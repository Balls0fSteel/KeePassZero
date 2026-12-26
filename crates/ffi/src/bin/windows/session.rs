//! No Win32 handles cross into the unlock worker. Dropping its receiver
//! cancels derivation and makes a late result unreachable by a new session.
use kpz_ffi::{
    CancelToken, Credentials, EntrySummary, SearchOptions, SecretBytes, Vault, VaultError, YubiKeyOtp,
};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// The defaults, for tests. The live values come from the shared settings.
#[cfg(test)]
pub const IDLE: Duration = Duration::from_secs(300);
#[cfg(test)]
pub const CLIPBOARD: Duration = Duration::from_secs(30);

/// How long without input before locking, now; `None` is an explicit "never".
pub fn idle() -> Option<Duration> {
    #[cfg(test)]
    if let Some(short) = SHORT_IDLE.get() {
        return Some(short);
    }
    idle_for(&super::settings::current())
}

// Test hook: an idle time of less than a minute, for this thread.
#[cfg(test)]
thread_local! {
    pub static SHORT_IDLE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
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
pub use kpz_ffi::desktop::DB_LIMIT;
pub const KEY_LIMIT: u64 = 16 << 20;

pub use kpz_ffi::desktop::keys::read;

pub struct Opened {
    pub vault: Arc<Vault>,
    pub identity: kpz_store::FileIdentity,
}

/// What an unlock that used a hardware key says when it fails.
pub fn unlock_error(error: &VaultError) -> &'static str {
    if let Some(text) = super::hwkey::describe(error) {
        return text;
    }
    match error {
        VaultError::Unsupported => {
            "A KDBX 3.1 database cannot use a hardware key. Unlock it without one, or upgrade it first."
        }
        VaultError::WrongKey => "Cannot unlock. Check the password, key file, hardware key and slot.",
        _ => kpz_ffi::desktop::keys::unlock_error(error, false),
    }
}

fn unlock(
    path: PathBuf,
    key: Option<PathBuf>,
    password: Option<SecretBytes>,
    hardware: Option<Arc<YubiKeyOtp>>,
    token: Arc<CancelToken>,
) -> Result<Opened> {
    let kpz_store::Loaded { bytes, identity } =
        kpz_store::load_bounded(&path, DB_LIMIT).map_err(|_| READ_ERROR)?;
    super::cost::check(&bytes)?;
    let key_file = key.as_deref().map(|p| read(p, KEY_LIMIT)).transpose()?;
    if token.is_cancelled() {
        return Err("Cancelled.");
    }
    let has_key_file = key_file.is_some();
    let credentials = Credentials { password, key_file };
    let vault = match hardware {
        Some(device) => Vault::open_with_hardware_key(bytes, credentials, device, Some(token))
            .map_err(|e| unlock_error(&e))?,
        None => Vault::open(bytes, credentials, Some(token))
            .map_err(|e| kpz_ffi::desktop::keys::unlock_error(&e, has_key_file))?,
    };
    Ok(Opened { vault, identity })
}

pub struct Pending {
    token: Arc<CancelToken>,
    /// The hardware key this job may be waiting on; dropping the job ends that wait too.
    device: Option<Arc<YubiKeyOtp>>,
    rx: mpsc::Receiver<Result<Opened>>,
}

impl Pending {
    pub fn start(path: PathBuf, key: Option<PathBuf>, password: Option<SecretBytes>) -> Result<Self> {
        Self::spawn(move |cancel| unlock(path, key, password, None, cancel))
    }

    /// Unlock with a hardware key as well (the key is asked once, off the UI thread).
    pub fn start_with_key(
        path: PathBuf,
        key: Option<PathBuf>,
        password: Option<SecretBytes>,
        device: Arc<YubiKeyOtp>,
    ) -> Result<Self> {
        let used = device.clone();
        Self::spawn_keyed(Some(device), move |cancel| {
            unlock(path, key, password, Some(used), cancel)
        })
    }

    /// Run any job that ends in an open database (an unlock, or creating a new
    /// file) on a worker. Dropping the `Pending` cancels its token.
    pub fn spawn(job: impl FnOnce(Arc<CancelToken>) -> Result<Opened> + Send + 'static) -> Result<Self> {
        Self::spawn_keyed(None, job)
    }

    /// As `spawn`, for a job that may wait on `device` (a touch): dropping the `Pending`
    /// cancels that wait as well.
    pub fn spawn_keyed(
        device: Option<Arc<YubiKeyOtp>>,
        job: impl FnOnce(Arc<CancelToken>) -> Result<Opened> + Send + 'static,
    ) -> Result<Self> {
        let token = Arc::new(CancelToken::new());
        let cancel = token.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(job(cancel));
            })
            .map_err(|_| "Cannot start unlock.")?;
        Ok(Self { token, device, rx })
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
        if let Some(device) = &self.device {
            device.cancel();
        }
    }
}

pub fn search(vault: &Vault, query: String, options: SearchOptions) -> Result<Vec<EntrySummary>> {
    vault
        .entries(query, options)
        .map_err(|_| "Cannot search this database.")
}

pub fn expired(last: Instant, now: Instant, limit: Duration) -> bool {
    now.saturating_duration_since(last) >= limit
}

/// The question about an unusual cost is one for the whole program: its tests take turns.
#[cfg(test)]
pub static COST: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The fast fixture with `rounds` rounds of AES-KDF in its header (it had 10). Its password
/// cannot open it any more.
#[cfg(test)]
pub fn with_rounds(file: &[u8], rounds: u64) -> Option<Vec<u8>> {
    let old = kpz_ffi::kdf_cost_slice(file).ok()?.rounds.to_le_bytes();
    let at = file.windows(8).position(|w| w == old)?;
    let mut file = file.to_vec();
    file.splice(at..at + 8, rounds.to_le_bytes());
    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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
        let entries = search(&vault, String::new(), SearchOptions::default())?;
        let first = entries.first().ok_or("missing fixture entry")?;
        assert!(
            !search(
                &vault,
                String::new(),
                super::super::listing::Place::Group(first.group_id.clone()).options(0, false, &[])
            )?
            .is_empty()
        );
        assert!(search(&vault, "unmatched-unique-query".into(), SearchOptions::default())?.is_empty());
        vault.lock();
        assert!(search(&vault, String::new(), SearchOptions::default()).is_err());
        assert!(vault.resolve(first.id.clone(), "Password".into()).is_err());
        assert!(read(&fixture(), DB_LIMIT)?.as_bytes() == original.as_bytes());
        Ok(())
    }

    #[test]
    fn rejected_inputs_and_deadlines() {
        assert!(read(&fixture(), 1).is_err());
        assert!(unlock(fixture(), None, None, None, Arc::new(CancelToken::new())).is_err());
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

    // ------------------------------------------------------------ hardware keys

    use super::super::hwkey::{
        self,
        fake::{self, Fake},
    };
    use super::super::newdb;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A keyed database with password `pw` (or the key alone), made through the form's code.
    fn keyed_file(password: Option<&str>) -> std::result::Result<(Dir, PathBuf), Box<dyn std::error::Error>> {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|_| "no random source")?;
        let dir = std::env::temp_dir().join(format!("kpz-hw-{:016x}", u64::from_be_bytes(nonce)));
        std::fs::create_dir(&dir)?;
        let dir = Dir(dir);
        let path = dir.0.join("keyed.kdbx");
        let key = hwkey::Key::open(Fake::one().as_ref(), "fake-0", 2)?;
        newdb::create(
            newdb::Request {
                path: path.clone(),
                name: "K".into(),
                key: newdb::KeyRequest {
                    password: password.map(|p| SecretBytes::new(p.as_bytes().to_vec())),
                    key: newdb::KeyChoice::None,
                },
                hardware: Some(key),
            },
            Arc::new(CancelToken::new()),
        )?;
        Ok((dir, path))
    }

    fn finish(pending: &Pending) -> Result<Opened> {
        let start = Instant::now();
        loop {
            if let Some(result) = pending.poll() {
                return result;
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err("worker timeout");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn password(text: &str) -> Option<SecretBytes> {
        Some(SecretBytes::new(text.as_bytes().to_vec()))
    }

    #[test]
    fn a_keyed_database_unlocks_with_its_key_and_says_why_it_does_not_otherwise()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (_dir, path) = keyed_file(Some("pw"))?;
        let bus = Fake::one();
        let key = hwkey::Key::open(bus.as_ref(), "fake-0", 2)?;
        // Password and key: opens, and the vault knows it has a key.
        let opened = finish(&Pending::start_with_key(
            path.clone(),
            None,
            password("pw"),
            key.device.clone(),
        )?)?;
        assert!(opened.vault.uses_hardware_key()?);
        // The other slot holds another secret: the database does not open.
        let other = hwkey::Key::open(bus.as_ref(), "fake-0", 1)?;
        let Err(text) = finish(&Pending::start_with_key(
            path.clone(),
            None,
            password("pw"),
            other.device,
        )?) else {
            return Err("another slot must not unlock".into());
        };
        assert!(text.contains("Check the password"), "{text}");
        // A wrong password with the right key is the same message.
        assert!(
            finish(&Pending::start_with_key(
                path.clone(),
                None,
                password("no"),
                key.device.clone()
            )?)
            .is_err()
        );
        // No key at all (plain unlock) cannot open a keyed database.
        assert!(finish(&Pending::start(path.clone(), None, password("pw"))?).is_err());
        // The key is gone.
        bus.unplug_all();
        let Err(text) = finish(&Pending::start_with_key(path, None, password("pw"), key.device)?) else {
            return Err("an unplugged key must not unlock".into());
        };
        assert!(text.contains("No hardware key answered"), "{text}");
        Ok(())
    }

    #[test]
    fn a_key_alone_can_protect_a_database_and_a_wait_for_a_touch_can_be_cancelled()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (_dir, path) = keyed_file(None)?;
        let quick = Fake::one();
        let key = hwkey::Key::open(quick.as_ref(), "fake-0", 2)?;
        assert!(finish(&Pending::start_with_key(path.clone(), None, None, key.device)?).is_ok());
        // A key that never gets touched: Cancel ends the wait with a plain message.
        let slow = Fake::with(vec![fake::waiting_forever()]);
        let key = hwkey::Key::open(slow.as_ref(), "fake-0", 2)?;
        let pending = Pending::start_with_key(path, None, None, key.device.clone())?;
        let start = Instant::now();
        while slow.calls() == 0 && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(slow.calls() > 0, "the exchange never started");
        key.device.cancel();
        let Err(text) = finish(&pending) else {
            return Err("a cancelled wait must not unlock".into());
        };
        assert_eq!(text, "Cancelled.");
        Ok(())
    }

    #[test]
    fn dropping_an_unlock_in_flight_cancels_its_wait_for_the_key()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (_dir, path) = keyed_file(None)?;
        let slow = Fake::with(vec![fake::waiting_forever()]);
        let key = hwkey::Key::open(slow.as_ref(), "fake-0", 2)?;
        let pending = Pending::start_with_key(path, None, None, key.device.clone())?;
        let start = Instant::now();
        while slow.calls() == 0 && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(pending);
        // The worker returns on its own: the exchange gate is free again for another unlock.
        let quick = Fake::one();
        let again = hwkey::Key::open(quick.as_ref(), "fake-0", 2)?;
        let (_d2, path2) = keyed_file(None)?;
        assert!(finish(&Pending::start_with_key(path2, None, None, again.device)?).is_ok());
        Ok(())
    }
}
