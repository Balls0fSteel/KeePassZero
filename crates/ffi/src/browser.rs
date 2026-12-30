//! Browser support over the FFI (M8, D16): a [`BrowserConnection`] per browser connection
//! turns raw native-messaging JSON (bytes in, bytes out) into answers from the open
//! [`Vault`], using `kpz-browser`'s protocol state machine.
//!
//! - **The app decides.** [`BrowserHost`] is the callback interface the Mac app implements:
//!   it asks the user to approve a pairing, asks for consent per request (fill, save, code)
//!   (a user can answer for one site until the lock, D44) and is told when the database changed and needs saving, and when the browser asks to lock it. Nothing is allowed by default:
//!   a callback that fails or throws counts as "no".
//! - **Bytes only.** The app reads frames from its socket (`kpz-browser`'s framing is the
//!   same on the socket as on the browser's stdio), hands each body to
//!   [`BrowserConnection::handle`], and writes the reply back as one frame. A locked
//!   vault answers with the protocol's "database not opened" error, and so does a connection
//!   made without one; [`BrowserConnection::attach`] gives it the database once one is open.
//! - **Changes.** Saving a login is one undoable step like any edit. A new association is
//!   written to the database's custom data (`KPXC_BROWSER_<name>`, other items untouched);
//!   it is not undoable and clears undo and redo so that an older undo cannot take a pairing
//!   away. Both call [`BrowserHost::save_needed`]; the app saves the way it saves edits.
//! - Registration waits for a verified write via [`BrowserHost::save_passkey`]. No
//!   other request can use the same approval. An expired request gets no credential.
//! - Errors carry no values. A passkey question names the site and account choices
//!   to the local UI only. It never gives a private key to the UI or the browser.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use kpz_browser::passkey::{Ceremony, Created, Creation, Request as AssertionRequest, Verification};
use kpz_browser::{
    AppError, BrowserApp, Consent, ConsentKind, ConsentRequest, Login, PairingDecision, SaveLogin, Session,
    association_custom_data_key, decode_association_value, encode_association_value,
};
use kpz_core::generator::{self, CharsetProfile, Profile};
use kpz_core::otp::has_otp;
use kpz_core::passkey::{Assertion, PasskeyInfo};
use kpz_core::{EntryChange, FieldValue, MatchLevel, MatchOptions, Timestamp, Uuid};
use kpz_kdbx::secret::{SecretString, Text};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::command::CommandKind;
use crate::error::VaultError;
use crate::vault::Vault;

mod registration;
pub use registration::BrowserPasskeySave;
pub(crate) use registration::PendingRegistration;

/// Group that holds logins the browser saves when the extension names no group.
const DEFAULT_GROUP: &str = "Browser Passwords";

/// What a browser asks for; the user is asked once per request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BrowserConsentKind {
    /// Hand the logins for a site to the page's extension.
    Fill,
    /// Create or change an entry for a site.
    Save,
    /// Give the one-time code of an entry of the page's site.
    Totp,
}

/// What the website requested for this operation. Approval alone proves presence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BrowserVerification {
    Required,
    Preferred,
    Discouraged,
}

/// One local account picker. No credential identifiers, handles or key material.
#[derive(Clone, uniffi::Record)]
pub struct BrowserPasskeyRequest {
    /// Registration only. The site names the account, the user picks a destination.
    pub create_for: Option<String>,
    pub origin: String,
    pub rp_id: String,
    pub association: String,
    /// Local sign-in accounts or save destinations. On registration, index
    /// zero is always a new entry and the rest are eligible password entries.
    pub accounts: Vec<String>,
    /// Registration only. Preselect a unique matching login or the new entry.
    pub suggested_index: Option<u32>,
    pub verification: BrowserVerification,
    pub timeout_ms: u32,
}

/// A choice in this question only. `verified` requires fresh user verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct BrowserPasskeyChoice {
    pub index: u32,
    pub verified: bool,
}

/// The user's answer to one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BrowserConsent {
    Deny,
    /// This request only.
    Once,
    /// This request and the same kind from the same browser and site, for the entries that
    /// match now, until the database locks. A new entry for the site asks again. For `Save` this
    /// means `Once`: a change is always confirmed.
    UntilLocked,
}

/// Answers "until locked" (D44). In memory only, inside the open database; a desktop save or
/// merge hands them on to the vault that takes its place.
#[derive(Clone, Default)]
pub(crate) struct Grants(Vec<Grant>);

#[derive(Clone)]
struct Grant {
    kind: BrowserConsentKind,
    site: String,
    association: String,
    entries: Vec<Uuid>,
}

impl Grants {
    fn covers(&self, kind: BrowserConsentKind, request: &ConsentRequest<'_>, entries: &[Uuid]) -> bool {
        self.0.iter().any(|g| {
            g.kind == kind
                && g.site == request.site
                && g.association == request.association
                && entries.iter().all(|e| g.entries.contains(e))
        })
    }

    fn add(&mut self, kind: BrowserConsentKind, request: &ConsentRequest<'_>, entries: Vec<Uuid>) {
        self.0
            .retain(|g| g.kind != kind || g.site != request.site || g.association != request.association);
        self.0.push(Grant {
            kind,
            site: request.site.to_owned(),
            association: request.association.to_owned(),
            entries,
        });
    }
}

/// A host callback failed (the Swift side threw). Treated as a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum BrowserHostError {
    Failed,
}

impl std::fmt::Display for BrowserHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the browser host callback failed")
    }
}

impl std::error::Error for BrowserHostError {}

impl From<uniffi::UnexpectedUniFFICallbackError> for BrowserHostError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        BrowserHostError::Failed
    }
}

/// The app's side of a browser connection. Methods run on the thread that called
/// [`BrowserConnection::handle`], with no vault lock held, and may block while the user
/// decides; call `handle` off the main thread.
#[uniffi::export(with_foreign)]
pub trait BrowserHost: Send + Sync {
    /// A new browser wants to pair. `fingerprint` identifies its key (hex groups the user
    /// can compare). Return the name to store the pairing under (shown in the extension and
    /// in the database); `nil` refuses, an empty name is replaced by one made from the
    /// fingerprint.
    fn approve_pairing(&self, fingerprint: String) -> Result<Option<String>, BrowserHostError>;

    /// Allow this request? `site` is `scheme://host[:port]` (for `Totp` too: the page's site);
    /// `association` is the pairing the request came in under. Not called for a fill when no
    /// entry matches, nor for what an earlier `UntilLocked` covers.
    fn consent(
        &self,
        kind: BrowserConsentKind,
        site: String,
        association: String,
    ) -> Result<BrowserConsent, BrowserHostError>;

    /// Ask for one registration or sign-in. Never reuse a previous approval or an unlocked session
    /// as verification. A host without a picker refuses every request.
    fn choose_passkey(
        &self,
        request: BrowserPasskeyRequest,
    ) -> Result<Option<BrowserPasskeyChoice>, BrowserHostError>;

    /// Apply this approved registration on the original database's editor.
    /// Return the resulting vault only after a verified write to the original file.
    fn save_passkey(&self, save: Arc<BrowserPasskeySave>) -> Result<Option<Arc<Vault>>, BrowserHostError>;

    /// The database changed (a pairing or a saved login): save it.
    fn save_needed(&self);

    /// The browser asked to lock the database. The vault is not locked yet: the app saves
    /// unsaved changes and then locks (a lock must never drop an edit, AGENTS.md rule 1).
    /// The browser gets the "database not opened" answer either way.
    fn lock_requested(&self);

    /// The user clicked the extension in the browser while no database is open: bring the
    /// window that unlocks one forward. The browser has its "database not opened" answer
    /// already and asks again when the user clicks again.
    fn unlock_requested(&self);
}

/// One browser connection. Create one per socket connection; the protocol keys and nonce
/// memory live in it and end with it.
#[derive(uniffi::Object)]
pub struct BrowserConnection {
    inner: Mutex<Connection>,
}

struct Connection {
    session: Session,
    vault: Option<Arc<Vault>>,
    host: Arc<dyn BrowserHost>,
}

#[uniffi::export]
impl BrowserConnection {
    /// Without a `vault` every request but the key exchange is answered with "database not
    /// opened". `Internal` when the system's random generator fails.
    #[uniffi::constructor]
    pub fn new(vault: Option<Arc<Vault>>, host: Arc<dyn BrowserHost>) -> Result<Arc<Self>, VaultError> {
        let session = Session::new().map_err(|_| VaultError::Internal)?;
        Ok(Arc::new(BrowserConnection {
            inner: Mutex::new(Connection { session, vault, host }),
        }))
    }

    /// Answer from `vault` from now on (none: as without one), asking `host`. The browser keeps its session and does
    /// not have to connect again; a pairing counts only if this database holds it too.
    pub fn attach(&self, vault: Option<Arc<Vault>>, host: Arc<dyn BrowserHost>) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.vault = vault;
        inner.host = host;
    }

    /// Answer one request message (the JSON body of one frame). Always returns a reply
    /// body; failures are `error` replies of the protocol. Requests of one connection are
    /// handled one at a time.
    pub fn handle(&self, request: Vec<u8>) -> Vec<u8> {
        self.handle_with_release(request, || {})
    }
}

impl BrowserConnection {
    pub(crate) fn handle_with_release(&self, request: Vec<u8>, release: impl FnOnce()) -> Vec<u8> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let Connection { session, vault, host } = &mut *inner;
        let mut release = Some(release);
        let mut app = VaultApp {
            vault: vault.clone(),
            host: &**host,
            before_save: &mut || {
                if let Some(leave) = release.take() {
                    leave();
                }
            },
        };
        session.handle(&mut app, &request)
    }
}

/// The socket path inside the app's group container folder `container` (the folder the
/// system names for the app group). `None` when the path would be longer than macOS allows
/// (103 bytes); the app then reports that browser support is unavailable. The proxy
/// computes the same path itself (`kpz_browser::socket`).
#[uniffi::export]
pub fn browser_socket_path(container: String) -> Option<String> {
    kpz_browser::socket::socket_path_in(std::path::Path::new(&container))
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
}

#[uniffi::export]
impl Vault {
    /// Names of the browsers paired with this database (the `KPXC_BROWSER_*` items of its
    /// custom data), in document order.
    pub fn browser_associations(&self) -> Result<Vec<String>, VaultError> {
        self.read_core(|v| {
            v.database_custom_keys(kpz_browser::app::ASSOCIATION_KEY_PREFIX)
                .into_iter()
                .filter_map(|k| {
                    k.strip_prefix(kpz_browser::app::ASSOCIATION_KEY_PREFIX)
                        .map(str::to_owned)
                })
                .collect()
        })
    }

    /// Revoke the pairing `name`: removes its item and nothing else. True when it existed
    /// (the revision then moves on and undo and redo are cleared, as for a new pairing;
    /// the caller saves like after an edit). The browser's next request is refused.
    pub fn revoke_browser_association(&self, name: String, now_unix: i64) -> Result<bool, VaultError> {
        let key = association_custom_data_key(&name);
        self.with_mut(|s| {
            s.browser_grants.0.retain(|g| g.association != name);
            Ok(())
        })?;
        self.set_database_custom_data(&key, None, now_unix)
    }
}

/// `kpz_browser::BrowserApp` over a [`Vault`] and a [`BrowserHost`].
struct VaultApp<'a> {
    vault: Option<Arc<Vault>>,
    host: &'a dyn BrowserHost,
    before_save: &'a mut dyn FnMut(),
}

fn app_error(e: VaultError) -> AppError {
    match e {
        VaultError::Locked => AppError::Locked,
        VaultError::NotFound => AppError::NotFound,
        _ => AppError::Failed,
    }
}

fn now() -> Timestamp {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0);
    Timestamp::from_unix(secs).unwrap_or(Timestamp::YEAR_ONE)
}

/// Groups of four hex digits of the first 16 bytes of SHA-256 of the key.
fn fingerprint(key: &[u8; 32]) -> String {
    let digest = Sha256::digest(key);
    let mut out = String::new();
    for (i, b) in digest.iter().take(16).enumerate() {
        if i > 0 && i % 2 == 0 {
            out.push(' ');
        }
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// The host part of a URL for a new entry's title.
fn title_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    host.to_owned()
}

fn plain(s: &str) -> FieldValue {
    FieldValue::Plain(Text::new(s.to_owned()))
}

fn value_for(v: &kpz_core::Vault, entry: &Uuid, field: &str, value: &str) -> FieldValue {
    if v.should_protect(entry, field) {
        FieldValue::Protected(SecretString::new(value.to_owned()))
    } else {
        plain(value)
    }
}

/// What a browser request may see: entries of the same host as the page (and the same port
/// when both give one), which is what the consent prompt names. The default matcher level
/// (any subdomain of the registrable domain) would hand `bank.example.com`'s login to a
/// page on `blog.example.com`.
fn site_options() -> MatchOptions {
    MatchOptions {
        include_recycle_bin: false,
        min_level: Some(MatchLevel::Host),
    }
}

/// The same site under its other common name: `www.example.com` for `example.com` and back.
/// Both belong to whoever holds the domain. `None` where the shorter name is no domain of its
/// own (`www.github.io` is somebody's page, `github.io` is everybody's).
fn www_sibling(url: &str) -> Option<String> {
    let site = kpz_core::urlmatch::site_of(url)?;
    let (scheme, rest) = site.split_once("://")?;
    let host = kpz_core::urlmatch::host_of(&site)?;
    let short = host.strip_prefix("www.").unwrap_or(&host);
    kpz_core::urlmatch::registrable_domain(short)?;
    let other = rest
        .strip_prefix("www.")
        .map_or_else(|| format!("www.{rest}"), str::to_owned);
    Some(format!("{scheme}://{other}"))
}

/// Entries of the page's site, best match first, then those saved under its `www` twin.
fn site_entries(v: &kpz_core::Vault, url: &str) -> Vec<Uuid> {
    let mut found: Vec<Uuid> = Vec::new();
    for url in std::iter::once(url.to_owned()).chain(www_sibling(url)) {
        for m in v.match_url(&url, &site_options()) {
            if !found.contains(&m.entry) {
                found.push(m.entry);
            }
        }
    }
    found
}

/// The entries a fill for `url` hands over: they match and have not expired.
fn fillable(v: &kpz_core::Vault, url: &str, at: Timestamp) -> Vec<Uuid> {
    site_entries(v, url)
        .into_iter()
        .filter(|id| current(v, id, at))
        .collect()
}

fn current(v: &kpz_core::Vault, id: &Uuid, at: Timestamp) -> bool {
    v.entry(id)
        .is_some_and(|e| !e.expiry().and_then(|t| t.value()).is_some_and(|x| x <= at))
}

/// Database fields are untrusted. Keep them on their own line and prevent
/// direction overrides from obscuring the rest of the question.
fn picker_label(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
        })
        .take(128)
        .collect()
}

fn account_label(v: &kpz_core::Vault, info: &PasskeyInfo, index: usize) -> String {
    let name = picker_label(&info.user_name);
    if !name.is_empty() {
        return name;
    }
    for field in ["UserName", "Title"] {
        if let Some(value) = v.reveal(&info.entry, field) {
            let label = picker_label(value.as_str());
            if !label.is_empty() {
                return label;
            }
        }
    }
    format!("Account {}", index + 1)
}

/// Two entries can have the same login. Use their titles to tell them apart.
/// Number similar choices without showing credential IDs or handles.
fn account_labels(v: &kpz_core::Vault, options: &[PasskeyInfo]) -> Vec<String> {
    let mut counts = std::collections::HashMap::new();
    let mut labels: Vec<_> = options
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let label = account_label(v, p, i);
            *counts.entry(label.clone()).or_insert(0) += 1;
            label
        })
        .collect();
    for (i, (label, info)) in labels.iter_mut().zip(options).enumerate() {
        if counts.get(label) == Some(&1) {
            continue;
        }
        if let Some(title) = v.reveal(&info.entry, "Title") {
            let title = picker_label(title.as_str());
            if !title.is_empty() && title != *label && title != info.rp_id {
                label.push_str(" · ");
                label.push_str(&title);
            }
        }
        *label = format!("{}. {label}", i + 1);
    }
    labels
}

/// An entry that exists, is not in the recycle bin, and matches `url` at [`site_options`].
fn matching_entry(v: &kpz_core::Vault, id: &Uuid, url: &str) -> bool {
    site_entries(v, url).contains(id)
}

/// A field's value for the browser. Text with a `{REF:` placeholder comes back literally:
/// resolving it would let a page that saved `{REF:P@T:Bank}` read another entry's password.
/// (Entries that rely on references therefore fill their literal text; documented in
/// SECURITY_DESIGN.md.) Everything else is resolved as usual.
fn browser_text(v: &kpz_core::Vault, id: &Uuid, field: &str) -> Option<Zeroizing<String>> {
    let raw = v.reveal(id, field)?;
    if raw.as_str().to_ascii_lowercase().contains("{ref:") {
        return Some(Zeroizing::new(raw.as_str().to_owned()));
    }
    v.resolve(id, field)
        .map(|s| Zeroizing::new(s.as_str().to_owned()))
}

impl VaultApp<'_> {
    fn open(&self) -> Result<&Vault, VaultError> {
        self.vault.as_deref().ok_or(VaultError::Locked)
    }

    fn read<R>(&self, f: impl FnOnce(&kpz_core::Vault) -> R) -> Result<R, VaultError> {
        self.open()?.read_core(f)
    }

    fn ask_passkey(
        &self,
        association: &str,
        request: &Ceremony,
        registration: Option<(String, u32)>,
        accounts: Vec<String>,
    ) -> Result<(usize, bool), AppError> {
        let timeout_ms = request.remaining_ms();
        if accounts.is_empty() || timeout_ms == 0 {
            return Err(AppError::NotFound);
        }
        // No vault lock across the callback, and no "until locked" grant.
        let choice = self
            .host
            .choose_passkey(BrowserPasskeyRequest {
                suggested_index: registration.as_ref().map(|(_, index)| *index),
                create_for: registration.map(|(name, _)| name),
                origin: request.origin.clone(),
                rp_id: request.rp_id.clone(),
                association: picker_label(association),
                accounts,
                verification: match request.verification {
                    Verification::Required => BrowserVerification::Required,
                    Verification::Preferred => BrowserVerification::Preferred,
                    Verification::Discouraged => BrowserVerification::Discouraged,
                },
                timeout_ms,
            })
            .ok()
            .flatten()
            .ok_or(AppError::Failed)?;
        let verified = choice.verified && request.verification != Verification::Discouraged;
        if !verified && request.verification == Verification::Required {
            return Err(AppError::Failed);
        }
        Ok((choice.index as usize, verified))
    }

    fn association_value(&self, name: &str) -> Option<[u8; 32]> {
        let key = association_custom_data_key(name);
        self.read(|v| v.database_custom_data(&key).and_then(decode_association_value))
            .ok()
            .flatten()
    }

    /// The name, or with a number after it when another browser has it: every PC proposes the
    /// name of its browser, and the pairings travel with the database.
    fn free_name(&self, name: String, id_key: &[u8; 32]) -> String {
        let free = |name: &String| self.association_value(name).is_none_or(|k| k == *id_key);
        if free(&name) {
            return name;
        }
        (2..=999)
            .map(|n| format!("{name} {n}"))
            .find(free)
            .unwrap_or(name)
    }
}

impl BrowserApp for VaultApp<'_> {
    fn database_identity(&self) -> Option<Vec<u8>> {
        // The root group's UUID, as KeePass databases are told apart by it.
        self.read(|v| v.root().id().0.to_vec())
            .ok()
            .filter(|id| id.iter().any(|b| *b != 0))
    }

    fn association(&self, name: &str) -> Option<[u8; 32]> {
        self.association_value(name)
    }

    fn request_pairing(&mut self, id_key: &[u8; 32]) -> PairingDecision {
        let fp = fingerprint(id_key);
        match self.host.approve_pairing(fp.clone()) {
            Ok(Some(name)) => {
                let name = name.trim().to_owned();
                let name = if name.is_empty() {
                    format!(
                        "browser-{}",
                        fp.chars().take(9).collect::<String>().replace(' ', "")
                    )
                } else {
                    name
                };
                if name.chars().any(char::is_control) {
                    return PairingDecision::Deny;
                }
                PairingDecision::Allow {
                    name: self.free_name(name, id_key),
                }
            }
            _ => PairingDecision::Deny,
        }
    }

    fn store_association(&mut self, name: &str, id_key: [u8; 32]) -> Result<(), AppError> {
        // A name already used by another key is not overwritten: that would take over
        // another browser's pairing.
        if self.association_value(name).is_some_and(|k| k != id_key) {
            return Err(AppError::Failed);
        }
        let key = association_custom_data_key(name);
        let value = encode_association_value(&id_key);
        let at = now();
        let changed = self
            .open()
            .map_err(app_error)?
            .edit_core_lasting(|v| v.set_database_custom_data(&key, Some(&value), at))
            .map_err(app_error)?;
        if changed {
            self.host.save_needed();
        }
        Ok(())
    }

    fn consent(&mut self, request: &ConsentRequest<'_>) -> Consent {
        let kind = match request.kind {
            ConsentKind::Fill => BrowserConsentKind::Fill,
            ConsentKind::Save => BrowserConsentKind::Save,
            ConsentKind::Totp => BrowserConsentKind::Totp,
        };
        // A request names a site, so the entries are those of the site whatever the page is.
        let entries = self
            .read(|v| fillable(v, request.site, now()))
            .unwrap_or_default();
        let lasting = kind != BrowserConsentKind::Save;
        if lasting
            && self
                .open()
                .and_then(|v| v.with(|s| Ok(s.browser_grants.covers(kind, request, &entries))))
                .unwrap_or(false)
        {
            return Consent::Allow;
        }
        match self
            .host
            .consent(kind, request.site.to_owned(), request.association.to_owned())
        {
            Ok(BrowserConsent::Once) => Consent::Allow,
            Ok(BrowserConsent::UntilLocked) => {
                if lasting {
                    // The entries the user was asked about, not any that came since.
                    let _ = self.open().and_then(|v| {
                        v.with_mut(|s| {
                            s.browser_grants.add(kind, request, entries);
                            Ok(())
                        })
                    });
                }
                Consent::Allow
            }
            Ok(BrowserConsent::Deny) | Err(_) => Consent::Deny,
        }
    }

    fn has_logins(&self, url: &str) -> Result<bool, AppError> {
        self.read(|v| !fillable(v, url, now()).is_empty())
            .map_err(app_error)
    }

    fn find_logins(&mut self, url: &str, _submit_url: Option<&str>) -> Result<Vec<Login>, AppError> {
        // The form's submit URL is not used: a page names it, and entries of another site
        // must not be handed over under this site's consent.
        let at = now();
        self.read(|v| {
            let groups = v.groups();
            fillable(v, url, at)
                .into_iter()
                .map(|id| {
                    let text = |field: &str| browser_text(v, &id, field);
                    Login {
                        uuid: id.to_string(),
                        name: text("Title").map(|t| (*t).clone()).unwrap_or_default(),
                        login: text("UserName").map(|t| (*t).clone()).unwrap_or_default(),
                        password: text("Password").unwrap_or_default(),
                        group: groups
                            .iter()
                            .find(|g| g.group.entries.iter().any(|e| e.uuid.as_ref() == Some(&id)))
                            .map(|g| g.group.name().to_owned())
                            .unwrap_or_default(),
                        expired: false,
                        has_code: v.entry(&id).is_some_and(has_otp),
                    }
                })
                .collect()
        })
        .map_err(app_error)
    }

    fn save_login(&mut self, login: &SaveLogin) -> Result<(), AppError> {
        let at = now();
        let existing = if login.uuid.is_empty() {
            None
        } else {
            Some(Uuid::from_hex(&login.uuid).ok_or(AppError::NotFound)?)
        };
        let changed = if let Some(id) = existing {
            // Only an entry of this site can be updated, and only when something differs.
            let (found, same) = self
                .read(|v| {
                    let found = matching_entry(v, &id, &login.url);
                    let same = |f: &str, want: &str| v.reveal(&id, f).is_some_and(|c| c.as_str() == want);
                    (
                        found,
                        same("UserName", &login.login) && same("Password", &login.password),
                    )
                })
                .map_err(app_error)?;
            if !found {
                return Err(AppError::NotFound);
            }
            if same {
                return Ok(());
            }
            self.open()
                .map_err(app_error)?
                .edit_core(CommandKind::EditEntry, |v| {
                    let changes = vec![
                        EntryChange::SetField {
                            name: "UserName".into(),
                            value: value_for(v, &id, "UserName", &login.login),
                        },
                        EntryChange::SetField {
                            name: "Password".into(),
                            value: value_for(v, &id, "Password", &login.password),
                        },
                    ];
                    v.edit_entry(&id, changes, at)?;
                    Ok(())
                })
                .map_err(app_error)?;
            true
        } else {
            self.open()
                .map_err(app_error)?
                .edit_core(CommandKind::AddEntry, |v| {
                    let group = target_group(v, login, at)?;
                    let id = v.add_entry(&group, at)?;
                    let changes = vec![
                        EntryChange::SetField {
                            name: "Title".into(),
                            value: value_for(v, &id, "Title", &title_of(&login.url)),
                        },
                        EntryChange::SetField {
                            name: "UserName".into(),
                            value: value_for(v, &id, "UserName", &login.login),
                        },
                        EntryChange::SetField {
                            name: "Password".into(),
                            value: value_for(v, &id, "Password", &login.password),
                        },
                        EntryChange::SetField {
                            name: "URL".into(),
                            value: value_for(v, &id, "URL", &login.url),
                        },
                    ];
                    v.edit_entry(&id, changes, at)?;
                    Ok(())
                })
                .map_err(app_error)?;
            true
        };
        if changed {
            self.host.save_needed();
        }
        Ok(())
    }

    fn generate_password(&mut self) -> Result<Zeroizing<String>, AppError> {
        let profile = Profile::Charset(CharsetProfile {
            length: 20,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
            include: String::new(),
            exclude: String::new(),
            exclude_lookalikes: false,
            each_class: true,
        });
        let secret = generator::generate(&profile).map_err(|_| AppError::Failed)?;
        Ok(Zeroizing::new(secret.as_str().to_owned()))
    }

    fn totp(&mut self, url: &str, uuid: &str) -> Result<Zeroizing<String>, AppError> {
        let id = Uuid::from_hex(uuid).ok_or(AppError::NotFound)?;
        let at = now();
        self.read(|v| {
            // Bound to the site the user consented for: an entry of another site is "not found".
            if !matching_entry(v, &id, url) {
                return Err(AppError::NotFound);
            }
            match v.otp(&id, at) {
                Ok(Some(code)) => Ok(Zeroizing::new(code.code.as_str().to_owned())),
                _ => Err(AppError::NotFound),
            }
        })
        .map_err(app_error)?
    }

    fn get_passkey(&mut self, association: &str, request: &AssertionRequest) -> Result<Assertion, AppError> {
        let vault = self.open().map_err(app_error)?;
        let (revision, options, accounts) = vault
            .with(|s| {
                let at = now();
                let options: Vec<_> = s
                    .vault
                    .passkeys(&request.ceremony.rp_id)
                    .into_iter()
                    .filter(|p| request.accepts(p) && current(&s.vault, &p.entry, at))
                    .collect();
                let accounts = account_labels(&s.vault, &options);
                Ok((s.passkey_revision(), options, accounts))
            })
            .map_err(app_error)?;
        let (index, verified) = self.ask_passkey(association, &request.ceremony, None, accounts)?;
        let selected = options.get(index).ok_or(AppError::Failed)?;
        // Lock, edits (including pairing changes), password changes and expiry
        // invalidate a pending choice. Re-read the selected key under the lock.
        vault
            .with(|s| {
                if s.passkey_revision() != revision
                    || request.ceremony.expired()
                    || !current(&s.vault, &selected.entry, now())
                {
                    return Err(VaultError::NotFound);
                }
                let key = s
                    .vault
                    .passkey(&selected.entry)
                    .map_err(|_| VaultError::NotFound)?;
                if &key.info != selected {
                    return Err(VaultError::NotFound);
                }
                key.assert_with_verification(&request.client_data_hash(), verified)
                    .map_err(|_| VaultError::Internal)
            })
            .map_err(app_error)
    }

    fn register_passkey(&mut self, association: &str, request: &Creation) -> Result<Created, AppError> {
        let source = self.vault.as_ref().ok_or(AppError::Locked)?;
        let choices = registration::destinations(source, request).map_err(app_error)?;
        let mut label = picker_label(&request.user_name);
        if label.is_empty() {
            label = "Unnamed account".into();
        } else if request.user_name.trim().chars().count() > 128 {
            label.push('…');
        }
        let (index, verified) = self.ask_passkey(
            association,
            &request.ceremony,
            Some((label, choices.suggested)),
            choices.labels,
        )?;
        let target = *choices.ids.get(index).ok_or(AppError::Failed)?;
        if request.ceremony.expired()
            || source.with(|s| Ok(s.passkey_revision())).map_err(app_error)? != choices.revision
        {
            return Err(AppError::Failed);
        }
        let save = BrowserPasskeySave::new(source, choices.revision, association, request, verified, target);
        (self.before_save)();
        let saved = self.host.save_passkey(save.clone()).ok().flatten();
        let created = save.finish(saved.as_deref()).map_err(app_error)?;
        // The window can replace the source on save. The session must recheck
        // the pairing and database identity against the actual written vault.
        self.vault = saved;
        Ok(created)
    }

    fn entry_site(&self, uuid: &str) -> Option<String> {
        let id = Uuid::from_hex(uuid)?;
        self.read(|v| {
            let url = browser_text(v, &id, "URL")?;
            // Many entries hold a bare host name.
            kpz_core::urlmatch::site_of(&url)
                .or_else(|| kpz_core::urlmatch::site_of(&format!("https://{}", url.trim())))
        })
        .ok()
        .flatten()
    }

    fn lock(&mut self) {
        self.host.lock_requested();
    }

    fn unlock_requested(&mut self) {
        self.host.unlock_requested();
    }
}

/// The group a new login goes to: the one the extension names (by id, else by name), else
/// [`DEFAULT_GROUP`] under the root, created when missing. Never the recycle bin.
fn target_group(v: &mut kpz_core::Vault, login: &SaveLogin, at: Timestamp) -> Result<Uuid, VaultError> {
    let named = Uuid::from_hex(&login.group_uuid).and_then(|id| {
        v.groups()
            .iter()
            .find(|g| g.group.id() == id && !g.in_recycle_bin)
            .map(|_| id)
    });
    if let Some(id) = named {
        return Ok(id);
    }
    let name = if login.group.is_empty() {
        DEFAULT_GROUP
    } else {
        &login.group
    };
    named_group(v, name, at)
}

fn named_group(v: &mut kpz_core::Vault, name: &str, at: Timestamp) -> Result<Uuid, VaultError> {
    let by_name = v
        .groups()
        .iter()
        .find(|g| g.depth > 0 && !g.in_recycle_bin && g.group.name() == name)
        .map(|g| g.group.id());
    if let Some(id) = by_name {
        return Ok(id);
    }
    let root = v.root().id();
    Ok(v.add_group(&root, name, at)?)
}
