//! Browser support in the Windows client (M8, D16, D24): the glue between the pipe server
//! (`browser.rs`), the windows (`ui.rs`) and the native-messaging registration
//! (`browser_manifest.rs`). The portable rules (gate, which window answers, dirty) are in
//! `browser_gate.rs`.
//!
//! - **One server per process.** [`Hub`] owns the [`PipeServer`]; the Browser support setting
//!   starts and stops it ([`follow_setting`]). Start failures come back as plain messages and
//!   the caller turns the setting off again.
//! - **Which database answers.** Every window keeps a [`Link`] into the hub. A browser
//!   connection is bound (with its first request) to the unlocked window used last: the one
//!   that was in front, or took input, most recently; locked windows never answer. The browser
//!   is never asked to pick. When that window saves, locks or closes, the connection stays and
//!   its next request goes to whichever window answers then; with none unlocked the answer is
//!   "Database not opened".
//! - **Questions** (pairing, consent) go to the window that answers, are modal to it and
//!   default to Deny. Anything but a click on Allow or Pair is a refusal: Escape, the close
//!   box, two minutes without an answer, the window locking or closing, the idle time
//!   running out, the browser connection ending.
//! - **Edits from the browser** change the visible vault outside the edit form. The window
//!   saves them through `saving::Flush` (the same verified path as any save) and finds out
//!   that it must by comparing the vault's live revision with the one the last save covered
//!   ([`Link::is_dirty`]), not by a flag.
//!
//! Nothing here logs; no message carries a URL, user name, title or path.
use super::browser::{Binding, BrowserEvent, Current, PasskeyWrite, PipeServer, ServerConfig, VaultProvider};
use super::browser_registry as registry;
use super::dialog::{Template, wide};
use super::form;
use super::modal;
use kpz_ffi::desktop::browser_gate::{self as rules, Candidate, Gate};
use kpz_ffi::desktop::browser_manifest::{
    self as manifest, Browser, Registration, WindowsConnection as Connection,
};
use kpz_ffi::{BrowserConsent, BrowserConsentKind, BrowserPasskeyChoice, Vault};
use std::cell::Cell;
use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETLIMITTEXT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[path = "browser_passkey.rs"]
mod passkey;

pub const MSG_PROXY_MISSING: &str =
    "The browser helper is missing. Reinstall VaultBadger or download the matching portable proxy.";
pub const MSG_IN_USE: &str = "The browser connection is already in use by another program or another copy of \
     VaultBadger. Close it and turn Browser support on again.";
/// How long a save waits for browser requests that are already inside the vault.
const QUIET: Duration = Duration::from_millis(1500);
/// How long a lock waits for them (questions abort within ~200 ms once the gate is paused).
pub const LOCK_QUIET: Duration = Duration::from_secs(5);
/// How many times in a row a save may find the gate busy before it stops waiting for it.
pub const BUSY_PATIENCE: Duration = Duration::from_secs(20);
/// A save of browser changes starts only after the browser has been silent this long. A
/// browser sends several requests in a row (pair, then ask for a login); a save closes its
/// connection, so one in the middle would refuse the rest.
const SETTLE: Duration = Duration::from_secs(1);
/// With a browser that never goes silent, save between two requests after this long.
const SETTLE_LIMIT: Duration = Duration::from_secs(10);
/// A little shorter than the server's two minutes, so the window answers first.
const PROMPT_LIMIT: Duration = Duration::from_secs(115);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ------------------------------------------------------------------ the hub

struct Slot {
    owner: u64,
    vault: Option<Arc<Vault>>,
    gate: Option<Arc<Gate>>,
    stamp: u64,
}

#[derive(Default)]
struct State {
    slots: Vec<Slot>,
    server: Option<PipeServer>,
    rx: Option<mpsc::Receiver<BrowserEvent>>,
    backlog: VecDeque<BrowserEvent>,
}

/// The browser side of the process: the windows' slots and the one pipe server.
pub struct Hub {
    state: Mutex<State>,
    next_owner: AtomicU64,
}

static GLOBAL: OnceLock<Arc<Hub>> = OnceLock::new();

/// The hub of this process.
pub fn global() -> Arc<Hub> {
    GLOBAL.get_or_init(Hub::new).clone()
}

/// The database an event belongs to; none for a request to unlock one.
fn gate_of(event: &BrowserEvent) -> Option<&Arc<Gate>> {
    match event {
        BrowserEvent::UnlockRequested => None,
        BrowserEvent::SavePasskey(write) => Some(&write.gate),
        BrowserEvent::Pairing { gate, .. }
        | BrowserEvent::Consent { gate, .. }
        | BrowserEvent::Passkey { gate, .. }
        | BrowserEvent::SaveNeeded { gate, .. }
        | BrowserEvent::LockRequested { gate, .. } => Some(gate),
    }
}

fn explain(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => MSG_PROXY_MISSING,
        io::ErrorKind::AddrInUse => MSG_IN_USE,
        io::ErrorKind::PermissionDenied => {
            "Windows denied access to the browser helper or connection. Check permissions and try again."
        }
        io::ErrorKind::OutOfMemory | io::ErrorKind::WouldBlock => {
            "Windows ran out of resources for the browser connection. Close other apps and try again."
        }
        // The original error text may include a private path.
        _ => {
            let reason = e
                .raw_os_error()
                .map_or_else(|| e.kind().to_string(), |code| format!("Windows error {code}"));
            return format!(
                "Could not start the browser listener ({reason}). Restart VaultBadger and try again."
            );
        }
    }
    .to_owned()
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub {
            state: Mutex::new(State::default()),
            next_owner: AtomicU64::new(1),
        })
    }

    fn register(&self) -> u64 {
        let owner = self.next_owner.fetch_add(1, Ordering::SeqCst);
        lock(&self.state).slots.push(Slot {
            owner,
            vault: None,
            gate: None,
            stamp: 0,
        });
        owner
    }

    fn unregister(&self, owner: u64) {
        lock(&self.state).slots.retain(|s| s.owner != owner);
    }

    fn publish(&self, owner: u64, bound: Option<(Arc<Vault>, Arc<Gate>)>) {
        if let Some(slot) = lock(&self.state).slots.iter_mut().find(|s| s.owner == owner) {
            if bound.is_some() {
                slot.stamp = rules::next_stamp();
            }
            let (vault, gate) = bound.unzip();
            slot.vault = vault;
            slot.gate = gate;
        }
    }

    fn touch(&self, owner: u64) {
        if let Some(slot) = lock(&self.state).slots.iter_mut().find(|s| s.owner == owner) {
            slot.stamp = rules::next_stamp();
        }
    }

    /// The rule: the unlocked window used last. See the module documentation.
    fn pick_binding(&self) -> Current {
        let state = lock(&self.state);
        let candidates: Vec<Candidate> = state
            .slots
            .iter()
            .map(|s| Candidate {
                owner: s.owner,
                answers: s.vault.is_some() && s.gate.as_ref().is_some_and(|g| g.is_open()),
                stamp: s.stamp,
            })
            .collect();
        let picked = rules::pick(&candidates).and_then(|owner| {
            let slot = state.slots.iter().find(|s| s.owner == owner)?;
            Some(Binding {
                vault: slot.vault.clone()?,
                gate: slot.gate.clone()?,
            })
        });
        match picked {
            Some(binding) => Current::Open(binding),
            None if state.slots.iter().any(|s| s.vault.is_some()) => Current::Busy,
            None => Current::Locked,
        }
    }

    #[cfg(test)]
    pub fn pick_binding_for_test(&self) -> Option<Arc<Vault>> {
        match self.pick_binding() {
            Current::Open(b) => Some(b.vault),
            _ => None,
        }
    }

    fn provider(self: &Arc<Self>) -> VaultProvider {
        let hub = self.clone();
        Arc::new(move || hub.pick_binding())
    }

    pub fn running(&self) -> bool {
        lock(&self.state).server.is_some()
    }

    fn support(&self, enabled: bool) -> Support {
        if !enabled {
            return Support::Off;
        }
        match lock(&self.state).server.as_ref() {
            Some(server) if server.accepting() => Support::Listening {
                answered: server.has_answered_client(),
            },
            _ => Support::Stopped,
        }
    }

    /// Start the one pipe server of this process (no-op when it runs).
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        self.start_with(ServerConfig::for_current_user)
    }

    /// As [`start`](Hub::start), with the configuration made by `make` (tests use their own
    /// pipe name and proxy path).
    pub fn start_with(
        self: &Arc<Self>,
        make: impl FnOnce(VaultProvider, Sender<BrowserEvent>) -> io::Result<ServerConfig>,
    ) -> Result<(), String> {
        if super::edition::packaged() {
            // The Store edition never opens a pipe (D25).
            return Err(super::edition::BROWSER_UNAVAILABLE.into());
        }
        if self.running() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel();
        let config = make(self.provider(), tx).map_err(|e| explain(&e))?;
        let server = PipeServer::start(config).map_err(|e| explain(&e))?;
        let mut state = lock(&self.state);
        state.server = Some(server);
        state.rx = Some(rx);
        Ok(())
    }

    /// Stop the server and disconnect every browser. Open questions are refused.
    pub fn stop(&self) {
        let (server, rx, backlog) = {
            let mut state = lock(&self.state);
            (
                state.server.take(),
                state.rx.take(),
                std::mem::take(&mut state.backlog),
            )
        };
        if let Some(mut server) = server {
            server.stop();
        }
        // The events hold the reply senders: dropping them refuses the questions.
        drop((rx, backlog));
    }

    /// The next event for window `owner`. Events nobody can answer any more are dropped
    /// first (which refuses their questions): those whose window or gate is gone, and
    /// questions whose gate is not open.
    pub fn next_event(&self, owner: u64) -> Option<BrowserEvent> {
        let mut state = lock(&self.state);
        Self::sweep(&mut state);
        let at = state
            .backlog
            .iter()
            .position(|e| gate_of(e).is_some_and(|g| g.owner() == owner))?;
        state.backlog.remove(at)
    }

    /// Whether window `owner` is to come forward because the user clicked the extension while
    /// every database was locked: the window used last does, once.
    fn take_unlock(&self, owner: u64) -> bool {
        let mut state = lock(&self.state);
        Self::sweep(&mut state);
        let last = state
            .slots
            .iter()
            .max_by_key(|s| (s.stamp, std::cmp::Reverse(s.owner)));
        if last.is_none_or(|s| s.owner != owner) {
            return false;
        }
        let before = state.backlog.len();
        state.backlog.retain(|e| gate_of(e).is_some());
        state.backlog.len() != before
    }

    /// Drop what nobody can answer any more (see [`next_event`](Hub::next_event)). Dropping a
    /// question refuses it, which lets its browser connection leave the gate.
    fn sweep(state: &mut State) {
        let State {
            slots, rx, backlog, ..
        } = state;
        if let Some(rx) = rx {
            while let Ok(event) = rx.try_recv() {
                backlog.push_back(event);
            }
        }
        backlog.retain(|event| {
            if let BrowserEvent::SavePasskey(write) = event
                && (!write.live() || !write.gate.is_open())
            {
                return false;
            }
            if let BrowserEvent::Passkey {
                deadline, waiting, ..
            } = event
                && (waiting.strong_count() == 0 || Instant::now() >= *deadline)
            {
                return false;
            }
            let Some(gate) = gate_of(event) else {
                return slots.iter().all(|s| s.vault.is_none());
            };
            let current = slots
                .iter()
                .any(|s| s.gate.as_ref().is_some_and(|g| Arc::ptr_eq(g, gate)));
            let question = matches!(
                event,
                BrowserEvent::Pairing { .. } | BrowserEvent::Consent { .. } | BrowserEvent::Passkey { .. }
            );
            current && !gate.is_retired() && (!question || gate.is_open())
        });
    }

    fn sweep_now(&self) {
        Self::sweep(&mut lock(&self.state));
    }
}

/// Make the server follow the Browser support setting. `Err` is a message for the user; the
/// caller turns the setting off again.
pub fn follow_setting(hub: &Arc<Hub>, on: bool) -> Result<(), String> {
    if on {
        hub.start()
    } else {
        hub.stop();
        Ok(())
    }
}

// ------------------------------------------------------------------ one window's link

/// A window's side of the hub: its gate, and which revision of its vault a save has covered.
pub struct Link {
    hub: Arc<Hub>,
    owner: u64,
    gate: Option<Arc<Gate>>,
    /// The revision the visible vault had when it was opened or last replaced by a save.
    clean: Option<u64>,
    /// The revision of the snapshot a write in flight was made from.
    snapped: Option<u64>,
    /// A flush of this revision was refused before it started; do not retry it every tick.
    refused: Option<u64>,
    /// Since when snapshots keep finding the gate busy (the gate stays paused meanwhile).
    busy_since: Option<Instant>,
    /// Since when a save of browser changes waits for the browser to go silent.
    unsaved_since: Option<Instant>,
}

/// Why no snapshot was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snap {
    /// A browser request is still inside. The gate **stays paused**; try again on the next
    /// tick. Never a reason to lock or to drop an edit.
    Busy,
    /// The snapshot itself failed; the gate is open again.
    Failed,
}

impl Link {
    pub fn new(hub: Arc<Hub>) -> Self {
        let owner = hub.register();
        Link {
            hub,
            owner,
            gate: None,
            clean: None,
            snapped: None,
            refused: None,
            busy_since: None,
            unsaved_since: None,
        }
    }

    /// A new visible vault (unlocked, or replaced by a save): a fresh gate opens, the old one is
    /// retired, and the revision is the clean one. Browsers go on with the new vault.
    pub fn attach(&mut self, vault: &Arc<Vault>) {
        let old = self.gate.take();
        let gate = Gate::new(self.owner);
        self.clean = vault.revision().ok();
        self.snapped = None;
        self.refused = None;
        self.busy_since = None;
        self.unsaved_since = None;
        self.gate = Some(gate.clone());
        self.hub.publish(self.owner, Some((vault.clone(), gate)));
        // Only now: a request that waits at the old gate finds the new one at once.
        if let Some(old) = old {
            old.retire();
        }
    }

    /// The window is locked: nothing answers for it.
    pub fn detach(&mut self) {
        self.retire();
        self.clean = None;
        self.snapped = None;
        self.refused = None;
        self.busy_since = None;
        self.unsaved_since = None;
        self.hub.publish(self.owner, None);
    }

    fn retire(&mut self) {
        if let Some(gate) = self.gate.take() {
            gate.retire();
        }
    }

    /// Refuse new browser requests now (a lock or close is starting). Does not wait.
    pub fn stop_requests(&self) {
        if let Some(gate) = &self.gate {
            gate.pause();
        }
    }

    /// Pause the gate and wait until the requests already inside have left (at most
    /// `limit`), sweeping questions nobody can answer meanwhile so their connections leave.
    /// `true` when quiet. The gate stays paused either way.
    pub fn quiesce(&self, limit: Duration) -> bool {
        let Some(gate) = &self.gate else { return true };
        gate.pause();
        let start = Instant::now();
        loop {
            self.hub.sweep_now();
            if gate.inside() == 0 {
                return true;
            }
            if start.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Pause the gate, wait for requests already inside, then snapshot `vault` for a write.
    /// While the snapshot is being written no browser edit can land. A request that does not
    /// leave in time is [`Snap::Busy`]: the gate stays paused so nothing new enters, and the
    /// caller tries again (see [`patient`](Link::patient)).
    pub fn snapshot(&mut self, vault: &Arc<Vault>) -> Result<Arc<Vault>, Snap> {
        let gate = self.gate.clone().ok_or(Snap::Failed)?;
        gate.pause();
        self.hub.sweep_now();
        if !gate.wait_quiet(QUIET) {
            self.busy_since.get_or_insert_with(Instant::now);
            return Err(Snap::Busy);
        }
        self.busy_since = None;
        self.take(vault, &gate)
    }

    /// Registration runs only after its connection left the gate. Refuse a
    /// concurrent request rather than cancelling someone else's open question.
    pub fn passkey_snapshot(&mut self, write: &PasskeyWrite) -> Option<Arc<Vault>> {
        let gate = self.gate.as_ref()?;
        if !Arc::ptr_eq(gate, &write.gate) || !write.live() || !gate.is_open() || !gate.pause_if_quiet() {
            return None;
        }
        let revision = write.database.revision().ok();
        if revision.is_some()
            && let Ok(snapshot) = write.save.snapshot(&write.database)
            && write.live()
        {
            self.snapped = revision;
            return Some(snapshot);
        }
        self.resume();
        None
    }

    /// A snapshot made now, without waiting for requests inside: for staging a draft of what
    /// the window holds when it must lock and a request still has not left. The gate is
    /// paused (and the vault is about to be locked), so nothing new enters.
    pub fn snapshot_forced(&mut self, vault: &Arc<Vault>) -> Result<Arc<Vault>, Snap> {
        let gate = self.gate.clone().ok_or(Snap::Failed)?;
        gate.pause();
        self.take(vault, &gate)
    }

    fn take(&mut self, vault: &Arc<Vault>, gate: &Arc<Gate>) -> Result<Arc<Vault>, Snap> {
        let revision = vault.revision().ok();
        match vault.edit_snapshot() {
            Ok(snapshot) if revision.is_some() => {
                self.snapped = revision;
                Ok(snapshot)
            }
            _ => {
                gate.resume();
                Err(Snap::Failed)
            }
        }
    }

    /// A browser request is inside the vault, perhaps waiting for the user's answer.
    pub fn is_busy(&self) -> bool {
        self.gate.as_ref().is_some_and(|g| g.inside() > 0)
    }

    /// Whether a save of browser changes may start now: nothing is inside and the browser has
    /// been silent for [`SETTLE`]. `true` leaves the gate **paused**: the caller snapshots or
    /// calls [`resume`](Link::resume).
    pub fn settled(&mut self) -> bool {
        let Some(gate) = &self.gate else { return true };
        let since = *self.unsaved_since.get_or_insert_with(Instant::now);
        let silent = gate.since_last().is_none_or(|t| t >= SETTLE);
        if (silent || since.elapsed() >= SETTLE_LIMIT) && gate.pause_if_quiet() {
            self.unsaved_since = None;
            return true;
        }
        false
    }

    /// Whether a caller that found the gate busy may keep waiting for it. When the patience
    /// is used up the gate opens again (the caller then reports the failure).
    pub fn patient(&mut self) -> bool {
        if self.busy_since.is_some_and(|t| t.elapsed() < BUSY_PATIENCE) {
            return true;
        }
        self.busy_since = None;
        self.resume();
        false
    }

    /// A write ended. When the visible vault stays, browser requests are admitted again.
    /// When it is replaced by the saved one (`replaced`), the old gate stays **paused** until
    /// [`attach`](Link::attach) retires it: a request that entered the old vault in between
    /// would be told "done" and then be discarded with it.
    pub fn write_ended(&mut self, replaced: bool) {
        if replaced {
            self.snapped = None;
        } else {
            self.resume();
        }
    }

    /// A write ended and the visible vault stays: admit browser requests again.
    pub fn resume(&mut self) {
        self.snapped = None;
        self.busy_since = None;
        if let Some(gate) = &self.gate {
            gate.resume();
        }
    }

    /// Whether `vault` holds changes the last save did not cover (read live from its
    /// revision). A write in flight covers what its snapshot held.
    pub fn is_dirty(&self, vault: Option<&Vault>) -> bool {
        rules::dirty(vault.and_then(|v| v.revision().ok()), self.snapped.or(self.clean))
    }

    /// Dirty, and not a revision whose save was refused before it began.
    pub fn needs_flush(&self, vault: &Vault) -> bool {
        self.is_dirty(Some(vault)) && self.refused != vault.revision().ok()
    }

    /// Remember that the flush of the current revision cannot start (do not retry it).
    pub fn flush_refused(&mut self, vault: &Vault) {
        self.refused = vault.revision().ok();
    }

    /// This window was used or is in front now.
    pub fn touch(&self) {
        self.hub.touch(self.owner);
    }

    pub fn next_event(&self) -> Option<BrowserEvent> {
        self.hub.next_event(self.owner)
    }

    pub fn take_unlock(&self) -> bool {
        self.hub.take_unlock(self.owner)
    }

    #[cfg(test)]
    pub fn gate(&self) -> Option<Arc<Gate>> {
        self.gate.clone()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.retire();
        self.hub.unregister(self.owner);
    }
}

// ------------------------------------------------------------------ handling events

/// What the window does after an event.
pub enum Next {
    Nothing,
    /// The browser changed the database: save it (the window checks the live revision).
    Save,
    SavePasskey(PasskeyWrite),
    /// The browser asked to lock: save unsaved changes, then lock.
    Lock,
}

/// What a question shows.
pub enum Ask {
    Pairing {
        asked_by: String,
        fingerprint: String,
    },
    Consent {
        asked_by: String,
        kind: BrowserConsentKind,
        site: String,
        association: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Pair under this name.
    Pair(String),
    /// This request only.
    Allow,
    /// This kind of request from this browser and site, until the database locks (D44).
    AllowUntilLocked,
    /// One registration or assertion for this request only.
    Passkey(BrowserPasskeyChoice),
    Deny,
}

#[cfg(test)]
pub type TestAnswer = Box<dyn Fn(&Ask) -> Answer>;

#[cfg(test)]
thread_local! {
    /// A test answers the questions of this thread instead of showing a dialog.
    pub static TEST_ANSWER: std::cell::RefCell<Option<TestAnswer>> = const { std::cell::RefCell::new(None) };
}

/// Show one event. A question is shown modal to `owner` and answered; anything but an
/// explicit Allow, Pair, Create or Sign in is a refusal. `abort` is polled while the question is open (a lock
/// or close of the window is waiting, say).
pub fn handle(owner: HWND, event: BrowserEvent, key_file: Option<&Path>, abort: &dyn Fn() -> bool) -> Next {
    match event {
        BrowserEvent::Pairing {
            asked_by,
            fingerprint,
            reply,
            gate,
            ..
        } => {
            let ask = Ask::Pairing {
                asked_by,
                fingerprint,
            };
            let answer = present(owner, &ask, &|| !gate.is_open() || abort());
            let _ = reply.send(match answer {
                Answer::Pair(name) => Some(name),
                _ => None,
            });
            Next::Nothing
        }
        BrowserEvent::Consent {
            asked_by,
            kind,
            site,
            association,
            reply,
            gate,
            ..
        } => {
            let ask = Ask::Consent {
                asked_by,
                kind,
                site,
                association,
            };
            let answer = present(owner, &ask, &|| !gate.is_open() || abort());
            let _ = reply.send(match answer {
                Answer::Allow => BrowserConsent::Once,
                Answer::AllowUntilLocked => BrowserConsent::UntilLocked,
                _ => BrowserConsent::Deny,
            });
            Next::Nothing
        }
        BrowserEvent::Passkey {
            database,
            gate,
            asked_by,
            request,
            deadline,
            waiting,
            reply,
        } => {
            let expired = || {
                Instant::now() >= deadline
                    || waiting.strong_count() == 0
                    || !gate.is_open()
                    || abort()
                    || modal::must_close()
                    || database.is_locked()
            };
            let answer = passkey::choose(owner, &asked_by, &request, &database, key_file, &expired);
            let _ = reply.send(answer.filter(|_| !expired()));
            Next::Nothing
        }
        BrowserEvent::SaveNeeded { .. } => Next::Save,
        BrowserEvent::SavePasskey(write) => Next::SavePasskey(write),
        BrowserEvent::LockRequested { .. } => Next::Lock,
        // Taken by `take_unlock`; no database's window gets it.
        BrowserEvent::UnlockRequested => Next::Nothing,
    }
}

/// A default name for a new pairing: the browser that asked, if it is a plain name.
pub fn default_pairing_name(asked_by: &str) -> String {
    // An unverified program's file name is its own claim: never a default name (R5).
    let first_line = asked_by.lines().next().unwrap_or_default();
    let name: String = first_line.chars().filter(|c| !c.is_control()).take(40).collect();
    let name = name.trim();
    if name.is_empty()
        || name == super::browser::UNKNOWN_PROCESS
        || name == super::browser::UNVERIFIED_PROGRAM
    {
        "Browser".to_owned()
    } else {
        name.to_owned()
    }
}

fn kind_text(kind: BrowserConsentKind) -> &'static str {
    match kind {
        BrowserConsentKind::Fill => "fill saved logins for",
        BrowserConsentKind::Save => "save a login for",
        BrowserConsentKind::Totp => "get a one-time code for",
    }
}

/// Title and text of a question.
pub fn describe(ask: &Ask) -> (&'static str, String) {
    match ask {
        Ask::Pairing {
            asked_by,
            fingerprint,
        } => (
            "Connect a browser",
            format!(
                "A browser extension wants to connect to this database.\n\nAsked by: {asked_by}\n\
                 Key fingerprint: {fingerprint}\n\nOnly allow this if you just started it from your \
                 browser. Name this connection:"
            ),
        ),
        Ask::Consent {
            asked_by,
            kind,
            site,
            association,
        } => (
            "Browser request",
            format!(
                "Allow the browser to {} {site}?\n\nAsked by: {asked_by}\nConnection: {association}",
                kind_text(*kind)
            ),
        ),
    }
}

// ------------------------------------------------------------------ the question dialog

const ALLOW: u16 = 2001;
const NAME: u16 = 2002;
const UNTIL_LOCKED: u16 = 2003;
const TIMER: usize = 1;
const COLUMNS: usize = 56;

enum Question<'a> {
    Pair(String),
    Consent { lasting: bool },
    Passkey(passkey::Prompt<'a>),
}

struct Ctx<'a> {
    abort: &'a dyn Fn() -> bool,
    deadline: Instant,
    question: Question<'a>,
    answer: Cell<Answer>,
}

fn lines(text: &str) -> i16 {
    text.split('\n')
        .map(|l| l.chars().count().div_ceil(COLUMNS).max(1))
        .sum::<usize>()
        .min(14) as i16
}

fn present(owner: HWND, ask: &Ask, abort: &dyn Fn() -> bool) -> Answer {
    #[cfg(test)]
    if let Some(answer) = TEST_ANSWER.with_borrow(|hook| hook.as_ref().map(|f| f(ask))) {
        return answer;
    }
    let (title, text) = describe(ask);
    let question = match ask {
        Ask::Pairing { asked_by, .. } => Question::Pair(default_pairing_name(asked_by)),
        Ask::Consent { kind, .. } => Question::Consent {
            lasting: *kind != BrowserConsentKind::Save,
        },
    };
    show(owner, title, &text, question, abort)
}

fn show(owner: HWND, title: &str, text: &str, question: Question<'_>, abort: &dyn Fn() -> bool) -> Answer {
    if abort() {
        return Answer::Deny;
    }
    let pairing = matches!(question, Question::Pair(_));
    let height = lines(text) * 9;
    let width = 300i16;
    let edit_y = 7 + height + 4;
    let button_y = if pairing { edit_y + 20 } else { edit_y + 4 };
    let template = Template::build(title, [width, button_y + 21], |t| {
        const SS_NOPREFIX: u32 = 0x80;
        const SS_EDITCONTROL: u32 = 0x2000;
        t.item(
            0x0082,
            SS_NOPREFIX | SS_EDITCONTROL,
            0xFFFF,
            [7, 7, width - 14, height],
            text,
        );
        let mut count = 1u16;
        if pairing {
            t.item(
                0x0081,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
                NAME,
                [7, edit_y, width - 14, 14],
                "",
            );
            count += 1;
        }
        if let Question::Passkey(prompt) = &question {
            count += prompt.fields(t);
        }
        t.item(
            0x0080,
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            ALLOW,
            [width - 112, button_y, 50, 14],
            match &question {
                Question::Pair(_) => "Pair",
                Question::Consent { .. } => "Allow once",
                Question::Passkey(prompt) => prompt.action(),
            },
        );
        // A change is confirmed every time.
        if matches!(question, Question::Consent { lasting: true }) {
            t.item(
                0x0080,
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                UNTIL_LOCKED,
                [width - 204, button_y, 86, 14],
                "Allow until locked",
            );
            count += 1;
        }
        // Deny is the default button and has the focus: Enter and Escape both refuse.
        t.item(
            0x0080,
            BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
            IDCANCEL as u16,
            [width - 56, button_y, 50, 14],
            "Deny",
        );
        count + 2
    });
    let ctx = Ctx {
        abort,
        deadline: Instant::now() + PROMPT_LIMIT,
        question,
        answer: Cell::new(Answer::Deny),
    };
    let aligned = template.aligned();
    // SAFETY: the template and `ctx` outlive the call; the procedure only reads `ctx` through
    // the pointer it is given, on this thread, while the call runs.
    unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            aligned.as_ptr().cast(),
            owner,
            Some(procedure),
            &ctx as *const Ctx<'_> as LPARAM,
        );
    }
    ctx.answer.into_inner()
}

/// The question, the box for the name of a pairing, and the buttons with Deny rightmost.
fn arrange(hwnd: HWND, question: &Question<'_>) -> bool {
    use crate::{
        dialog::{self, MARGIN},
        draw,
        theme::{self, Face, Tone, px},
    };
    use windows_sys::Win32::Graphics::Gdi::{DT_EDITCONTROL, DT_NOPREFIX};
    // SAFETY: the controls belong to this dialog.
    unsafe {
        let text = GetWindow(hwnd, GW_CHILD);
        theme::style_text(text, Face::Body, Tone::Plain, true);
        let Some(words) = crate::control::Control(text).input() else {
            return false;
        };
        let units: Vec<u16> = words.encode_utf16().collect();
        let width = px(500);
        let wide = width - 2 * px(MARGIN);
        let h = draw::measure(&units, Face::Body, Some(wide), DT_NOPREFIX | DT_EDITCONTROL).cy;
        let mut y = px(20);
        MoveWindow(text, px(MARGIN), y, wide, h, 0);
        y += h + px(12);
        let name = GetDlgItem(hwnd, i32::from(NAME));
        if !name.is_null() {
            theme::place_edit(name, &draw::rect(px(MARGIN), y, wide, px(34)), 0, 0);
            y += px(34 + 8);
        }
        if let Question::Passkey(prompt) = question {
            let Some(bottom) = prompt.arrange(hwnd, y, wide) else {
                return false;
            };
            y = bottom;
        }
        let mut buttons = vec![(GetDlgItem(hwnd, IDCANCEL), px(104))];
        let lasting = GetDlgItem(hwnd, i32::from(UNTIL_LOCKED));
        if !lasting.is_null() {
            buttons.push((lasting, px(150)));
        }
        let action_width = if matches!(question, Question::Passkey(_)) {
            144
        } else {
            112
        };
        buttons.push((GetDlgItem(hwnd, i32::from(ALLOW)), px(action_width)));
        dialog::footer(hwnd, width, y + px(8), &buttons);
    }
    true
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    // SAFETY: show owns this context until DialogBoxIndirectParamW returns.
    let ctx = unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
        }
        (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Ctx<'_>).as_ref()
    };
    let Some(c) = ctx else { return 0 };
    let expired = || Instant::now() >= c.deadline || (c.abort)() || modal::must_close();
    let finish = |answer| {
        if let Question::Passkey(prompt) = &c.question {
            prompt.wipe(hwnd);
        }
        c.answer.set(if expired() { Answer::Deny } else { answer });
        // SAFETY: closes this dialog on its own thread.
        unsafe {
            KillTimer(hwnd, TIMER);
            EndDialog(hwnd, 0);
        }
        1
    };
    match msg {
        WM_INITDIALOG => {
            // SAFETY: the dialog and all its controls belong to this thread.
            unsafe {
                if let Question::Pair(name) = &c.question {
                    let edit = GetDlgItem(hwnd, i32::from(NAME));
                    SendMessageW(edit, EM_SETLIMITTEXT, 64, 0);
                    SetWindowTextW(edit, wide(name).as_ptr());
                }
                crate::theme::dress(hwnd);
                crate::widgets::dress(hwnd);
                if !arrange(hwnd, &c.question) || SetTimer(hwnd, TIMER, 200, None) == 0 {
                    return finish(Answer::Deny);
                }
                SendMessageW(hwnd, DM_SETDEFID, IDCANCEL as usize, 0);
                modal::touch();
                // The window behind it may be hidden: nothing in the taskbar leads to the
                // question then, so it stays on top.
                let owner = GetWindow(hwnd, GW_OWNER);
                if !owner.is_null() && IsWindowVisible(owner) == 0 {
                    let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                    SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, how);
                }
                SetForegroundWindow(hwnd);
                let deny = GetDlgItem(hwnd, IDCANCEL);
                if !deny.is_null() {
                    SetFocus(deny);
                }
            }
            0 // the focus was set above
        }
        WM_TIMER => {
            if expired() {
                return finish(Answer::Deny);
            }
            if let Question::Passkey(prompt) = &c.question
                && let Some(choice) = prompt.poll(hwnd)
            {
                return finish(Answer::Passkey(choice));
            }
            0
        }
        WM_CLOSE => finish(Answer::Deny),
        WM_COMMAND => {
            let id = (wp & 0xffff) as u16;
            if i32::from(id) == IDCANCEL {
                return finish(Answer::Deny);
            }
            if i32::from(id) == IDOK {
                return 1; // Enter in an edit control never approves.
            }
            if !matches!(id, ALLOW | UNTIL_LOCKED) || wp >> 16 != 0 {
                return 0;
            }
            if expired() {
                return finish(Answer::Deny);
            }
            match &c.question {
                Question::Consent { lasting: true } if id == UNTIL_LOCKED => finish(Answer::AllowUntilLocked),
                _ if id != ALLOW => 1,
                Question::Consent { .. } => finish(Answer::Allow),
                Question::Pair(_) => {
                    // SAFETY: the name box belongs to this dialog.
                    let edit = crate::control::Control(unsafe { GetDlgItem(hwnd, i32::from(NAME)) });
                    match edit.input() {
                        Some(name) => finish(Answer::Pair(name.trim().to_owned())),
                        None => finish(Answer::Deny),
                    }
                }
                Question::Passkey(prompt) => match prompt.approve(hwnd) {
                    Some(choice) => finish(Answer::Passkey(choice)),
                    None => 1,
                },
            }
        }
        _ => 0,
    }
}

// ------------------------------------------------------------------ browser integration

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Register,
    Remove,
}

/// The text a registration shows in the Browser integration dialog.
pub fn status_text(registration: &io::Result<Registration>) -> &'static str {
    match registration {
        Ok(Registration::None) => "Connection not registered",
        Ok(Registration::Ours) => "Connection registered",
        Ok(Registration::Other(_)) => "Connection registered for another program",
        Err(_) => "Cannot read the connection registration",
    }
}

/// Before the program is removed: take out every registration that starts this folder's helper.
/// One that starts a helper elsewhere, or is another program's, stays.
pub fn unregister(program: &Path) {
    if let Some(dir) = manifest::default_manifest_dir() {
        let proxy = program.with_file_name(super::edition::installed_helpers(program).0);
        unregister_all(manifest::REGISTRY_ROOT, &proxy, &dir);
    }
}

fn unregister_all(root: &str, proxy: &Path, dir: &Path) {
    // Each host may share its manifest with other browsers.
    let ours: Vec<_> = Connection::all()
        .filter(|b| registry::is_current(*b, proxy, dir))
        .collect();
    for browser in ours {
        let _ = registry::remove(root, browser, dir);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Support {
    Off,
    Stopped,
    Listening { answered: bool },
}

impl Support {
    fn status(self) -> &'static str {
        match self {
            Self::Off => "Browser support is off. Turn it on in Settings before connecting.",
            Self::Stopped => "Browser support is on but not listening. Turn it off and back on in Settings.",
            Self::Listening { answered: false } => {
                "Browser support is on and listening. Waiting for an extension request."
            }
            Self::Listening { answered: true } => {
                "Browser support is on and listening. VaultBadger has answered a request on an active connection."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Store {
    VaultBadger,
    VaultBadgerFirefoxSetup,
    Chrome,
    Edge,
    Firefox,
}

impl Store {
    fn for_browser(browser: Browser) -> Self {
        match browser {
            Browser::Edge => Self::Edge,
            Browser::Firefox => Self::Firefox,
            Browser::Chrome | Browser::Chromium | Browser::Brave | Browser::Vivaldi => Self::Chrome,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::VaultBadger | Self::Chrome => "Chrome Web Store",
            Self::VaultBadgerFirefoxSetup => "Firefox setup",
            Self::Edge => "Microsoft Edge Add-ons",
            Self::Firefox => "Firefox Add-ons",
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::VaultBadger => "https://chromewebstore.google.com/detail/comkdniddfndmdkfkhenophapopaenpp",
            Self::VaultBadgerFirefoxSetup => {
                "https://balls0fsteel.github.io/VaultBadger/support.html#browser"
            }
            Self::Chrome => "https://chromewebstore.google.com/detail/oboonakemofpalcgghocfoadofidjkkk",
            Self::Edge => {
                "https://microsoftedge.microsoft.com/addons/detail/keepassxcbrowser/pdffhmdngciaglkoonimfcmckehcpafo"
            }
            Self::Firefox => "https://addons.mozilla.org/firefox/addon/keepassxc-browser/",
        }
    }
}

fn connection_name(target: Connection) -> &'static str {
    match target.browser() {
        Browser::Brave | Browser::Chromium => "Brave and Chromium",
        other => other.title(),
    }
}

const PAIR: &str = "Close this window, unlock your database and choose Pair database \
    in the extension. For passkeys, turn on Use passkeys on this site and reload the page.";

fn registered(target: Connection, support: Support) -> String {
    let name = connection_name(target);
    let status = support.status();
    let next = match target {
        Connection::KeePassXC(browser) => {
            let store = Store::for_browser(browser).name();
            format!(
                "Install KeePassXC-Browser from {store} in the browser you use. \
                Restart that browser. Close this window, unlock your database and choose Connect in the extension to pair it. \
                For passkeys, select Enable passkeys in the extension settings."
            )
        }
        Connection::VaultBadgerFirefox => {
            format!("Install VaultBadger from Firefox Add-ons in Firefox. {PAIR}")
        }
        _ => format!("Install VaultBadger from the Chrome Web Store in the browser you registered. {PAIR}"),
    };
    format!("Connection registered for {name}. {status}\n\n{next}")
}

/// Registering never changes Browser support. Replacing another program needs confirmation.
fn apply(
    root: &str,
    target: Connection,
    action: Action,
    proxy: &Path,
    dir: &Path,
    replace: &dyn Fn() -> bool,
    support: Support,
) -> Result<String, &'static str> {
    let found =
        registry::registration(root, target, dir).map_err(|_| "Cannot read the browser's registration.")?;
    match action {
        Action::Register => {
            if !proxy.is_file() {
                return Err(MSG_PROXY_MISSING);
            }
            if matches!(found, Registration::Other(_)) && !replace() {
                return Ok("Nothing was changed. The other program's registration was kept.".into());
            }
            registry::install(root, target, proxy, dir).map_err(|_| "Cannot write the registration.")?;
            Ok(registered(target, support))
        }
        Action::Remove => match found {
            Registration::Other(_) => {
                Ok("This browser is registered for another program, so nothing was removed.".into())
            }
            Registration::None => Ok("Connection not registered.".into()),
            Registration::Ours => {
                registry::remove(root, target, dir).map_err(|_| "Cannot remove the registration.")?;
                Ok("Connection removed.".into())
            }
        },
    }
}

const OTHER_WARNING: &str = "Another program is registered for this browser, most likely KeePassXC. Registering VaultBadger \
     replaces its registration, so KeePassXC stops working in this browser until you restore it in \
     KeePassXC's settings.\n\nReplace it?";

const VAULTBADGER_WARNING: &str = "Another program is registered for this VaultBadger connection. \
    Replacing it will disconnect that program.\n\nReplace it?";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Setup {
    VaultBadger,
    KeePassXC,
}

impl Setup {
    fn connections(self) -> impl Iterator<Item = Connection> {
        Connection::all().filter(move |target| match target {
            Connection::KeePassXC(_) => self == Self::KeePassXC,
            _ => self == Self::VaultBadger,
        })
    }
}

/// What a button of the Browser integration page does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Press {
    Browser(Connection, Action),
    Show(Setup),
    OpenStore(Store),
    Revoke(String),
}

/// The Browser integration page: its items, and what the button of each does. `proxy`: the
/// helper program is there. `paired`: the pairings of the open database, `None` without one.
fn page(
    setup: Setup,
    found: &[(Connection, io::Result<Registration>)],
    stale: &[Connection],
    support: Support,
    proxy: bool,
    paired: Option<&[String]>,
    saving: bool,
) -> (Vec<form::Item>, Vec<Option<Press>>) {
    fn put(page: &mut (Vec<form::Item>, Vec<Option<Press>>), item: form::Item, press: Option<Press>) {
        page.0.push(item);
        page.1.push(press);
    }
    let mut page = (Vec::new(), Vec::new());
    put(&mut page, form::Item::Note(support.status().into()), None);
    put(
        &mut page,
        form::Item::Heading(match setup {
            Setup::VaultBadger => "VaultBadger extension",
            Setup::KeePassXC => "KeePassXC-Browser connections",
        }),
        None,
    );
    for (target, registration) in found {
        let old = stale.contains(target);
        let detail = if old {
            "Connection needs repair".into()
        } else {
            status_text(registration).into()
        };
        let (face, action) = match registration {
            Ok(Registration::Ours) if old => ("Repair", Action::Register),
            Ok(Registration::Ours) => ("Remove", Action::Remove),
            _ => ("Register", Action::Register),
        };
        put(
            &mut page,
            form::Item::Row {
                title: connection_name(*target).to_owned(),
                detail,
                button: Some((face, connection_name(*target).to_owned())),
                enabled: proxy || action == Action::Remove,
            },
            Some(Press::Browser(*target, action)),
        );
    }
    if setup == Setup::VaultBadger {
        put(
            &mut page,
            form::Item::Row {
                title: Store::VaultBadger.name().into(),
                detail: "VaultBadger for Brave and Chrome".into(),
                button: Some(("Open store", "VaultBadger".into())),
                enabled: true,
            },
            Some(Press::OpenStore(Store::VaultBadger)),
        );
        put(
            &mut page,
            form::Item::Row {
                title: Store::VaultBadgerFirefoxSetup.name().into(),
                detail: "Install VaultBadger from Firefox Add-ons.".into(),
                button: Some(("Open guide", "Firefox setup".into())),
                enabled: true,
            },
            Some(Press::OpenStore(Store::VaultBadgerFirefoxSetup)),
        );
        put(
            &mut page,
            form::Item::Note(format!(
                "Links open in your default browser. Install VaultBadger in the browser you registered. {PAIR}"
            )),
            None,
        );
        put(&mut page, form::Item::Heading("Other extension"), None);
        put(
            &mut page,
            form::Item::Row {
                title: "KeePassXC-Browser (optional)".into(),
                detail: "Manage separate connections and store links.".into(),
                button: Some(("Set up", "KeePassXC-Browser".into())),
                enabled: true,
            },
            Some(Press::Show(Setup::KeePassXC)),
        );
    } else {
        put(
            &mut page,
            form::Item::Heading("Install KeePassXC-Browser separately"),
            None,
        );
        for store in [Store::Chrome, Store::Edge, Store::Firefox] {
            put(
                &mut page,
                form::Item::Row {
                    title: store.name().into(),
                    detail: if store == Store::Chrome {
                        "Chrome, Chromium, Brave and Vivaldi".into()
                    } else {
                        String::new()
                    },
                    button: Some(("Open store", store.name().into())),
                    enabled: true,
                },
                Some(Press::OpenStore(store)),
            );
        }
        put(
            &mut page,
            form::Item::Note(
                "Store links open in your default browser. Install the extension in the browser you registered, \
                 then restart that browser. Close this window and unlock your database. Choose Connect in the \
                 extension to pair it. For passkeys, select Enable passkeys in the extension settings."
                    .into(),
            ),
            None,
        );
        put(
            &mut page,
            form::Item::Row {
                title: "VaultBadger extension".into(),
                detail: String::new(),
                button: Some(("Back", "to VaultBadger".into())),
                enabled: true,
            },
            Some(Press::Show(Setup::VaultBadger)),
        );
    }
    if let Some(paired) = paired {
        put(
            &mut page,
            form::Item::Heading("Paired with the open database"),
            None,
        );
        for name in paired {
            put(
                &mut page,
                form::Item::Row {
                    title: name.clone(),
                    detail: String::new(),
                    button: Some(("Revoke", format!("the pairing {name}"))),
                    enabled: !saving,
                },
                Some(Press::Revoke(name.clone())),
            );
        }
        let say = if paired.is_empty() {
            Some(("No browser is paired.", ""))
        } else if saving {
            Some((
                "The database is being saved.",
                "Open this window again after that to revoke a pairing.",
            ))
        } else {
            None
        };
        if let Some((title, detail)) = say {
            put(
                &mut page,
                form::Item::Row {
                    title: title.into(),
                    detail: detail.into(),
                    button: None,
                    enabled: false,
                },
                None,
            );
        }
    } else {
        put(
            &mut page,
            form::Item::Note("Unlock a database to see its pairings.".into()),
            None,
        );
    }
    if !proxy {
        put(&mut page, form::Item::Note(MSG_PROXY_MISSING.into()), None);
    }
    page
}

/// The Browser integration dialog: register or remove a browser connection, and say
/// what is registered now. Repeats until Close. `vault` is the open database, whose pairings
/// can be revoked here; the window saves it like after any browser change.
/// `saving`: the database is being saved, and its pairings stay as they are until that is done.
pub fn integrate(owner: HWND, vault: Option<&Arc<Vault>>, saving: bool) {
    if super::edition::packaged() {
        message(owner, super::edition::BROWSER_UNAVAILABLE);
        return;
    }
    let Some(dir) = manifest::default_manifest_dir() else {
        message(owner, "Cannot find the folder for the browser files.");
        return;
    };
    let proxy = super::browser::default_proxy_path().unwrap_or_default();
    let mut focus = None;
    let mut setup = Setup::VaultBadger;
    loop {
        let found: Vec<_> = setup
            .connections()
            .map(|b| (b, registry::registration(manifest::REGISTRY_ROOT, b, &dir)))
            .collect();
        let paired = vault.map(|v| v.browser_associations().unwrap_or_default());
        // A copy that was moved has to write where its helper program is now.
        let stale: Vec<_> = (found.iter())
            .filter(|(b, r)| {
                proxy.is_file()
                    && matches!(r, Ok(Registration::Ours))
                    && !registry::is_current(*b, &proxy, &dir)
            })
            .map(|(b, _)| *b)
            .collect();
        let support = global().support(super::settings::current().browser_support);
        let (items, presses) = page(
            setup,
            &found,
            &stale,
            support,
            proxy.is_file(),
            paired.as_deref(),
            saving,
        );
        let Some(item) = form::run_page(owner, "Browser integration", items, focus) else {
            return;
        };
        focus = Some(item);
        match presses.into_iter().nth(item).flatten() {
            Some(Press::Revoke(name)) => {
                if let Some(vault) = vault
                    && ask_yes_no(
                        owner,
                        &format!(
                            "“{name}” can no longer use this database until you pair it again.\n\nRevoke it?"
                        ),
                    )
                {
                    message(owner, revoke(vault, &name));
                }
            }
            Some(Press::Show(next)) => {
                focus = None;
                setup = next;
            }
            Some(Press::OpenStore(store)) => {
                if !super::ui::open_in_browser(owner, store.url()) {
                    message(
                        owner,
                        &format!(
                            "Could not open {}. Open this address in your browser:\n\n{}",
                            store.name(),
                            store.url()
                        ),
                    );
                }
            }
            Some(Press::Browser(target, action)) => {
                let warning = match target {
                    Connection::KeePassXC(_) => OTHER_WARNING,
                    _ => VAULTBADGER_WARNING,
                };
                let result = apply(
                    manifest::REGISTRY_ROOT,
                    target,
                    action,
                    &proxy,
                    &dir,
                    &|| ask_yes_no(owner, warning),
                    global().support(super::settings::current().browser_support),
                );
                message(owner, result.as_deref().unwrap_or_else(|e| *e));
            }
            None => return,
        }
    }
}

fn revoke(vault: &Arc<Vault>, name: &str) -> &'static str {
    let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return "The pairing could not be revoked: check the clock of this PC.";
    };
    let now = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
    match vault.revoke_browser_association(name.to_owned(), now) {
        Ok(_) if vault.info().is_ok_and(|i| i.needs_upgrade) => {
            "Revoked until the database is locked. This older file has to be upgraded to KDBX 4 to keep it: \
             edit an entry to save."
        }
        Ok(_) => "Revoked.",
        Err(_) => "The pairing could not be revoked.",
    }
}

fn message(owner: HWND, text: &str) {
    modal::message_box(
        owner,
        wide(text).as_ptr(),
        wide("Browser integration").as_ptr(),
        MB_OK | MB_ICONINFORMATION,
        IDOK,
    );
}

/// A Yes/No question where No is the default.
fn ask_yes_no(owner: HWND, text: &str) -> bool {
    modal::message_box(
        owner,
        wide(text).as_ptr(),
        wide("Browser integration").as_ptr(),
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        IDNO,
    ) == IDYES
}

/// Keep the reason for the failed start even if the rollback cannot be saved.
pub fn reset_after_failure(mut reason: String) -> String {
    if let Err(error) = super::settings::update(|s| s.browser_support = false) {
        reason.push_str(&format!(" {error} Check Browser support again after restarting."));
    }
    reason
}

/// A message about Browser support that could not start, owned by `owner` (may be null).
pub fn warn_not_started(owner: HWND, text: &str) {
    modal::message_box(
        owner,
        wide(&format!("Browser support is off. {text}")).as_ptr(),
        wide("Browser support").as_ptr(),
        MB_OK | MB_ICONWARNING,
        IDOK,
    );
}

/// Start the server at launch when the setting is on. On failure the setting goes back off
/// and the message is shown, or with `quiet` given back for later.
pub fn start_at_launch(quiet: bool) -> Option<String> {
    if super::edition::packaged() {
        // A setting carried over from a portable copy must not stay on in the Store edition.
        if super::settings::current().browser_support {
            let _ = super::settings::update(|s| s.browser_support = false);
        }
        return None;
    }
    if super::settings::current().browser_support
        && let Err(text) = global().start()
    {
        let text = reset_after_failure(text);
        if quiet {
            return Some(text);
        }
        warn_not_started(null_mut(), &text);
    }
    None
}

/// The program is ending: stop the server.
pub fn shutdown() {
    global().stop();
}

#[cfg(test)]
pub mod fake {
    //! An independent browser-protocol client over the pipe (NaCl box, JSON, base64), as the
    //! extension would be, for the native tests. It shares no code with `kpz-browser`.
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )]
    use base64::{Engine, engine::general_purpose::STANDARD as B64};
    use crypto_box::{Nonce, PublicKey, SalsaBox, SecretKey, aead::Aead};
    use kpz_browser::framing;
    use kpz_browser::winpipe::Pipe;
    use serde_json::{Value, json};

    /// Drive only this process's registration dialog. An empty password and
    /// the ordinary Enter command must both leave this required prompt open.
    pub fn create_driver(
        approve: bool,
        picker: Option<(usize, usize)>,
        before_approval: impl FnOnce() -> bool + Send + 'static,
    ) -> std::thread::JoinHandle<bool> {
        use super::{ALLOW, UNTIL_LOCKED, passkey};
        use crate::control::Control;
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        std::thread::spawn(move || {
            let Some(d) = crate::dialog::wait_open(passkey::CREATE) else {
                return false;
            };
            // SAFETY: all controls belong to the test process's own modal dialog.
            unsafe {
                let field = |id| Control(GetDlgItem(d, i32::from(id)));
                let edit = field(passkey::PASSWORD);
                let target = field(passkey::ACCOUNT);
                let ready = SendMessageW(d, DM_GETDEFID, 0, 0) as u32 & 0xffff == IDCANCEL as u32
                    && field(UNTIL_LOCKED).0.is_null()
                    && match picker {
                        None => target.0.is_null(),
                        Some((suggested, _)) => !target.0.is_null() && target.choice() == Some(suggested),
                    }
                    && GetWindowLongPtrW(edit.0, GWL_STYLE) & ES_PASSWORD as isize != 0
                    && field(ALLOW)
                        .input()
                        .is_some_and(|s| s.as_str() == passkey::CREATE)
                    && Control(GetWindow(d, GW_CHILD)).input().is_some_and(|s| {
                        s.contains("https://login.example.com")
                            && s.contains("Passkey for: example.com")
                            && s.contains("Account: Demo")
                            && s.contains("test-link")
                            && s.contains(if picker.is_some() {
                                "Save to"
                            } else {
                                "new entry in “Browser Passwords”"
                            })
                    });
                SendMessageW(d, WM_COMMAND, IDOK as usize, 0);
                SendMessageW(d, WM_COMMAND, ALLOW as usize, 0);
                if let Some((_, chosen)) = picker {
                    target.pick(chosen);
                }
                let ready = ready && before_approval();
                if approve && ready {
                    edit.set("demopass");
                    PostMessageW(d, WM_COMMAND, ALLOW as usize, 0);
                } else {
                    PostMessageW(d, WM_COMMAND, IDCANCEL as usize, 0);
                }
                ready
            }
        })
    }

    pub struct Client {
        pipe: Pipe,
        secret: SecretKey,
        host_key: Option<PublicKey>,
        id_secret: SecretKey,
        counter: u8,
        /// What the app said without being asked.
        pub told: std::collections::VecDeque<Vec<u8>>,
    }

    fn nonce(seed: u8, n: u8) -> [u8; 24] {
        let mut a = [seed; 24];
        a[23] = n;
        a
    }

    impl Client {
        pub fn connect(name: &str) -> std::io::Result<Client> {
            Ok(Client {
                pipe: Pipe::connect(name)?,
                secret: SecretKey::from([9; 32]),
                host_key: None,
                id_secret: SecretKey::from([109; 32]),
                counter: 0,
                told: Default::default(),
            })
        }

        /// One plain request; `None` when the connection is closed.
        pub fn raw(&mut self, request: &[u8]) -> Option<Vec<u8>> {
            framing::write_message(&mut self.pipe, request).ok()?;
            loop {
                let message = framing::read_message(&mut self.pipe).ok().flatten()?;
                if !message.starts_with(br#"{"action":"database-"#) {
                    return Some(message);
                }
                self.told.push_back(message);
            }
        }

        /// The next thing the app says, or said, without being asked.
        pub fn hear(&mut self) -> Vec<u8> {
            let next = self.told.pop_front();
            next.unwrap_or_else(|| framing::read_message(&mut self.pipe).unwrap().unwrap())
        }

        pub fn key_exchange(&mut self) {
            let req = json!({
                "action": "change-public-keys",
                "publicKey": B64.encode(self.secret.public_key().as_bytes()),
                "nonce": B64.encode(nonce(1, 0)),
                "clientID": "client-id-0123456789",
            });
            let reply = self.raw(&serde_json::to_vec(&req).unwrap()).unwrap();
            let r: Value = serde_json::from_slice(&reply).unwrap();
            assert_eq!(r["success"], "true");
            let pk: [u8; 32] = B64
                .decode(r["publicKey"].as_str().unwrap())
                .unwrap()
                .try_into()
                .unwrap();
            self.host_key = Some(PublicKey::from(pk));
        }

        fn bx(&self) -> SalsaBox {
            SalsaBox::new(self.host_key.as_ref().unwrap(), &self.secret)
        }

        /// An encrypted request: the outer reply, and the decrypted inner one when there is one.
        /// `None` when the connection was closed.
        pub fn call(&mut self, action: &str, inner: Value) -> Option<(Value, Option<Value>)> {
            self.send(action, inner, json!({}))
        }

        /// What the extension sends when the user clicked its icon.
        pub fn click(&mut self) -> Option<Value> {
            let more = json!({ "triggerUnlock": "true" });
            Some(self.send("get-databasehash", json!({}), more)?.0)
        }

        fn send(&mut self, action: &str, mut inner: Value, more: Value) -> Option<(Value, Option<Value>)> {
            self.counter += 1;
            let n = nonce(2, self.counter);
            inner["action"] = json!(action);
            let c = self
                .bx()
                .encrypt(&Nonce::from(n), serde_json::to_vec(&inner).unwrap().as_slice())
                .unwrap();
            let mut req = json!({
                "action": action, "message": B64.encode(c), "nonce": B64.encode(n),
                "clientID": "client-id-0123456789",
            });
            for (key, value) in more.as_object().unwrap() {
                req[key] = value.clone();
            }
            let req = serde_json::to_vec(&req).unwrap();
            let outer: Value = serde_json::from_slice(&self.raw(&req)?).unwrap();
            let Some(msg) = outer.get("message") else {
                return Some((outer, None));
            };
            let rn: [u8; 24] = B64
                .decode(outer["nonce"].as_str().unwrap())
                .unwrap()
                .try_into()
                .unwrap();
            let plain = self
                .bx()
                .decrypt(
                    &Nonce::from(rn),
                    B64.decode(msg.as_str().unwrap()).unwrap().as_slice(),
                )
                .unwrap();
            Some((outer, Some(serde_json::from_slice(&plain).unwrap())))
        }

        pub fn associate(&mut self) -> Option<Value> {
            let inner = json!({
                "key": B64.encode(self.secret.public_key().as_bytes()),
                "idKey": B64.encode(self.id_secret.public_key().as_bytes()),
            });
            self.call("associate", inner)?.1
        }

        pub fn register_passkey(&mut self) -> Option<Value> {
            let inner = json!({
                "keys": [{"id":"test-link", "key": B64.encode(self.id_secret.public_key().as_bytes())}],
                "origin": "https://login.example.com",
                "publicKey": {
                    "challenge": "AQIDBA", "rp": {"name":"Example", "id":"example.com"},
                    "user": {"name":"Demo", "displayName":"Demo", "id":"AQID"},
                    "pubKeyCredParams": [{"type":"public-key", "alg":-7}],
                    "authenticatorSelection": {"residentKey":"required", "userVerification":"required"},
                    "timeout": 30000
                }
            });
            self.call("passkeys-register", inner)?.1
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )]
    use super::*;
    use Connection::{KeePassXC, VaultBadgerBrave, VaultBadgerChrome, VaultBadgerFirefox};
    use kpz_ffi::{Credentials, SecretBytes};
    use std::sync::atomic::AtomicU32;

    static COUNTER: AtomicU32 = AtomicU32::new(0);
    /// The question dialogs of these tests find their window by title: one at a time.
    static DIALOGS: Mutex<()> = Mutex::new(());
    const NOW: i64 = 1_700_000_000;

    pub fn test_pipe(tag: &str) -> String {
        format!(
            r"\\.\pipe\kpz-test-ui-{}-{}-{tag}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        )
    }

    fn vault() -> Arc<Vault> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx");
        Vault::open(
            std::fs::read(path).unwrap(),
            Credentials {
                password: Some(SecretBytes::new(b"demopass".to_vec())),
                key_file: None,
            },
            None,
        )
        .unwrap()
    }

    fn answers(hub: &Arc<Hub>) -> Option<Arc<Vault>> {
        hub.pick_binding_for_test()
    }

    #[test]
    fn the_frontmost_unlocked_window_answers_and_a_locked_one_never_does() {
        let hub = Hub::new();
        let (mut a, mut b) = (Link::new(hub.clone()), Link::new(hub.clone()));
        assert!(answers(&hub).is_none(), "all locked: nothing answers");
        let (va, vb) = (vault(), vault());
        a.attach(&va);
        b.attach(&vb);
        assert!(
            Arc::ptr_eq(&answers(&hub).unwrap(), &vb),
            "unlocked last = used last"
        );
        a.touch();
        assert!(Arc::ptr_eq(&answers(&hub).unwrap(), &va), "A came to the front");
        a.detach();
        assert!(
            Arc::ptr_eq(&answers(&hub).unwrap(), &vb),
            "a locked window never answers"
        );
        b.stop_requests();
        assert!(
            answers(&hub).is_none(),
            "a window that is saving, locking or closing does not answer"
        );
        b.resume();
        assert!(answers(&hub).is_some());
        drop(b);
        assert!(answers(&hub).is_none(), "a closed window is gone");
    }

    #[test]
    fn a_click_while_all_is_locked_brings_the_window_used_last_forward_once() {
        let hub = Hub::new();
        let (tx, rx) = mpsc::channel();
        lock(&hub.state).rx = Some(rx);
        let (mut a, mut b) = (Link::new(hub.clone()), Link::new(hub.clone()));
        assert!(!a.take_unlock() && !b.take_unlock());
        let click = || tx.send(BrowserEvent::UnlockRequested).unwrap();
        // Nothing was open yet: the first window.
        click();
        click();
        assert!(!b.take_unlock());
        assert!(a.take_unlock());
        assert!(!a.take_unlock(), "two clicks are one request");
        // B was open last, then both were locked.
        a.attach(&vault());
        b.attach(&vault());
        a.detach();
        b.detach();
        click();
        assert!(!a.take_unlock());
        assert!(b.take_unlock());
        // One of them is open by now: nothing comes forward, now or later.
        click();
        a.attach(&vault());
        assert!(a.next_event().is_none());
        a.detach();
        assert!(!a.take_unlock() && !b.take_unlock());
    }

    #[test]
    fn a_revoked_pairing_is_gone_and_waits_to_be_saved() {
        let mut link = Link::new(Hub::new());
        let v = vault();
        v.set_database_custom_data("KPXC_BROWSER_laptop", Some("k"), NOW)
            .unwrap();
        link.attach(&v);
        assert_eq!(v.browser_associations().unwrap(), ["laptop"]);
        assert_eq!(revoke(&v, "laptop"), "Revoked.");
        assert!(v.browser_associations().unwrap().is_empty());
        assert!(link.is_dirty(Some(&v)) && link.needs_flush(&v));
    }

    #[test]
    fn dirty_is_read_from_the_live_revision_and_a_snapshot_covers_what_it_held() {
        let hub = Hub::new();
        let mut link = Link::new(hub.clone());
        let v = vault();
        link.attach(&v);
        assert!(!link.is_dirty(Some(&v)));
        v.set_database_custom_data("KPXC_BROWSER_x", Some("k"), NOW)
            .unwrap();
        assert!(
            link.is_dirty(Some(&v)) && link.needs_flush(&v),
            "a browser edit moved the revision"
        );
        let snapshot = link.snapshot(&v).unwrap();
        assert!(
            !link.gate().unwrap().is_open(),
            "no request can land behind the snapshot"
        );
        assert!(!link.is_dirty(Some(&v)), "the snapshot holds the edit");
        assert!(snapshot.revision().is_ok());
        // The write failed and the vault stays: dirty again, requests admitted again.
        link.resume();
        assert!(link.is_dirty(Some(&v)) && link.gate().unwrap().is_open());
        // A flush that cannot start is not retried for the same revision, but a new edit is.
        link.flush_refused(&v);
        assert!(!link.needs_flush(&v));
        v.set_database_custom_data("KPXC_BROWSER_y", Some("k"), NOW)
            .unwrap();
        assert!(link.needs_flush(&v));
        // The vault is replaced by the saved one: clean again, the old gate is shut for good.
        let old = link.gate().unwrap();
        let saved = vault();
        link.attach(&saved);
        assert!(old.is_retired() && !link.is_dirty(Some(&saved)));
        assert!(!link.is_dirty(None), "a locked window holds nothing");
    }

    #[test]
    fn a_snapshot_waits_for_requests_inside_and_gives_up_when_one_stays() {
        let hub = Hub::new();
        let mut link = Link::new(hub);
        let v = vault();
        link.attach(&v);
        let gate = link.gate().unwrap();
        std::thread::scope(|scope| {
            let inside = gate.enter().unwrap();
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                drop(inside);
            });
            assert!(link.snapshot(&v).is_ok(), "it waited for the request to leave");
        });
        link.resume();
        let stuck = gate.enter().unwrap();
        let start = Instant::now();
        assert!(
            matches!(link.snapshot(&v), Err(Snap::Busy)),
            "a request that stays makes the snapshot busy"
        );
        assert!(
            start.elapsed() >= QUIET && !gate.is_open() && gate.enter().is_none(),
            "and the gate stays paused: nothing new enters while the caller retries"
        );
        assert!(link.patient(), "patience is not used up yet");
        drop(stuck);
        assert!(link.snapshot(&v).is_ok(), "the retry finds it quiet");
        assert!(!gate.is_open(), "paused for the write");
        link.resume();
        assert!(gate.is_open());
    }

    #[test]
    fn a_save_of_browser_changes_waits_until_the_browser_is_quiet() {
        let mut link = Link::new(Hub::new());
        assert!(link.settled(), "no browser, nothing to wait for");
        link.attach(&vault());
        let gate = link.gate().unwrap();
        // A question is open: no save starts and the request is not refused.
        let inside = gate.enter().unwrap();
        assert!(link.is_busy() && !link.settled() && gate.is_open());
        drop(inside);
        // It was answered: the browser's next request follows at once and must get in.
        assert!(!link.settled());
        drop(gate.enter().expect("the next request of the same action"));
        let start = Instant::now();
        while !link.settled() {
            assert!(start.elapsed() < SETTLE_LIMIT + Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(start.elapsed() >= SETTLE / 2);
        assert!(!gate.is_open(), "paused for the snapshot in the same step");
        link.resume();
        assert!(gate.is_open());
    }

    #[test]
    fn a_replaced_vault_keeps_the_old_gate_shut_until_the_new_one_attaches() {
        let hub = Hub::new();
        let mut link = Link::new(hub.clone());
        let v = vault();
        link.attach(&v);
        let old = link.gate().unwrap();
        v.set_database_custom_data("KPXC_BROWSER_x", Some("k"), NOW)
            .unwrap();
        let _snapshot = link.snapshot(&v).unwrap();
        // The write ended and the saved vault will replace the visible one: a browser request
        // arriving now must not enter the old vault, whose edits would be discarded.
        link.write_ended(true);
        assert!(old.enter().is_none(), "the old gate is still shut");
        assert!(answers(&hub).is_none(), "and no new connection is bound to it");
        let saved = vault();
        link.attach(&saved);
        assert!(old.is_retired());
        assert!(link.gate().unwrap().enter().is_some(), "the new gate is open");
        // A write that ended with the vault kept admits requests again.
        let _snapshot = link.snapshot(&saved).unwrap();
        link.write_ended(false);
        assert!(link.gate().unwrap().is_open());
    }

    #[test]
    fn a_lock_waits_for_requests_inside_and_gives_up_without_opening_the_gate() {
        let hub = Hub::new();
        let link = {
            let mut l = Link::new(hub);
            l.attach(&vault());
            l
        };
        let gate = link.gate().unwrap();
        let inside = gate.enter().unwrap();
        assert!(!link.quiesce(Duration::from_millis(40)));
        assert!(!gate.is_open(), "the gate stays paused");
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(60));
                drop(inside);
            });
            assert!(link.quiesce(Duration::from_secs(5)));
        });
    }

    #[test]
    fn events_go_to_their_window_and_stale_questions_are_refused() {
        let hub = Hub::new();
        let (mut a, mut b) = (Link::new(hub.clone()), Link::new(hub.clone()));
        let (va, vb) = (vault(), vault());
        a.attach(&va);
        b.attach(&vb);
        let (tx, rx) = mpsc::channel();
        hub.state.lock().unwrap().rx = Some(rx);
        let ga = a.gate().unwrap();
        let gb = b.gate().unwrap();
        let (rtx_a, rrx_a) = mpsc::channel();
        let (rtx_b, rrx_b) = mpsc::channel();
        let consent =
            |gate: &Arc<Gate>, vault: &Arc<Vault>, reply: Sender<BrowserConsent>| BrowserEvent::Consent {
                database: vault.clone(),
                gate: gate.clone(),
                asked_by: "t".into(),
                kind: BrowserConsentKind::Fill,
                site: "https://example.com".into(),
                association: "x".into(),
                reply,
            };
        tx.send(consent(&ga, &va, rtx_a)).unwrap();
        tx.send(consent(&gb, &vb, rtx_b)).unwrap();
        tx.send(BrowserEvent::SaveNeeded {
            database: va.clone(),
            gate: ga.clone(),
        })
        .unwrap();
        assert!(
            matches!(b.next_event(), Some(BrowserEvent::Consent { .. })),
            "B gets only its own"
        );
        assert!(b.next_event().is_none());
        // A saves: its gate is paused, so its waiting question is refused (dropped) and the
        // save notice stays for it.
        a.stop_requests();
        assert!(matches!(a.next_event(), Some(BrowserEvent::SaveNeeded { .. })));
        assert!(rrx_a.recv().is_err(), "the reply sender was dropped: a refusal");
        assert!(rrx_b.try_recv().is_err());
        // Nothing is delivered for a vault that was replaced.
        tx.send(BrowserEvent::SaveNeeded {
            database: va.clone(),
            gate: ga.clone(),
        })
        .unwrap();
        a.attach(&vault());
        assert!(a.next_event().is_none());
    }

    fn test_config(
        name: String,
        proxy: std::path::PathBuf,
    ) -> impl FnOnce(VaultProvider, Sender<BrowserEvent>) -> io::Result<ServerConfig> {
        move |vault, events| {
            Ok(ServerConfig {
                pipe_name: name,
                proxy_path: proxy,
                vault,
                events,
                prompt_timeout: Duration::from_secs(10),
            })
        }
    }

    #[test]
    fn a_browser_that_came_while_all_was_locked_is_answered_after_the_unlock() {
        let hub = Hub::new();
        let me = std::env::current_exe().unwrap();
        let name = test_pipe("locked");
        hub.start_with(test_config(name.clone(), me)).unwrap();
        let mut link = Link::new(hub.clone());
        let mut c = fake::Client::connect(&name).unwrap();
        c.key_exchange();
        // A page that was loaded says so, a click asks for the window as well.
        let locked = c.call("get-databasehash", serde_json::json!({})).unwrap().0;
        assert_eq!(locked["errorCode"], 1);
        assert!(!link.take_unlock());
        assert_eq!(c.click().unwrap()["errorCode"], 1);
        assert!(link.take_unlock());
        // The same connection has the database once it is open.
        link.attach(&vault());
        let (_, open) = c.call("get-databasehash", serde_json::json!({})).unwrap();
        assert!(open.unwrap()["hash"].as_str().is_some_and(|h| h.len() == 64));
        assert!(!link.take_unlock());
        // Locked again: the connection stays, and is as at the start.
        link.detach();
        assert_eq!(c.click().unwrap()["errorCode"], 1);
        assert!(link.take_unlock());
        hub.stop();
    }

    #[test]
    fn the_store_edition_never_starts_a_pipe_and_resets_the_setting() {
        use crate::edition::{BROWSER_UNAVAILABLE, with_edition};
        with_edition(true, || {
            let hub = Hub::new();
            let me = std::env::current_exe().unwrap();
            assert_eq!(follow_setting(&hub, true), Err(BROWSER_UNAVAILABLE.into()));
            let name = test_pipe("store");
            assert_eq!(
                hub.start_with(test_config(name.clone(), me)),
                Err(BROWSER_UNAVAILABLE.into())
            );
            assert!(!hub.running());
            assert!(fake::Client::connect(&name).is_err(), "no pipe exists");
            assert!(follow_setting(&hub, false).is_ok(), "turning it off is fine");
            // A stored `true` is reset at launch, without a message.
            let before = crate::settings::current();
            crate::settings::update(|s| s.browser_support = true).unwrap();
            assert_eq!(start_at_launch(true), None);
            assert!(!crate::settings::current().browser_support);
            crate::settings::update(|s| *s = before).unwrap();
        });
    }

    #[test]
    fn the_settings_switch_is_greyed_out_with_the_reason_in_the_store_edition() {
        use crate::settings::browser_item;
        assert!(matches!(
            browser_item(true, true),
            form::Item::Unavailable(t) if t == "Browser support: not available in the Microsoft Store \
                version; the portable download from GitHub has it."
        ));
        assert!(matches!(
            browser_item(false, true),
            form::Item::Check { initial: true, .. }
        ));
        // Only an installed copy can look for updates by itself.
        use crate::{settings::update_item, update::Way};
        assert!(matches!(
            update_item(Way::Own, true),
            form::Item::Check { initial: true, .. }
        ));
        for way in [Way::ByHand, Way::Store] {
            assert!(matches!(update_item(way, true), form::Item::Unavailable(_)));
        }
    }

    #[test]
    fn the_setting_starts_and_stops_one_server_and_failures_say_why() {
        let hub = Hub::new();
        let me = std::env::current_exe().unwrap();
        // The real configuration: the proxy is not next to the test program.
        assert_eq!(follow_setting(&hub, true), Err(MSG_PROXY_MISSING.into()));
        assert!(!hub.running());
        let name = test_pipe("setting");
        assert!(hub.start_with(test_config(name.clone(), me.clone())).is_ok());
        assert!(hub.running());
        assert!(
            hub.start_with(test_config(name.clone(), me.clone())).is_ok(),
            "one server, not two"
        );
        // Another instance owning the name: a clear message, and the second hub stays off.
        let other = Hub::new();
        assert_eq!(
            other.start_with(test_config(name.clone(), me.clone())),
            Err(MSG_IN_USE.into())
        );
        assert!(!other.running());
        // A client is connected, then the setting goes off: it is disconnected.
        let mut link = Link::new(hub.clone());
        link.attach(&vault());
        let mut client = fake::Client::connect(&name).unwrap();
        assert!(client.raw(b"not json").is_some());
        assert!(follow_setting(&hub, false).is_ok());
        assert!(!hub.running());
        assert!(client.raw(b"{}").is_none(), "stopping disconnects the browser");
        assert!(fake::Client::connect(&name).is_err(), "and nobody listens");
        // It can be turned on again.
        assert!(hub.start_with(test_config(name, me)).is_ok() && hub.running());
        hub.stop();
    }

    #[test]
    fn failed_launch_explains_the_reset_without_exposing_error_details() {
        use crate::settings;
        settings::init(None);
        settings::update(|s| s.browser_support = true).unwrap();
        assert_eq!(start_at_launch(true).as_deref(), Some(MSG_PROXY_MISSING));
        assert!(!settings::current().browser_support);
        let reason = explain(&io::Error::other("private detail"));
        assert!(!reason.contains("private detail"));
        assert!(explain(&io::Error::from_raw_os_error(1234)).contains("1234"));
    }

    #[test]
    fn registration_preserves_opt_in_across_restart_and_only_traffic_counts_as_contact() {
        use crate::settings;
        let root = format!(r"Software\KpzTest\setup-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("kpz-setup-{}", std::process::id()));
        let path = dir.join("settings.json");
        let proxy = std::env::current_exe().unwrap();
        let name = test_pipe("setup");
        let hub = Hub::new();
        settings::init(Some(path.clone()));
        let state = || hub.support(settings::current().browser_support);
        let register =
            |target| apply(&root, target, Action::Register, &proxy, &dir, &|| false, state()).unwrap();
        for target in Connection::all() {
            let text = register(target);
            assert!(text.starts_with(&format!("Connection registered for {}.", connection_name(target))));
            assert!(text.contains("Browser support is off"));
            assert!(text.contains("passkeys"));
            match target {
                KeePassXC(browser) => {
                    assert!(text.contains("Install KeePassXC-Browser"));
                    assert!(text.contains(Store::for_browser(browser).name()));
                    assert!(text.contains("Connect"));
                }
                VaultBadgerFirefox => {
                    assert!(text.contains("Firefox Add-ons") && text.contains("Pair database"));
                    assert!(!text.contains("KeePassXC") && !text.contains("Chrome Web Store"));
                }
                _ => {
                    assert!(text.contains(Store::VaultBadger.name()) && text.contains("Pair database"));
                    assert!(!text.contains("KeePassXC"));
                }
            }
            assert!(!settings::current().browser_support && !hub.running());
        }
        settings::update(|s| s.browser_support = true).unwrap();
        assert_eq!(state(), Support::Stopped);
        hub.start_with(test_config(name.clone(), proxy.clone())).unwrap();
        assert!(register(KeePassXC(Browser::Brave)).contains("on and listening"));
        assert!(register(VaultBadgerBrave).contains("on and listening"));
        assert!(settings::current().browser_support);
        hub.stop();
        settings::init(Some(path));
        assert!(settings::current().browser_support);
        let restarted = Hub::new();
        restarted
            .start_with(test_config(name.clone(), proxy.clone()))
            .unwrap();
        let mut client = fake::Client::connect(&name).unwrap();
        assert_eq!(restarted.support(true), Support::Listening { answered: false });
        client.key_exchange();
        let since = Instant::now();
        while restarted.support(true) != (Support::Listening { answered: true }) {
            assert!(since.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        restarted.stop();
        settings::init(None);
        unregister_all(&root, &proxy, &dir);
        registry::delete_tree(&root);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn register_and_remove_work_under_a_test_root_and_never_take_another_programs_entry_unasked() {
        let root = format!(r"Software\KpzTest\ui-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("kpz-ui-manifest-{}", std::process::id()));
        let proxy = std::env::current_exe().unwrap();
        let yes = || true;
        let no = || false;
        let change = |b, action, confirm: &dyn Fn() -> bool| {
            apply(&root, b, action, &proxy, &dir, confirm, Support::Off)
        };
        for b in Connection::all() {
            assert_eq!(
                change(b, Action::Remove, &no),
                Ok("Connection not registered.".into())
            );
            assert!(
                change(b, Action::Register, &no)
                    .unwrap()
                    .starts_with("Connection registered")
            );
            assert_eq!(
                registry::registration(&root, b, &dir).unwrap(),
                Registration::Ours
            );
            assert_eq!(
                status_text(&registry::registration(&root, b, &dir)),
                "Connection registered"
            );
            assert_eq!(change(b, Action::Remove, &no), Ok("Connection removed.".into()));
            assert_eq!(
                registry::registration(&root, b, &dir).unwrap(),
                Registration::None
            );
        }
        // A moved copy: its registration is ours but names the old helper.
        assert!(change(KeePassXC(Browser::Edge), Action::Register, &no).is_ok());
        assert!(registry::is_current(KeePassXC(Browser::Edge), &proxy, &dir));
        assert!(!registry::is_current(
            KeePassXC(Browser::Edge),
            &dir.join("moved.exe"),
            &dir
        ));
        // The uninstaller of a copy elsewhere leaves it, the one of this copy takes all of its own.
        assert!(change(KeePassXC(Browser::Chrome), Action::Register, &no).is_ok());
        assert!(change(KeePassXC(Browser::Firefox), Action::Register, &no).is_ok());
        assert!(change(VaultBadgerChrome, Action::Register, &no).is_ok());
        assert!(change(VaultBadgerBrave, Action::Register, &no).is_ok());
        assert!(change(VaultBadgerFirefox, Action::Register, &no).is_ok());
        unregister_all(&root, &dir.join("moved.exe"), &dir);
        assert!(registry::is_current(VaultBadgerBrave, &proxy, &dir));
        assert!(registry::is_current(VaultBadgerFirefox, &proxy, &dir));
        assert!(registry::is_current(KeePassXC(Browser::Firefox), &proxy, &dir));
        unregister_all(&root, &proxy, &dir);
        for b in Connection::all() {
            assert_eq!(
                registry::registration(&root, b, &dir).unwrap(),
                Registration::None
            );
        }
        assert!(!dir.join(KeePassXC(Browser::Edge).manifest_file_name()).exists());
        assert!(!VaultBadgerBrave.manifest_path(&dir).exists());
        assert!(!VaultBadgerFirefox.manifest_path(&dir).exists());
        // Another program's registration (KeePassXC): kept unless the user says replace.
        let theirs = r"C:\Other\other.json";
        registry::set_default(&Browser::Chromium.registry_key(&root), theirs).unwrap();
        change(VaultBadgerBrave, Action::Register, &|| panic!("independent host")).unwrap();
        assert!(registry::is_current(VaultBadgerBrave, &proxy, &dir));
        assert!(
            status_text(&registry::registration(&root, KeePassXC(Browser::Brave), &dir))
                .contains("another program")
        );
        let kept = change(KeePassXC(Browser::Brave), Action::Register, &no).unwrap();
        assert!(kept.starts_with("Nothing was changed"));
        assert_eq!(
            registry::registration(&root, KeePassXC(Browser::Brave), &dir).unwrap(),
            Registration::Other(theirs.into())
        );
        assert!(
            change(KeePassXC(Browser::Brave), Action::Remove, &yes)
                .unwrap()
                .contains("another program")
        );
        assert_eq!(
            registry::registration(&root, KeePassXC(Browser::Brave), &dir).unwrap(),
            Registration::Other(theirs.into()),
            "Remove only removes ours"
        );
        assert!(
            change(KeePassXC(Browser::Brave), Action::Register, &yes)
                .unwrap()
                .starts_with("Connection registered")
        );
        assert_eq!(
            registry::registration(&root, KeePassXC(Browser::Brave), &dir).unwrap(),
            Registration::Ours
        );
        change(KeePassXC(Browser::Brave), Action::Remove, &no).unwrap();
        assert!(registry::is_current(VaultBadgerBrave, &proxy, &dir));
        change(VaultBadgerBrave, Action::Remove, &no).unwrap();
        // Another program using the VaultBadger host also requires explicit consent.
        registry::set_default(&VaultBadgerBrave.registry_key(&root), theirs).unwrap();
        let kept = change(VaultBadgerBrave, Action::Register, &no).unwrap();
        assert!(kept.starts_with("Nothing was changed"));
        change(VaultBadgerBrave, Action::Remove, &yes).unwrap();
        assert_eq!(
            registry::registration(&root, VaultBadgerBrave, &dir).unwrap(),
            Registration::Other(theirs.into())
        );
        // No proxy next to the program: no registration that would point nowhere.
        let missing = dir.join("nothing.exe");
        assert_eq!(
            apply(
                &root,
                KeePassXC(Browser::Brave),
                Action::Register,
                &missing,
                &dir,
                &yes,
                Support::Off
            ),
            Err(MSG_PROXY_MISSING)
        );
        assert_eq!(
            registry::registration(&root, KeePassXC(Browser::Brave), &dir).unwrap(),
            Registration::None
        );
        registry::delete_tree(&root);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vaultbadger_page_offers_brave_chrome_and_firefox_before_optional_compatibility() {
        let found = Setup::VaultBadger
            .connections()
            .map(|target| (target, Ok(Registration::None)))
            .collect::<Vec<_>>();
        let (items, presses) = page(Setup::VaultBadger, &found, &[], Support::Off, true, None, false);
        assert_eq!(items.len(), presses.len());
        assert!(
            matches!(items.first(), Some(form::Item::Note(text)) if text.contains("Browser support is off"))
        );
        assert!(items.iter().any(|i| {
            matches!(i, form::Item::Note(text) if text.contains("Pair database") && text.contains("reload the page"))
        }));
        assert!(items.iter().any(|i| {
            matches!(i, form::Item::Row { title, detail, button: Some(("Open guide", _)), .. }
                if title == "Firefox setup" && detail.contains("Firefox Add-ons"))
        }));
        let id = Store::VaultBadger
            .url()
            .strip_prefix("https://chromewebstore.google.com/detail/")
            .unwrap();
        assert_eq!(manifest::VAULTBADGER_ORIGIN, format!("chrome-extension://{id}/"));
        assert_ne!(Store::VaultBadger.url(), Store::Chrome.url());
        assert_ne!(Store::VaultBadgerFirefoxSetup.url(), Store::Firefox.url());
        assert_eq!(
            presses.into_iter().flatten().collect::<Vec<_>>(),
            [
                Press::Browser(VaultBadgerBrave, Action::Register),
                Press::Browser(VaultBadgerChrome, Action::Register),
                Press::Browser(VaultBadgerFirefox, Action::Register),
                Press::OpenStore(Store::VaultBadger),
                Press::OpenStore(Store::VaultBadgerFirefoxSetup),
                Press::Show(Setup::KeePassXC),
            ]
        );
        assert_eq!(
            Setup::KeePassXC.connections().collect::<Vec<_>>(),
            Browser::WINDOWS.map(KeePassXC)
        );
    }

    #[test]
    fn the_page_offers_what_each_state_allows_and_warns_only_when_it_applies() {
        let found = [
            (KeePassXC(Browser::Edge), Ok(Registration::Ours)),
            (KeePassXC(Browser::Brave), Ok(Registration::None)),
            (KeePassXC(Browser::Firefox), Ok(Registration::Other("x".into()))),
        ];
        let rows = |items: &[form::Item]| {
            items
                .iter()
                .filter_map(|i| match i {
                    form::Item::Row { button, enabled, .. } => Some((button.as_ref().map(|b| b.0), *enabled)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let notes = |items: &[form::Item]| items.iter().filter(|i| matches!(i, form::Item::Note(_))).count();
        let paired = vec!["Laptop".to_owned()];
        let (items, presses) = page(
            Setup::KeePassXC,
            &found,
            &[],
            Support::Off,
            true,
            Some(&paired),
            false,
        );
        assert_eq!(items.len(), presses.len());
        assert_eq!(
            rows(&items),
            [
                (Some("Remove"), true),
                (Some("Register"), true),
                (Some("Register"), true),
                (Some("Open store"), true),
                (Some("Open store"), true),
                (Some("Open store"), true),
                (Some("Back"), true),
                (Some("Revoke"), true)
            ]
        );
        assert_eq!(notes(&items), 2);
        assert!(
            matches!(items.first(), Some(form::Item::Note(text)) if text.contains("Browser support is off"))
        );
        assert_eq!(
            presses.iter().flatten().cloned().collect::<Vec<_>>(),
            [
                Press::Browser(KeePassXC(Browser::Edge), Action::Remove),
                Press::Browser(KeePassXC(Browser::Brave), Action::Register),
                Press::Browser(KeePassXC(Browser::Firefox), Action::Register),
                Press::OpenStore(Store::Chrome),
                Press::OpenStore(Store::Edge),
                Press::OpenStore(Store::Firefox),
                Press::Show(Setup::VaultBadger),
                Press::Revoke("Laptop".into()),
            ]
        );
        // Without the helper nothing installs, removing still works, and the page says why.
        let (items, _) = page(
            Setup::KeePassXC,
            &found,
            &[],
            Support::Off,
            false,
            Some(&paired),
            true,
        );
        assert_eq!(
            rows(&items),
            [
                (Some("Remove"), true),
                (Some("Register"), false),
                (Some("Register"), false),
                (Some("Open store"), true),
                (Some("Open store"), true),
                (Some("Open store"), true),
                (Some("Back"), true),
                (Some("Revoke"), false),
                (None, false)
            ]
        );
        assert_eq!(notes(&items), 3);
        // A registration that names an old helper can be written again.
        let (items, presses) = page(
            Setup::KeePassXC,
            &found,
            &[KeePassXC(Browser::Edge)],
            Support::Off,
            true,
            None,
            false,
        );
        assert_eq!(rows(&items).first(), Some(&(Some("Repair"), true)));
        assert_eq!(
            presses.into_iter().flatten().next(),
            Some(Press::Browser(KeePassXC(Browser::Edge), Action::Register))
        );
        // No database, no card of pairings.
        let (items, _) = page(Setup::KeePassXC, &found, &[], Support::Off, true, None, false);
        assert_eq!(rows(&items).len(), 7);
    }

    #[test]
    fn question_texts_name_who_asks_what_and_where() {
        let pairing = describe(&Ask::Pairing {
            asked_by: "chrome".into(),
            fingerprint: "ab cd ef".into(),
        });
        assert!(pairing.1.contains("Asked by: chrome") && pairing.1.contains("ab cd ef"));
        let consent = describe(&Ask::Consent {
            asked_by: "firefox".into(),
            kind: BrowserConsentKind::Save,
            site: "https://example.com".into(),
            association: "laptop".into(),
        });
        assert!(consent.1.contains("save a login for https://example.com"));
        assert!(consent.1.contains("Asked by: firefox") && consent.1.contains("Connection: laptop"));
        assert_eq!(default_pairing_name("chrome"), "chrome");
        assert_eq!(
            default_pairing_name(super::super::browser::UNKNOWN_PROCESS),
            "Browser"
        );
        assert_eq!(default_pairing_name("  \u{7}"), "Browser");
        assert_eq!(default_pairing_name("Unverified program\nchrome.exe"), "Browser");
    }

    fn ask() -> Ask {
        Ask::Consent {
            asked_by: "tester".into(),
            kind: BrowserConsentKind::Fill,
            site: "https://example.com".into(),
            association: "laptop".into(),
        }
    }

    fn pairing() -> Ask {
        Ask::Pairing {
            asked_by: "tester".into(),
            fingerprint: "ab cd".into(),
        }
    }

    /// Find the dialog by title from another thread, then drive it.
    fn drive(
        title: &'static str,
        act: impl FnOnce(HWND) -> bool + Send + 'static,
    ) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || crate::dialog::wait_open(title).is_some_and(act))
    }

    #[test]
    fn a_passkey_requires_a_specific_account_and_fresh_verification() {
        use crate::control::Control;
        use kpz_ffi::{BrowserPasskeyRequest, BrowserVerification};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
        let _one = lock(&DIALOGS);
        let db = vault();
        let mut request = BrowserPasskeyRequest {
            create_for: None,
            suggested_index: None,
            origin: "https://login.example.org:8443".into(),
            rp_id: "example.org".into(),
            association: "Work".into(),
            accounts: vec!["First".into(), "Second".into()],
            verification: BrowserVerification::Required,
            timeout_ms: 10_000,
        };
        let ask = |request: &BrowserPasskeyRequest| {
            let start = Instant::now();
            passkey::choose(null_mut(), "Test browser", request, &db, None, &|| {
                start.elapsed() >= Duration::from_secs(10)
            })
        };
        // SAFETY: only controls belonging to the test dialog in this process.
        let driver = drive(passkey::TITLE, |d| unsafe {
            let account = Control(GetDlgItem(d, i32::from(passkey::ACCOUNT)));
            let edit = Control(GetDlgItem(d, i32::from(passkey::PASSWORD)));
            let sign = GetDlgItem(d, i32::from(ALLOW));
            let ready = SendMessageW(d, DM_GETDEFID, 0, 0) as u32 & 0xffff == IDCANCEL as u32
                && GetDlgItem(d, i32::from(UNTIL_LOCKED)).is_null()
                && GetWindowLongPtrW(edit.0, GWL_STYLE) & ES_PASSWORD as isize != 0
                && account.choice().is_none()
                && Control(GetWindow(d, GW_CHILD)).input().is_some_and(|s| {
                    s.contains("https://login.example.org:8443")
                        && s.contains("Passkey for: example.org")
                        && s.contains("Test browser")
                        && s.contains("Work")
                });
            SendMessageW(d, WM_COMMAND, ALLOW as usize, 0);
            account.pick(1);
            SendMessageW(d, WM_COMMAND, ALLOW as usize, 0);
            edit.set("wrong");
            SendMessageW(d, WM_COMMAND, ALLOW as usize, 0);
            let cleared = edit.input().is_some_and(|s| s.is_empty());
            let start = Instant::now();
            while IsWindowEnabled(sign) == 0 && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(20));
            }
            edit.set("demopass");
            PostMessageW(d, WM_COMMAND, ALLOW as usize, 0);
            ready && cleared
        });
        assert_eq!(
            ask(&request),
            Some(BrowserPasskeyChoice {
                index: 1,
                verified: true
            })
        );
        assert!(driver.join().unwrap());
        request.accounts.truncate(1);
        for verification in [BrowserVerification::Preferred, BrowserVerification::Discouraged] {
            request.verification = verification;
            let driver = drive(passkey::TITLE, move |d| unsafe {
                let edit = GetDlgItem(d, i32::from(passkey::PASSWORD));
                PostMessageW(d, WM_COMMAND, ALLOW as usize, 0);
                edit.is_null() == (verification == BrowserVerification::Discouraged)
            });
            assert_eq!(
                ask(&request),
                Some(BrowserPasskeyChoice {
                    index: 0,
                    verified: false
                })
            );
            assert!(driver.join().unwrap());
        }
        let driver = drive(passkey::TITLE, |d| unsafe {
            SendMessageW(d, WM_COMMAND, UNTIL_LOCKED as usize, 0);
            PostMessageW(d, WM_COMMAND, IDCANCEL as usize, 0) != 0
        });
        assert_eq!(ask(&request), None);
        assert!(driver.join().unwrap());
    }

    #[test]
    fn the_question_dialog_defaults_to_deny_and_only_a_click_allows() {
        let _one = lock(&DIALOGS);
        // Enter on the default button, Escape and the close box all deny; Enter in a box does nothing.
        let driver = drive("Browser request", |d| unsafe {
            let default = SendMessageW(d, DM_GETDEFID, 0, 0) as u32 & 0xffff;
            let ok_ignored = {
                SendMessageW(d, WM_COMMAND, IDOK as usize, 0);
                IsWindow(d) != 0
            };
            PostMessageW(d, WM_COMMAND, IDCANCEL as usize, 0);
            default == IDCANCEL as u32 && ok_ignored
        });
        assert_eq!(present(null_mut(), &ask(), &|| false), Answer::Deny);
        assert!(
            driver.join().unwrap(),
            "Deny is the default button and Enter alone never allows"
        );
        let driver = drive("Browser request", |d| unsafe {
            PostMessageW(d, WM_COMMAND, ALLOW as usize, 0);
            true
        });
        assert_eq!(present(null_mut(), &ask(), &|| false), Answer::Allow);
        assert!(driver.join().unwrap());
        let driver = drive("Browser request", |d| unsafe {
            PostMessageW(d, WM_COMMAND, UNTIL_LOCKED as usize, 0);
            true
        });
        assert_eq!(present(null_mut(), &ask(), &|| false), Answer::AllowUntilLocked);
        assert!(driver.join().unwrap());
        // A change is confirmed every time: no lasting answer is offered.
        let save = Ask::Consent {
            asked_by: "tester".into(),
            kind: BrowserConsentKind::Save,
            site: "https://example.com".into(),
            association: "laptop".into(),
        };
        let driver = drive("Browser request", |d| unsafe {
            let offered = !GetDlgItem(d, i32::from(UNTIL_LOCKED)).is_null();
            PostMessageW(d, WM_COMMAND, IDCANCEL as usize, 0);
            !offered
        });
        assert_eq!(present(null_mut(), &save, &|| false), Answer::Deny);
        assert!(driver.join().unwrap());
        let driver = drive("Browser request", |d| unsafe {
            PostMessageW(d, WM_CLOSE, 0, 0);
            true
        });
        assert_eq!(
            present(null_mut(), &ask(), &|| false),
            Answer::Deny,
            "the close box denies"
        );
        assert!(driver.join().unwrap());
        // A lock or close waiting (the abort check) denies an open question by itself.
        let waiting = Cell::new(false);
        let flag = std::sync::atomic::AtomicBool::new(false);
        let driver = drive("Browser request", |_| true);
        let start = Instant::now();
        let answer = present(null_mut(), &ask(), &|| {
            if start.elapsed() > Duration::from_millis(800) {
                flag.store(true, Ordering::SeqCst);
            }
            waiting.set(true);
            flag.load(Ordering::SeqCst)
        });
        assert_eq!(answer, Answer::Deny);
        assert!(driver.join().unwrap() && waiting.get());
    }

    #[test]
    fn a_pairing_names_the_connection_and_a_blank_name_is_left_to_the_server() {
        let _one = lock(&DIALOGS);
        let driver = drive("Connect a browser", |d| unsafe {
            let edit = GetDlgItem(d, i32::from(NAME));
            let mut text = vec![0u16; 64];
            let n = GetWindowTextW(edit, text.as_mut_ptr(), 64);
            let prefilled = String::from_utf16_lossy(&text[..n as usize]) == "tester";
            SendMessageW(edit, WM_SETTEXT, 0, wide("  My laptop ").as_ptr() as isize);
            PostMessageW(d, WM_COMMAND, ALLOW as usize, 0);
            prefilled
        });
        assert_eq!(
            present(null_mut(), &pairing(), &|| false),
            Answer::Pair("My laptop".into())
        );
        assert!(driver.join().unwrap(), "the name starts as the asking program");
        let driver = drive("Connect a browser", |d| unsafe {
            PostMessageW(d, WM_COMMAND, IDCANCEL as usize, 0);
            true
        });
        assert_eq!(present(null_mut(), &pairing(), &|| false), Answer::Deny);
        assert!(driver.join().unwrap());
    }
}
