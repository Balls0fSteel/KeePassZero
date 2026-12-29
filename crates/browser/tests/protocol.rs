//! Protocol tests against a second, independent client built straight on `crypto_box`
//! (it shares no code with the crate's own envelope).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::collections::HashMap;
use std::io::Cursor;

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use crypto_box::{Nonce, PublicKey, SalsaBox, SecretKey, aead::Aead};
use kpz_browser::framing::{self, FrameError, MAX_MESSAGE};
use kpz_browser::*;
use serde_json::{Value, json};
use zeroize::Zeroizing;

// ---------------------------------------------------------------- fake app

#[derive(Default)]
struct FakeApp {
    locked: bool,
    assoc: HashMap<String, [u8; 32]>,
    pairing: Option<String>, // Some(name) = allow
    consent: Option<bool>,   // None = deny
    consent_log: Vec<(ConsentKind, String, String)>,
    saved: Vec<(String, String, String)>,
    lock_called: bool,
    codes: bool,            // the login has a one-time code
    site: Option<String>,   // the address stored in every entry
    code_urls: Vec<String>, // the pages codes were given for
    unlock_asked: usize,
}

impl BrowserApp for FakeApp {
    fn database_identity(&self) -> Option<Vec<u8>> {
        (!self.locked).then(|| b"db-one".to_vec())
    }
    fn association(&self, name: &str) -> Option<[u8; 32]> {
        self.assoc.get(name).copied()
    }
    fn request_pairing(&mut self, _k: &[u8; 32]) -> PairingDecision {
        match &self.pairing {
            Some(name) => PairingDecision::Allow { name: name.clone() },
            None => PairingDecision::Deny,
        }
    }
    fn store_association(&mut self, name: &str, k: [u8; 32]) -> Result<(), AppError> {
        self.assoc.insert(name.to_owned(), k);
        Ok(())
    }
    fn consent(&mut self, r: &ConsentRequest<'_>) -> Consent {
        self.consent_log
            .push((r.kind, r.site.to_owned(), r.association.to_owned()));
        if self.consent == Some(true) {
            Consent::Allow
        } else {
            Consent::Deny
        }
    }
    fn has_logins(&self, url: &str) -> Result<bool, AppError> {
        Ok(!url.contains("nothing.example"))
    }
    fn find_logins(&mut self, url: &str, _s: Option<&str>) -> Result<Vec<Login>, AppError> {
        assert!(url.starts_with("https://"));
        Ok(vec![Login {
            uuid: "u-1".into(),
            name: "Example".into(),
            login: "alice".into(),
            password: Zeroizing::new("hunter2".into()),
            group: "Shops".into(),
            expired: false,
            has_code: self.codes,
        }])
    }
    fn save_login(&mut self, l: &SaveLogin) -> Result<(), AppError> {
        self.saved
            .push((l.url.clone(), l.login.clone(), l.password.to_string()));
        Ok(())
    }
    fn generate_password(&mut self) -> Result<Zeroizing<String>, AppError> {
        Ok(Zeroizing::new("generated-pw".into()))
    }
    fn totp(&mut self, url: &str, _u: &str) -> Result<Zeroizing<String>, AppError> {
        assert!(url.starts_with("https://"));
        self.code_urls.push(url.to_owned());
        Ok(Zeroizing::new("123456".into()))
    }
    fn entry_site(&self, _u: &str) -> Option<String> {
        self.site.clone()
    }
    fn unlock_requested(&mut self) {
        self.unlock_asked += 1;
    }
    fn lock(&mut self) {
        self.lock_called = true;
        self.locked = true;
    }
}

// ---------------------------------------------------------------- independent client

struct Client {
    secret: SecretKey,
    host: Option<PublicKey>,
    id: String,
    id_secret: SecretKey,
    counter: u8,
}

fn nonce(seed: u8, n: u8) -> [u8; 24] {
    let mut a = [seed; 24];
    a[23] = n;
    a
}

impl Client {
    fn new(seed: u8) -> Self {
        Client {
            secret: SecretKey::from([seed; 32]),
            host: None,
            id: "client-id-0123456789".into(),
            id_secret: SecretKey::from([seed.wrapping_add(100); 32]),
            counter: 0,
        }
    }
    fn id_key(&self) -> [u8; 32] {
        *self.id_secret.public_key().as_bytes()
    }
    fn key_exchange(&mut self, s: &mut Session, app: &mut FakeApp) {
        let n = nonce(1, 0);
        let req = json!({
            "action": "change-public-keys",
            "publicKey": B64.encode(self.secret.public_key().as_bytes()),
            "nonce": B64.encode(n),
            "clientID": self.id,
        });
        let r: Value = serde_json::from_slice(&s.handle(app, &serde_json::to_vec(&req).unwrap())).unwrap();
        assert_eq!(r["success"], "true");
        let pk: [u8; 32] = B64
            .decode(r["publicKey"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        self.host = Some(PublicKey::from(pk));
        let rn: [u8; 24] = B64
            .decode(r["nonce"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let mut expect = n;
        expect[0] = expect[0].wrapping_add(1);
        assert_eq!(rn, expect);
    }
    fn bx(&self) -> SalsaBox {
        SalsaBox::new(self.host.as_ref().unwrap(), &self.secret)
    }
    fn build(&mut self, action: &str, inner: Value, n: [u8; 24]) -> Vec<u8> {
        let mut inner = inner;
        inner["action"] = json!(action);
        let c = self
            .bx()
            .encrypt(&Nonce::from(n), serde_json::to_vec(&inner).unwrap().as_slice())
            .unwrap();
        serde_json::to_vec(&json!({
            "action": action, "message": B64.encode(c), "nonce": B64.encode(n), "clientID": self.id,
        }))
        .unwrap()
    }
    /// Send an encrypted request with a fresh nonce; return (outer, decrypted inner if any).
    fn call(
        &mut self,
        s: &mut Session,
        app: &mut FakeApp,
        action: &str,
        inner: Value,
    ) -> (Value, Option<Value>) {
        self.counter += 1;
        let n = nonce(2, self.counter);
        let bytes = self.build(action, inner, n);
        self.read_reply(&s.handle(app, &bytes), n)
    }
    fn read_reply(&self, bytes: &[u8], sent: [u8; 24]) -> (Value, Option<Value>) {
        let outer: Value = serde_json::from_slice(bytes).unwrap();
        let Some(msg) = outer.get("message") else {
            return (outer, None);
        };
        let rn: [u8; 24] = B64
            .decode(outer["nonce"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        // The reply nonce is the request nonce plus one (little-endian).
        let mut expect = sent;
        for b in &mut expect {
            let (v, c) = b.overflowing_add(1);
            *b = v;
            if !c {
                break;
            }
        }
        assert_eq!(rn, expect);
        let plain = self
            .bx()
            .decrypt(
                &Nonce::from(rn),
                B64.decode(msg.as_str().unwrap()).unwrap().as_slice(),
            )
            .unwrap();
        let inner: Value = serde_json::from_slice(&plain).unwrap();
        (outer, Some(inner))
    }
    fn associate(&mut self, s: &mut Session, app: &mut FakeApp) -> Value {
        let inner = json!({
            "key": B64.encode(self.secret.public_key().as_bytes()),
            "idKey": B64.encode(self.id_key()),
        });
        self.call(s, app, "associate", inner).1.unwrap()
    }
    fn keys(&self, name: &str) -> Value {
        json!([{ "id": name, "key": B64.encode(self.id_key()) }])
    }
}

fn setup(consent: bool) -> (Session, FakeApp, Client) {
    let mut s = Session::with_keys(kpz_browser::crypto::KeyPair::from_secret_bytes([9; 32]));
    let mut app = FakeApp {
        pairing: Some("laptop".into()),
        consent: Some(consent),
        ..FakeApp::default()
    };
    let mut c = Client::new(7);
    c.key_exchange(&mut s, &mut app);
    (s, app, c)
}

// ---------------------------------------------------------------- framing

#[test]
fn framing_round_trip() {
    let mut buf = Vec::new();
    framing::write_message(&mut buf, b"{\"a\":1}").unwrap();
    framing::write_message(&mut buf, b"").unwrap();
    assert_eq!(&buf[..4], &7u32.to_ne_bytes());
    let mut r = Cursor::new(buf);
    assert_eq!(framing::read_message(&mut r).unwrap().unwrap(), b"{\"a\":1}");
    assert_eq!(framing::read_message(&mut r).unwrap().unwrap(), b"");
    assert!(framing::read_message(&mut r).unwrap().is_none());
}

#[test]
fn framing_refuses_oversized_before_allocating() {
    let announced = ((MAX_MESSAGE + 1) as u32).to_ne_bytes();
    let mut r = Cursor::new(announced.to_vec());
    assert!(matches!(framing::read_message(&mut r), Err(FrameError::TooLarge)));
    let huge = u32::MAX.to_ne_bytes();
    assert!(matches!(
        framing::read_message(&mut Cursor::new(huge.to_vec())),
        Err(FrameError::TooLarge)
    ));
    assert!(matches!(
        framing::write_message(&mut Vec::new(), &vec![0u8; MAX_MESSAGE + 1]),
        Err(FrameError::TooLarge)
    ));
    // Exactly the limit is fine.
    let mut buf = Vec::new();
    framing::write_message(&mut buf, &vec![b'x'; MAX_MESSAGE]).unwrap();
    assert_eq!(
        framing::read_message(&mut Cursor::new(buf))
            .unwrap()
            .unwrap()
            .len(),
        MAX_MESSAGE
    );
}

#[test]
fn framing_truncated() {
    let mut r = Cursor::new(vec![1u8, 0]);
    assert!(matches!(
        framing::read_message(&mut r),
        Err(FrameError::Truncated)
    ));
    let mut b = 5u32.to_ne_bytes().to_vec();
    b.extend_from_slice(b"ab");
    assert!(matches!(
        framing::read_message(&mut Cursor::new(b)),
        Err(FrameError::Truncated)
    ));
}

// ---------------------------------------------------------------- envelope

#[test]
fn envelope_round_trip_database_hash() {
    let (mut s, mut app, mut c) = setup(true);
    let (_, inner) = c.call(&mut s, &mut app, "get-databasehash", json!({}));
    let inner = inner.unwrap();
    assert_eq!(inner["action"], "hash");
    assert_eq!(inner["hash"].as_str().unwrap().len(), 64);
    assert_eq!(inner["version"], PROTOCOL_VERSION);
}

#[test]
fn replayed_nonce_refused() {
    let (mut s, mut app, mut c) = setup(true);
    let n = nonce(3, 1);
    let bytes = c.build("get-databasehash", json!({}), n);
    let first: Value = serde_json::from_slice(&s.handle(&mut app, &bytes)).unwrap();
    assert!(first.get("message").is_some());
    let second: Value = serde_json::from_slice(&s.handle(&mut app, &bytes)).unwrap();
    assert!(second.get("message").is_none());
    assert_eq!(second["errorCode"], 4);
}

#[test]
fn reflected_response_nonce_refused() {
    let (mut s, mut app, mut c) = setup(true);
    let n = nonce(3, 1);
    let bytes = c.build("get-databasehash", json!({}), n);
    let _ = s.handle(&mut app, &bytes);
    let mut reply_nonce = n;
    reply_nonce[0] = reply_nonce[0].wrapping_add(1);
    let again = c.build("get-databasehash", json!({}), reply_nonce);
    let r: Value = serde_json::from_slice(&s.handle(&mut app, &again)).unwrap();
    assert_eq!(r["errorCode"], 4);
}

#[test]
fn wrong_nonce_and_wrong_key_refused() {
    let (mut s, mut app, mut c) = setup(true);
    // Encrypted under one nonce, sent with another.
    let bytes = c.build("get-databasehash", json!({}), nonce(4, 1));
    let mut v: Value = serde_json::from_slice(&bytes).unwrap();
    v["nonce"] = json!(B64.encode(nonce(4, 2)));
    let r: Value = serde_json::from_slice(&s.handle(&mut app, &serde_json::to_vec(&v).unwrap())).unwrap();
    assert_eq!(r["errorCode"], 4);
    // Short nonce.
    v["nonce"] = json!(B64.encode([1u8; 5]));
    let r: Value = serde_json::from_slice(&s.handle(&mut app, &serde_json::to_vec(&v).unwrap())).unwrap();
    assert_eq!(r["errorCode"], 4);
    // A different client key, same session.
    let mut other = Client::new(55);
    other.host = c.host;
    other.id = c.id.clone();
    let bytes = other.build("get-databasehash", json!({}), nonce(5, 1));
    let r: Value = serde_json::from_slice(&s.handle(&mut app, &bytes)).unwrap();
    assert_eq!(r["errorCode"], 4);
}

#[test]
fn requests_before_key_exchange_and_wrong_client_id_refused() {
    let mut s = Session::new().unwrap();
    let mut app = FakeApp::default();
    let r: Value = serde_json::from_slice(&s.handle(
        &mut app,
        br#"{"action":"get-databasehash","message":"AA==","nonce":"AA==","clientID":"x"}"#,
    ))
    .unwrap();
    assert_eq!(r["errorCode"], 3);
    let (mut s, mut app, mut c) = setup(true);
    c.id = "another-client".into();
    let (outer, inner) = c.call(&mut s, &mut app, "get-databasehash", json!({}));
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 17);
}

#[test]
fn garbage_and_locked() {
    let (mut s, mut app, mut c) = setup(true);
    let r: Value = serde_json::from_slice(&s.handle(&mut app, b"not json")).unwrap();
    assert_eq!(r["errorCode"], 17);
    app.locked = true;
    let (outer, inner) = c.call(&mut s, &mut app, "get-databasehash", json!({}));
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 1);
    assert_eq!(outer["error"], "Database not opened");
}

#[test]
fn unknown_action_and_action_mismatch() {
    let (mut s, mut app, mut c) = setup(true);
    let (outer, _) = c.call(&mut s, &mut app, "frobnicate", json!({}));
    assert_eq!(outer["errorCode"], 6);
    // Outer says one thing, the sealed payload another.
    let n = nonce(6, 1);
    let mut v: Value = serde_json::from_slice(&c.build("get-databasehash", json!({}), n)).unwrap();
    v["action"] = json!("lock-database");
    let r: Value = serde_json::from_slice(&s.handle(&mut app, &serde_json::to_vec(&v).unwrap())).unwrap();
    assert_eq!(r["errorCode"], 6);
    assert!(!app.lock_called);
}

// ---------------------------------------------------------------- flows

#[test]
fn associate_test_associate_get_logins() {
    let (mut s, mut app, mut c) = setup(true);
    let a = c.associate(&mut s, &mut app);
    assert_eq!(a["id"], "laptop");
    assert_eq!(a["success"], "true");
    assert_eq!(app.assoc["laptop"], c.id_key());

    // A later session on the same app: new key exchange, then test-associate.
    let mut s2 = Session::new().unwrap();
    let mut c2 = Client::new(8);
    c2.id_secret = SecretKey::from(c.id_secret.to_bytes());
    c2.key_exchange(&mut s2, &mut app);
    let t = c2
        .call(
            &mut s2,
            &mut app,
            "test-associate",
            json!({"id": "laptop", "key": B64.encode(c2.id_key())}),
        )
        .1
        .unwrap();
    assert_eq!(t["success"], "true");
    assert_eq!(t["id"], "laptop");

    let keys = c2.keys("laptop");
    let g = c2
        .call(
            &mut s2,
            &mut app,
            "get-logins",
            json!({"url": "https://Example.com/login", "keys": keys}),
        )
        .1
        .unwrap();
    assert_eq!(g["count"], "1");
    assert_eq!(g["entries"][0]["login"], "alice");
    assert_eq!(g["entries"][0]["group"], "Shops");
    assert_eq!(g["entries"][0]["password"], "hunter2");
    assert_eq!(
        app.consent_log,
        vec![(ConsentKind::Fill, "https://example.com".into(), "laptop".into())]
    );
}

#[test]
fn associate_denied_and_wrong_session_key() {
    let (mut s, mut app, mut c) = setup(true);
    app.pairing = None;
    let (outer, inner) = c.call(
        &mut s,
        &mut app,
        "associate",
        json!({"key": B64.encode(c.secret.public_key().as_bytes()), "idKey": B64.encode(c.id_key())}),
    );
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 5);
    assert!(app.assoc.is_empty());

    app.pairing = Some("laptop".into());
    let (outer, _) = c.call(
        &mut s,
        &mut app,
        "associate",
        json!({"key": B64.encode([1u8; 32]), "idKey": B64.encode(c.id_key())}),
    );
    assert_eq!(outer["errorCode"], 5);
    assert!(app.assoc.is_empty());
}

#[test]
fn test_associate_wrong_key_fails() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    let (outer, inner) = c.call(
        &mut s,
        &mut app,
        "test-associate",
        json!({"id": "laptop", "key": B64.encode([3u8; 32])}),
    );
    assert!(inner.is_none());
    assert_eq!(outer["errorCode"], 5);
}

#[test]
fn consent_denied_blocks_fill_save_and_totp() {
    let (mut s, mut app, mut c) = setup(false);
    c.associate(&mut s, &mut app);
    let keys = c.keys("laptop");
    let (o, i) = c.call(
        &mut s,
        &mut app,
        "get-logins",
        json!({"url": "https://example.com/", "keys": keys}),
    );
    assert!(i.is_none());
    assert_eq!(o["errorCode"], 15);
    let (o, _) = c.call(
        &mut s,
        &mut app,
        "set-login",
        json!({"url": "https://example.com/", "id": "laptop", "login": "bob", "password": "pw"}),
    );
    assert_eq!(o["errorCode"], 15);
    assert!(app.saved.is_empty());
    let (o, _) = c.call(
        &mut s,
        &mut app,
        "get-totp",
        json!({"uuid": "u-1", "url": "https://example.com/"}),
    );
    assert_eq!(o["errorCode"], 15);
    assert_eq!(app.consent_log.len(), 3);
}

#[test]
fn revoked_pairing_stops_working() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    let keys = c.keys("laptop");
    let ok = c.call(
        &mut s,
        &mut app,
        "get-logins",
        json!({"url": "https://example.com/", "keys": keys.clone()}),
    );
    assert!(ok.1.is_some());

    app.assoc.remove("laptop"); // the user revokes the pairing

    let (o, i) = c.call(
        &mut s,
        &mut app,
        "get-logins",
        json!({"url": "https://example.com/", "keys": keys}),
    );
    assert!(i.is_none());
    assert_eq!(o["errorCode"], 5);
    let (o, _) = c.call(
        &mut s,
        &mut app,
        "test-associate",
        json!({"id": "laptop", "key": B64.encode(c.id_key())}),
    );
    assert_eq!(o["errorCode"], 5);
    // Even in the session that proved it earlier.
    let (o, _) = c.call(
        &mut s,
        &mut app,
        "set-login",
        json!({"url": "https://example.com/", "id": "laptop", "login": "bob", "password": "pw"}),
    );
    assert_eq!(o["errorCode"], 5);
    let (o, _) = c.call(&mut s, &mut app, "generate-password", json!({}));
    assert_eq!(o["errorCode"], 5);
    assert!(app.saved.is_empty());
}

#[test]
fn unpaired_session_cannot_save_or_generate() {
    let (mut s, mut app, mut c) = setup(true);
    app.assoc.insert("laptop".into(), c.id_key()); // exists, but not proven in this session
    let (o, _) = c.call(
        &mut s,
        &mut app,
        "set-login",
        json!({"url": "https://example.com/", "id": "laptop", "login": "bob", "password": "pw"}),
    );
    assert_eq!(o["errorCode"], 5);
    let (o, _) = c.call(&mut s, &mut app, "generate-password", json!({}));
    assert_eq!(o["errorCode"], 5);
}

#[test]
fn save_generate_totp_lock() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    let r = c
        .call(
            &mut s,
            &mut app,
            "set-login",
            json!({"url": "https://example.com/", "submitUrl": "https://example.com/go", "id": "laptop",
                   "login": "bob", "password": "pw", "group": "", "groupUuid": "", "uuid": ""}),
        )
        .1
        .unwrap();
    assert_eq!(r["success"], "true");
    assert_eq!(
        app.saved,
        vec![("https://example.com/".into(), "bob".into(), "pw".into())]
    );

    let g = c
        .call(&mut s, &mut app, "generate-password", json!({}))
        .1
        .unwrap();
    assert_eq!(g["password"], "generated-pw");
    // The extension types an `entries` list into the page as "[object Object]".
    assert!(g.get("entries").is_none());
    let t = c
        .call(
            &mut s,
            &mut app,
            "get-totp",
            json!({"uuid": "u-1", "url": "https://example.com/"}),
        )
        .1
        .unwrap();
    assert_eq!(t["totp"], "123456");
    assert_eq!(app.consent_log.last().unwrap().0, ConsentKind::Totp);

    let (o, i) = c.call(&mut s, &mut app, "lock-database", json!({}));
    assert!(i.is_none());
    assert_eq!(o["errorCode"], 1);
    assert!(app.lock_called);
}

#[test]
fn bad_urls_refused() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    let keys = c.keys("laptop");
    for url in ["", "javascript:alert(1)", "ftp://x.test/", "https://"] {
        let (o, _) = c.call(
            &mut s,
            &mut app,
            "get-logins",
            json!({"url": url, "keys": keys.clone()}),
        );
        assert_eq!(o["errorCode"], 8, "{url}");
    }
    assert!(app.consent_log.is_empty());
}

#[test]
fn association_value_convention() {
    let key = [5u8; 32];
    let v = encode_association_value(&key);
    assert_eq!(decode_association_value(&v), Some(key));
    assert_eq!(association_custom_data_key("laptop"), "KPXC_BROWSER_laptop");
    assert_eq!(decode_association_value("AAAA"), None);
}

// ---------------------------------------------------------------- review fixes

#[test]
fn repair_under_same_name_with_other_key_loses_rights() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    // The user revokes the pairing and another browser pairs under the same name.
    app.assoc.insert("laptop".into(), [42u8; 32]);
    let (o, _) = c.call(
        &mut s,
        &mut app,
        "set-login",
        json!({"url": "https://example.com/", "id": "laptop", "login": "bob", "password": "pw"}),
    );
    assert_eq!(o["errorCode"], 5);
    let (o, _) = c.call(&mut s, &mut app, "generate-password", json!({}));
    assert_eq!(o["errorCode"], 5);
    let (o, _) = c.call(
        &mut s,
        &mut app,
        "get-totp",
        json!({"uuid": "u-1", "url": "https://example.com/"}),
    );
    assert_eq!(o["errorCode"], 5);
    assert!(app.saved.is_empty());
}

#[test]
fn change_public_keys_keeps_the_nonce_memory() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    // Capture one request and answer it once.
    let n = nonce(3, 1);
    let bytes = c.build("get-databasehash", json!({}), n);
    let first: Value = serde_json::from_slice(&s.handle(&mut app, &bytes)).unwrap();
    assert!(first.get("message").is_some());
    // A new key exchange with the same client key (a new nonce).
    let req = json!({
        "action": "change-public-keys",
        "publicKey": B64.encode(c.secret.public_key().as_bytes()),
        "nonce": B64.encode(nonce(3, 2)),
        "clientID": c.id,
    });
    let r: Value = serde_json::from_slice(&s.handle(&mut app, &serde_json::to_vec(&req).unwrap())).unwrap();
    assert_eq!(r["success"], "true");
    // The captured request must still be refused, and so must a replayed key exchange.
    let again: Value = serde_json::from_slice(&s.handle(&mut app, &bytes)).unwrap();
    assert_eq!(again["errorCode"], 4);
    let r: Value = serde_json::from_slice(&s.handle(&mut app, &serde_json::to_vec(&req).unwrap())).unwrap();
    assert_eq!(r["errorCode"], 4);
}

#[test]
fn a_code_names_the_page_the_login_was_given_to() {
    // The extension's own request: the entry's id and nothing else.
    let ask = json!({"uuid": "u-1"});
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    // Not handed out in this session, and no address in the entry: no site to ask about.
    let (o, _) = c.call(&mut s, &mut app, "get-totp", ask.clone());
    assert_eq!(o["errorCode"], 8);
    assert!(app.consent_log.is_empty());
    // The entry's own address, then.
    app.site = Some("https://own.example".into());
    let t = c.call(&mut s, &mut app, "get-totp", ask.clone()).1.unwrap();
    assert_eq!(t["totp"], "123456");
    // Once the login was given to a page, that page is the site.
    let keys = c.keys("laptop");
    let page = json!({"url": "https://Example.com:8443/x", "keys": keys});
    assert!(c.call(&mut s, &mut app, "get-logins", page).1.is_some());
    assert!(c.call(&mut s, &mut app, "get-totp", ask.clone()).1.is_some());
    // A page that is named is the site, and a bad one is refused.
    let named = json!({"uuid": "u-1", "url": "https://other.example/"});
    assert!(c.call(&mut s, &mut app, "get-totp", named).1.is_some());
    let bad = json!({"uuid": "u-1", "url": "javascript:alert(1)"});
    assert_eq!(c.call(&mut s, &mut app, "get-totp", bad).0["errorCode"], 8);
    let asked: Vec<_> = app
        .consent_log
        .iter()
        .filter(|(kind, ..)| *kind == ConsentKind::Totp)
        .map(|(_, site, name)| (site.as_str(), name.as_str()))
        .collect();
    let sites = [
        "https://own.example",
        "https://example.com:8443",
        "https://other.example",
    ];
    assert_eq!(asked, sites.map(|site| (site, "laptop")));
    let given = [
        "https://own.example",
        "https://Example.com:8443/x",
        "https://other.example/",
    ];
    assert_eq!(app.code_urls, given);
    // Refused by the user: no code.
    app.consent = None;
    let (o, i) = c.call(&mut s, &mut app, "get-totp", ask);
    assert!(i.is_none());
    assert_eq!(o["errorCode"], 15);
    assert_eq!(app.code_urls.len(), 3);
}

#[test]
fn a_login_says_that_it_has_a_code_but_not_the_code() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    for codes in [false, true] {
        app.codes = codes;
        let keys = c.keys("laptop");
        let page = json!({"url": "https://example.com/", "keys": keys});
        let g = c.call(&mut s, &mut app, "get-logins", page).1.unwrap();
        assert_eq!(g["entries"][0].get("totp"), codes.then_some(&json!("1")));
    }
    assert!(app.code_urls.is_empty());
}

#[test]
fn a_click_while_locked_asks_for_the_unlock_window() {
    let (mut s, mut app, mut c) = setup(true);
    app.locked = true;
    for (n, trigger, asked) in [(1, None, 0), (2, Some("false"), 0), (3, Some("true"), 1)] {
        let mut req: Value =
            serde_json::from_slice(&c.build("get-databasehash", json!({}), nonce(9, n))).unwrap();
        if let Some(t) = trigger {
            req["triggerUnlock"] = json!(t);
        }
        req["requestID"] = json!("abcd1234");
        let r: Value =
            serde_json::from_slice(&s.handle(&mut app, &serde_json::to_vec(&req).unwrap())).unwrap();
        assert_eq!(r["errorCode"], 1);
        assert_eq!(r["requestID"], "abcd1234");
        assert_eq!(app.unlock_asked, asked);
    }
    // Open: nothing to ask for.
    app.locked = false;
    let mut req: Value =
        serde_json::from_slice(&c.build("get-databasehash", json!({}), nonce(9, 4))).unwrap();
    req["triggerUnlock"] = json!("true");
    s.handle(&mut app, &serde_json::to_vec(&req).unwrap());
    assert_eq!(app.unlock_asked, 1);
}

#[test]
fn a_login_that_comes_after_the_lock_is_refused() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    app.locked = true;
    let login = json!({"url": "https://example.com/", "id": "laptop", "login": "bob", "password": "made-up"});
    let (outer, inner) = c.call(&mut s, &mut app, "set-login", login);
    assert_eq!(
        (&outer["errorCode"], &outer["action"]),
        (&json!(1), &json!("set-login"))
    );
    assert!(inner.is_none() && app.saved.is_empty());
}

#[test]
fn saving_a_reference_is_refused() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    for (login, password) in [
        ("bob", "{REF:P@T:Bank}"),
        ("bob", "x{ref:p@t:bank}y"),
        ("{Ref:U@T:Bank}", "pw"),
    ] {
        let (o, _) = c.call(
            &mut s,
            &mut app,
            "set-login",
            json!({"url": "https://example.com/", "id": "laptop", "login": login, "password": password}),
        );
        assert_eq!(o["errorCode"], 17);
    }
    assert!(app.saved.is_empty());
    assert!(app.consent_log.is_empty());
}

#[test]
fn consent_site_is_parsed_like_the_matcher() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    let keys = c.keys("laptop");
    // The matcher ends the authority at a backslash, so the host is good.com. // privacy-check: allow
    let g = c
        .call(
            &mut s,
            &mut app,
            "get-logins",
            json!({"url": "https://good.com\\@evil.com/", "keys": keys}), // privacy-check: allow
        )
        .1
        .unwrap();
    assert_eq!(g["success"], "true");
    assert_eq!(app.consent_log[0].1, "https://good.com");
}

#[test]
fn a_site_without_a_login_is_answered_without_a_question() {
    let (mut s, mut app, mut c) = setup(true);
    c.associate(&mut s, &mut app);
    let keys = c.keys("laptop");
    let g = c
        .call(
            &mut s,
            &mut app,
            "get-logins",
            json!({"url": "https://nothing.example/", "keys": keys}),
        )
        .1
        .unwrap();
    assert_eq!(g["count"], "0");
    assert!(app.consent_log.is_empty());
}

#[test]
fn what_the_app_says_unasked_is_plain_json_with_an_action_alone() {
    for (open, action) in [(true, "database-unlocked"), (false, "database-locked")] {
        let said: Value = serde_json::from_slice(kpz_browser::state_message(open)).unwrap();
        assert_eq!(said, json!({ "action": action }));
    }
}
