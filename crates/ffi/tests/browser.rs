//! M8: the browser connection over a real vault, driven end to end through the FFI object
//! with an independent protocol client (it shares no code with `kpz-browser`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use crypto_box::{Nonce, PublicKey, SalsaBox, SecretKey, aead::Aead};
use kpz_ffi::{
    BrowserConnection, BrowserConsent, BrowserConsentKind, BrowserHost, BrowserHostError,
    BrowserPasskeyChoice, BrowserPasskeyRequest, BrowserPasskeySave, BrowserVerification, Command,
    Credentials, EntryEdit, MatchOptions, SaveOptions, SearchOptions, SecretBytes, SecretString, Vault,
};
use serde_json::{Value, json};

#[path = "browser/passkeys.rs"]
mod passkeys;

const NOW: i64 = 1_700_000_000;
const MASTER: &str = "demopass";
const SENTINEL_PASSWORD: &str = "SENTINEL-PW-browser-ffi";
const UNKNOWN_KEY: &str = "SOME_OTHER_PLUGIN_SETTING";

// ---------------------------------------------------------------- the host (the app's side)

type SavePasskey = Box<dyn FnOnce(Arc<BrowserPasskeySave>) -> Option<Arc<Vault>> + Send>;

#[derive(Default)]
struct HostState {
    pairing: Option<String>,
    allow: bool,
    until_locked: bool,
    consents: Vec<(BrowserConsentKind, String, String)>,
    pairing_asks: usize,
    saves: usize,
    locks: usize,
    unlocks: usize,
    passkeys: Vec<BrowserPasskeyRequest>,
    choice: Option<BrowserPasskeyChoice>,
    while_choosing: Option<Box<dyn FnOnce() + Send>>,
    save_passkey: Option<SavePasskey>,
}

#[derive(Default)]
struct Host(Mutex<HostState>);

impl Host {
    fn new(pairing: Option<&str>, allow: bool) -> Arc<Self> {
        let h = Host::default();
        {
            let mut s = h.0.lock().unwrap();
            s.pairing = pairing.map(str::to_owned);
            s.allow = allow;
        }
        Arc::new(h)
    }
}

impl BrowserHost for Host {
    fn approve_pairing(&self, _fingerprint: String) -> Result<Option<String>, BrowserHostError> {
        let mut s = self.0.lock().unwrap();
        s.pairing_asks += 1;
        Ok(s.pairing.clone())
    }
    fn consent(
        &self,
        kind: BrowserConsentKind,
        site: String,
        association: String,
    ) -> Result<BrowserConsent, BrowserHostError> {
        let mut s = self.0.lock().unwrap();
        s.consents.push((kind, site, association));
        Ok(match (s.allow, s.until_locked) {
            (false, _) => BrowserConsent::Deny,
            (true, false) => BrowserConsent::Once,
            (true, true) => BrowserConsent::UntilLocked,
        })
    }
    fn choose_passkey(
        &self,
        request: BrowserPasskeyRequest,
    ) -> Result<Option<BrowserPasskeyChoice>, BrowserHostError> {
        let mut s = self.0.lock().unwrap();
        s.passkeys.push(request);
        if let Some(f) = s.while_choosing.take() {
            f()
        }
        Ok(s.choice.take())
    }
    fn save_passkey(&self, save: Arc<BrowserPasskeySave>) -> Result<Option<Arc<Vault>>, BrowserHostError> {
        let callback = self.0.lock().unwrap().save_passkey.take();
        Ok(callback.and_then(|run| run(save)))
    }
    fn save_needed(&self) {
        self.0.lock().unwrap().saves += 1;
    }
    fn lock_requested(&self) {
        self.0.lock().unwrap().locks += 1;
    }
    fn unlock_requested(&self) {
        self.0.lock().unwrap().unlocks += 1;
    }
}

// ---------------------------------------------------------------- the independent client

struct Client {
    secret: SecretKey,
    host_key: Option<PublicKey>,
    id_secret: SecretKey,
    counter: u8,
}

fn nonce(seed: u8, n: u8) -> [u8; 24] {
    let mut a = [seed; 24];
    a[23] = n;
    a
}

impl Client {
    fn new(seed: u8, id_seed: u8) -> Self {
        Client {
            secret: SecretKey::from([seed; 32]),
            host_key: None,
            id_secret: SecretKey::from([id_seed; 32]),
            counter: 0,
        }
    }
    fn id_key(&self) -> [u8; 32] {
        *self.id_secret.public_key().as_bytes()
    }
    fn key_exchange(&mut self, conn: &BrowserConnection) {
        let req = json!({
            "action": "change-public-keys",
            "publicKey": B64.encode(self.secret.public_key().as_bytes()),
            "nonce": B64.encode(nonce(1, 0)),
            "clientID": "client-id-0123456789",
        });
        let r: Value = serde_json::from_slice(&conn.handle(serde_json::to_vec(&req).unwrap())).unwrap();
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
    /// Send an encrypted request; return the outer reply and the decrypted inner one.
    fn call(&mut self, conn: &BrowserConnection, action: &str, mut inner: Value) -> (Value, Option<Value>) {
        self.counter += 1;
        let n = nonce(2, self.counter);
        inner["action"] = json!(action);
        let c = self
            .bx()
            .encrypt(&Nonce::from(n), serde_json::to_vec(&inner).unwrap().as_slice())
            .unwrap();
        let req = serde_json::to_vec(&json!({
            "action": action, "message": B64.encode(c), "nonce": B64.encode(n),
            "clientID": "client-id-0123456789",
        }))
        .unwrap();
        let reply = conn.handle(req);
        let outer: Value = serde_json::from_slice(&reply).unwrap();
        let Some(msg) = outer.get("message") else {
            return (outer, None);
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
        (outer, Some(serde_json::from_slice(&plain).unwrap()))
    }
    fn associate(&mut self, conn: &BrowserConnection) -> Value {
        let inner = json!({
            "key": B64.encode(self.secret.public_key().as_bytes()),
            "idKey": B64.encode(self.id_key()),
        });
        self.call(conn, "associate", inner).1.unwrap()
    }
    fn test_associate(&mut self, conn: &BrowserConnection, name: &str) -> Value {
        let inner = json!({"id": name, "key": B64.encode(self.id_key())});
        self.call(conn, "test-associate", inner).1.unwrap()
    }
    fn keys(&self, name: &str) -> Value {
        json!([{ "id": name, "key": B64.encode(self.id_key()) }])
    }
}

// ---------------------------------------------------------------- the vault

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn password(p: &str) -> Credentials {
    Credentials {
        password: Some(SecretBytes::new(p.as_bytes().to_vec())),
        key_file: None,
    }
}

fn set(name: &str, value: &str) -> EntryEdit {
    EntryEdit::SetField {
        name: name.into(),
        value: SecretString::new(value.into()),
        protect: None,
    }
}

fn add_login(v: &Vault, url: &str, user: &str, pw: &str, extra: Vec<EntryEdit>) -> String {
    let root = v.info().unwrap().root_group_id;
    let id = v
        .apply(Command::AddEntry { group_id: root }, NOW)
        .unwrap()
        .created_id
        .unwrap();
    let mut changes = vec![
        set("Title", user),
        set("URL", url),
        set("UserName", user),
        set("Password", pw),
    ];
    changes.extend(extra);
    v.apply(
        Command::EditEntry {
            entry_id: id.clone(),
            changes,
        },
        NOW,
    )
    .unwrap();
    id
}

/// The recycle-bin fixture (a copy of it, opened from bytes) with: a live login for
/// example.com, a deleted one (recycle bin), an expired one, one for another site, and a
/// custom-data item of "another plugin".
fn setup_vault() -> (Arc<Vault>, String) {
    let v = Vault::open(
        fixture("k40_argon2d_aes_pw_recyclebin.kdbx"),
        password(MASTER),
        None,
    )
    .unwrap();
    assert!(
        v.set_database_custom_data(UNKNOWN_KEY, Some("keep-me"), NOW)
            .unwrap()
    );
    let live = add_login(
        &v,
        "https://example.com/login",
        "alice",
        SENTINEL_PASSWORD,
        vec![],
    );
    let binned = add_login(&v, "https://example.com/", "binned-user", "binned-pw", vec![]);
    let deleted = v.apply(Command::DeleteEntry { entry_id: binned }, NOW).unwrap();
    assert_eq!(deleted.deletion, Some(kpz_ffi::DeletionKind::MovedToRecycleBin));
    add_login(
        &v,
        "https://example.com/",
        "expired-user",
        "expired-pw",
        vec![EntryEdit::SetExpiry {
            expires_at: Some(NOW - 1000),
        }],
    );
    add_login(&v, "https://other.test/", "mallory", "other-pw", vec![]);
    (v, live)
}

fn save_and_reopen(v: &Vault) -> Arc<Vault> {
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();
    Vault::open(bytes, password(MASTER), None).unwrap()
}

fn connect(v: &Arc<Vault>, host: &Arc<Host>) -> Arc<BrowserConnection> {
    BrowserConnection::new(Some(v.clone()), host.clone()).unwrap()
}

fn get_logins(c: &mut Client, conn: &BrowserConnection, url: &str) -> (Value, Option<Value>) {
    let keys = c.keys("laptop");
    c.call(conn, "get-logins", json!({"url": url, "keys": keys}))
}

// ---------------------------------------------------------------- tests

#[test]
fn pair_test_associate_and_get_logins_skip_recycle_bin_expired_and_other_sites() {
    let (v, live) = setup_vault();
    let host = Host::new(Some("laptop"), true);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);

    let a = c.associate(&conn);
    assert_eq!(a["success"], "true");
    assert_eq!(a["id"], "laptop");
    assert_eq!(host.0.lock().unwrap().pairing_asks, 1);
    assert_eq!(host.0.lock().unwrap().saves, 1);

    // A second connection (a browser restart): same identity key, test-associate.
    let conn2 = connect(&v, &host);
    let mut c2 = Client::new(8, 107);
    c2.key_exchange(&conn2);
    assert_eq!(c2.test_associate(&conn2, "laptop")["success"], "true");
    let conn_wrong = connect(&v, &host);
    let mut wrong = Client::new(9, 99);
    wrong.key_exchange(&conn_wrong);
    let (outer, inner) = wrong.call(
        &conn_wrong,
        "test-associate",
        json!({"id": "laptop", "key": B64.encode(wrong.id_key())}),
    );
    assert!(inner.is_none_or(|i| i["success"] != "true"));
    assert!(outer.to_string().contains("errorCode") || outer.get("message").is_some());

    let (_, g) = get_logins(&mut c2, &conn2, "https://Example.com/signin");
    let g = g.unwrap();
    assert_eq!(g["count"], "1");
    assert_eq!(g["entries"][0]["login"], "alice");
    assert_eq!(g["entries"][0]["password"], SENTINEL_PASSWORD);
    assert_eq!(g["entries"][0]["uuid"], live);
    assert_eq!(g["entries"][0]["group"], "Root");
    assert!(g["entries"][0].get("expired").is_none());
    let consents = host.0.lock().unwrap().consents.clone();
    assert_eq!(
        consents,
        vec![(
            BrowserConsentKind::Fill,
            "https://example.com".into(),
            "laptop".into()
        )]
    );

    // Another site's entry is not offered for this one, and vice versa.
    let (_, g) = get_logins(&mut c2, &conn2, "https://other.test/");
    assert_eq!(g.unwrap()["entries"][0]["login"], "mallory");
    let (_, g) = get_logins(&mut c2, &conn2, "https://nothing.invalid/");
    assert_eq!(g.unwrap()["count"], "0");
    // Nobody is asked about a site without a login.
    assert_eq!(host.0.lock().unwrap().consents.len(), 2);

    // The core matcher sees the recycle-bin entry too, so the exclusion is ours to prove.
    let with_bin = v
        .match_url(
            "https://example.com/".into(),
            MatchOptions {
                include_recycle_bin: true,
                min_level: None,
            },
        )
        .unwrap();
    assert!(with_bin.len() >= 3);
}

#[test]
fn consent_denied_returns_nothing_and_changes_nothing() {
    let (v, _) = setup_vault();
    let host = Host::new(Some("laptop"), false);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    assert_eq!(c.associate(&conn)["success"], "true"); // pairing is its own question
    let before = v.revision().unwrap();

    let keys = c.keys("laptop");
    let req = json!({"url": "https://example.com/", "keys": keys});
    let (outer, inner) = c.call(&conn, "get-logins", req);
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 15);
    let text = outer.to_string();
    assert!(!text.contains(SENTINEL_PASSWORD) && !text.contains("alice"));

    let (outer, _) = c.call(
        &conn,
        "set-login",
        json!({"url": "https://example.com/", "id": "laptop", "login": "bob", "password": "pw",
               "group": "", "groupUuid": "", "uuid": ""}),
    );
    assert_eq!(outer["errorCode"], 15);
    assert_eq!(v.revision().unwrap(), before);
    assert!(
        v.entries("bob".into(), SearchOptions::default())
            .unwrap()
            .is_empty(),
        "a refused save must not create an entry"
    );
}

#[test]
fn pairing_denied_stores_nothing() {
    let (v, _) = setup_vault();
    let host = Host::new(None, true);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    let before = v.revision().unwrap();
    let (outer, inner) = c.call(
        &conn,
        "associate",
        json!({"key": B64.encode(c.secret.public_key().as_bytes()), "idKey": B64.encode(c.id_key())}),
    );
    assert!(inner.is_none());
    assert!(outer.get("errorCode").is_some());
    assert_eq!(v.revision().unwrap(), before);
    assert_eq!(host.0.lock().unwrap().saves, 0);
    assert_eq!(v.database_custom_data("KPXC_BROWSER_laptop").unwrap(), None);
}

#[test]
fn association_survives_save_and_reopen_and_unknown_custom_data_is_kept() {
    let (v, _) = setup_vault();
    let host = Host::new(Some("laptop"), true);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    c.associate(&conn);

    let stored = v.database_custom_data("KPXC_BROWSER_laptop").unwrap().unwrap();
    assert_eq!(B64.decode(stored).unwrap(), c.id_key());

    let reopened = save_and_reopen(&v);
    assert_eq!(
        reopened.database_custom_data(UNKNOWN_KEY).unwrap().as_deref(),
        Some("keep-me")
    );
    assert!(
        reopened
            .database_custom_data("KPXC_BROWSER_laptop")
            .unwrap()
            .is_some()
    );

    // The reopened database still recognises the paired browser, and answers.
    let conn3 = connect(&reopened, &host);
    let mut c3 = Client::new(11, 107);
    c3.key_exchange(&conn3);
    assert_eq!(c3.test_associate(&conn3, "laptop")["success"], "true");
    let (_, g) = get_logins(&mut c3, &conn3, "https://example.com/");
    assert_eq!(g.unwrap()["entries"][0]["login"], "alice");
}

#[test]
fn pairing_ends_undo_so_it_cannot_be_undone_away_and_a_name_is_not_taken_over() {
    let (v, _) = setup_vault();
    let host = Host::new(Some("laptop"), true);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    c.associate(&conn);
    assert!(!v.undo_state().unwrap().can_undo);

    // A second browser asks for the same name with another key: it gets a number, the first
    // stays. The same browser again keeps its name.
    let conn2 = connect(&v, &host);
    let mut other = Client::new(8, 120);
    other.key_exchange(&conn2);
    for _ in 0..2 {
        let (_, inner) = other.call(
            &conn2,
            "associate",
            json!({"key": B64.encode(other.secret.public_key().as_bytes()), "idKey": B64.encode(other.id_key())}),
        );
        assert_eq!(inner.unwrap()["id"], "laptop 2");
    }
    let second = v.database_custom_data("KPXC_BROWSER_laptop 2").unwrap().unwrap();
    assert_eq!(B64.decode(second).unwrap(), other.id_key());
    assert!(v.database_custom_data("KPXC_BROWSER_laptop 3").unwrap().is_none());
    let stored = v.database_custom_data("KPXC_BROWSER_laptop").unwrap().unwrap();
    assert_eq!(B64.decode(stored).unwrap(), c.id_key());
}

#[test]
fn set_login_creates_and_updates_entries_that_survive_save_and_reopen() {
    let (v, live) = setup_vault();
    let host = Host::new(Some("laptop"), true);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    c.associate(&conn);
    let saves_before = host.0.lock().unwrap().saves;

    let r = c
        .call(
            &conn,
            "set-login",
            json!({"url": "https://new.example.org/login", "submitUrl": "https://new.example.org/go",
                   "id": "laptop", "login": "bob", "password": "bob-pw",
                   "group": "", "groupUuid": "", "uuid": ""}),
        )
        .1
        .unwrap();
    assert_eq!(r["success"], "true");
    assert_eq!(host.0.lock().unwrap().saves, saves_before + 1);
    assert!(v.undo_state().unwrap().can_undo);

    // Update alice's password (an entry of this site), once with the same values (no change).
    let r = c
        .call(
            &conn,
            "set-login",
            json!({"url": "https://example.com/login", "id": "laptop", "login": "alice",
                   "password": "alice-new", "group": "", "groupUuid": "", "uuid": live}),
        )
        .1
        .unwrap();
    assert_eq!(r["success"], "true");
    let revision = v.revision().unwrap();
    c.call(
        &conn,
        "set-login",
        json!({"url": "https://example.com/login", "id": "laptop", "login": "alice",
               "password": "alice-new", "group": "", "groupUuid": "", "uuid": live}),
    );
    assert_eq!(
        v.revision().unwrap(),
        revision,
        "an identical update is not a change"
    );

    // An update naming an entry of another site is refused.
    let (outer, _) = c.call(
        &conn,
        "set-login",
        json!({"url": "https://new.example.org/", "id": "laptop", "login": "x", "password": "y",
               "group": "", "groupUuid": "", "uuid": live}),
    );
    assert!(outer.get("errorCode").is_some());

    let reopened = save_and_reopen(&v);
    let found = reopened
        .match_url("https://new.example.org/".into(), MatchOptions::default())
        .unwrap();
    assert_eq!(found.len(), 1);
    let detail = reopened.entry(found[0].entry_id.clone()).unwrap();
    assert_eq!(detail.user_name.as_deref(), Some("bob"));
    assert_eq!(
        detail.group_path.last().map(String::as_str),
        Some("Browser Passwords")
    );
    assert_eq!(
        reopened.reveal(detail.id, "Password".into()).unwrap(),
        b"bob-pw".to_vec()
    );
    assert_eq!(
        reopened.reveal(live.clone(), "Password".into()).unwrap(),
        b"alice-new".to_vec()
    );
    assert_eq!(reopened.entry(live).unwrap().history_count, 1);
}

#[test]
fn generate_totp_lock_and_locked_vault() {
    let (v, _) = setup_vault();
    let totp_entry = add_login(
        &v,
        "https://example.com/",
        "carol",
        "carol-pw",
        vec![set("otp", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP")],
    );
    let host = Host::new(Some("laptop"), true);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    c.associate(&conn);

    let g = c.call(&conn, "generate-password", json!({})).1.unwrap();
    let pw = g["password"].as_str().unwrap();
    assert_eq!(pw.len(), 20);
    let t = c
        .call(
            &conn,
            "get-totp",
            json!({"uuid": totp_entry, "url": "https://example.com/"}),
        )
        .1
        .unwrap();
    let code = t["totp"].as_str().unwrap();
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(
        host.0.lock().unwrap().consents.last().unwrap().0,
        BrowserConsentKind::Totp
    );

    let (outer, _) = c.call(&conn, "lock-database", json!({}));
    assert_eq!(outer["errorCode"], 1);
    // The app decides when to lock (it saves first); the FFI only asks.
    assert!(!v.is_locked());
    assert_eq!(host.0.lock().unwrap().locks, 1);
    v.lock();

    // Locked: the protocol's "database not opened" answer, nothing else.
    let (outer, inner) = c.call(&conn, "get-databasehash", json!({}));
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 1);
    let (outer, inner) = get_logins(&mut c, &conn, "https://example.com/");
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 1);
}

#[test]
fn garbage_input_is_an_error_reply() {
    let (v, _) = setup_vault();
    let conn = connect(&v, &Host::new(None, false));
    let r: Value = serde_json::from_slice(&conn.handle(b"\xff\x00 not json".to_vec())).unwrap();
    assert!(r.get("errorCode").is_some());
}

#[test]
fn associations_are_listed_and_revoked_and_the_browser_is_then_refused() {
    let (v, _) = setup_vault();
    assert!(v.browser_associations().unwrap().is_empty());
    let host = Host::new(Some("laptop"), true);
    let conn = connect(&v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    c.associate(&conn);
    assert_eq!(v.browser_associations().unwrap(), vec!["laptop".to_owned()]);

    let before = v.revision().unwrap();
    assert!(v.revoke_browser_association("laptop".into(), NOW).unwrap());
    assert!(v.revision().unwrap() > before);
    assert!(v.browser_associations().unwrap().is_empty());
    // Other custom data is untouched; revoking again changes nothing.
    assert_eq!(
        v.database_custom_data(UNKNOWN_KEY).unwrap().as_deref(),
        Some("keep-me")
    );
    assert!(!v.revoke_browser_association("laptop".into(), NOW).unwrap());

    // The paired browser's next request no longer works.
    let conn2 = connect(&v, &host);
    let mut c2 = Client::new(7, 107);
    c2.key_exchange(&conn2);
    let (outer, inner) = c2.call(
        &conn2,
        "test-associate",
        json!({"id": "laptop", "key": B64.encode(c2.id_key())}),
    );
    assert!(
        inner.is_none()
            || inner
                .as_ref()
                .is_some_and(|i| i.get("success").is_none_or(|s| s != "true"))
    );
    let _ = outer;
}

#[test]
#[cfg(unix)] // The socket is the Mac app's (Unix domain socket); Windows joins paths with `\`.
fn socket_path_is_in_the_container_and_refused_when_too_long() {
    let p = kpz_ffi::browser_socket_path("/tmp/g".into()).unwrap();
    assert_eq!(p, "/tmp/g/kpz-b.sock");
    assert!(kpz_ffi::browser_socket_path(format!("/{}", "x".repeat(120))).is_none());
}

// ---------------------------------------------------------------- review fixes

fn paired(v: &Arc<Vault>) -> (Arc<Host>, Arc<BrowserConnection>, Client) {
    let host = Host::new(Some("laptop"), true);
    let conn = connect(v, &host);
    let mut c = Client::new(7, 107);
    c.key_exchange(&conn);
    assert_eq!(c.associate(&conn)["success"], "true");
    (host, conn, c)
}

#[test]
fn a_fill_is_limited_to_the_host_the_consent_names() {
    let (v, _) = setup_vault();
    add_login(&v, "https://bank.example.com/", "banker", "bank-pw", vec![]);
    add_login(&v, "https://blog.example.com/", "blogger", "blog-pw", vec![]);
    add_login(
        &v,
        "https://blog.example.com:8443/",
        "other-port",
        "port-pw",
        vec![],
    );
    let (host, conn, mut c) = paired(&v);

    let (_, g) = get_logins(&mut c, &conn, "https://blog.example.com/post");
    let g = g.unwrap();
    let logins: Vec<&str> = g["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["login"].as_str().unwrap())
        .collect();
    assert_eq!(logins, ["blogger"]);
    assert_eq!(host.0.lock().unwrap().consents[0].1, "https://blog.example.com");

    // The parent domain does not release its subdomains either.
    let (_, g) = get_logins(&mut c, &conn, "https://example.com/");
    let g = g.unwrap();
    assert_eq!(g["count"], "1");
    assert_eq!(g["entries"][0]["login"], "alice");
}

#[test]
fn a_saved_reference_is_refused_and_an_existing_one_fills_as_literal_text() {
    let (v, _) = setup_vault();
    add_login(&v, "https://bank.test/", "Bank", "bank-secret", vec![]);
    // An entry that already holds a reference (made by a page before the fix, or by hand).
    let sneaky = add_login(&v, "https://evil.test/", "sneaky", "{REF:P@T:Bank}", vec![]);
    let (_host, conn, mut c) = paired(&v);

    let (_, g) = get_logins(&mut c, &conn, "https://evil.test/");
    let g = g.unwrap();
    assert_eq!(g["entries"][0]["password"], "{REF:P@T:Bank}");
    assert!(!g.to_string().contains("bank-secret"));

    // A page cannot save one.
    let (outer, inner) = c.call(
        &conn,
        "set-login",
        json!({"url": "https://evil2.test/", "id": "laptop", "login": "x",
               "password": "{ref:p@t:Bank}", "uuid": ""}),
    );
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 17);
    let (outer, _) = c.call(
        &conn,
        "set-login",
        json!({"url": "https://evil.test/", "id": "laptop", "login": "sneaky",
               "password": "{REF:P@T:Bank}", "uuid": sneaky}),
    );
    assert_eq!(outer["errorCode"], 17);
    let (_, g) = get_logins(&mut c, &conn, "https://evil2.test/");
    assert_eq!(g.unwrap()["count"], "0");
}

#[test]
fn a_code_is_bound_to_the_site_and_the_entry() {
    let (v, _) = setup_vault();
    let bank = add_login(
        &v,
        "https://bank.example.com/",
        "banker",
        "bank-pw",
        vec![set("otp", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP")],
    );
    let (host, conn, mut c) = paired(&v);

    // An entry without a website: nothing to name in the question, so nothing is asked.
    let loose = add_login(&v, "", "x", "y", vec![]);
    let (outer, _) = c.call(&conn, "get-totp", json!({"uuid": loose}));
    assert_eq!(outer["errorCode"], 8);
    assert!(host.0.lock().unwrap().consents.is_empty());

    // Another site of the same registrable domain, or another domain: no code.
    for url in ["https://blog.example.com/", "https://other.test/"] {
        let (outer, inner) = c.call(&conn, "get-totp", json!({"uuid": bank, "url": url}));
        assert!(inner.is_none(), "{url}");
        assert_eq!(outer["errorCode"], 16, "{url}");
    }
    // The consent named the requested site each time.
    assert_eq!(host.0.lock().unwrap().consents[0].1, "https://blog.example.com");

    // The right site gets it.
    let (_, t) = c.call(
        &conn,
        "get-totp",
        json!({"uuid": bank, "url": "https://bank.example.com/x"}),
    );
    assert_eq!(t.unwrap()["totp"].as_str().unwrap().len(), 6);

    // The extension names the entry alone: the question then names the entry's own site.
    let bare = add_login(
        &v,
        "shop.example.com",
        "buyer",
        "shop-pw",
        vec![set("otp", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP")],
    );
    let (_, t) = c.call(&conn, "get-totp", json!({"uuid": bare}));
    assert_eq!(t.unwrap()["totp"].as_str().unwrap().len(), 6);
    assert_eq!(
        host.0.lock().unwrap().consents.last().unwrap().1,
        "https://shop.example.com"
    );
    // Its login says that there is a code, and not what it is.
    let (_, g) = get_logins(&mut c, &conn, "https://shop.example.com/");
    assert_eq!(g.unwrap()["entries"][0]["totp"], "1");
}

#[test]
fn a_connection_made_while_locked_gets_the_database_later() {
    let (v, _) = setup_vault();
    let (_, _, mut c) = paired(&v);
    let locked = Host::new(None, false);
    let conn = BrowserConnection::new(None, locked.clone()).unwrap();
    c.key_exchange(&conn);
    for (action, inner) in [
        ("get-databasehash", json!({})),
        ("generate-password", json!({})),
        (
            "get-logins",
            json!({"url": "https://example.com/", "keys": c.keys("laptop")}),
        ),
    ] {
        let (outer, inner) = c.call(&conn, action, inner);
        assert!(inner.is_none());
        assert_eq!(outer["errorCode"], 1);
    }
    let asked = locked.0.lock().unwrap();
    assert_eq!((asked.consents.len(), asked.pairing_asks, asked.locks), (0, 0, 0));
    drop(asked);
    let host = Host::new(None, true);
    conn.attach(Some(v.clone()), host.clone());
    let (_, g) = get_logins(&mut c, &conn, "https://example.com/");
    assert_ne!(g.unwrap()["count"], "0");
    assert_eq!(host.0.lock().unwrap().consents.len(), 1);
    assert!(locked.0.lock().unwrap().consents.is_empty());
}

#[test]
fn an_answer_until_locked_covers_one_site_one_browser_and_the_entries_it_was_given_for() {
    let (v, _) = setup_vault();
    add_login(&v, "blog.example.com", "blogger", "blog-pw", vec![]);
    let (host, conn, mut c) = paired(&v);
    let asked = || host.0.lock().unwrap().consents.len();
    host.0.lock().unwrap().until_locked = true;

    let count = |g: Option<Value>| g.unwrap()["count"].as_str().unwrap().to_owned();
    assert_eq!(
        count(get_logins(&mut c, &conn, "https://blog.example.com/a").1),
        "1"
    );
    assert_eq!(
        count(get_logins(&mut c, &conn, "https://blog.example.com/b?c").1),
        "1"
    );
    assert_eq!(asked(), 1);
    // The browser restarts its helper often: the answer belongs to the open database.
    let conn = connect(&v, &host);
    c.key_exchange(&conn);
    assert_eq!(
        count(get_logins(&mut c, &conn, "https://blog.example.com/").1),
        "1"
    );
    assert_eq!(asked(), 1);
    // A desktop save or merge puts another vault in the place of this one; that is no lock.
    #[cfg(feature = "desktop-edit")]
    {
        let next = v.edit_snapshot().unwrap();
        let conn = connect(&next, &host);
        c.key_exchange(&conn);
        assert_eq!(
            count(get_logins(&mut c, &conn, "https://blog.example.com/").1),
            "1"
        );
        let disk = next.save(Default::default(), None).unwrap();
        let (merged, _) = next.merged_for_save(&disk, 1_800_000_000).unwrap();
        let conn = connect(&merged, &host);
        c.key_exchange(&conn);
        assert_eq!(
            count(get_logins(&mut c, &conn, "https://blog.example.com/").1),
            "1"
        );
        assert_eq!(asked(), 1);
    }
    let conn = connect(&v, &host);
    c.key_exchange(&conn);

    // Another site, another port, and another kind of request ask.
    host.0.lock().unwrap().until_locked = false;
    get_logins(&mut c, &conn, "https://example.com/");
    assert_eq!(asked(), 2);
    get_logins(&mut c, &conn, "https://blog.example.com:444/");
    assert_eq!(asked(), 3);
    host.0.lock().unwrap().until_locked = true;
    let save = json!({"url": "https://blog.example.com/", "id": "laptop", "login": "new",
                      "password": "pw", "group": "", "groupUuid": "", "uuid": ""});
    // Every save asks, and the entry it made was not part of the answer above.
    c.call(&conn, "set-login", save.clone());
    assert_eq!(asked(), 4);
    host.0.lock().unwrap().allow = false;
    let (outer, _) = c.call(&conn, "set-login", save);
    assert_eq!(outer["errorCode"], 15);
    assert_eq!(asked(), 5);
    let keys = c.keys("laptop");
    let (outer, _) = c.call(
        &conn,
        "get-logins",
        json!({"url": "https://blog.example.com/", "keys": keys}),
    );
    assert_eq!(outer["errorCode"], 15);
    assert_eq!(asked(), 6);

    // Revoking the pairing takes its answers along, also for a pairing of the same name.
    host.0.lock().unwrap().allow = true;
    get_logins(&mut c, &conn, "https://blog.example.com/");
    get_logins(&mut c, &conn, "https://blog.example.com/");
    assert_eq!(asked(), 7);
    assert!(v.revoke_browser_association("laptop".into(), 1).unwrap());
    assert_eq!(c.associate(&conn)["success"], "true");
    get_logins(&mut c, &conn, "https://blog.example.com/");
    assert_eq!(asked(), 8);
}

#[test]
fn a_login_saved_with_or_without_www_fills_on_both() {
    let (v, _) = setup_vault();
    add_login(&v, "https://www.shop.test/", "with", "pw1", vec![]);
    add_login(&v, "https://bare.test/", "without", "pw2", vec![]);
    add_login(&v, "https://github.io/", "shared", "pw3", vec![]);
    add_login(&v, "https://app.bare.test/", "sub", "pw4", vec![]);
    let (host, conn, mut c) = paired(&v);
    let mut logins = |url: &str| -> Vec<String> {
        let (_, g) = get_logins(&mut c, &conn, url);
        let g = g.unwrap();
        let entries = g["entries"].as_array().unwrap();
        entries
            .iter()
            .map(|e| e["login"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(logins("https://shop.test/a"), ["with"]);
    assert_eq!(logins("https://www.bare.test/"), ["without"]);
    // The question names the page the browser is on.
    assert_eq!(host.0.lock().unwrap().consents[1].1, "https://www.bare.test");
    // Other subdomains stay apart, and so does a name under a shared suffix.
    assert_eq!(logins("https://app.bare.test/"), ["sub"]);
    assert!(logins("https://other.bare.test/").is_empty());
    assert!(logins("https://www.github.io/").is_empty());
}
