//! What the protocol needs from the app. Every method that lets a site see or change
//! something is a question the app must answer; none has a default that says yes.

use base64::{Engine, engine::general_purpose::STANDARD};
use zeroize::Zeroizing;

use crate::crypto::KEY_LEN;

/// A failure inside the app. No payload: nothing secret can leak through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppError {
    /// The database is locked or closed.
    Locked,
    /// The thing asked for does not exist (for example an entry id).
    NotFound,
    /// The app could not do it (read-only database, save failed, ...).
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingDecision {
    Deny,
    /// Store the association under this name; the extension keeps the name as the id.
    Allow {
        name: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentKind {
    /// Hand logins for the site to the page's extension.
    Fill,
    /// Create or change an entry for the site.
    Save,
    /// Give a one-time code for an entry of the site.
    Totp,
}

/// Asked once per request. `site` is `scheme://host[:port]`, lower case, parsed with the
/// URL matcher's rules (also for [`ConsentKind::Totp`], which names the page's site and an
/// entry that must match it). The app decides by asking the user, or by an answer the user
/// gave for that site until the database locks; it must not allow by default.
#[derive(Debug, Clone, Copy)]
pub struct ConsentRequest<'a> {
    pub kind: ConsentKind,
    pub site: &'a str,
    /// The association the request came in under.
    pub association: &'a str,
}

/// One login handed back to the extension.
pub struct Login {
    /// Entry id as text (the entry UUID).
    pub uuid: String,
    pub name: String,
    pub login: String,
    pub password: Zeroizing<String>,
    /// The name of the group it is in. The extension's list for updating a login shows it.
    pub group: String,
    pub expired: bool,
    /// The entry can give a one-time code. The code itself is only given on request.
    pub has_code: bool,
}

/// A login to create or update. `uuid` is empty for a new entry.
pub struct SaveLogin {
    pub url: String,
    pub submit_url: String,
    pub login: String,
    pub password: Zeroizing<String>,
    pub group: String,
    pub group_uuid: String,
    pub uuid: String,
}

pub trait BrowserApp {
    /// Bytes that identify the open database (the protocol shows their SHA-256 as the
    /// database hash). `None` while locked or closed.
    fn database_identity(&self) -> Option<Vec<u8>>;

    /// The identification public key stored for association `name`. Returning `None`
    /// after the user revoked a pairing is what makes it stop working.
    fn association(&self, name: &str) -> Option<[u8; KEY_LEN]>;

    /// A new browser wants to pair. Ask the user; show the key's fingerprint if useful.
    fn request_pairing(&mut self, id_key: &[u8; KEY_LEN]) -> PairingDecision;

    /// Persist an association (in the database's custom data, see
    /// [`association_custom_data_key`]).
    fn store_association(&mut self, name: &str, id_key: [u8; KEY_LEN]) -> Result<(), AppError>;

    fn consent(&mut self, request: &ConsentRequest<'_>) -> Consent;

    /// Whether [`BrowserApp::find_logins`] would return anything. Extensions ask on every page
    /// with a form, so the user is only asked when there is something to hand over. The paired
    /// extension learns that this site has no login, nothing else.
    fn has_logins(&self, url: &str) -> Result<bool, AppError>;

    /// Logins for `url`, best match first. The app uses `kpz-core`'s URL matcher at the
    /// strictest useful level (same host, and port when both give one), the level the
    /// consent prompt describes: a consent for one site must not release another site's
    /// entries. Values that hold a `{REF:` placeholder come back as literal text.
    fn find_logins(&mut self, url: &str, submit_url: Option<&str>) -> Result<Vec<Login>, AppError>;

    fn save_login(&mut self, login: &SaveLogin) -> Result<(), AppError>;

    fn generate_password(&mut self) -> Result<Zeroizing<String>, AppError>;

    /// Current one-time code of entry `uuid`, only when that entry matches `url` at the
    /// same level as [`BrowserApp::find_logins`]; `NotFound` otherwise.
    fn totp(&mut self, url: &str, uuid: &str) -> Result<Zeroizing<String>, AppError>;

    /// Ask about this assertion, even if the user allowed a login fill before.
    /// Only a host with a per-request account picker can answer.
    fn get_passkey(
        &mut self,
        _association: &str,
        _request: &crate::passkey::Request,
    ) -> Result<kpz_core::passkey::Assertion, AppError> {
        Err(AppError::NotFound)
    }

    /// Ask about one registration and wait for the verified database write.
    fn register_passkey(
        &mut self,
        _association: &str,
        _request: &crate::passkey::Creation,
    ) -> Result<crate::passkey::Created, AppError> {
        Err(AppError::NotFound)
    }

    /// The address stored in entry `uuid`, when it is one of a website: the site a code is asked
    /// for when the request names none and the entry was not filled in this session.
    fn entry_site(&self, uuid: &str) -> Option<String>;

    /// Lock the database now.
    fn lock(&mut self);

    /// The user asked for a login in the browser while no database is open. The request is
    /// refused whatever the app does; it can bring its unlock window forward.
    fn unlock_requested(&mut self);
}

/// Prefix of the database custom-data key that holds one association (the convention an
/// already paired KeePassXC database uses; to be verified black-box, see the work note).
pub const ASSOCIATION_KEY_PREFIX: &str = "KPXC_BROWSER_";

/// Custom-data key for association `name`.
pub fn association_custom_data_key(name: &str) -> String {
    format!("{ASSOCIATION_KEY_PREFIX}{name}")
}

/// The custom-data value: the identification public key as standard base64.
pub fn encode_association_value(key: &[u8; KEY_LEN]) -> String {
    STANDARD.encode(key)
}

pub fn decode_association_value(value: &str) -> Option<[u8; KEY_LEN]> {
    STANDARD.decode(value.trim()).ok()?.try_into().ok()
}
