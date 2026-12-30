//! One browser connection: key exchange, the encrypted envelope, and the actions.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fmt::Write as _;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::app::{AppError, BrowserApp, Consent, ConsentKind, ConsentRequest, PairingDecision, SaveLogin};
use crate::crypto::{KEY_LEN, KeyPair, NONCE_LEN, NonceBytes, increment_nonce};

/// The version we claim; the extension refuses hosts below the one it needs.
pub const PROTOCOL_VERSION: &str = "2.7.9";

/// How many request and response nonces a session remembers to refuse repeats.
const NONCE_MEMORY: usize = 4096;
const MAX_URL: usize = 8192;
const MAX_FIELD: usize = 65_536;
const MAX_NAME: usize = 256;
/// Longest `requestID` that is sent back; the description says eight characters.
const MAX_REQUEST_ID: usize = 64;
/// How many entries a session remembers the page of (see `Session::given`).
const MAX_GIVEN: usize = 1024;
/// The `totp` value of a login that has a one-time code. The extension offers a code only for
/// logins that carry this field, then asks for the code itself with `get-totp`, which is a
/// question of its own for the user. So this only says that there is one.
const HAS_CODE: &str = "1";

/// `errorCode` values. Only `DatabaseNotOpened` (1) is in the protocol description; the
/// others are our own numbers and must be checked against the real extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ErrorCode {
    DatabaseNotOpened = 1,
    ClientKeyMissing = 3,
    CannotDecrypt = 4,
    AssociationFailed = 5,
    UnknownAction = 6,
    EmptyMessage = 7,
    NoUrl = 8,
    AccessDenied = 15,
    Failed = 16,
    BadRequest = 17,
}

impl ErrorCode {
    fn text(self) -> &'static str {
        match self {
            ErrorCode::DatabaseNotOpened => "Database not opened",
            ErrorCode::ClientKeyMissing => "Client public key not received",
            ErrorCode::CannotDecrypt => "Cannot decrypt message",
            ErrorCode::AssociationFailed => "Association failed",
            ErrorCode::UnknownAction => "Incorrect action",
            ErrorCode::EmptyMessage => "Empty message received",
            ErrorCode::NoUrl => "No URL provided",
            ErrorCode::AccessDenied => "Access denied",
            ErrorCode::Failed => "Request failed",
            ErrorCode::BadRequest => "Malformed request",
        }
    }
}

struct Failure(ErrorCode);

impl From<AppError> for Failure {
    fn from(e: AppError) -> Self {
        Failure(match e {
            AppError::Locked => ErrorCode::DatabaseNotOpened,
            AppError::NotFound | AppError::Failed => ErrorCode::Failed,
        })
    }
}

type Reply = Result<Map<String, Value>, Failure>;

pub struct Session {
    keys: KeyPair,
    client_id: Option<String>,
    client_key: Option<[u8; KEY_LEN]>,
    seen: HashSet<NonceBytes>,
    order: VecDeque<NonceBytes>,
    /// Associations proven in this session (by `associate` or `test-associate`): name and
    /// the identification key proven under it. Every use re-checks the key against the
    /// association stored now, so a revoked or replaced pairing loses its rights at once.
    verified: BTreeMap<String, [u8; KEY_LEN]>,
    /// The page each entry was last handed to in this session, by the entry's id: a request for
    /// a code names the entry only.
    given: BTreeMap<String, String>,
}

impl Session {
    /// A session with a fresh host key pair.
    pub fn new() -> Result<Self, crate::crypto::CryptoError> {
        Ok(Self::with_keys(KeyPair::generate()?))
    }

    pub fn with_keys(keys: KeyPair) -> Self {
        Session {
            keys,
            client_id: None,
            client_key: None,
            seen: HashSet::new(),
            order: VecDeque::new(),
            verified: BTreeMap::new(),
            given: BTreeMap::new(),
        }
    }

    /// Handle one request message (the JSON bytes from the framing layer) and return the
    /// reply message. Always returns something; failures come back as `error` replies.
    pub fn handle(&mut self, app: &mut dyn BrowserApp, request: &[u8]) -> Vec<u8> {
        let out = match serde_json::from_slice::<Value>(request) {
            Ok(Value::Object(m)) => self.dispatch(app, &m),
            _ => error_reply("", ErrorCode::BadRequest, None),
        };
        serde_json::to_vec(&out).unwrap_or_default()
    }

    fn remember(&mut self, n: NonceBytes) {
        if self.seen.insert(n) {
            self.order.push_back(n);
            while self.order.len() > NONCE_MEMORY {
                if let Some(old) = self.order.pop_front() {
                    self.seen.remove(&old);
                }
            }
        }
    }

    fn dispatch(&mut self, app: &mut dyn BrowserApp, req: &Map<String, Value>) -> Value {
        let mut reply = self.answer(app, req);
        // The extension tells by this which request failed.
        if let Some(id) = str_of(req, "requestID").filter(|id| id.len() <= MAX_REQUEST_ID)
            && let Some(reply) = reply.as_object_mut()
            && reply.contains_key("errorCode")
        {
            reply.insert("requestID".into(), json!(id));
        }
        reply
    }

    fn answer(&mut self, app: &mut dyn BrowserApp, req: &Map<String, Value>) -> Value {
        let action = str_of(req, "action").unwrap_or_default().to_owned();
        if action == "change-public-keys" {
            return self.change_public_keys(req);
        }
        let Some(client_key) = self.client_key else {
            return error_reply(&action, ErrorCode::ClientKeyMissing, None);
        };
        if str_of(req, "clientID") != self.client_id.as_deref() {
            return error_reply(&action, ErrorCode::BadRequest, None);
        }
        let Some(nonce) = str_of(req, "nonce").and_then(b64_array::<NONCE_LEN>) else {
            return error_reply(&action, ErrorCode::CannotDecrypt, None);
        };
        if self.seen.contains(&nonce) {
            return error_reply(&action, ErrorCode::CannotDecrypt, None);
        }
        let sealed = match str_of(req, "message") {
            None | Some("") => return error_reply(&action, ErrorCode::EmptyMessage, None),
            Some(m) => match STANDARD.decode(m) {
                Ok(b) => b,
                Err(_) => return error_reply(&action, ErrorCode::CannotDecrypt, None),
            },
        };
        let Ok(plain) = self.keys.open(&client_key, &nonce, &sealed) else {
            return error_reply(&action, ErrorCode::CannotDecrypt, None);
        };
        // Only a message that decrypted counts as seen, so garbage cannot push real
        // nonces out of the memory.
        self.remember(nonce);
        let reply_nonce = increment_nonce(&nonce);
        self.remember(reply_nonce);

        // The request can hold a password (`set-login`): its strings are wiped on every way out.
        // What remains in memory: serde_json's own parse buffers and the copies the OS and
        // the socket layer make, which we do not control.
        let mut parsed = serde_json::from_slice::<Value>(&plain).unwrap_or_default();
        let parsed = Wiped(&mut parsed);
        let Value::Object(inner) = &*parsed.0 else {
            return error_reply(&action, ErrorCode::BadRequest, Some(reply_nonce));
        };
        // If the payload names an action it must be the one on the outside.
        if str_of(inner, "action").is_some_and(|a| a != action) {
            return error_reply(&action, ErrorCode::UnknownAction, Some(reply_nonce));
        }
        let Some(hash) = app.database_identity().map(|id| hex(&Sha256::digest(&id))) else {
            // Set when the user clicked the extension's icon or one of its buttons, not when a
            // page was loaded.
            if str_of(req, "triggerUnlock") == Some("true") {
                app.unlock_requested();
            }
            return error_reply(&action, ErrorCode::DatabaseNotOpened, Some(reply_nonce));
        };

        let result = match action.as_str() {
            "get-databasehash" => Ok(obj([("action", json!("hash")), ("hash", json!(hash))])),
            "associate" => self.associate(app, inner, &client_key, &hash),
            "test-associate" => self.test_associate(app, inner, &hash),
            "get-logins" => self.get_logins(app, inner, &hash),
            "set-login" => self.set_login(app, inner, &hash),
            "generate-password" => self.generate_password(app),
            "get-totp" => self.get_totp(app, inner),
            "passkeys-get" => self.passkey(app, inner, &hash, false),
            "passkeys-register" => self.passkey(app, inner, &hash, true),
            "lock-database" => self.lock_database(app),
            _ => Err(Failure(ErrorCode::UnknownAction)),
        };
        match result {
            Ok(mut body) => {
                body.insert("version".into(), json!(PROTOCOL_VERSION));
                body.insert("success".into(), json!("true"));
                body.insert("nonce".into(), json!(STANDARD.encode(reply_nonce)));
                let mut body = Value::Object(body);
                let bytes = serde_json::to_vec(&body).map(Zeroizing::new);
                // The reply tree holds passwords and codes: wipe it once serialized.
                wipe(&mut body);
                let Ok(bytes) = bytes else {
                    return error_reply(&action, ErrorCode::Failed, Some(reply_nonce));
                };
                match self.keys.seal(&client_key, &reply_nonce, &bytes) {
                    Ok(c) => json!({
                        "action": action,
                        "message": STANDARD.encode(c),
                        "nonce": STANDARD.encode(reply_nonce),
                    }),
                    Err(_) => error_reply(&action, ErrorCode::Failed, Some(reply_nonce)),
                }
            }
            Err(Failure(code)) => error_reply(&action, code, Some(reply_nonce)),
        }
    }

    fn change_public_keys(&mut self, req: &Map<String, Value>) -> Value {
        let action = "change-public-keys";
        let (Some(key), Some(id), Some(nonce)) = (
            str_of(req, "publicKey").and_then(b64_array::<KEY_LEN>),
            str_of(req, "clientID").filter(|s| !s.is_empty() && s.len() <= MAX_NAME),
            str_of(req, "nonce").and_then(b64_array::<NONCE_LEN>),
        ) else {
            return error_reply(action, ErrorCode::BadRequest, None);
        };
        // A request nonce is never accepted twice, also not across key exchanges: the
        // memory is kept so that a captured message cannot be replayed after a new
        // `change-public-keys` with the same client key.
        if self.seen.contains(&nonce) {
            return error_reply(action, ErrorCode::CannotDecrypt, None);
        }
        // A new key exchange starts the session over (rights are proven again).
        self.client_key = Some(key);
        self.client_id = Some(id.to_owned());
        self.verified.clear();
        self.given.clear();
        let reply_nonce = increment_nonce(&nonce);
        self.remember(nonce);
        self.remember(reply_nonce);
        json!({
            "action": action,
            "version": PROTOCOL_VERSION,
            "publicKey": STANDARD.encode(self.keys.public_bytes()),
            "success": "true",
            "nonce": STANDARD.encode(reply_nonce),
        })
    }

    fn associate(
        &mut self,
        app: &mut dyn BrowserApp,
        inner: &Map<String, Value>,
        client_key: &[u8; KEY_LEN],
        hash: &str,
    ) -> Reply {
        let key = str_of(inner, "key").and_then(b64_array::<KEY_LEN>);
        let id_key = str_of(inner, "idKey").and_then(b64_array::<KEY_LEN>);
        let (Some(key), Some(id_key)) = (key, id_key) else {
            return Err(Failure(ErrorCode::BadRequest));
        };
        // The key in the request must be the session key we are talking to.
        if &key != client_key {
            return Err(Failure(ErrorCode::AssociationFailed));
        }
        let name = match app.request_pairing(&id_key) {
            PairingDecision::Allow { name } if valid_name(&name) => name,
            _ => return Err(Failure(ErrorCode::AssociationFailed)),
        };
        app.store_association(&name, id_key)?;
        self.verified.insert(name.clone(), id_key);
        Ok(obj([("id", json!(name)), ("hash", json!(hash))]))
    }

    fn test_associate(&mut self, app: &mut dyn BrowserApp, inner: &Map<String, Value>, hash: &str) -> Reply {
        let id = str_of(inner, "id").unwrap_or_default();
        let key = str_of(inner, "key").and_then(b64_array::<KEY_LEN>);
        match (app.association(id), key) {
            (Some(stored), Some(given)) if ct_eq(&stored, &given) => {
                self.verified.insert(id.to_owned(), given);
                Ok(obj([("id", json!(id)), ("hash", json!(hash))]))
            }
            _ => Err(Failure(ErrorCode::AssociationFailed)),
        }
    }

    /// First entry of `keys` that matches a stored association; the name is also marked
    /// verified for the session.
    fn matching_key(&mut self, app: &dyn BrowserApp, inner: &Map<String, Value>) -> Option<String> {
        let list = inner.get("keys")?.as_array()?;
        for item in list.iter().take(64) {
            let Some(m) = item.as_object() else { continue };
            let (Some(id), Some(key)) = (str_of(m, "id"), str_of(m, "key").and_then(b64_array::<KEY_LEN>))
            else {
                continue;
            };
            if app.association(id).is_some_and(|stored| ct_eq(&stored, &key)) {
                self.verified.insert(id.to_owned(), key);
                return Some(id.to_owned());
            }
        }
        None
    }

    fn get_logins(&mut self, app: &mut dyn BrowserApp, inner: &Map<String, Value>, hash: &str) -> Reply {
        let url = str_of(inner, "url").unwrap_or_default();
        let site = site_of(url).ok_or(Failure(ErrorCode::NoUrl))?;
        let assoc = self
            .matching_key(app, inner)
            .ok_or(Failure(ErrorCode::AssociationFailed))?;
        let submit = str_of(inner, "submitUrl").filter(|s| !s.is_empty() && s.len() <= MAX_URL);
        // Nothing to hand over: no question. (The entries are read again after the answer.)
        let logins = if app.has_logins(url)? {
            ask(app, ConsentKind::Fill, &site, &assoc)?;
            app.find_logins(url, submit)?
        } else {
            Vec::new()
        };
        for l in &logins {
            if self.given.len() < MAX_GIVEN || self.given.contains_key(&l.uuid) {
                self.given.insert(l.uuid.clone(), url.to_owned());
            }
        }
        let entries: Vec<Value> = logins
            .iter()
            .map(|l| {
                let mut e = obj([
                    ("group", json!(l.group)),
                    ("login", json!(l.login)),
                    ("name", json!(l.name)),
                    ("password", json!(l.password.as_str())),
                    ("uuid", json!(l.uuid)),
                ]);
                if l.has_code {
                    e.insert("totp".into(), json!(HAS_CODE));
                }
                if l.expired {
                    e.insert("expired".into(), json!("true"));
                }
                Value::Object(e)
            })
            .collect();
        Ok(obj([
            ("count", json!(entries.len().to_string())),
            ("entries", Value::Array(entries)),
            ("hash", json!(hash)),
        ]))
    }

    fn set_login(&mut self, app: &mut dyn BrowserApp, inner: &Map<String, Value>, hash: &str) -> Reply {
        let url = str_of(inner, "url").unwrap_or_default();
        let site = site_of(url).ok_or(Failure(ErrorCode::NoUrl))?;
        // `set-login` names the association but carries no key, so it must have been
        // proven earlier in this session and must still exist.
        let id = str_of(inner, "id").unwrap_or_default();
        if !self.is_verified(app, id) {
            return Err(Failure(ErrorCode::AssociationFailed));
        }
        let field = |k: &str| {
            str_of(inner, k)
                .filter(|s| s.len() <= MAX_FIELD)
                .unwrap_or_default()
                .to_owned()
        };
        // A page must not store a reference to another entry (`{REF:...}`): filling it later
        // would hand over that entry's value.
        if has_ref(&field("login")) || has_ref(&field("password")) {
            return Err(Failure(ErrorCode::BadRequest));
        }
        let login = SaveLogin {
            url: url.to_owned(),
            submit_url: field("submitUrl"),
            login: field("login"),
            password: Zeroizing::new(field("password")),
            group: field("group"),
            group_uuid: field("groupUuid"),
            uuid: field("uuid"),
        };
        ask(app, ConsentKind::Save, &site, id)?;
        app.save_login(&login)?;
        Ok(obj([
            ("count", Value::Null),
            ("entries", json!([])),
            ("error", json!("")),
            ("hash", json!(hash)),
        ]))
    }

    /// `name` was proven in this session and the stored association still holds the same
    /// key (not revoked, not replaced by a re-pairing under the same name).
    fn is_verified(&self, app: &dyn BrowserApp, name: &str) -> bool {
        match (self.verified.get(name), app.association(name)) {
            (Some(proven), Some(stored)) => ct_eq(proven, &stored),
            _ => false,
        }
    }

    /// Any association proven in this session (the lowest name, for a stable choice).
    fn any_verified(&self, app: &dyn BrowserApp) -> Result<String, Failure> {
        self.verified
            .keys()
            .find(|n| self.is_verified(app, n))
            .cloned()
            .ok_or(Failure(ErrorCode::AssociationFailed))
    }

    fn generate_password(&mut self, app: &mut dyn BrowserApp) -> Reply {
        self.any_verified(app)?;
        let pw = app.generate_password()?;
        // Nothing but `password`: with an `entries` list, as versions before 2.7 sent it, the
        // extension types "[object Object]" into the page.
        Ok(obj([("password", json!(pw.as_str()))]))
    }

    fn passkey(
        &mut self,
        app: &mut dyn BrowserApp,
        inner: &Map<String, Value>,
        hash: &str,
        creating: bool,
    ) -> Reply {
        let association = self
            .matching_key(app, inner)
            .ok_or(Failure(ErrorCode::AssociationFailed))?;
        // Keep a refusal, a malformed request and no matching account indistinguishable.
        // The extension expects an encrypted error inside a successful envelope.
        let denied = || {
            obj([(
                "response",
                json!({"errorCode": (ErrorCode::AccessDenied as u32).to_string()}),
            )])
        };
        let (ceremony, response) = if creating {
            let Some(request) = crate::passkey::Creation::parse(inner) else {
                return Ok(denied());
            };
            let Ok(saved) = app.register_passkey(&association, &request) else {
                return Ok(denied());
            };
            let response = request.response(&saved);
            (request.ceremony, response)
        } else {
            let Some(request) = crate::passkey::Request::parse(inner) else {
                return Ok(denied());
            };
            let Ok(assertion) = app.get_passkey(&association, &request) else {
                return Ok(denied());
            };
            let response = request.response(&assertion);
            (request.ceremony, response)
        };
        if ceremony.expired()
            || !self.is_verified(app, &association)
            || !app
                .database_identity()
                .is_some_and(|id| hex(&Sha256::digest(id)) == hash)
        {
            return Ok(denied());
        }
        Ok(obj([("response", response)]))
    }

    fn get_totp(&mut self, app: &mut dyn BrowserApp, inner: &Map<String, Value>) -> Reply {
        let assoc = self.any_verified(app)?;
        let uuid = str_of(inner, "uuid")
            .filter(|s| !s.is_empty() && s.len() <= MAX_NAME)
            .ok_or(Failure(ErrorCode::BadRequest))?;
        // A code is bound to a site and an entry: the consent names the site, and the app only
        // answers for an entry that matches it. The extension names the entry alone, so the site
        // is that of the page the entry was last handed to in this session, else the entry's own.
        let url = match str_of(inner, "url").filter(|u| !u.is_empty()) {
            Some(url) => url.to_owned(),
            None => match self.given.get(uuid) {
                Some(url) => url.clone(),
                None => app.entry_site(uuid).ok_or(Failure(ErrorCode::NoUrl))?,
            },
        };
        let site = site_of(&url).ok_or(Failure(ErrorCode::NoUrl))?;
        ask(app, ConsentKind::Totp, &site, &assoc)?;
        let code = app.totp(&url, uuid)?;
        Ok(obj([("totp", json!(code.as_str()))]))
    }

    fn lock_database(&mut self, app: &mut dyn BrowserApp) -> Reply {
        self.any_verified(app)?;
        app.lock();
        // The protocol answers a lock with "Database not opened".
        Err(Failure(ErrorCode::DatabaseNotOpened))
    }
}

fn ask(app: &mut dyn BrowserApp, kind: ConsentKind, site: &str, association: &str) -> Result<(), Failure> {
    match app.consent(&ConsentRequest {
        kind,
        site,
        association,
    }) {
        Consent::Allow => Ok(()),
        Consent::Deny => Err(Failure(ErrorCode::AccessDenied)),
    }
}

fn error_reply(action: &str, code: ErrorCode, nonce: Option<NonceBytes>) -> Value {
    let mut m = obj([
        ("action", json!(action)),
        ("error", json!(code.text())),
        ("errorCode", json!(code as u32)),
    ]);
    if let Some(n) = nonce {
        m.insert("nonce".into(), json!(STANDARD.encode(n)));
    }
    Value::Object(m)
}

fn obj<const N: usize>(items: [(&str, Value); N]) -> Map<String, Value> {
    items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn str_of<'a>(m: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    m.get(key)?.as_str()
}

fn b64_array<const N: usize>(s: &str) -> Option<[u8; N]> {
    STANDARD.decode(s).ok()?.try_into().ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// What the app tells every browser when a database opened, or when none is open any more. A
/// page that was loaded while everything was locked goes on by itself then; without it the page
/// has to be loaded again. Not encrypted, and says nothing else.
pub fn state_message(open: bool) -> &'static [u8] {
    if open {
        br#"{"action":"database-unlocked"}"#
    } else {
        br#"{"action":"database-locked"}"#
    }
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= MAX_NAME && !n.chars().any(char::is_control)
}

/// `scheme://host[:port]` in lower case, for http(s) pages only. Parsed by the URL matcher
/// of `kpz-core`, so the consent prompt and the match always agree on the host.
fn site_of(url: &str) -> Option<String> {
    if url.is_empty() || url.len() > MAX_URL {
        return None;
    }
    kpz_core::site_of(url)
}

/// Whether `text` holds a `{REF:` placeholder (any case).
fn has_ref(text: &str) -> bool {
    text.to_ascii_lowercase().contains("{ref:")
}

/// Constant-time equality of two keys.
///
/// Keys here are public identification keys, but a compare that does not stop at the first
/// difference costs nothing. (A plain loop, not the `subtle` crate, so no new direct dependency.)
fn ct_eq(a: &[u8; KEY_LEN], b: &[u8; KEY_LEN]) -> bool {
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Wipes the value when dropped.
struct Wiped<'a>(&'a mut Value);

impl Drop for Wiped<'_> {
    fn drop(&mut self) {
        wipe(self.0);
    }
}

/// Overwrite every string inside `v` with zeros before it is dropped.
fn wipe(v: &mut Value) {
    match v {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(wipe),
        Value::Object(m) => m.values_mut().for_each(wipe),
        _ => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Wiped, site_of};
    use serde_json::json;

    #[test]
    fn sites() {
        assert_eq!(
            site_of("https://User@Example.com:8443/a?b#c").unwrap(), // synthetic user info in a URL; privacy-check: allow
            "https://example.com:8443"
        );
        assert_eq!(site_of("http://a.test").unwrap(), "http://a.test");
        assert!(site_of("ftp://a.test").is_none());
        assert!(site_of("https:///x").is_none());
        assert!(site_of("example.com").is_none());
        assert!(site_of("https://a b").is_none());
    }

    #[test]
    fn a_request_is_wiped_when_it_goes_out_of_scope() {
        let mut request = json!({"password": "made-up", "keys": [{"id": "a"}], "count": 1});
        drop(Wiped(&mut request));
        assert_eq!(request, json!({"password": "", "keys": [{"id": ""}], "count": 1}));
    }
}
