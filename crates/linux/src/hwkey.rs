//! The hardware key of a database: which device answers, and the words for what went wrong.
use kpz_ffi::hidraw::{self, Problem};
use kpz_ffi::{HidReports, VaultError, YubiKeyOtp};
use std::sync::Arc;

pub const TOUCH: &str = "Touch your key if it blinks…";
const NONE: &str = "No YubiKey found. Plug it in.";

#[cfg(test)]
thread_local! {
    /// Tests only: the key this thread uses instead of a real one.
    pub static TEST: std::cell::RefCell<Option<Arc<dyn HidReports>>> = const { std::cell::RefCell::new(None) };
}

/// The attached key with this slot (1 or 2). Nothing is opened before the vault asks it.
pub fn key(slot: u8) -> Option<Arc<YubiKeyOtp>> {
    #[cfg(test)]
    if let Some(reports) = TEST.with_borrow(Clone::clone) {
        return YubiKeyOtp::new(reports, slot).ok();
    }
    let reports: Arc<dyn HidReports> = hidraw::Attached::new();
    YubiKeyOtp::new(reports, slot).ok()
}

/// What to say when the key was the reason. `None` for other errors.
pub fn describe(error: &VaultError) -> Option<&'static str> {
    Some(match error {
        VaultError::HardwareKeyMissing => match hidraw::problem() {
            Some(Problem::None) => NONE,
            Some(Problem::Several) => "More than one YubiKey is attached. Unplug the others and try again.",
            Some(Problem::Denied) => {
                "This computer does not let you use the YubiKey. Install your distribution's package with the YubiKey udev rules (libu2f-udev, libfido2 or yubikey-personalization), then plug the key in again."
            }
            _ => "No hardware key answered. Plug your YubiKey in and try again.",
        },
        VaultError::HardwareKeyTimeout => "The hardware key did not answer in time. Try again.",
        VaultError::HardwareKeyNotTouched => {
            "The hardware key was not touched in time. Try again and touch it when it blinks."
        }
        VaultError::HardwareKeyFailed => "The hardware key failed. Unplug it, plug it in and try again.",
        VaultError::HardwareKeyMismatch => "This is not the hardware key that opened this database.",
        _ => return None,
    })
}

/// The simulated YubiKey of the tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use kpz_ffi::{Credentials, HardwareKeyError, SaveOptions, SecretBytes, Vault};
    use kpz_hwkey::FeatureReports;
    use kpz_hwkey::simulator::{Sim, Touch};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Mutex, MutexGuard};

    pub struct Plug {
        sim: Mutex<Arc<Sim>>,
        pub unplugged: AtomicBool,
        /// Taken out and back since the last report: the next one fails.
        pub moved: AtomicBool,
        pub calls: AtomicUsize,
    }

    impl Plug {
        pub fn new(untouched: bool) -> Arc<Self> {
            let mut sim = Sim::raw();
            if untouched {
                sim.touch = Touch::Forever;
            }
            Self::of(sim)
        }

        /// Put another key in its place, or the first one again.
        pub fn swap(&self, other: bool) {
            let mut sim = Sim::raw();
            if other {
                sim.secrets.iter_mut().for_each(|s| s.fill(0x5a));
            }
            *self.sim() = sim.arc();
            self.moved.store(true, Ordering::SeqCst);
        }

        fn sim(&self) -> MutexGuard<'_, Arc<Sim>> {
            self.sim.lock().unwrap_or_else(|e| e.into_inner())
        }

        fn of(sim: Sim) -> Arc<Self> {
            Arc::new(Self {
                sim: Mutex::new(sim.arc()),
                unplugged: AtomicBool::default(),
                moved: AtomicBool::default(),
                calls: AtomicUsize::default(),
            })
        }

        fn ready(&self) -> Result<(), HardwareKeyError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let moved = self.moved.swap(false, Ordering::SeqCst);
            match moved || self.unplugged.load(Ordering::SeqCst) {
                true => Err(HardwareKeyError::NoDevice),
                false => Ok(()),
            }
        }
    }

    impl HidReports for Plug {
        fn set_feature(&self, report: Vec<u8>) -> Result<(), HardwareKeyError> {
            self.ready()?;
            let report = report.try_into().map_err(|_| HardwareKeyError::Failed)?;
            self.sim()
                .set_feature(&report)
                .map_err(|_| HardwareKeyError::Failed)
        }

        fn get_feature(&self) -> Result<Vec<u8>, HardwareKeyError> {
            self.ready()?;
            let report = self.sim().get_feature().map_err(|_| HardwareKeyError::Failed)?;
            Ok(report.to_vec())
        }
    }

    pub fn credentials() -> Credentials {
        Credentials {
            password: Some(SecretBytes::new(b"demopass".to_vec())),
            key_file: None,
        }
    }

    /// Add slot 2 of `plug` to the test database at `db`.
    pub fn protect(db: &Path, plug: Arc<Plug>) -> Result<(), &'static str> {
        const E: &str = "cannot protect";
        let bytes = std::fs::read(db).map_err(|_| E)?;
        let vault = Vault::open(bytes, credentials(), None).map_err(|_| E)?;
        let key = YubiKeyOtp::new(plug, 2).map_err(|_| E)?;
        let now = crate::saving::now()?;
        vault
            .change_credentials_with_hardware_key(credentials(), Some(key), now)
            .map_err(|_| E)?;
        let options = SaveOptions {
            allow_upgrade: false,
            renew_kdf_seed: true,
        };
        let bytes = vault.save(options, None).map_err(|_| E)?;
        std::fs::write(db, bytes).map_err(|_| E)
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Plug, protect};
    use super::*;
    use crate::reader::Reader;
    use crate::saving::tests::{Scratch, count};
    use crate::saving::{Change, Failure};
    use kpz_ffi::{CancelToken, SecretBytes};
    use std::path::Path;
    use std::sync::atomic::Ordering;

    fn open(path: &Path, plug: Option<&Arc<Plug>>, slot: u8) -> Result<Reader, &'static str> {
        let device = plug.and_then(|p| YubiKeyOtp::new(p.clone(), slot).ok());
        Reader::open_keyed(
            path,
            None,
            SecretBytes::new(b"demopass".to_vec()),
            device,
            Arc::new(CancelToken::new()),
        )
    }

    #[test]
    fn a_key_opens_saves_and_merges() -> Result<(), &'static str> {
        let s = Scratch::new()?;
        let plug = Plug::new(false);
        protect(&s.db, plug.clone())?;
        assert!(open(&s.db, None, 2).is_err());
        assert!(open(&s.db, Some(&plug), 1).is_err_and(|e| e.contains("slot")));
        let r = open(&s.db, Some(&plug), 2)?;
        let id = r.entries.first().ok_or("no entry")?.id.clone();
        let saved = s
            .write(&r, Change::Duplicate(id.clone()))?
            .commit()
            .map_err(|_| "not saved")?;
        assert!(open(&s.db, Some(&plug), 2)?.entries.len() == 2);
        assert!(open(&s.db, None, 2).is_err());

        // Another program saved with a new seed first: both changes stay.
        let other = open(&s.db, Some(&plug), 2)?;
        s.write(&other, Change::Duplicate(id.clone()))?
            .commit()
            .map_err(|_| "not saved")?;
        let merged = s
            .write(&saved.reader, Change::Duplicate(id))?
            .commit()
            .map_err(|_| "not merged")?;
        assert!(merged.reader.entries.len() == 4);
        assert!(open(&s.db, Some(&plug), 2)?.entries.len() == 4);
        Ok(())
    }

    #[test]
    fn another_key_never_takes_the_place_of_the_first() -> Result<(), &'static str> {
        let s = Scratch::new()?;
        let plug = Plug::new(false);
        protect(&s.db, plug.clone())?;
        let r = open(&s.db, Some(&plug), 2)?;
        let id = r.entries.first().ok_or("no entry")?.id.clone();
        let change = |r: &Reader| s.write(r, Change::Duplicate(id.clone()));
        let r = change(&r)?.commit().map_err(|_| "not saved")?.reader;
        // Out and in again between two saves: it goes on.
        plug.swap(false);
        let r = change(&r)?.commit().map_err(|_| "not saved")?.reader;
        let before = std::fs::read(&s.db).map_err(|_| "no file")?;
        // Another key instead: refused each time, whatever it would answer.
        plug.swap(true);
        for _ in 0..2 {
            let refused = change(&r)?.commit();
            assert!(matches!(refused, Err(Failure::Retry(text)) if text.contains("not the hardware key")));
            assert!(std::fs::read(&s.db).map_err(|_| "no file")? == before);
        }
        plug.swap(false);
        assert!(change(&r)?.commit().is_ok());
        Ok(())
    }

    #[test]
    fn a_missing_key_keeps_the_file_and_the_change() -> Result<(), &'static str> {
        let s = Scratch::new()?;
        let plug = Plug::new(false);
        protect(&s.db, plug.clone())?;
        let r = open(&s.db, Some(&plug), 2)?;
        let before = std::fs::read(&s.db).map_err(|_| "no file")?;
        let id = r.entries.first().ok_or("no entry")?.id.clone();
        plug.unplugged.store(true, Ordering::SeqCst);
        let mut kept = None;
        let result = s
            .write(&r, Change::Duplicate(id.clone()))?
            .commit_or_keep(&mut kept);
        assert!(matches!(result, Err(Failure::Retry(text)) if text.contains("YubiKey")));
        // A draft needs no key either.
        s.write(&r, Change::Duplicate(id.clone()))?.draft()?;
        assert!(count(&s.root) == 2);
        assert!(std::fs::read(&s.db).map_err(|_| "no file")? == before);
        plug.unplugged.store(false, Ordering::SeqCst);
        let copy = open(&kept.ok_or("no copy")?, Some(&plug), 2)?;
        assert!(copy.entries.len() == 2);
        assert!(s.write(&r, Change::Duplicate(id))?.commit().is_ok());
        Ok(())
    }
}
