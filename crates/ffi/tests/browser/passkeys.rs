//! Round trips through the encrypted extension protocol. The website here
//! checks the returned assertion against its original registration.
use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as URL;
use kpz_ffi::PasskeyRegistration;
use p256::ecdsa::{DerSignature, VerifyingKey, signature::Verifier as _};
use sha2::{Digest as _, Sha256};

const RP: &str = "example.com";
const ORIGIN: &str = "https://login.example.com:8443";
const CHALLENGE: &[u8] = &[0xfb; 32];

fn add(v: &Vault, name: &str, handle: &[u8]) -> String {
    v.apply(
        Command::CreatePasskey {
            group_id: Some(v.info().unwrap().root_group_id),
            entry_id: None,
            rp_id: RP.into(),
            user_name: name.into(),
            user_handle: handle.to_vec(),
        },
        NOW,
    )
    .unwrap()
    .created_id
    .unwrap()
}

struct Browser {
    v: Arc<Vault>,
    host: Arc<Host>,
    conn: Arc<BrowserConnection>,
    client: Client,
    request: Value,
}

impl Browser {
    fn new() -> Self {
        let (v, _) = setup_vault();
        let host = Host::new(Some("laptop"), true);
        let conn = connect(&v, &host);
        let mut client = Client::new(17, 114);
        client.key_exchange(&conn);
        client.associate(&conn);
        let request = json!({
            "origin": ORIGIN, "keys": client.keys("laptop"),
            "publicKey": { "rpId": RP, "challenge": URL.encode(CHALLENGE) }
        });
        Self {
            v,
            host,
            conn,
            client,
            request,
        }
    }

    fn approve(&self, index: u32, verified: bool) {
        self.host.0.lock().unwrap().choice = Some(BrowserPasskeyChoice { index, verified });
    }

    fn get(&mut self) -> Value {
        let (_, reply) = self.client.call(&self.conn, "passkeys-get", self.request.clone());
        let reply = reply.unwrap();
        assert_eq!(reply["success"], "true");
        reply["response"].clone()
    }

    fn denied(&mut self) {
        let r = self.get();
        assert!(r["errorCode"].is_string());
        assert_eq!(r.as_object().unwrap().len(), 1);
    }
}

fn verify(reg: &PasskeyRegistration, credential: &Value, handle: &[u8], verified: bool) {
    assert_eq!(credential["type"], "public-key");
    assert!(credential["id"] == URL.encode(&reg.credential_id));
    assert!(credential["rawId"] == credential["id"]);
    let response = &credential["response"];
    let bytes = |k: &str| URL.decode(response[k].as_str().unwrap()).unwrap();
    let data = bytes("clientDataJSON");
    let client: Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(client["type"], "webauthn.get");
    assert!(client["challenge"] == URL.encode(CHALLENGE));
    assert!(client["origin"] == ORIGIN);
    assert_eq!(client["crossOrigin"], false);
    assert!(data.starts_with(br#"{"type":"webauthn.get","challenge":"#));
    assert!(bytes("userHandle") == handle);
    let mut msg = bytes("authenticatorData");
    assert_eq!(msg.len(), 37);
    assert!(msg[..32] == Sha256::digest(RP.as_bytes())[..]);
    assert_eq!(msg[32], if verified { 0x1d } else { 0x19 });
    msg.extend_from_slice(&Sha256::digest(&data));
    let cose = &reg.authenticator_data[55 + reg.credential_id.len()..];
    let mut point = vec![4];
    point.extend_from_slice(&cose[10..42]);
    point.extend_from_slice(&cose[45..77]);
    let key = VerifyingKey::from_sec1_bytes(&point).unwrap();
    let signature = DerSignature::try_from(bytes("signature").as_slice()).unwrap();
    assert!(key.verify(&msg, &signature).is_ok());
}

#[test]
fn signs_only_for_the_chosen_valid_account_and_challenge_without_editing() {
    let mut b = Browser::new();
    let first = add(&b.v, "First", b"first-handle");
    let second = add(&b.v, "Second", b"second-handle");
    let deleted = add(&b.v, "Deleted", b"gone");
    let expired = add(&b.v, "Expired", b"old");
    b.v.apply(Command::DeleteEntry { entry_id: deleted }, NOW)
        .unwrap();
    b.v.apply(
        Command::EditEntry {
            entry_id: expired,
            changes: vec![EntryEdit::SetExpiry {
                expires_at: Some(NOW - 1),
            }],
        },
        NOW,
    )
    .unwrap();
    let reg = b.v.passkey_registration(second).unwrap();
    let revision = b.v.revision().unwrap();
    b.approve(1, true);
    let credential = b.get();
    verify(&reg, &credential, b"second-handle", true);
    assert!(!credential.to_string().contains("PRIVATE KEY"));
    {
        let s = b.host.0.lock().unwrap();
        let q = &s.passkeys[0];
        assert!(q.origin == ORIGIN && q.rp_id == RP && q.association == "laptop");
        assert!(q.accounts == ["First", "Second"]);
        assert_eq!(q.verification, BrowserVerification::Preferred);
        assert!(q.timeout_ms > 0 && q.timeout_ms <= 120_000);
        assert!(s.consents.is_empty());
    }
    // A site may limit acceptable credentials. Picker indices refer to that subset.
    let reg = b.v.passkey_registration(first).unwrap();
    b.request["publicKey"]["allowCredentials"] = json!([{
        "type":"public-key", "id":URL.encode(&reg.credential_id), "transports":["internal"]
    }]);
    b.request["publicKey"]["userVerification"] = json!("discouraged");
    b.approve(0, true);
    verify(&reg, &b.get(), b"first-handle", false);
    let s = b.host.0.lock().unwrap();
    assert!(s.passkeys[1].accounts == ["First"]);
    assert_eq!(s.passkeys[1].verification, BrowserVerification::Discouraged);
    assert_eq!(s.saves, 1); // The pairing only.
    assert_eq!(b.v.revision().unwrap(), revision);
}

#[test]
fn local_picker_distinguishes_duplicate_names_and_strips_control_characters() {
    let mut b = Browser::new();
    for title in ["Home", "Work"] {
        let id = add(&b.v, "Sam\u{202e}", title.as_bytes());
        b.v.apply(
            Command::EditEntry {
                entry_id: id,
                changes: vec![set("Title", title)],
            },
            NOW,
        )
        .unwrap();
    }
    b.denied();
    let s = b.host.0.lock().unwrap();
    assert!(s.passkeys[0].accounts == ["1. Sam · Home", "2. Sam · Work"]);
}

#[test]
fn approvals_are_one_shot_and_required_verification_cannot_be_skipped() {
    let mut b = Browser::new();
    let id = add(&b.v, "First", b"first-handle");
    let reg = b.v.passkey_registration(id).unwrap();
    b.host.0.lock().unwrap().until_locked = true;
    get_logins(&mut b.client, &b.conn, "https://example.com");
    b.request["origin"] = json!("https://example.com");
    b.denied(); // Fill consent is not passkey consent.
    b.request["origin"] = json!(ORIGIN);
    b.approve(0, false);
    verify(&reg, &b.get(), b"first-handle", false);
    b.request["publicKey"]["userVerification"] = json!("required");
    b.approve(0, false);
    b.denied();
    b.approve(1, true);
    b.denied();
    b.approve(0, true);
    verify(&reg, &b.get(), b"first-handle", true);
    b.denied();
    let s = b.host.0.lock().unwrap();
    assert_eq!(s.passkeys.len(), 6);
    assert_eq!(s.passkeys[2].verification, BrowserVerification::Required);
}

#[test]
fn missing_pairing_invalid_origin_or_unknown_credential_never_asks() {
    let mut b = Browser::new();
    add(&b.v, "First", b"first-handle");
    let mut invalid = b.request.clone();
    invalid["keys"] = json!([]);
    let (outer, inner) = b.client.call(&b.conn, "passkeys-get", invalid);
    assert!(inner.is_none() && outer["errorCode"] == 5);
    b.approve(0, true);
    for origin in [
        "https://notexample.com",
        "http://example.com",
        "https://example.com.evil.test",
        "https://example.com@example.net",
        "https://example.net@example.com",
        "https://example.com/path",
    ] {
        b.request["origin"] = json!(origin);
        b.denied();
    }
    b.request["origin"] = json!(ORIGIN);
    b.request["publicKey"]["allowCredentials"] = json!([{"id":"AQID","type":"public-key"}]);
    b.denied();
    b.request["publicKey"]["allowCredentials"] = json!([]);
    b.request["publicKey"]["rpId"] = json!("login.example.com");
    b.denied(); // Exact RP, no domain-wide fallback.
    assert!(b.host.0.lock().unwrap().passkeys.is_empty());
}

#[test]
fn lock_revoke_edits_and_expiry_while_choosing_invalidate_the_answer() {
    for case in 0..4 {
        let mut b = Browser::new();
        let id = add(&b.v, "First", b"first-handle");
        b.approve(0, true);
        let v = b.v.clone();
        if case == 3 {
            b.request["publicKey"]["timeout"] = json!(100);
        }
        b.host.0.lock().unwrap().while_choosing = Some(Box::new(move || match case {
            0 => v.lock(),
            1 => {
                assert!(v.revoke_browser_association("laptop".into(), NOW).unwrap());
            }
            2 => {
                v.apply(Command::DeleteEntry { entry_id: id }, NOW).unwrap();
            }
            _ => std::thread::sleep(std::time::Duration::from_millis(120)),
        }));
        b.denied();
        assert_eq!(b.host.0.lock().unwrap().passkeys.len(), 1);
    }
}
