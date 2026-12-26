use crate::hwkey;
use kpz_ffi::{
    CancelToken, Credentials, EntrySummary, GroupInfo, SecretBytes, Vault, VaultError, YubiKeyOtp,
};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::saving::Source;
use kpz_ffi::desktop::{DB_LIMIT, cost, keys};
const KEY_LIMIT: u64 = 16 << 20;
const READ_ERROR: &str = "Cannot read the database. Check access, size and offline availability.";
const KEY_ERROR: &str = "Cannot read the key file. Check access and size.";
const UNLOCK_ERROR: &str = "Cannot unlock. Check your password, key file and database.";
const KEYED_ERROR: &str = "Cannot unlock. Check your password, key file, hardware key and its slot.";

pub struct Reader {
    pub(crate) watch: Option<kpz_ffi::desktop::sync::Watch>,
    pub notice: Option<&'static str>,
    pub source: Source,
    pub vault: Arc<Vault>,
    /// Without the recycle bin.
    pub groups: Vec<GroupInfo>,
    /// Every group, the recycle bin and what is in it too.
    pub all: Vec<GroupInfo>,
    pub entries: Vec<EntrySummary>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.vault.lock();
    }
}

fn read_key(path: &Path) -> Result<SecretBytes, &'static str> {
    if !path.is_file() {
        return Err(KEY_ERROR);
    }
    let file = std::fs::File::open(path).map_err(|_| KEY_ERROR)?;
    let meta = file.metadata().map_err(|_| KEY_ERROR)?;
    if !meta.is_file() || meta.len() > KEY_LIMIT {
        return Err(KEY_ERROR);
    }
    let mut bytes = SecretBytes::new(Vec::with_capacity(meta.len() as usize + 1));
    file.take(meta.len() + 1)
        .read_to_end(bytes.as_mut_vec())
        .map_err(|_| KEY_ERROR)?;
    if bytes.len() as u64 != meta.len() {
        return Err(KEY_ERROR);
    }
    Ok(bytes)
}

impl Reader {
    /// Runs on a worker. No path, library error or database value crosses the error boundary.
    pub fn open(
        path: &Path,
        key: Option<&Path>,
        password: SecretBytes,
        token: Arc<CancelToken>,
    ) -> Result<Self, &'static str> {
        Self::open_keyed(path, key, password, None, token)
    }

    /// `open`, for a database that also needs this hardware key. The wait for a touch ends
    /// with the key's own `cancel`.
    pub fn open_keyed(
        path: &Path,
        key: Option<&Path>,
        password: SecretBytes,
        device: Option<Arc<YubiKeyOtp>>,
        token: Arc<CancelToken>,
    ) -> Result<Self, &'static str> {
        if token.is_cancelled() || !path.is_file() {
            return Err(READ_ERROR);
        }
        let requested = path.to_owned();
        let path = path.canonicalize().map_err(|_| READ_ERROR)?;
        let digest = kpz_store::path_digest(&path).map_err(|_| READ_ERROR)?;
        let loaded = kpz_store::load_bounded(&path, DB_LIMIT).map_err(|_| READ_ERROR)?;
        cost::check(&loaded.bytes)?;
        let key_file = key.map(read_key).transpose()?;
        let password = (!password.is_empty() || (key_file.is_none() && device.is_none())).then_some(password);
        let has_key_file = key_file.is_some();
        let credentials = Credentials { password, key_file };
        let vault = match device {
            None => Vault::open(loaded.bytes, credentials, Some(token.clone()))
                .map_err(|e| keys::unlock_error(&e, has_key_file))?,
            Some(device) => {
                Vault::open_with_hardware_key(loaded.bytes, credentials, device, Some(token.clone()))
                    .map_err(|e| match e {
                        VaultError::Unsupported => "A KDBX 3.1 database cannot use a hardware key.",
                        VaultError::WrongKey => KEYED_ERROR,
                        _ => hwkey::describe(&e).unwrap_or(keys::unlock_error(&e, false)),
                    })?
            }
        };
        if token.is_cancelled() {
            return Err(UNLOCK_ERROR);
        }
        Self::from_vault(
            vault,
            Source {
                identity: loaded.identity,
                requested,
                path,
                digest,
            },
        )
    }

    pub fn from_vault(vault: Arc<Vault>, source: Source) -> Result<Self, &'static str> {
        let mut reader = Self {
            watch: None,
            notice: None,
            source,
            vault,
            groups: Vec::new(),
            all: Vec::new(),
            entries: Vec::new(),
        };
        reader.all = reader.vault.groups().map_err(|_| UNLOCK_ERROR)?;
        reader.groups = reader.all.clone();
        reader.groups.retain(|g| !g.in_recycle_bin && !g.is_recycle_bin);
        reader.entries = reader
            .vault
            .entries(String::new(), Default::default())
            .map_err(|_| UNLOCK_ERROR)?;
        reader
            .entries
            .sort_by_cached_key(|e| e.title.as_deref().unwrap_or_default().to_lowercase());
        Ok(reader)
    }
}

pub fn matches(row: &EntrySummary, query: &str, group: Option<&str>, codes: bool) -> bool {
    if row.in_recycle_bin || group.is_some_and(|id| id != row.group_id) || (codes && !row.has_otp) {
        return false;
    }
    query.is_empty()
        || [&row.title, &row.user_name, &row.url]
            .into_iter()
            .flatten()
            .chain(row.tags.iter())
            .any(|s| s.to_lowercase().contains(query))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;
    pub const FAST: &str = "k40_aeskdf10_aes_pw.kdbx";
    #[cfg(feature = "linux-ui")]
    pub const OTP: &str = "k40_argon2d64m_aes_pw_totp.kdbx";

    pub fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    fn open(file: &str, key: Option<&str>, password: &[u8]) -> Result<Reader, &'static str> {
        Reader::open(
            &fixture(file),
            key.map(fixture).as_deref(),
            SecretBytes::new(password.to_vec()),
            Arc::new(CancelToken::new()),
        )
    }

    /// A database whose header asks for more AES-KDF rounds than any program sets.
    #[cfg(feature = "linux-ui")]
    pub fn costly() -> Result<Vec<u8>, &'static str> {
        const E: &str = "no fixture";
        for file in std::fs::read_dir(fixture("")).map_err(|_| E)?.flatten() {
            let Ok(mut bytes) = std::fs::read(file.path()) else {
                continue;
            };
            let Ok(cost) = kpz_ffi::kdf_cost_slice(&bytes) else {
                continue;
            };
            let rounds = cost.rounds.to_le_bytes();
            if cost.memory_bytes == 0
                && cost.rounds > 1000
                && let Some(at) = bytes.windows(8).position(|w| w == rounds)
            {
                bytes.splice(at..at + 8, 300_000_000u64.to_le_bytes());
                // KDBX 4 also checks a hash of its header.
                if kpz_ffi::kdf_cost_slice(&bytes).is_ok_and(|c| c.unusual) {
                    return Ok(bytes);
                }
            }
        }
        Err(E)
    }

    #[test]
    fn password_reader_filter_and_lock() -> Result<(), &'static str> {
        let before = std::fs::read(fixture(FAST)).map_err(|_| READ_ERROR)?;
        let reader = open(FAST, None, b"demopass")?;
        let row = reader.entries.first().ok_or("missing entry")?;
        assert!(matches(row, "test", Some(&row.group_id), false));
        assert!(matches(row, "jdoe", None, false));
        assert!(!matches(row, "", Some("other"), false));
        assert!(!matches(row, "", None, true));
        assert!(!matches(row, "hunter2", None, false));
        let vault = reader.vault.clone();
        drop(reader);
        assert!(vault.is_locked());
        assert!(std::fs::read(fixture(FAST)).map_err(|_| READ_ERROR)? == before);
        Ok(())
    }

    #[test]
    fn key_only_and_combined_credentials() -> Result<(), &'static str> {
        let key = open(
            "k3_aeskdf100_keyfile_arbitrary.kdbx",
            Some("keyfile_arbitrary128.key"),
            b"",
        )?;
        assert!(!key.entries.is_empty());
        let file = "gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx";
        let both = open(file, Some("gen_keyfile_raw32.key"), b"fixturepass")?;
        assert!(!both.entries.is_empty());
        assert!(open(file, None, b"fixturepass").is_err());
        Ok(())
    }

    #[test]
    fn rejects_invalid_and_cancelled_input() {
        assert!(matches!(open(FAST, None, b"wrong"), Err(e) if e.starts_with("Wrong password.")));
        assert!(matches!(open(FAST, Some("missing"), b""), Err(KEY_ERROR)));
        assert!(matches!(open("", None, b""), Err(READ_ERROR)));
        assert!(open("gen_keyfile_raw32.key", None, b"").is_err());
        let token = Arc::new(CancelToken::new());
        token.cancel();
        assert!(
            Reader::open(
                &fixture(FAST),
                None,
                SecretBytes::new(b"demopass".to_vec()),
                token
            )
            .is_err()
        );
    }
}
