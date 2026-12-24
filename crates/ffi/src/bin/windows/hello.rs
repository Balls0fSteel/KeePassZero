//! Windows Hello quick unlock (D23): the Windows counterpart of the Mac's Touch ID unlock.
//!
//! After a full unlock the client may keep the D20 quick-unlock material (composite key,
//! transformed key, KDF fingerprint) in a small file under `%LOCALAPPDATA%\KeePassZero\quick`.
//! The file is encrypted by DPAPI for the current user. The DPAPI entropy is the SHA-256 of
//! a Windows Hello signature over a random per-database challenge, made with an RSA key that
//! the Microsoft Passport key storage provider keeps behind the Hello gesture. RSA PKCS#1 v1.5
//! signing is deterministic, so the same gesture gives the same entropy; ECDSA would not. No
//! cipher, hash or KDF is written here (D3): DPAPI, the key store and `sha2` do the work.
//!
//! Everything platform-specific sits behind two small traits so the file format, the expiry
//! rules and the removal rules run in tests with fakes. The real implementations at the end
//! of the file are compiled on Windows only.
//!
//! File format, version 1 (all numbers big endian):
//!
//! | Offset | Length | Content |
//! |---|---|---|
//! | 0 | 4 | `KPZH` |
//! | 4 | 1 | version, `1` |
//! | 5 | 3 | flags and reserved, zero |
//! | 8 | 32 | challenge (random, per file) |
//! | 40 | 8 | created: Unix seconds of the last full unlock |
//! | 48 | 8 | expires: created plus 7 days |
//! | 56 | 32 | KDF fingerprint of the material (D20) |
//! | 88 | 4 | length of the DPAPI blob |
//! | 92 | n | DPAPI blob of: these first 88 bytes, then the 97-byte material |
//!
//! The first 88 bytes are in the clear so a screen can tell, without asking for a gesture,
//! whether a usable file exists. They are repeated inside the encrypted part and must match,
//! so moving the dates or the fingerprint outside changes nothing but makes the file refuse.
//! The file name is a hash of the canonical database path; no path is stored anywhere.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

/// D20: the material expires this long after the last full unlock.
pub const EXPIRY_SECS: u64 = 7 * 24 * 60 * 60;
const MAGIC: &[u8; 4] = b"KPZH";
const VERSION: u8 = 1;
const HEADER: usize = 88;
/// The `quick` module's material: version, composite key, transformed key, fingerprint.
const MATERIAL: usize = 97;
const FILE_LIMIT: u64 = 8192;
/// A clock this far ahead of the file's own date means the file or the clock is wrong.
const SKEW_SECS: u64 = 24 * 60 * 60;

/// Why a step did not work. The text for the user is always the same neutral line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// The user closed the Hello prompt.
    Cancelled,
    /// Hello (or the key store) is not usable now; try again later.
    Unavailable,
    /// This file can never work again (expired, Hello key changed, damaged): it is deleted.
    Gone,
    /// Anything else, such as a write error.
    Failed,
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Fail {}

impl Fail {
    pub fn message(self) -> &'static str {
        match self {
            Fail::Cancelled => "Windows Hello was cancelled. Enter your password.",
            _ => "Windows Hello could not unlock this database. Enter your password.",
        }
    }
}

/// The Hello key: one signature per challenge, made behind the gesture.
pub trait Signer {
    fn available(&self) -> bool;
    /// Sign `challenge` (the prompt belongs to the window `owner`). With `create`, a missing
    /// key is made first; without it a missing key is `Gone`.
    fn sign(&self, owner: isize, challenge: &[u8; 32], create: bool) -> Result<Zeroizing<Vec<u8>>, Fail>;
    /// Delete the key.
    fn forget(&self);
}

/// Encryption for the current user with optional entropy.
pub trait Protector {
    fn protect(&self, plain: &[u8], entropy: &[u8; 32]) -> Result<Vec<u8>, Fail>;
    fn unprotect(&self, blob: &[u8], entropy: &[u8; 32]) -> Result<Zeroizing<Vec<u8>>, Fail>;
}

/// What a session that has used Hello keeps in memory so a save can refresh the file
/// without a second gesture. Wiped when dropped; the window drops it on lock.
#[derive(Clone)]
pub struct Armed {
    challenge: [u8; 32],
    entropy: Zeroizing<[u8; 32]>,
    created: u64,
    expires: u64,
}

impl std::fmt::Debug for Armed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Armed").finish_non_exhaustive()
    }
}

struct Header {
    challenge: [u8; 32],
    created: u64,
    expires: u64,
    fingerprint: [u8; 32],
}

impl Header {
    fn encode(&self) -> [u8; HEADER] {
        let mut out = [0u8; HEADER];
        let parts: [(usize, &[u8]); 6] = [
            (0, MAGIC),
            (4, &[VERSION]),
            (8, &self.challenge),
            (40, &self.created.to_be_bytes()),
            (48, &self.expires.to_be_bytes()),
            (56, &self.fingerprint),
        ];
        for (at, bytes) in parts {
            if let Some(slot) = out.get_mut(at..at + bytes.len()) {
                slot.copy_from_slice(bytes);
            }
        }
        out
    }

    fn parse(bytes: &[u8]) -> Option<Header> {
        let head = bytes.get(..HEADER)?;
        if head.get(..4)? != MAGIC || *head.get(4)? != VERSION || head.get(5..8)? != [0, 0, 0] {
            return None;
        }
        Some(Header {
            challenge: head.get(8..40)?.try_into().ok()?,
            created: u64::from_be_bytes(head.get(40..48)?.try_into().ok()?),
            expires: u64::from_be_bytes(head.get(48..56)?.try_into().ok()?),
            fingerprint: head.get(56..88)?.try_into().ok()?,
        })
    }

    fn usable(&self, now: u64) -> bool {
        now < self.expires
            && self.created <= now.saturating_add(SKEW_SECS)
            && self.expires == self.created.saturating_add(EXPIRY_SECS)
    }
}

/// The material for `vault`, or `None` when quick unlock is not allowed for it: a database
/// with a hardware key (D15, D23), or no credentials, or no file yet.
pub fn material_of(vault: &kpz_ffi::Vault) -> Option<kpz_ffi::SecretBytes> {
    if vault.uses_hardware_key().unwrap_or(true) {
        return None;
    }
    vault.quick_unlock_material().ok()
}

/// A `.tmp-*` file older than this is the leftover of a write that never finished.
const STALE_TMP_SECS: u64 = 600;

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The folder of Hello files and the rules around it.
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// `%LOCALAPPDATA%\KeePassZero\quick`.
    pub fn default_dir() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
        Some(PathBuf::from(base).join("KeePassZero").join("quick"))
    }

    /// The default store, when the folder can be named. Tests of the window never reach the
    /// real folder, the real key or a Hello prompt.
    pub fn standard() -> Option<Store> {
        if cfg!(test) {
            return None;
        }
        Self::default_dir().map(Store::new)
    }

    /// The file name stem for a database: a hash of its canonical path, never the path.
    fn id(db: &Path) -> String {
        let path = fs::canonicalize(db).unwrap_or_else(|_| db.to_path_buf());
        let mut hash = Sha256::new();
        hash.update(b"kpz-hello-file-v1\0");
        hash.update(path.to_string_lossy().to_lowercase().as_bytes());
        hash.finalize()
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn file(&self, db: &Path) -> PathBuf {
        self.dir.join(format!("{}.bin", Self::id(db)))
    }

    fn read(&self, db: &Path) -> Option<Zeroizing<Vec<u8>>> {
        use std::io::Read;
        let file = fs::File::open(self.file(db)).ok()?;
        let mut bytes = Zeroizing::new(Vec::new());
        file.take(FILE_LIMIT + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= FILE_LIMIT).then_some(bytes)
    }

    /// Whether a usable, unexpired file exists for `db`. Asks for no gesture.
    pub fn offered(&self, db: &Path, now: u64) -> bool {
        self.read(db)
            .and_then(|bytes| Header::parse(&bytes))
            .is_some_and(|h| h.usable(now))
    }

    pub fn remove(&self, db: &Path) {
        let _ = fs::remove_file(self.file(db));
    }

    /// Remove every file (quick unlock switched off).
    pub fn remove_all(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.ends_with(".bin") || name.starts_with(".tmp-") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// At start: remove files whose time is up (or that cannot be read as ours) and stale
    /// half-written `.tmp-*` files, so an abandoned database leaves nothing behind. A file in
    /// use is never older than its expiry, so nothing live is touched.
    pub fn sweep(&self, now: u64) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let remove = if name.ends_with(".bin") {
                use std::io::Read;
                let mut head = [0u8; HEADER];
                let readable = fs::File::open(entry.path())
                    .and_then(|mut f| f.read_exact(&mut head))
                    .is_ok();
                !(readable && Header::parse(&head).is_some_and(|h| h.usable(now)))
            } else if name.starts_with(".tmp-") {
                entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_none_or(|age| age.as_secs() > STALE_TMP_SECS)
            } else {
                false
            };
            if remove {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn write(
        &self,
        db: &Path,
        header: &Header,
        entropy: &[u8; 32],
        material: &[u8],
        p: &dyn Protector,
    ) -> Result<(), Fail> {
        if material.len() != MATERIAL || material.first() != Some(&1) {
            return Err(Fail::Failed);
        }
        let head = header.encode();
        let mut plain = Zeroizing::new(Vec::with_capacity(HEADER + MATERIAL));
        plain.extend_from_slice(&head);
        plain.extend_from_slice(material);
        let protected = p.protect(&plain, entropy)?;
        let mut out = Vec::with_capacity(HEADER + 4 + protected.len());
        out.extend_from_slice(&head);
        out.extend_from_slice(
            &u32::try_from(protected.len())
                .map_err(|_| Fail::Failed)?
                .to_be_bytes(),
        );
        out.extend_from_slice(&protected);
        write_atomic(&self.dir, &self.file(db), &out).map_err(|_| Fail::Failed)
    }

    /// Make a new file after a full unlock: new challenge, one Hello gesture, new dates.
    pub fn arm(
        &self,
        db: &Path,
        material: &[u8],
        owner: isize,
        now: u64,
        signer: &dyn Signer,
        p: &dyn Protector,
    ) -> Result<Armed, Fail> {
        if !signer.available() {
            return Err(Fail::Unavailable);
        }
        let fingerprint: [u8; 32] = material
            .get(65..MATERIAL)
            .and_then(|f| f.try_into().ok())
            .ok_or(Fail::Failed)?;
        let mut challenge = [0u8; 32];
        getrandom::fill(&mut challenge).map_err(|_| Fail::Failed)?;
        let signature = signer.sign(owner, &challenge, true)?;
        let armed = Armed {
            challenge,
            entropy: Zeroizing::new(Sha256::digest(&*signature).into()),
            created: now,
            expires: now.saturating_add(EXPIRY_SECS),
        };
        drop(signature);
        let header = Header {
            challenge,
            created: armed.created,
            expires: armed.expires,
            fingerprint,
        };
        self.write(db, &header, &armed.entropy, material, p)?;
        Ok(armed)
    }

    /// Write the file again with fresh material (after a save, or after a quick unlock that
    /// had to run the KDF). The dates stay those of the last full unlock; no gesture.
    pub fn refresh(
        &self,
        db: &Path,
        armed: &Armed,
        material: &[u8],
        now: u64,
        p: &dyn Protector,
    ) -> Result<(), Fail> {
        if now >= armed.expires {
            self.remove(db);
            return Err(Fail::Gone);
        }
        let fingerprint: [u8; 32] = material
            .get(65..MATERIAL)
            .and_then(|f| f.try_into().ok())
            .ok_or(Fail::Failed)?;
        let header = Header {
            challenge: armed.challenge,
            created: armed.created,
            expires: armed.expires,
            fingerprint,
        };
        self.write(db, &header, &armed.entropy, material, p)
    }

    /// Read the file, ask for the gesture and give back the material. A file that can never
    /// work again is deleted; a cancelled or unavailable prompt leaves it alone.
    pub fn unlock(
        &self,
        db: &Path,
        owner: isize,
        now: u64,
        signer: &dyn Signer,
        p: &dyn Protector,
    ) -> Result<(Zeroizing<Vec<u8>>, Armed), Fail> {
        let bytes = self.read(db).ok_or(Fail::Gone)?;
        let result = self.unlock_bytes(&bytes, owner, now, signer, p);
        if result.as_ref().err() == Some(&Fail::Gone) {
            self.remove(db);
        }
        result
    }

    fn unlock_bytes(
        &self,
        bytes: &[u8],
        owner: isize,
        now: u64,
        signer: &dyn Signer,
        p: &dyn Protector,
    ) -> Result<(Zeroizing<Vec<u8>>, Armed), Fail> {
        let header = Header::parse(bytes).ok_or(Fail::Gone)?;
        if !header.usable(now) {
            return Err(Fail::Gone);
        }
        let len = bytes
            .get(HEADER..HEADER + 4)
            .and_then(|l| l.try_into().ok())
            .map(u32::from_be_bytes)
            .ok_or(Fail::Gone)? as usize;
        let blob = bytes
            .get(HEADER + 4..)
            .filter(|b| b.len() == len)
            .ok_or(Fail::Gone)?;
        let signature = signer.sign(owner, &header.challenge, false)?;
        let entropy = Zeroizing::new(<[u8; 32]>::from(Sha256::digest(&*signature)));
        drop(signature);
        let plain = p.unprotect(blob, &entropy).map_err(|_| Fail::Gone)?;
        let inner = Header::parse(&plain).ok_or(Fail::Gone)?;
        let same = plain.get(..HEADER) == bytes.get(..HEADER);
        if !same || plain.len() != HEADER + MATERIAL || inner.fingerprint != header.fingerprint {
            return Err(Fail::Gone);
        }
        let material = Zeroizing::new(plain.get(HEADER..).ok_or(Fail::Gone)?.to_vec());
        if material.get(65..) != Some(&header.fingerprint[..]) {
            return Err(Fail::Gone);
        }
        Ok((
            material,
            Armed {
                challenge: header.challenge,
                entropy,
                created: header.created,
                expires: header.expires,
            },
        ))
    }
}

/// Open `db` with the Hello file: the gesture, then the quick-unlock path. A failure gives
/// the neutral line for the status; a file that can never work again is deleted on the way.
/// `armed` receives the session's secret so a later save can refresh the file.
#[allow(clippy::too_many_arguments)]
pub fn quick_unlock(
    db: &Path,
    owner: isize,
    store: &Store,
    signer: &dyn Signer,
    p: &dyn Protector,
    token: std::sync::Arc<kpz_ffi::CancelToken>,
    armed: &std::sync::Mutex<Option<Armed>>,
) -> Result<super::session::Opened, &'static str> {
    use super::{
        cost,
        session::{DB_LIMIT, Opened},
    };
    use kpz_ffi::{SecretBytes, UnlockPath, Vault, VaultError};
    let (material, session) = store.unlock(db, owner, now(), signer, p).map_err(Fail::message)?;
    let kpz_store::Loaded { bytes, identity } =
        kpz_store::load_bounded(db, DB_LIMIT).map_err(|_| Fail::Failed.message())?;
    let fast = kpz_ffi::quick_unlock_skips_kdf(bytes.clone(), SecretBytes::new(material.to_vec()));
    if fast {
        // The key derivation of this very file ran for an earlier unlock, so its cost was
        // agreed to then. Later saves and merges run it again.
        cost::agree(&bytes);
    } else {
        cost::check(&bytes)?;
    }
    let vault = Vault::open_with_quick_unlock(bytes, SecretBytes::new(material.to_vec()), Some(token))
        .map_err(|e| {
            if matches!(e, VaultError::WrongKey) {
                // The credentials changed elsewhere: this file can never work again.
                store.remove(db);
            }
            match e {
                VaultError::Cancelled => "Cancelled.",
                _ => Fail::Failed.message(),
            }
        })?;
    drop(material);
    if vault
        .unlock_path()
        .is_ok_and(|path| path == UnlockPath::QuickUnlockWithKdf)
        && let Some(fresh) = material_of(&vault)
    {
        // Another app renewed the KDF seed: keep the dates, store the new fingerprint.
        let _ = store.refresh(db, &session, fresh.as_bytes(), now(), p);
    }
    *armed.lock().unwrap_or_else(|e| e.into_inner()) = Some(session);
    Ok(Opened { vault, identity })
}

fn write_atomic(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let mut nonce = [0u8; 4];
    let _ = getrandom::fill(&mut nonce);
    let temp = dir.join(format!(".tmp-{:08x}", u32::from_be_bytes(nonce)));
    let result = (|| {
        let mut file = fs::File::create_new(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// The tail of the Passport key name for this edition (D25). The key store is not
/// virtualised for packaged apps, so each edition has its own key: with one shared name,
/// turning Hello off in one edition would delete the other's key. The portable names are
/// the ones existing users' keys already have and must never change.
#[cfg(any(windows, test))]
fn key_tail(packaged: bool) -> &'static str {
    if packaged {
        "//KeePassZeroStore//Hello1"
    } else {
        "//KeePassZero//Hello1"
    }
}

/// The probe name that goes with [`key_tail`].
#[cfg(any(windows, test))]
fn probe_tail(packaged: bool) -> &'static str {
    if packaged {
        "//KeePassZeroStore//HelloProbe"
    } else {
        "//KeePassZero//HelloProbe"
    }
}

#[cfg(windows)]
pub use real::{Dpapi, Passport};

#[cfg(windows)]
mod real {
    use super::{Fail, Protector, Signer};
    use sha2::{Digest, Sha256};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{
        CloseHandle, LocalFree, NTE_BAD_KEYSET, NTE_EXISTS, NTE_NO_KEY, NTE_NOT_FOUND, NTE_USER_CANCELLED,
    };
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::Cryptography::*;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use zeroize::Zeroizing;

    /// `HRESULT_FROM_WIN32(ERROR_CANCELLED)`.
    const CANCELLED: i32 = 0x800704C7_u32 as i32;
    // The Passport provider names keys `<user SID>//<app>//<key>` and refuses other shapes
    // (checked on Windows 11: a bare name is an invalid parameter, a name with a wrong SID
    // an invalid-SID error). One key per Windows user and edition (`key_tail`). The probe name
    // is only ever used to ask "can this user make a Hello key?" without touching the real
    // key (which every database's quick unlock shares).

    /// The current user's SID as text.
    fn user_sid() -> Option<String> {
        let mut token = null_mut();
        // SAFETY: the pseudo handle needs no closing; `token` is a valid out pointer.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let mut need = 0u32;
        // SAFETY: a size query with no buffer.
        unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut need) };
        let mut buffer = vec![0u64; (need as usize).div_ceil(8).max(1)];
        // SAFETY: the buffer is at least `need` bytes and 8-byte aligned.
        let ok =
            unsafe { GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), need, &mut need) };
        // SAFETY: the token was opened above.
        unsafe { CloseHandle(token) };
        if ok == 0 {
            return None;
        }
        // SAFETY: on success the buffer starts with a TOKEN_USER whose SID lives inside it.
        let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        let mut text: *mut u16 = null_mut();
        // SAFETY: `sid` is valid; the string is allocated by the call and freed below.
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
            return None;
        }
        let mut len = 0;
        // SAFETY: the string is NUL-terminated.
        while unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `len` units were just counted.
        let out = String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) }).ok();
        // SAFETY: allocated by ConvertSidToStringSidW with LocalAlloc.
        unsafe { LocalFree(text.cast()) };
        out
    }

    fn key_name() -> Result<Vec<u16>, Fail> {
        named(super::key_tail(crate::edition::packaged()))
    }

    fn named(tail: &str) -> Result<Vec<u16>, Fail> {
        let sid = user_sid().ok_or(Fail::Unavailable)?;
        Ok(format!("{sid}{tail}").encode_utf16().chain([0]).collect())
    }

    /// Whether a key-creation result says "Hello can make keys for this user": success, or
    /// the name already exists (someone made it first).
    fn can_make(hr: i32) -> bool {
        hr >= 0 || hr == NTE_EXISTS
    }
    const KEY_BITS: u32 = 2048;

    fn classify(hr: i32) -> Fail {
        match hr {
            NTE_USER_CANCELLED | CANCELLED => Fail::Cancelled,
            NTE_NO_KEY | NTE_BAD_KEYSET | NTE_NOT_FOUND => Fail::Gone,
            _ => Fail::Unavailable,
        }
    }

    /// A handle from the key store, freed on drop.
    struct Handle(usize);
    impl Drop for Handle {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: the handle came from NCrypt and is freed once.
                unsafe { NCryptFreeObject(self.0) };
            }
        }
    }

    fn provider() -> Result<Handle, Fail> {
        let mut h = 0usize;
        // SAFETY: `h` is a valid out pointer; the provider name is a static string.
        let hr = unsafe { NCryptOpenStorageProvider(&mut h, MS_NGC_KEY_STORAGE_PROVIDER, 0) };
        let handle = Handle(h);
        if hr < 0 { Err(classify(hr)) } else { Ok(handle) }
    }

    pub struct Passport;

    impl Passport {
        fn open(prov: &Handle) -> Result<Handle, i32> {
            let name = key_name().map_err(|_| NTE_NOT_FOUND)?;
            let mut key = 0usize;
            // SAFETY: valid provider, out pointer and a NUL-terminated name.
            let hr = unsafe { NCryptOpenKey(prov.0, &mut key, name.as_ptr(), 0, 0) };
            let handle = Handle(key);
            if hr < 0 { Err(hr) } else { Ok(handle) }
        }

        /// A new, not yet finalized key under `name`. Making one asks for no gesture; it fails
        /// when Hello is not set up for this user (`NTE_BAD_KEYSET` on the test machine without
        /// Hello). Never with the overwrite flag: whether a provider applies the overwrite
        /// before the key is finalized is not something to bet every database's key on.
        /// `Err` is the raw result (`NTE_EXISTS`: the name is taken).
        fn begin(prov: &Handle, name: &[u16]) -> Result<Handle, i32> {
            let mut key = 0usize;
            // SAFETY: valid provider, out pointer, static algorithm and a NUL-terminated name.
            let hr = unsafe {
                NCryptCreatePersistedKey(prov.0, &mut key, NCRYPT_RSA_ALGORITHM, name.as_ptr(), 0, 0)
            };
            let handle = Handle(key);
            if hr < 0 { Err(hr) } else { Ok(handle) }
        }

        fn create(prov: &Handle, owner: isize) -> Result<Handle, Fail> {
            let name = key_name()?;
            let handle = match Self::begin(prov, &name) {
                Ok(handle) => handle,
                // Another copy (or an earlier call) made the key first: use that one.
                Err(NTE_EXISTS) => return Self::open(prov).map_err(classify),
                Err(hr) => {
                    return Err(match classify(hr) {
                        Fail::Cancelled => Fail::Cancelled,
                        _ => Fail::Unavailable,
                    });
                }
            };
            let bits = KEY_BITS.to_le_bytes();
            // SAFETY: the buffers are valid for the sizes passed.
            let hr = unsafe { NCryptSetProperty(handle.0, NCRYPT_LENGTH_PROPERTY, bits.as_ptr(), 4, 0) };
            if hr < 0 {
                return Err(classify(hr));
            }
            Self::prompt_details(&handle, owner);
            // SAFETY: a valid, unfinalized key handle.
            let hr = unsafe { NCryptFinalizeKey(handle.0, 0) };
            if hr < 0 { Err(classify(hr)) } else { Ok(handle) }
        }

        /// Tie the prompt to our window and say what it is for.
        fn prompt_details(key: &Handle, owner: isize) {
            let hwnd = owner.to_ne_bytes();
            let text: Vec<u8> = "Unlock KeePassZero"
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            // SAFETY: the buffers are valid for the sizes passed. Failures only cost the owner
            // window or the caption of the prompt.
            unsafe {
                NCryptSetProperty(
                    key.0,
                    NCRYPT_WINDOW_HANDLE_PROPERTY,
                    hwnd.as_ptr(),
                    hwnd.len() as u32,
                    0,
                );
                NCryptSetProperty(
                    key.0,
                    NCRYPT_USE_CONTEXT_PROPERTY,
                    text.as_ptr(),
                    text.len() as u32,
                    0,
                );
            }
        }
    }

    impl Signer for Passport {
        fn available(&self) -> bool {
            // Called on every password unlock, so it must never touch the real key: look for
            // it, and if there is none ask whether a key could be made, under a separate
            // probe name. An unfinalized key is dropped (discarded) when its handle is freed.
            let Ok(prov) = provider() else { return false };
            if Self::open(&prov).is_ok() {
                return true;
            }
            named(super::probe_tail(crate::edition::packaged())).is_ok_and(|name| {
                match Self::begin(&prov, &name) {
                    Ok(_) => true,
                    Err(hr) => can_make(hr),
                }
            })
        }

        fn sign(&self, owner: isize, challenge: &[u8; 32], create: bool) -> Result<Zeroizing<Vec<u8>>, Fail> {
            let prov = provider()?;
            let key = match Self::open(&prov) {
                Ok(key) => {
                    Self::prompt_details(&key, owner);
                    key
                }
                Err(hr) if create && classify(hr) == Fail::Gone => Self::create(&prov, owner)?,
                Err(hr) => return Err(classify(hr)),
            };
            let hash = Sha256::digest(challenge);
            let padding = BCRYPT_PKCS1_PADDING_INFO {
                pszAlgId: BCRYPT_SHA256_ALGORITHM,
            };
            let mut out = Zeroizing::new(vec![0u8; (KEY_BITS / 8) as usize]);
            let mut written = 0u32;
            // SAFETY: every pointer is valid for the length passed; `padding` outlives the call.
            let hr = unsafe {
                NCryptSignHash(
                    key.0,
                    std::ptr::from_ref(&padding).cast(),
                    hash.as_ptr(),
                    hash.len() as u32,
                    out.as_mut_ptr(),
                    out.len() as u32,
                    &mut written,
                    NCRYPT_PAD_PKCS1_FLAG,
                )
            };
            if hr < 0 {
                return Err(classify(hr));
            }
            out.truncate(written as usize);
            Ok(out)
        }

        fn forget(&self) {
            let Ok(prov) = provider() else { return };
            let Ok(key) = Self::open(&prov) else { return };
            // SAFETY: a valid key handle; NCryptDeleteKey frees it, so it is not freed again.
            unsafe { NCryptDeleteKey(key.0, 0) };
            std::mem::forget(key);
        }
    }

    pub struct Dpapi;

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr().cast_mut(),
        }
    }

    /// Copy out of a system-allocated blob, wipe it and free it.
    fn take(out: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
        // SAFETY: DPAPI filled `pbData` with `cbData` bytes allocated with LocalAlloc.
        unsafe {
            let slice = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
            let copy = Zeroizing::new(slice.to_vec());
            for b in slice.iter_mut() {
                std::ptr::write_volatile(b, 0);
            }
            LocalFree(out.pbData.cast());
            copy
        }
    }

    impl Protector for Dpapi {
        fn protect(&self, plain: &[u8], entropy: &[u8; 32]) -> Result<Vec<u8>, Fail> {
            let (input, extra) = (blob(plain), blob(entropy));
            let mut out = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: null_mut(),
            };
            // SAFETY: the blobs point at live slices; `out` is filled by the call.
            let ok = unsafe {
                CryptProtectData(
                    &input,
                    null(),
                    &extra,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            };
            if ok == 0 {
                return Err(Fail::Failed);
            }
            Ok(take(out).to_vec())
        }

        fn unprotect(&self, sealed: &[u8], entropy: &[u8; 32]) -> Result<Zeroizing<Vec<u8>>, Fail> {
            let (input, extra) = (blob(sealed), blob(entropy));
            let mut out = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: null_mut(),
            };
            // SAFETY: as above.
            let ok = unsafe {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    &extra,
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            };
            if ok == 0 {
                return Err(Fail::Gone);
            }
            Ok(take(out))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_probe_and_the_real_key_never_share_a_name() -> Result<(), Fail> {
            for packaged in [false, true] {
                assert_ne!(
                    named(super::super::key_tail(packaged))?,
                    named(super::super::probe_tail(packaged))?
                );
            }
            assert_ne!(
                named(super::super::key_tail(false))?,
                named(super::super::key_tail(true))?,
                "the editions never share a key"
            );
            assert!(
                can_make(0) && can_make(NTE_EXISTS),
                "an existing name is no failure"
            );
            assert!(!can_make(NTE_BAD_KEYSET), "no Hello set up for this user");
            assert!(!can_make(NTE_USER_CANCELLED));
            Ok(())
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    #[cfg(windows)]
    use super::Dpapi;
    use super::*;
    use std::cell::{Cell, RefCell};

    type Test = Result<(), Box<dyn std::error::Error>>;
    const NOW: u64 = 1_700_000_000;

    #[test]
    fn key_names_per_edition_and_the_portable_ones_never_change() {
        // Existing users' keys carry these exact names.
        assert_eq!(key_tail(false), "//KeePassZero//Hello1");
        assert_eq!(probe_tail(false), "//KeePassZero//HelloProbe");
        assert_eq!(key_tail(true), "//KeePassZeroStore//Hello1");
        assert_eq!(probe_tail(true), "//KeePassZeroStore//HelloProbe");
        assert_ne!(key_tail(true), key_tail(false));
        assert_ne!(probe_tail(true), probe_tail(false));
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn dir() -> Result<Dir, Box<dyn std::error::Error>> {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|_| "randomness")?;
        let path = std::env::temp_dir().join(format!("kpz-hello-{:016x}", u64::from_be_bytes(nonce)));
        fs::create_dir(&path)?;
        Ok(Dir(path))
    }

    /// A key that signs deterministically from its secret, like RSA PKCS#1 v1.5 does.
    struct FakeSigner {
        key: RefCell<Option<u8>>,
        next: Cell<u8>,
        cancel: Cell<bool>,
        off: Cell<bool>,
        signs: Cell<u32>,
    }
    impl FakeSigner {
        fn new() -> Self {
            Self {
                key: RefCell::new(None),
                next: Cell::new(1),
                cancel: Cell::new(false),
                off: Cell::new(false),
                signs: Cell::new(0),
            }
        }
        /// "Hello was reset": the next key is a different one.
        fn reset(&self) {
            self.next.set(self.next.get() + 1);
            *self.key.borrow_mut() = None;
        }
    }
    impl Signer for FakeSigner {
        fn available(&self) -> bool {
            !self.off.get()
        }
        fn sign(&self, _: isize, challenge: &[u8; 32], create: bool) -> Result<Zeroizing<Vec<u8>>, Fail> {
            if self.off.get() {
                return Err(Fail::Unavailable);
            }
            if self.cancel.get() {
                return Err(Fail::Cancelled);
            }
            if self.key.borrow().is_none() {
                if !create {
                    return Err(Fail::Gone);
                }
                *self.key.borrow_mut() = Some(self.next.get());
            }
            self.signs.set(self.signs.get() + 1);
            let mut h = Sha256::new();
            h.update([self.key.borrow().unwrap_or(0)]);
            h.update(challenge);
            Ok(Zeroizing::new(h.finalize().to_vec()))
        }
        fn forget(&self) {
            *self.key.borrow_mut() = None;
        }
    }

    /// Not encryption: it only refuses a wrong entropy, as DPAPI does.
    struct FakeProtector;
    impl Protector for FakeProtector {
        fn protect(&self, plain: &[u8], entropy: &[u8; 32]) -> Result<Vec<u8>, Fail> {
            let mut out = Sha256::digest(entropy).to_vec();
            out.extend_from_slice(plain);
            Ok(out)
        }
        fn unprotect(&self, blob: &[u8], entropy: &[u8; 32]) -> Result<Zeroizing<Vec<u8>>, Fail> {
            let (tag, rest) = blob.split_at_checked(32).ok_or(Fail::Failed)?;
            if tag != Sha256::digest(entropy).as_slice() {
                return Err(Fail::Failed);
            }
            Ok(Zeroizing::new(rest.to_vec()))
        }
    }

    fn material(fill: u8, fingerprint: u8) -> Vec<u8> {
        let mut m = vec![fill; MATERIAL];
        m[0] = 1;
        m[65..].fill(fingerprint);
        m
    }

    fn db(dir: &Dir) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let path = dir.0.join("Private Family Vault.kdbx");
        fs::write(&path, b"x")?;
        Ok(path)
    }

    struct Setup {
        _dir: Dir,
        store: Store,
        db: PathBuf,
        signer: FakeSigner,
    }
    fn setup() -> Result<Setup, Box<dyn std::error::Error>> {
        let dir = dir()?;
        let db = db(&dir)?;
        let store = Store::new(dir.0.join("quick"));
        Ok(Setup {
            _dir: dir,
            store,
            db,
            signer: FakeSigner::new(),
        })
    }

    impl Setup {
        fn arm(&self, m: &[u8]) -> Result<Armed, Fail> {
            self.store.arm(&self.db, m, 0, NOW, &self.signer, &FakeProtector)
        }
        fn unlock(&self, now: u64) -> Result<(Zeroizing<Vec<u8>>, Armed), Fail> {
            self.store.unlock(&self.db, 0, now, &self.signer, &FakeProtector)
        }
        fn file(&self) -> PathBuf {
            self.store.file(&self.db)
        }
    }

    #[test]
    fn round_trip() -> Test {
        let s = setup()?;
        assert!(!s.store.offered(&s.db, NOW));
        let m = material(7, 9);
        let armed = s.arm(&m)?;
        assert!(s.store.offered(&s.db, NOW + 1));
        let (back, again) = s.unlock(NOW + 60)?;
        assert_eq!(*back, m);
        assert_eq!((again.created, again.expires), (armed.created, armed.expires));
        assert_eq!(*again.entropy, *armed.entropy);
        assert_eq!(armed.expires, NOW + EXPIRY_SECS);
        // The signature is deterministic, so the same gesture gives the same entropy.
        let (_, third) = s.unlock(NOW + 120)?;
        assert_eq!(*third.entropy, *armed.entropy);
        assert!(s.store.offered(&s.db, NOW + EXPIRY_SECS - 1));
        Ok(())
    }

    #[test]
    fn header_round_trip_and_refusals() {
        let h = Header {
            challenge: [1; 32],
            created: 5,
            expires: 5 + EXPIRY_SECS,
            fingerprint: [3; 32],
        };
        let bytes = h.encode();
        assert_eq!(bytes.len(), HEADER);
        let p = Header::parse(&bytes);
        assert!(
            p.as_ref()
                .is_some_and(|p| p.created == 5 && p.fingerprint == [3; 32])
        );
        assert!(Header::parse(&bytes[..HEADER - 1]).is_none());
        for (at, value) in [(0, b'X'), (4, 2), (5, 1), (7, 1)] {
            let mut other = bytes;
            other[at] = value;
            assert!(Header::parse(&other).is_none(), "byte {at}");
        }
        assert!(h.usable(5));
        assert!(!h.usable(5 + EXPIRY_SECS));
        let later = Header {
            created: 5 + 2 * SKEW_SECS,
            expires: 5 + 2 * SKEW_SECS + EXPIRY_SECS,
            ..h
        };
        assert!(!later.usable(5));
        let stretched = Header {
            expires: 6 + EXPIRY_SECS,
            ..later
        };
        assert!(!stretched.usable(5 + 2 * SKEW_SECS));
    }

    #[test]
    fn the_start_up_sweep_removes_expired_and_broken_files_and_stale_temporaries_only() -> Test {
        let s = setup()?;
        s.arm(&material(1, 2))?;
        let dir = s.file().parent().map(Path::to_path_buf).ok_or("no folder")?;
        let junk = dir.join("0000.bin");
        fs::write(&junk, b"not ours")?;
        let fresh = dir.join(".tmp-00000001");
        fs::write(&fresh, b"x")?;
        let stale = dir.join(".tmp-00000002");
        fs::write(&stale, b"x")?;
        fs::File::options().write(true).open(&stale)?.set_modified(
            std::time::SystemTime::now() - std::time::Duration::from_secs(STALE_TMP_SECS + 60),
        )?;
        s.store.sweep(NOW);
        assert!(s.file().exists(), "a live file stays");
        assert!(!junk.exists(), "a file that is not ours goes");
        assert!(fresh.exists(), "a temporary that may be in use stays");
        assert!(!stale.exists(), "an old temporary goes");
        s.store.sweep(NOW + EXPIRY_SECS);
        assert!(!s.file().exists(), "an expired file goes");
        Ok(())
    }

    #[test]
    fn expired_file_is_refused_and_deleted() -> Test {
        let s = setup()?;
        s.arm(&material(1, 2))?;
        assert!(!s.store.offered(&s.db, NOW + EXPIRY_SECS));
        assert_eq!(s.unlock(NOW + EXPIRY_SECS).err(), Some(Fail::Gone));
        assert!(!s.file().exists());
        Ok(())
    }

    #[test]
    fn a_file_dated_in_the_future_is_refused() -> Test {
        let s = setup()?;
        s.arm(&material(1, 2))?;
        assert_eq!(s.unlock(NOW - 3 * SKEW_SECS).err(), Some(Fail::Gone));
        assert!(!s.file().exists());
        Ok(())
    }

    fn tamper(s: &Setup, change: impl FnOnce(&mut Vec<u8>)) -> Test {
        s.arm(&material(1, 2))?;
        let mut bytes = fs::read(s.file())?;
        change(&mut bytes);
        fs::write(s.file(), bytes)?;
        Ok(())
    }

    #[test]
    fn damaged_files_are_refused_and_deleted() -> Test {
        type Change = Box<dyn FnOnce(&mut Vec<u8>)>;
        let cases: Vec<(&str, Change)> = vec![
            ("version", Box::new(|b| b[4] = 2)),
            ("magic", Box::new(|b| b[0] = 0)),
            ("longer expiry", Box::new(|b| b[55] = b[55].wrapping_add(1))),
            ("outer fingerprint", Box::new(|b| b[60] ^= 1)),
            ("challenge", Box::new(|b| b[10] ^= 1)),
            ("truncated", Box::new(|b| b.truncate(HEADER + 10))),
            ("trailing", Box::new(|b| b.push(0))),
            ("blob", Box::new(|b| b[HEADER + 10] ^= 1)),
            ("empty", Box::new(|b| b.clear())),
        ];
        for (name, change) in cases {
            let s = setup()?;
            tamper(&s, change)?;
            assert_eq!(s.unlock(NOW + 5).err(), Some(Fail::Gone), "{name}");
            assert!(!s.file().exists(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_new_hello_key_cannot_open_the_file() -> Test {
        let s = setup()?;
        s.arm(&material(1, 2))?;
        s.signer.reset();
        // The key is gone: no gesture is asked, and the file can never work again.
        assert_eq!(s.unlock(NOW + 5).err(), Some(Fail::Gone));
        assert!(!s.file().exists());
        // A different key present (signature differs): the entropy is wrong.
        let s = setup()?;
        s.arm(&material(1, 2))?;
        s.signer.reset();
        *s.signer.key.borrow_mut() = Some(200);
        assert_eq!(s.unlock(NOW + 5).err(), Some(Fail::Gone));
        assert!(!s.file().exists());
        Ok(())
    }

    #[test]
    fn wrong_entropy_fails_in_the_protector() {
        let p = FakeProtector;
        let sealed = p.protect(b"secret", &[1; 32]);
        assert!(sealed.is_ok());
        let sealed = sealed.unwrap_or_default();
        assert!(p.unprotect(&sealed, &[2; 32]).is_err());
        assert_eq!(
            p.unprotect(&sealed, &[1; 32]).ok().as_deref().map(Vec::as_slice),
            Some(&b"secret"[..])
        );
    }

    #[test]
    fn cancel_and_unavailable_keep_the_file() -> Test {
        let s = setup()?;
        s.arm(&material(1, 2))?;
        s.signer.cancel.set(true);
        assert_eq!(s.unlock(NOW + 5).err(), Some(Fail::Cancelled));
        assert!(s.file().exists());
        s.signer.cancel.set(false);
        s.signer.off.set(true);
        assert_eq!(s.unlock(NOW + 5).err(), Some(Fail::Unavailable));
        assert!(s.file().exists());
        s.signer.off.set(false);
        assert!(s.unlock(NOW + 5).is_ok());
        Ok(())
    }

    #[test]
    fn arming_needs_hello_and_leaves_nothing_behind_on_failure() -> Test {
        let s = setup()?;
        s.signer.off.set(true);
        assert_eq!(s.arm(&material(1, 2)).err(), Some(Fail::Unavailable));
        s.signer.off.set(false);
        s.signer.cancel.set(true);
        assert_eq!(s.arm(&material(1, 2)).err(), Some(Fail::Cancelled));
        assert!(!s.file().exists());
        s.signer.cancel.set(false);
        // Material of the wrong size or version is never stored.
        assert_eq!(s.arm(&[1; 96]).err(), Some(Fail::Failed));
        let mut wrong = material(1, 2);
        wrong[0] = 2;
        assert_eq!(s.arm(&wrong).err(), Some(Fail::Failed));
        assert!(!s.file().exists());
        assert!(!s.store.dir.join("x").exists());
        Ok(())
    }

    #[test]
    fn refresh_keeps_the_dates_and_asks_for_no_gesture() -> Test {
        let s = setup()?;
        let armed = s.arm(&material(1, 2))?;
        let signs = s.signer.signs.get();
        s.store
            .refresh(&s.db, &armed, &material(5, 6), NOW + 3600, &FakeProtector)?;
        assert_eq!(s.signer.signs.get(), signs);
        let (back, again) = s.unlock(NOW + 7200)?;
        assert_eq!(*back, material(5, 6));
        assert_eq!(again.created, NOW);
        assert_eq!(again.expires, NOW + EXPIRY_SECS);
        // A session whose date passed refreshes into nothing and clears the file.
        assert_eq!(
            s.store
                .refresh(&s.db, &armed, &material(5, 6), NOW + EXPIRY_SECS, &FakeProtector)
                .err(),
            Some(Fail::Gone)
        );
        assert!(!s.file().exists());
        Ok(())
    }

    #[test]
    fn removal_for_one_database_and_for_all() -> Test {
        let s = setup()?;
        s.arm(&material(1, 2))?;
        let other = s._dir.0.join("Other.kdbx");
        fs::write(&other, b"y")?;
        s.store
            .arm(&other, &material(3, 4), 0, NOW, &s.signer, &FakeProtector)?;
        s.store.remove(&s.db);
        assert!(!s.store.offered(&s.db, NOW) && s.store.offered(&other, NOW));
        s.store.remove_all();
        assert!(!s.store.offered(&other, NOW));
        assert!(fs::read_dir(&s.store.dir)?.count() == 0);
        // Removing what is not there is fine.
        s.store.remove(&s.db);
        s.store.remove_all();
        Ok(())
    }

    #[test]
    fn the_store_folder_names_no_path_and_leaves_no_temporary_file() -> Test {
        let s = setup()?;
        s.arm(&material(1, 2))?;
        let mut names = Vec::new();
        for entry in fs::read_dir(&s.store.dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let bytes = fs::read(entry.path())?;
            let text = String::from_utf8_lossy(&bytes).to_lowercase();
            for needle in ["private family vault", "kdbx", "kpz-hello"] {
                assert!(!text.contains(needle) && !name.to_lowercase().contains(needle));
            }
            names.push(name);
        }
        assert_eq!(names.len(), 1);
        let name = names.concat();
        let stem = name.strip_suffix(".bin").ok_or("extension")?;
        assert!(stem.len() == 32 && stem.bytes().all(|b| b.is_ascii_hexdigit()));
        // Another spelling of the same path is the same file; another database is not.
        assert_eq!(
            Store::id(&s.db),
            Store::id(&s.db.with_file_name("PRIVATE FAMILY VAULT.KDBX"))
        );
        assert_ne!(Store::id(&s.db), Store::id(&s.db.with_file_name("other.kdbx")));
        Ok(())
    }

    #[test]
    fn armed_debug_shows_nothing() -> Test {
        let s = setup()?;
        let armed = s.arm(&material(1, 2))?;
        assert_eq!(format!("{armed:?}"), "Armed { .. }");
        Ok(())
    }

    // The real vault: the quick path skips the KDF, a changed seed does not, and a database
    // with a hardware key gets no material at all.
    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx")
    }

    #[test]
    fn unlock_through_the_quick_path_skips_the_kdf() -> Test {
        use kpz_ffi::{Credentials, SecretBytes, UnlockPath, Vault};
        let bytes = fs::read(fixture())?;
        let vault = Vault::open(
            bytes.clone(),
            Credentials {
                password: Some(SecretBytes::new(b"demopass".to_vec())),
                key_file: None,
            },
            None,
        )?;
        let m = material_of(&vault).ok_or("material")?;
        let s = setup()?;
        // The fixture stands in for the database file on disk.
        let armed = s
            .store
            .arm(&s.db, m.as_bytes(), 0, NOW, &s.signer, &FakeProtector)?;
        let (plain, _) = s.unlock(NOW + 10)?;
        let material = SecretBytes::new(plain.to_vec());
        assert!(kpz_ffi::quick_unlock_skips_kdf(
            bytes.clone(),
            SecretBytes::new(plain.to_vec())
        ));
        let opened = Vault::open_with_quick_unlock(bytes.clone(), material, None)?;
        assert_eq!(opened.unlock_path()?, UnlockPath::QuickUnlockWithoutKdf);
        assert!(
            !opened
                .entries(String::new(), kpz_ffi::SearchOptions::default())?
                .is_empty()
        );
        // A material of another KDF seed runs the KDF; the session refreshes the file with
        // the new material and keeps its dates.
        let renewed = opened.save(kpz_ffi::SaveOptions::default(), None)?;
        opened.verify_saved(renewed.clone(), None)?;
        assert!(!kpz_ffi::quick_unlock_skips_kdf(
            renewed,
            SecretBytes::new(plain.to_vec())
        ));
        let fresh = material_of(&opened).ok_or("material")?;
        s.store
            .refresh(&s.db, &armed, fresh.as_bytes(), NOW + 20, &FakeProtector)?;
        let (again, back) = s.unlock(NOW + 30)?;
        assert_eq!(&again[..], fresh.as_bytes());
        assert_eq!(back.created, NOW);
        Ok(())
    }

    #[test]
    fn hardware_key_databases_get_no_material() -> Test {
        use kpz_ffi::{Credentials, HardwareKey, HardwareKeyError, NewVaultSettings, SecretBytes, Vault};
        struct Device(kpz_hwkey::SoftwareKey);
        impl HardwareKey for Device {
            fn respond(&self, challenge: Vec<u8>) -> Result<Vec<u8>, HardwareKeyError> {
                use kpz_hwkey::ChallengeResponse;
                let r = self.0.respond(&challenge).map_err(|_| HardwareKeyError::Failed)?;
                Ok(r.as_bytes().to_vec())
            }
        }
        let device: std::sync::Arc<dyn HardwareKey> =
            std::sync::Arc::new(Device(kpz_hwkey::SoftwareKey::new(b"slot-secret-0123456789")));
        let vault = Vault::create_with_hardware_key(
            NewVaultSettings {
                name: "HW".into(),
                cipher: None,
                kdf: None,
                compression: None,
            },
            Credentials {
                password: Some(SecretBytes::new(b"pw".to_vec())),
                key_file: None,
            },
            device,
            1_700_000_000,
        )?;
        assert!(vault.uses_hardware_key()?);
        assert!(material_of(&vault).is_none());
        Ok(())
    }

    // The real DPAPI works without Hello: same user, same entropy.
    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip_and_wrong_entropy() {
        let p = Dpapi;
        let sealed = p.protect(b"plain secret bytes", &[7; 32]).unwrap_or_default();
        assert!(!sealed.is_empty());
        assert!(!sealed.windows(5).any(|w| w == b"plain"));
        assert_eq!(
            p.unprotect(&sealed, &[7; 32]).ok().as_deref().map(Vec::as_slice),
            Some(&b"plain secret bytes"[..])
        );
        assert!(p.unprotect(&sealed, &[8; 32]).is_err());
        let mut damaged = sealed.clone();
        if let Some(b) = damaged.last_mut() {
            *b ^= 1;
        }
        assert!(p.unprotect(&damaged, &[7; 32]).is_err());
        assert!(p.unprotect(&[], &[7; 32]).is_err());
    }

    // The whole store with the real DPAPI and a fake key.
    #[cfg(windows)]
    #[test]
    fn real_dpapi_through_the_store() -> Test {
        let s = setup()?;
        let m = material(4, 5);
        s.store.arm(&s.db, &m, 0, NOW, &s.signer, &Dpapi)?;
        let (back, _) = s.store.unlock(&s.db, 0, NOW + 1, &s.signer, &Dpapi)?;
        assert_eq!(*back, m);
        let bytes = fs::read(s.file())?;
        assert!(!bytes.windows(MATERIAL - 1).any(|w| w == &m[1..]));
        s.signer.reset();
        *s.signer.key.borrow_mut() = Some(99);
        assert_eq!(
            s.store.unlock(&s.db, 0, NOW + 1, &s.signer, &Dpapi).err(),
            Some(Fail::Gone)
        );
        Ok(())
    }

    fn copy_of(name: &str, to: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name);
        fs::copy(source, to)?;
        Ok(to.to_path_buf())
    }

    fn full_material(path: &Path) -> Result<kpz_ffi::SecretBytes, Box<dyn std::error::Error>> {
        use kpz_ffi::{Credentials, SecretBytes, Vault};
        let vault = Vault::open(
            fs::read(path)?,
            Credentials {
                password: Some(SecretBytes::new(b"demopass".to_vec())),
                key_file: None,
            },
            None,
        )?;
        material_of(&vault).ok_or_else(|| "material".into())
    }

    #[test]
    fn the_unlock_flow_opens_without_the_kdf_and_hands_over_the_session() -> Test {
        use std::sync::{Arc, Mutex};
        let s = setup()?;
        let db = copy_of("k40_aeskdf10_aes_pw.kdbx", &s.db)?;
        let m = full_material(&db)?;
        s.store
            .arm(&db, m.as_bytes(), 0, NOW, &s.signer, &FakeProtector)?;
        let slot = Mutex::new(None);
        let opened = quick_unlock(
            &db,
            0,
            &s.store,
            &s.signer,
            &FakeProtector,
            Arc::new(kpz_ffi::CancelToken::new()),
            &slot,
        );
        let opened = opened.map_err(|e| e.to_string());
        // `now()` is the real clock here, far past the fixed test clock: the file has expired.
        assert!(opened.is_err());
        assert!(!s.file().exists());
        // With the real clock the same flow works.
        let real = now();
        s.store
            .arm(&db, m.as_bytes(), 0, real, &s.signer, &FakeProtector)?;
        let opened = quick_unlock(
            &db,
            0,
            &s.store,
            &s.signer,
            &FakeProtector,
            Arc::new(kpz_ffi::CancelToken::new()),
            &slot,
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(
            opened.vault.unlock_path()?,
            kpz_ffi::UnlockPath::QuickUnlockWithoutKdf
        );
        assert!(slot.lock().map_err(|_| "lock")?.is_some());
        assert!(s.file().exists());
        Ok(())
    }

    #[test]
    fn an_unusual_cost_is_asked_about_before_the_kdf_runs() -> Test {
        use std::sync::{Arc, Mutex};
        let _one = super::super::session::COST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let s = setup()?;
        let db = copy_of("k40_aeskdf10_aes_pw.kdbx", &s.db)?;
        let m = full_material(&db)?;
        s.store
            .arm(&db, m.as_bytes(), 0, now(), &s.signer, &FakeProtector)?;
        let costly = super::super::session::with_rounds(&fs::read(&db)?, 300_000_007).ok_or("rounds")?;
        fs::write(&db, costly)?;
        let result = quick_unlock(
            &db,
            0,
            &s.store,
            &s.signer,
            &FakeProtector,
            Arc::new(kpz_ffi::CancelToken::new()),
            &Mutex::new(None),
        );
        assert_eq!(result.err(), Some(super::super::cost::ASK));
        assert!(s.file().exists(), "the file is kept for the next try");
        Ok(())
    }

    #[test]
    fn material_of_another_database_is_refused_and_removed() -> Test {
        use std::sync::{Arc, Mutex};
        let s = setup()?;
        let a = copy_of("k40_aeskdf10_aes_pw.kdbx", &s.db)?;
        let m = full_material(&a)?;
        // The file on disk is another database now (or its credentials changed).
        let other = copy_of("k40_aeskdf100_aes_pw_keyfile_xmlv2_tabs.kdbx", &s.db)?;
        s.store
            .arm(&other, m.as_bytes(), 0, now(), &s.signer, &FakeProtector)?;
        let slot = Mutex::new(None);
        let result = quick_unlock(
            &other,
            0,
            &s.store,
            &s.signer,
            &FakeProtector,
            Arc::new(kpz_ffi::CancelToken::new()),
            &slot,
        );
        assert!(result.is_err());
        assert!(slot.lock().map_err(|_| "lock")?.is_none());
        assert!(!s.file().exists());
        Ok(())
    }

    #[test]
    fn a_cancelled_prompt_leaves_the_file_for_the_next_try() -> Test {
        use std::sync::{Arc, Mutex};
        let s = setup()?;
        let db = copy_of("k40_aeskdf10_aes_pw.kdbx", &s.db)?;
        let m = full_material(&db)?;
        s.store
            .arm(&db, m.as_bytes(), 0, now(), &s.signer, &FakeProtector)?;
        s.signer.cancel.set(true);
        let slot = Mutex::new(None);
        let result = quick_unlock(
            &db,
            0,
            &s.store,
            &s.signer,
            &FakeProtector,
            Arc::new(kpz_ffi::CancelToken::new()),
            &slot,
        );
        assert_eq!(result.err(), Some(Fail::Cancelled.message()));
        assert!(s.file().exists());
        Ok(())
    }
}
