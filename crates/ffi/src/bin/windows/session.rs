//! No Win32 handles cross into the unlock worker. Dropping its receiver
//! cancels derivation and makes a late result unreachable by a new session.
use kpz_ffi::{CancelToken, Credentials, EntrySummary, SearchOptions, SecretBytes, Vault};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// The defaults, for tests. The live values come from the shared settings.
#[cfg(test)]
pub const IDLE: Duration = Duration::from_secs(300);
#[cfg(test)]
pub const CLIPBOARD: Duration = Duration::from_secs(30);

/// How long without input before locking, now; `None` is an explicit "never".
pub fn idle() -> Option<Duration> {
    idle_for(&super::settings::current())
}

pub fn idle_for(settings: &super::settings::Settings) -> Option<Duration> {
    settings
        .idle_minutes
        .map(|m| Duration::from_secs(u64::from(m) * 60))
}

/// How long a copied value stays on the clipboard, now.
pub fn clipboard() -> Duration {
    Duration::from_secs(u64::from(super::settings::current().clipboard_seconds))
}

type Result<T> = std::result::Result<T, &'static str>;
const READ_ERROR: &str = "Cannot read this file. Check access, size and offline availability.";
pub const DB_LIMIT: u64 = 512 << 20;
pub const KEY_LIMIT: u64 = 16 << 20;

pub fn read(path: &Path, limit: u64) -> Result<SecretBytes> {
    let file = File::open(path).map_err(|_| READ_ERROR)?;
    let meta = file.metadata().map_err(|_| READ_ERROR)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(READ_ERROR);
    }
    let mut bytes = SecretBytes::new(Vec::with_capacity(meta.len() as usize + 1));
    file.take(meta.len() + 1)
        .read_to_end(bytes.as_mut_vec())
        .map_err(|_| READ_ERROR)?;
    if bytes.len() as u64 != meta.len() {
        return Err(READ_ERROR);
    }
    Ok(bytes)
}

pub struct Opened {
    pub vault: Arc<Vault>,
    pub identity: kpz_store::FileIdentity,
}

pub fn check_cost(bytes: &[u8]) -> Result<()> {
    let cost = kpz_ffi::kdf_cost_slice(bytes).map_err(|_| "Cannot read the KDBX header.")?;
    if cost.unusual || cost.memory_bytes > 512 << 20 {
        return Err("Key derivation exceeds the Windows preview limit.");
    }
    Ok(())
}

fn unlock(
    path: PathBuf,
    key: Option<PathBuf>,
    password: Option<SecretBytes>,
    token: Arc<CancelToken>,
) -> Result<Opened> {
    let kpz_store::Loaded { bytes, identity } =
        kpz_store::load_bounded(&path, DB_LIMIT).map_err(|_| READ_ERROR)?;
    check_cost(&bytes)?;
    let key_file = key.as_deref().map(|p| read(p, KEY_LIMIT)).transpose()?;
    if token.is_cancelled() {
        return Err("Cancelled.");
    }
    let vault = Vault::open(bytes, Credentials { password, key_file }, Some(token))
        .map_err(|_| "Cannot unlock. Check the password, key file and database.")?;
    Ok(Opened { vault, identity })
}

pub struct Pending {
    token: Arc<CancelToken>,
    rx: mpsc::Receiver<Result<Opened>>,
}

impl Pending {
    pub fn start(path: PathBuf, key: Option<PathBuf>, password: Option<SecretBytes>) -> Result<Self> {
        Self::spawn(move |cancel| unlock(path, key, password, cancel))
    }

    /// Run any job that ends in an open database (an unlock, or creating a new
    /// file) on a worker. Dropping the `Pending` cancels its token.
    pub fn spawn(job: impl FnOnce(Arc<CancelToken>) -> Result<Opened> + Send + 'static) -> Result<Self> {
        let token = Arc::new(CancelToken::new());
        let cancel = token.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(job(cancel));
            })
            .map_err(|_| "Cannot start unlock.")?;
        Ok(Self { token, rx })
    }

    pub fn poll(&self) -> Option<Result<Opened>> {
        match self.rx.try_recv() {
            Ok(value) => Some(value),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("Unlock interrupted.")),
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

pub fn search(vault: &Vault, query: String, group_id: Option<String>) -> Result<Vec<EntrySummary>> {
    vault
        .entries(
            query,
            SearchOptions {
                group_id,
                include_subgroups: true,
                ..Default::default()
            },
        )
        .map_err(|_| "Cannot search this database.")
}

pub fn expired(last: Instant, now: Instant, limit: Duration) -> bool {
    now.saturating_duration_since(last) >= limit
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx")
    }

    #[test]
    fn read_only_session() -> std::result::Result<(), &'static str> {
        let original = read(&fixture(), DB_LIMIT)?;
        let pending = Pending::start(fixture(), None, Some(SecretBytes::new(b"demopass".to_vec())))?;
        let start = Instant::now();
        let vault = loop {
            if let Some(result) = pending.poll() {
                break result?.vault;
            }
            if start.elapsed() > Duration::from_secs(15) {
                return Err("worker timeout");
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let entries = search(&vault, String::new(), None)?;
        let first = entries.first().ok_or("missing fixture entry")?;
        assert!(!search(&vault, String::new(), Some(first.group_id.clone()))?.is_empty());
        assert!(search(&vault, "unmatched-unique-query".into(), None)?.is_empty());
        vault.lock();
        assert!(search(&vault, String::new(), None).is_err());
        assert!(vault.resolve(first.id.clone(), "Password".into()).is_err());
        assert!(read(&fixture(), DB_LIMIT)?.as_bytes() == original.as_bytes());
        Ok(())
    }

    #[test]
    fn rejected_inputs_and_deadlines() {
        assert!(read(&fixture(), 1).is_err());
        assert!(unlock(fixture(), None, None, Arc::new(CancelToken::new())).is_err());
        let now = Instant::now();
        assert!(!expired(now, now + CLIPBOARD, IDLE));
        assert!(expired(now, now + IDLE, IDLE));
        assert!(expired(now, now + CLIPBOARD, CLIPBOARD));
        let mut settings = super::super::settings::Settings::default();
        assert_eq!(idle_for(&settings), Some(IDLE));
        settings.idle_minutes = Some(720);
        assert_eq!(idle_for(&settings), Some(Duration::from_secs(720 * 60)));
        settings.idle_minutes = None;
        assert_eq!(idle_for(&settings), None);
    }
}
