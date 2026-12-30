//! The rules of browser support on Windows and Linux (no system calls here, so they are
//! tested on any host): the per-database [`Gate`], the choice of which window answers a new browser
//! connection ([`pick`]), what a connection does while no gate is open ([`Client`]) and the live dirty check ([`dirty`]).
//!
//! - **The gate** is what keeps a browser edit from landing after the final save of a
//!   window's database. Every browser request enters the gate of the vault it is bound to.
//!   The window pauses the gate before it snapshots the vault for a save and retires it when
//!   the vault is replaced, locked or closed; a paused or retired gate refuses new requests
//!   (the browser sees "Database not opened"), refuses waiting questions, and
//!   [`Gate::wait_quiet`] tells when the requests already inside have left, so the snapshot
//!   holds every browser edit and nothing can change the vault behind it.
//! - **Which window answers:** the unlocked window that was in front last ([`pick`]).
//! - **Dirty** is read live from the vault's revision, never from a flag ([`dirty`]).
use crate::{BrowserConnection, BrowserConsent, BrowserConsentKind, BrowserHost, BrowserHostError, Vault};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Local to the app. No password, key file or verification token crosses the
/// browser connection. Use only the open database's own key file, off the UI thread.
pub fn verify_passkey_user(vault: &Vault, password: &str, key_file: Option<&std::path::Path>) -> bool {
    if password.is_empty() || vault.is_locked() {
        return false;
    }
    let file = key_file
        .map(|p| super::keys::read(p, super::keys::KEY_LIMIT))
        .transpose();
    let Ok(key_file) = file else { return false };
    let credentials = crate::Credentials {
        password: Some(crate::SecretBytes::new(password.as_bytes().to_vec())),
        key_file,
    };
    vault.check_passkey_user(credentials).unwrap_or(false)
}

const OPEN: usize = 0;
const PAUSED: usize = 1;
const RETIRED: usize = 2;
/// The low bits of [`Gate::word`] hold the state, the rest counts the requests inside.
const STATE: usize = 3;
const ONE: usize = 4;

/// How long a request waits for a window that is saving or locking.
const CLOSED_WAIT: Duration = Duration::from_secs(3);
const CLOSED_POLL: Duration = Duration::from_millis(10);
/// The same while there is no gate to look at. On Linux each look is a message to the main thread.
const FIND_POLL: Duration = Duration::from_millis(50);

/// Admission of browser requests to one database (one unlocked session of one window).
pub struct Gate {
    owner: u64,
    /// State and count in one word, so "nobody is inside, close now" is one step.
    word: AtomicUsize,
    /// When the last request left.
    left: Mutex<Option<Instant>>,
}

/// A request inside the gate. Dropping it leaves.
pub struct Entry<'a>(&'a Gate);

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        *self.0.left.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.0.word.fetch_sub(ONE, Ordering::SeqCst);
    }
}

impl Gate {
    /// An open gate for the window `owner`.
    pub fn new(owner: u64) -> Arc<Gate> {
        Arc::new(Gate {
            owner,
            word: AtomicUsize::new(OPEN),
            left: Mutex::new(None),
        })
    }

    /// The window this gate belongs to.
    pub fn owner(&self) -> u64 {
        self.owner
    }

    fn state(&self) -> usize {
        self.word.load(Ordering::SeqCst) & STATE
    }

    /// Change the state when `allowed` agrees with the present word.
    fn switch(&self, to: usize, allowed: impl Fn(usize) -> bool) -> bool {
        self.word
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |word| {
                allowed(word).then_some((word & !STATE) | to)
            })
            .is_ok()
    }

    pub fn is_open(&self) -> bool {
        self.state() == OPEN
    }

    /// Refuse new requests until [`resume`](Gate::resume). Does not wait; see
    /// [`wait_quiet`](Gate::wait_quiet).
    pub fn pause(&self) {
        self.switch(PAUSED, |word| word & STATE == OPEN);
    }

    /// Pause only if no request is inside. `true`: the gate is paused and quiet. `false`:
    /// nothing changed, so a question that is being answered is not refused by the pause.
    pub fn pause_if_quiet(&self) -> bool {
        self.switch(PAUSED, |word| word == OPEN || word == PAUSED)
    }

    /// How long ago the last request left; `None` when there was none.
    pub fn since_last(&self) -> Option<Duration> {
        self.left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map(|at| at.elapsed())
    }

    /// Admit requests again after a pause that did not end with a new vault. A retired gate
    /// stays closed for good.
    pub fn resume(&self) {
        self.switch(OPEN, |word| word & STATE == PAUSED);
    }

    /// Close for good (the vault was replaced, locked or its window is closing).
    pub fn retire(&self) {
        self.switch(RETIRED, |_| true);
    }

    pub fn is_retired(&self) -> bool {
        self.state() == RETIRED
    }

    /// Enter with a request; `None` when the gate is not open. The state is checked and the
    /// count raised in one step, so a pause followed by [`wait_quiet`](Gate::wait_quiet)
    /// never misses a request that saw the gate open.
    pub fn enter(&self) -> Option<Entry<'_>> {
        self.word
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |word| {
                (word & STATE == OPEN).then_some(word + ONE)
            })
            .is_ok()
            .then(|| Entry(self))
    }

    /// Requests inside the gate now.
    pub fn inside(&self) -> usize {
        self.word.load(Ordering::SeqCst) / ONE
    }

    /// Wait until no request is inside, at most `limit`. `true` when quiet.
    pub fn wait_quiet(&self, limit: Duration) -> bool {
        let start = Instant::now();
        while self.inside() > 0 {
            if start.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

/// Which database answers now.
pub enum Found {
    /// This one, until its gate is retired. `host` asks its window.
    Open {
        vault: Arc<Vault>,
        gate: Arc<Gate>,
        host: Arc<dyn BrowserHost>,
    },
    /// One is unlocked, but its window is saving, locking or closing: over in a moment.
    Busy,
    /// None is unlocked. The next request looks again.
    Locked,
}

/// One browser's connection. It outlives saves and locks, because the extension needs several
/// clicks to notice a lost one.
pub struct Client {
    connection: Arc<BrowserConnection>,
    /// Of the database it is attached to.
    gate: Option<Arc<Gate>>,
    nobody: Arc<dyn BrowserHost>,
}

impl Client {
    /// `unlock` runs when the user clicked the extension while no database answered. `None`
    /// when the system's random generator fails.
    pub fn new(unlock: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let nobody: Arc<dyn BrowserHost> = Arc::new(Nobody(unlock));
        Some(Client {
            connection: BrowserConnection::new(None, nobody.clone()).ok()?,
            gate: None,
            nobody,
        })
    }

    /// Answer from the database that is open now. While its window is busy the request waits, and
    /// after [`CLOSED_WAIT`] it is answered as if everything were locked: it never reaches a vault
    /// whose gate is shut. `None` when `stopped` says so.
    pub fn answer(
        &mut self,
        request: Vec<u8>,
        find: &dyn Fn() -> Found,
        stopped: &dyn Fn() -> bool,
    ) -> Option<Vec<u8>> {
        let since = Instant::now();
        loop {
            if self.gate.as_ref().is_none_or(|g| g.is_retired()) {
                self.gate = None;
                match find() {
                    Found::Open { vault, gate, host } => {
                        self.connection.attach(Some(vault), host);
                        self.gate = Some(gate);
                    }
                    Found::Busy => {}
                    Found::Locked => return Some(self.refuse(request)),
                }
            }
            if let Some(inside) = self.gate.as_ref().and_then(|g| g.enter()) {
                // A registration asks the window to take an exclusive snapshot.
                // Leave just before handing it the one-use, revision-bound edit.
                return Some(self.connection.handle_with_release(request, || drop(inside)));
            }
            if stopped() {
                return None;
            }
            if since.elapsed() >= CLOSED_WAIT {
                return Some(self.refuse(request));
            }
            std::thread::sleep(if self.gate.is_some() {
                CLOSED_POLL
            } else {
                FIND_POLL
            });
        }
    }

    /// Answer without a database: the key exchange still works, and an error names its request.
    fn refuse(&mut self, request: Vec<u8>) -> Vec<u8> {
        // Forgotten, so that the next request attaches a database again.
        self.gate = None;
        self.connection.attach(None, self.nobody.clone());
        self.connection.handle(request)
    }
}

/// The [`BrowserHost`] of a connection without a database: there is nothing to allow.
struct Nobody<F>(F);

impl<F: Fn() + Send + Sync> BrowserHost for Nobody<F> {
    fn approve_pairing(&self, _fingerprint: String) -> Result<Option<String>, BrowserHostError> {
        Ok(None)
    }

    fn consent(
        &self,
        _kind: BrowserConsentKind,
        _site: String,
        _association: String,
    ) -> Result<BrowserConsent, BrowserHostError> {
        Ok(BrowserConsent::Deny)
    }

    fn choose_passkey(
        &self,
        _request: crate::BrowserPasskeyRequest,
    ) -> Result<Option<crate::BrowserPasskeyChoice>, BrowserHostError> {
        Ok(None)
    }

    fn save_needed(&self) {}

    fn save_passkey(
        &self,
        _save: Arc<crate::BrowserPasskeySave>,
    ) -> Result<Option<Arc<Vault>>, BrowserHostError> {
        Ok(None)
    }

    fn lock_requested(&self) {}

    fn unlock_requested(&self) {
        (self.0)();
    }
}

/// A window as the provider sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub owner: u64,
    /// Holds an unlocked database whose gate is open.
    pub answers: bool,
    /// Higher is more recent: when the window was last in front or used.
    pub stamp: u64,
}

/// The rule for which database answers a new browser connection: among the windows that
/// hold an unlocked database with an open gate, the one used last. A locked window (or
/// one whose gate is closed because it is saving, locking or closing) never answers; with
/// none left the browser hears "Database not opened".
pub fn pick(windows: &[Candidate]) -> Option<u64> {
    windows
        .iter()
        .filter(|w| w.answers)
        .max_by_key(|w| (w.stamp, std::cmp::Reverse(w.owner)))
        .map(|w| w.owner)
}

static STAMP: AtomicU64 = AtomicU64::new(1);

/// A new, larger recency stamp.
pub fn next_stamp() -> u64 {
    STAMP.fetch_add(1, Ordering::SeqCst)
}

/// Whether a vault holds changes that a save has not covered: its live `revision` differs
/// from `covered`, the revision the last save snapshot (or the opened file) had. No vault
/// (`None`) is never dirty; a vault without a covered revision always is.
pub fn dirty(revision: Option<u64>, covered: Option<u64>) -> bool {
    match (revision, covered) {
        (None, _) => false,
        (Some(r), Some(c)) => r != c,
        (Some(_), None) => true,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD as B64};
    use crypto_box::{Nonce, PublicKey, SalsaBox, SecretKey, aead::Aead};
    use serde_json::{Value, json};

    fn c(owner: u64, answers: bool, stamp: u64) -> Candidate {
        Candidate {
            owner,
            answers,
            stamp,
        }
    }

    #[test]
    fn the_frontmost_unlocked_window_answers() {
        let windows = [c(1, true, 5), c(2, true, 9), c(3, true, 7)];
        assert_eq!(pick(&windows), Some(2));
    }

    #[test]
    fn a_locked_window_never_answers_however_recent() {
        let windows = [c(1, true, 5), c(2, false, 99)];
        assert_eq!(pick(&windows), Some(1));
        assert_eq!(pick(&[c(1, false, 5), c(2, false, 6)]), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn stamps_grow() {
        let a = next_stamp();
        let b = next_stamp();
        assert!(b > a);
    }

    #[test]
    fn requests_are_refused_once_the_gate_closes_and_inside_ones_are_waited_for() {
        let gate = Gate::new(7);
        assert_eq!(gate.owner(), 7);
        let inside = gate.enter();
        assert!(inside.is_some() && gate.inside() == 1);
        gate.pause();
        assert!(gate.enter().is_none(), "no new request after the pause");
        assert_eq!(gate.inside(), 1, "a refused request leaves no trace");
        assert!(!gate.wait_quiet(Duration::from_millis(30)), "one is still inside");
        drop(inside);
        assert!(gate.wait_quiet(Duration::from_millis(30)));
        gate.resume();
        assert!(gate.is_open() && gate.enter().is_some());
        gate.retire();
        gate.resume();
        assert!(gate.is_retired() && !gate.is_open(), "a retired gate stays shut");
        assert!(gate.enter().is_none());
    }

    #[test]
    fn a_quiet_pause_never_shuts_out_a_request_that_is_inside() {
        let gate = Gate::new(1);
        assert!(gate.since_last().is_none());
        let inside = gate.enter();
        assert!(!gate.pause_if_quiet() && gate.is_open());
        drop(inside);
        assert!(gate.since_last().is_some());
        assert!(gate.pause_if_quiet() && !gate.is_open());
        assert!(gate.pause_if_quiet(), "already paused and quiet");
        gate.retire();
        assert!(!gate.pause_if_quiet() && gate.is_retired());
    }

    #[test]
    fn a_waiter_sees_a_request_that_left_from_another_thread() {
        let gate = Gate::new(1);
        let g = gate.clone();
        // Told, not guessed: on a busy machine the request could come and go unseen.
        let (entered, inside) = std::sync::mpsc::channel();
        let (paused, go) = std::sync::mpsc::channel::<()>();
        let t = std::thread::spawn(move || {
            let e = g.enter();
            let _ = entered.send(e.is_some());
            let _ = go.recv();
            std::thread::sleep(Duration::from_millis(40));
            drop(e);
        });
        assert_eq!(inside.recv(), Ok(true));
        gate.pause();
        assert_eq!(gate.inside(), 1);
        assert!(paused.send(()).is_ok());
        assert!(gate.wait_quiet(Duration::from_secs(5)));
        assert!(t.join().is_ok());
    }

    /// A browser that seals its requests itself, and the vaults it can reach.
    struct Browser {
        client: Client,
        host_key: [u8; 32],
        count: u8,
        found: std::cell::RefCell<Vec<Found>>,
        looks: std::cell::Cell<usize>,
        unlocks: Arc<AtomicUsize>,
    }

    impl Browser {
        fn new() -> Self {
            let unlocks = Arc::new(AtomicUsize::new(0));
            let clicks = unlocks.clone();
            let click = move || {
                clicks.fetch_add(1, Ordering::SeqCst);
            };
            Browser {
                client: Client::new(click).unwrap(),
                host_key: [0; 32],
                count: 0,
                found: Default::default(),
                looks: Default::default(),
                unlocks,
            }
        }

        fn ask(&mut self, request: Value) -> Value {
            let find = || {
                self.looks.set(self.looks.get() + 1);
                self.found.borrow_mut().pop().unwrap_or(Found::Busy)
            };
            let bytes = serde_json::to_vec(&request).unwrap();
            let reply = self.client.answer(bytes, &find, &|| false).unwrap();
            serde_json::from_slice(&reply).unwrap()
        }

        fn key_exchange(&mut self) {
            let reply = self.ask(json!({
                "action": "change-public-keys",
                "publicKey": B64.encode(SecretKey::from([9; 32]).public_key().as_bytes()),
                "nonce": B64.encode([1u8; 24]),
                "clientID": "test-client",
            }));
            assert_eq!(reply["success"], "true");
            let key = B64.decode(reply["publicKey"].as_str().unwrap()).unwrap();
            self.host_key = key.try_into().unwrap();
        }

        /// Asks for the hash of the database, as a click on the extension does.
        fn hash(&mut self) -> Value {
            self.count += 1;
            let nonce = [self.count + 1; 24];
            let secrets = SalsaBox::new(&PublicKey::from(self.host_key), &SecretKey::from([9; 32]));
            let plain = br#"{"action":"get-databasehash"}"#;
            let sealed = secrets.encrypt(&Nonce::from(nonce), plain.as_slice()).unwrap();
            self.ask(json!({
                "action": "get-databasehash",
                "message": B64.encode(sealed),
                "nonce": B64.encode(nonce),
                "clientID": "test-client",
                "requestID": "abcd1234",
                "triggerUnlock": "true",
            }))
        }
    }

    fn open(gate: &Arc<Gate>) -> Found {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx"
        );
        let credentials = crate::Credentials {
            password: Some(crate::SecretBytes::new(b"demopass".to_vec())),
            key_file: None,
        };
        Found::Open {
            vault: Vault::open(std::fs::read(path).unwrap(), credentials, None).unwrap(),
            gate: gate.clone(),
            host: Arc::new(Nobody(|| {})),
        }
    }

    #[test]
    fn verification_uses_the_current_master_password_and_any_active_key_file() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let file = fixtures.join("keyfile_xmlv2_a.keyx");
        let bytes = std::fs::read(fixtures.join("k40_argon2d_aes_pw_keyfile_xmlv2.kdbx")).unwrap();
        let password = |p: &str| Some(crate::SecretBytes::new(p.as_bytes().to_vec()));
        let v = Vault::open(
            bytes.clone(),
            crate::Credentials {
                password: password("demopass"),
                key_file: Some(super::super::keys::read(&file, super::super::keys::KEY_LIMIT).unwrap()),
            },
            None,
        )
        .unwrap();
        let quick = Vault::open_with_quick_unlock(bytes, v.quick_unlock_material().unwrap(), None).unwrap();
        for vault in [v, quick] {
            let revision = vault.revision().unwrap();
            assert!(!verify_passkey_user(&vault, "", Some(&file)));
            assert!(!verify_passkey_user(&vault, "incorrect", Some(&file)));
            assert!(!verify_passkey_user(&vault, "demopass", None));
            assert!(!verify_passkey_user(
                &vault,
                "demopass",
                Some(&fixtures.join("keyfile_arbitrary128.key"))
            ));
            assert!(verify_passkey_user(&vault, "demopass", Some(&file)));
            assert_eq!(vault.revision().unwrap(), revision);

            vault
                .apply(
                    crate::Command::ChangeCredentials {
                        credentials: crate::Credentials {
                            password: password("changed"),
                            key_file: None,
                        },
                    },
                    1_700_000_000,
                )
                .unwrap();
            assert!(!verify_passkey_user(&vault, "demopass", Some(&file)));
            assert!(verify_passkey_user(&vault, "changed", None));
            vault.lock();
            assert!(!verify_passkey_user(&vault, "changed", None));
        }
    }

    #[test]
    fn a_shut_gate_delays_a_request_and_then_the_error_names_it() {
        let mut browser = Browser::new();
        let gate = Gate::new(1);
        // Nothing to talk to yet: the keys are exchanged all the same.
        browser.key_exchange();
        browser.found.replace(vec![open(&gate)]);
        assert!(browser.hash()["message"].is_string());
        gate.pause();
        let start = Instant::now();
        let refused = browser.hash();
        assert!(start.elapsed() >= CLOSED_WAIT);
        assert_eq!(refused["errorCode"], 1);
        assert_eq!(refused["action"], "get-databasehash");
        assert_eq!(refused["requestID"], "abcd1234");
        // Open again: the same connection reaches the vault.
        gate.resume();
        browser.found.replace(vec![open(&gate)]);
        assert!(browser.hash()["message"].is_string());
    }

    #[test]
    fn a_request_waits_until_a_database_is_found() {
        let mut browser = Browser::new();
        let (first, second) = (Gate::new(1), Gate::new(2));
        let soon = |gate| vec![open(gate), Found::Busy, Found::Busy];
        browser.found.replace(soon(&first));
        browser.key_exchange();
        assert_eq!(browser.looks.get(), 3);
        first.retire();
        browser.found.replace(soon(&second));
        assert!(browser.hash()["message"].is_string());
        assert_eq!(browser.looks.get(), 6);
        // Its gate is open: no other look.
        assert!(browser.hash()["message"].is_string());
        assert_eq!(browser.looks.get(), 6);
        assert_eq!(browser.unlocks.load(Ordering::SeqCst), 0);
        // All locked: refused at once.
        second.retire();
        browser.found.replace(vec![Found::Locked]);
        assert_eq!(browser.hash()["errorCode"], 1);
        assert_eq!(browser.looks.get(), 7);
        assert_eq!(browser.unlocks.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_server_that_stops_ends_the_wait() {
        let mut client = Client::new(|| {}).unwrap();
        assert!(client.answer(b"{}".to_vec(), &|| Found::Busy, &|| true).is_none());
    }

    #[test]
    fn dirty_is_the_revision_against_what_a_save_covered() {
        assert!(!dirty(Some(3), Some(3)));
        assert!(dirty(Some(4), Some(3)), "a browser edit moved the revision");
        assert!(dirty(Some(0), Some(3)), "any difference counts");
        assert!(dirty(Some(1), None));
        assert!(!dirty(None, Some(3)), "a locked vault holds nothing");
    }
}
