//! Round trips through the encrypted extension protocol. The website here
//! checks the returned assertion against its original registration.
use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as URL;
use kpz_ffi::PasskeyRegistration;
use p256::ecdsa::{DerSignature, VerifyingKey, signature::Verifier as _};
use p256::pkcs8::DecodePublicKey as _;
use sha2::{Digest as _, Sha256};

/// The production path verifies the temporary file, replaces the original and
/// only then reports the write. Keep the exact verified bytes for reopening.
fn written(v: &Vault) -> Vec<u8> {
    let bytes = v.save(SaveOptions::default(), None).unwrap();
    v.verify_saved(bytes.clone(), None).unwrap();
    v.file_written().unwrap();
    bytes
}

#[test]
fn creates_a_new_entry_then_signs_after_reopen_with_the_registered_key() {
    let mut b = Browser::new();
    let revision = b.v.revision().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    b.on_save(move |edit, v| {
        assert!(edit.remaining_ms() > 0);
        edit.apply_to(v.clone()).unwrap();
        assert!(edit.apply_to(v.clone()).is_err());
        send.send(written(&v)).unwrap();
        Some(v)
    });
    b.approve(0, true);
    let credential = b.register(b.creation());
    assert_eq!(b.v.revision().unwrap(), revision + 1);
    {
        let s = b.host.0.lock().unwrap();
        let q = &s.passkeys[0];
        assert!(
            q.create_for.as_deref() == Some("alice")
                && q.origin == ORIGIN
                && q.rp_id == RP
                && q.association == "laptop"
        );
        assert!(
            q.accounts == ["New entry in “Browser Passwords”", "alice"]
                && q.suggested_index == Some(1)
                && q.verification == BrowserVerification::Required
        );
        assert!(s.consents.is_empty() && s.saves == 1); // The pairing only.
    }
    b.v.lock();
    let reopened = Vault::open(receive.try_recv().unwrap(), password(MASTER), None).unwrap();
    let keys = reopened.passkeys(RP.into()).unwrap();
    assert_eq!(keys.len(), 1);
    let key = &keys[0];
    assert!(key.user_name == "alice" && key.user_handle == b"account");
    let group = reopened.entry(key.entry_id.clone()).unwrap().group_id;
    assert!(
        reopened
            .groups()
            .unwrap()
            .iter()
            .any(|g| g.id == group && g.name == "Browser Passwords")
    );
    let reg = reopened.passkey_registration(key.entry_id.clone()).unwrap();

    assert!(credential["id"] == URL.encode(&reg.credential_id));
    assert!(credential["rawId"] == credential["id"] && credential["type"] == "public-key");
    assert!(credential["clientExtensionResults"]["credProps"]["rk"] == true);
    let response = &credential["response"];
    assert!(response["publicKeyAlgorithm"] == -7 && response["transports"] == json!(["internal"]));
    let bytes = |k: &str| URL.decode(response[k].as_str().unwrap()).unwrap();
    let client: Value = serde_json::from_slice(&bytes("clientDataJSON")).unwrap();
    assert!(
        client
            == json!({"type":"webauthn.create","challenge":URL.encode(CHALLENGE),"origin":ORIGIN,"crossOrigin":false})
    );
    assert!(bytes("attestationObject") == reg.attestation_object);
    assert!(bytes("authenticatorData") == reg.authenticator_data);
    assert!(reg.authenticator_data[..32] == Sha256::digest(RP.as_bytes())[..]);
    assert_eq!(reg.authenticator_data[32], 0x5d);
    assert!(reg.authenticator_data[55..55 + reg.credential_id.len()] == reg.credential_id);
    assert!(VerifyingKey::from_public_key_der(&bytes("publicKey")).unwrap() == registration_key(&reg));
    assert!(!credential.to_string().contains("PRIVATE KEY") && !credential.to_string().contains("alice"));

    b.conn.attach(Some(reopened), b.host.clone());
    // Saving a passkey for an existing username must preserve the password.
    let (_, logins) = get_logins(&mut b.client, &b.conn, "https://example.com");
    assert!(
        logins.unwrap()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["login"] == "alice" && e["password"] == SENTINEL_PASSWORD)
    );
    b.approve(0, true);
    verify(&reg, &b.get(), b"account", true);
    b.denied();
}

#[test]
fn attaches_to_a_selected_login_preserving_its_password_fields_and_history() {
    let mut b = Browser::new();
    let before = b.v.entry(b.login.clone()).unwrap();
    let mut request = b.creation();
    // The local name differs from the name the website uses for this account.
    request["publicKey"]["user"]["name"] = json!("Account 1");
    b.on_save(|edit, v| {
        edit.apply_to(v.clone()).unwrap();
        written(&v);
        assert!(edit.discard_unwritten(v.clone()).is_none());
        Some(v)
    });
    b.approve(1, true);
    let response = b.register(request);
    let reopened = save_and_reopen(&b.v);
    let login = reopened.entry(b.login.clone()).unwrap();
    assert!(login.has_passkey && login.history_count > before.history_count);
    assert!(before.user_name == login.user_name && before.title == login.title && before.url == login.url);
    assert!(reopened.reveal(b.login.clone(), "Password".into()).unwrap() == SENTINEL_PASSWORD.as_bytes());
    let keys = reopened.passkeys(RP.into()).unwrap();
    assert_eq!(keys.len(), 1);
    assert!(keys[0].entry_id == b.login && keys[0].user_name == "Account 1");
    assert!(response["id"] == URL.encode(&keys[0].credential_id));
    b.refused(b.creation());
    let s = b.host.0.lock().unwrap();
    assert!(s.passkeys[0].suggested_index == Some(0) && s.passkeys[0].accounts.len() == 2);
    // A login that already holds a key cannot be selected again.
    assert!(s.passkeys[1].accounts == ["New entry in “Browser Passwords”"]);
}

#[test]
fn ambiguous_logins_default_to_new_and_ineligible_entries_never_appear() {
    let mut b = Browser::new();
    add_login(&b.v, ORIGIN, "alice", "different", vec![]);
    add_login(
        &b.v,
        ORIGIN,
        "partial",
        "pw",
        vec![set("KPEX_PASSKEY_USER_HANDLE", "partial")],
    );
    add_login(&b.v, ORIGIN, "empty", "", vec![]);
    add_login(&b.v, "https://sibling.example.com", "elsewhere", "pw", vec![]);
    b.refused(b.creation());
    let s = b.host.0.lock().unwrap();
    assert!(s.passkeys[0].suggested_index == Some(0));
    assert!(s.passkeys[0].accounts == ["New entry in “Browser Passwords”", "1. alice", "2. alice"]);
}

#[test]
fn a_failed_write_can_only_roll_back_its_own_unwritten_registration() {
    for index in [0, 1] {
        let mut b = Browser::new();
        let before = b.v.entry(b.login.clone()).unwrap();
        let count = b.v.groups().unwrap().len();
        b.on_save(|edit, v| {
            edit.apply_to(v.clone()).unwrap();
            let bytes = v.save(SaveOptions::default(), None).unwrap();
            v.verify_saved(bytes, None).unwrap();
            assert!(edit.discard_unwritten(v.clone()).is_some());
            assert!(edit.discard_unwritten(v.clone()).is_none());
            assert!(!v.undo_state().unwrap().can_redo);
            None
        });
        b.approve(index, true);
        b.refused(b.creation());
        assert!(b.v.entry(b.login.clone()).unwrap() == before);
        assert_eq!(b.v.groups().unwrap().len(), count);
        assert!(b.v.passkeys(RP.into()).unwrap().is_empty());
        // Failures must not leave the live editor stuck.
        b.on_save(|edit, v| {
            edit.apply_to(v.clone()).unwrap();
            v.set_database_custom_data(UNKNOWN_KEY, Some("edited"), NOW)
                .unwrap();
            let rev = v.revision().unwrap();
            assert!(edit.discard_unwritten(v.clone()).is_none());
            assert_eq!(v.revision().unwrap(), rev);
            None
        });
        b.approve(index, true);
        b.refused(b.creation());
    }
}

#[test]
fn live_registration_checks_the_disk_for_revocation_or_an_excluded_credential_before_merging() {
    for revoked in [true, false] {
        let mut b = Browser::new();
        let other = save_and_reopen(&b.v);
        let mut request = b.creation();
        if revoked {
            assert!(other.revoke_browser_association("laptop".into(), NOW).unwrap());
        } else {
            let id = add(&other, "Already registered", b"account");
            let reg = other.passkey_registration(id).unwrap();
            request["publicKey"]["excludeCredentials"] =
                json!([{"id": URL.encode(reg.credential_id), "type":"public-key"}]);
        }
        let bytes = written(&other);
        b.on_save(move |edit, v| {
            edit.apply_to(v.clone()).unwrap();
            assert!(matches!(
                v.reconcile_file(bytes, NOW + 1),
                Err(kpz_ffi::VaultError::MergeConflict)
            ));
            assert!(edit.discard_unwritten(v.clone()).is_some());
            None
        });
        b.approve(1, true);
        b.refused(request);
        assert!(b.v.passkeys(RP.into()).unwrap().is_empty());
    }
}

#[cfg(feature = "desktop-edit")]
#[test]
fn merging_an_outside_edit_preserves_the_passkey_or_refuses_a_changed_target() {
    for changed_login in [false, true] {
        let mut b = Browser::new();
        let disk = save_and_reopen(&b.v);
        let login = b.login.clone();
        let extra = add_login(&disk, "https://other.test", "edit", "extra", vec![]);
        if changed_login {
            disk.apply(
                Command::EditEntry {
                    entry_id: login.clone(),
                    changes: vec![set("UserName", "changed")],
                },
                NOW + 1,
            )
            .unwrap();
        }
        let bytes = written(&disk);
        b.on_save(move |edit, v| {
            let copy = edit.snapshot(&v).unwrap();
            let result = copy.merged_for_save(&bytes, NOW + 2);
            if changed_login {
                assert!(matches!(result, Err(kpz_ffi::VaultError::MergeConflict)));
                return None;
            }
            let (merged, _) = result.unwrap();
            kpz_ffi::desktop::redo::keep_beside_browser(&copy, &merged, NOW + 2).unwrap();
            assert!(merged.entry(extra).is_ok() && merged.entry(login).unwrap().has_passkey);
            written(&merged);
            Some(merged)
        });
        b.approve(1, true);
        if changed_login {
            b.refused(b.creation());
        } else {
            assert!(b.register(b.creation())["id"].is_string());
        }
        assert!(!b.v.entry(b.login.clone()).unwrap().has_passkey);
    }
}

#[test]
fn creation_needs_the_right_pairing_account_and_fresh_consent() {
    let mut b = Browser::new();
    let id = add(&b.v, "Existing", b"old");
    let reg = b.v.passkey_registration(id).unwrap();
    let revision = b.v.revision().unwrap();
    let mut req = b.creation();
    req["keys"] = json!([]);
    let (outer, inner) = b.client.call(&b.conn, "passkeys-register", req);
    assert!(inner.is_none() && outer["errorCode"] == 5);
    let mut req = b.creation();
    req["publicKey"]["excludeCredentials"] =
        json!([{"id": URL.encode(reg.credential_id), "type":"public-key"}]);
    b.refused(req);
    let mut req = b.creation();
    req["origin"] = json!("https://example.com.evil.test");
    b.refused(req);
    assert!(b.host.0.lock().unwrap().passkeys.is_empty());

    b.on_save(|_, _| panic!("unapproved registration reached the editor"));
    b.refused(b.creation());
    b.approve(0, false);
    b.refused(b.creation());
    b.approve(u32::MAX, true);
    b.refused(b.creation());
    assert_eq!(b.host.0.lock().unwrap().passkeys.len(), 3);
    assert_eq!(b.v.revision().unwrap(), revision);
}

#[test]
fn changed_or_locked_database_and_expired_approval_cannot_create() {
    for case in 0..4 {
        let mut b = Browser::new();
        let mut req = b.creation();
        if case == 3 {
            req["publicKey"]["timeout"] = json!(100);
        }
        let v = b.v.clone();
        b.host.0.lock().unwrap().while_choosing = Some(Box::new(move || match case {
            0 => v.lock(),
            1 => {
                assert!(v.revoke_browser_association("laptop".into(), NOW).unwrap());
            }
            2 => {
                v.set_database_custom_data(UNKNOWN_KEY, Some("edited"), NOW)
                    .unwrap();
            }
            _ => std::thread::sleep(std::time::Duration::from_millis(130)),
        }));
        b.on_save(|_, _| panic!("stale registration reached the editor"));
        b.approve(0, true);
        b.refused(req);
        if !b.v.is_locked() {
            assert!(b.v.passkeys(RP.into()).unwrap().is_empty());
        }
    }
}

#[test]
fn missing_unwritten_stale_or_changed_credentials_cannot_complete_registration() {
    for case in 0..8 {
        let mut b = Browser::new();
        written(&b.v); // A successful earlier write must not cover the new edit.
        b.on_save(move |edit, v| {
            edit.apply_to(v.clone()).unwrap();
            match case {
                0 => return None, // The editor refused the save.
                1 => {}           // The edit alone is insufficient.
                2 => {
                    // Staged and verified, but the swap failed.
                    let bytes = v.save(SaveOptions::default(), None).unwrap();
                    v.verify_saved(bytes, None).unwrap();
                }
                3 => {
                    written(&v);
                    v.lock();
                }
                4 => {
                    v.revoke_browser_association("laptop".into(), NOW).unwrap();
                    written(&v);
                }
                5 => {
                    v.undo().unwrap();
                    written(&v);
                }
                6 => {
                    written(&v);
                    return Some(setup_vault().0);
                }
                _ => {
                    // A database edit after the last verification.
                    let bytes = v.save(SaveOptions::default(), None).unwrap();
                    v.verify_saved(bytes, None).unwrap();
                    v.set_database_custom_data(UNKNOWN_KEY, Some("edited"), NOW)
                        .unwrap();
                    v.file_written().unwrap();
                }
            }
            Some(v)
        });
        b.approve(0, true);
        b.refused(b.creation());
    }
}

#[test]
fn approvals_cannot_follow_a_switched_database_or_outlive_the_callback() {
    let mut b = Browser::new();
    let copy = save_and_reopen(&b.v);
    let (send, receive) = std::sync::mpsc::channel();
    b.on_save(move |edit, _| {
        assert!(edit.apply_to(copy.clone()).is_err());
        assert!(copy.passkeys(RP.into()).unwrap().is_empty());
        send.send(edit).unwrap();
        None
    });
    b.approve(0, true);
    b.refused(b.creation());
    assert!(receive.try_recv().unwrap().apply_to(b.v.clone()).is_err());
    assert!(b.v.passkeys(RP.into()).unwrap().is_empty());
}

#[cfg(feature = "desktop-edit")]
#[test]
fn snapshot_registration_survives_retiring_the_original_and_never_promotes_presence_to_verification() {
    let mut b = Browser::new();
    let mut req = b.creation();
    req["publicKey"]["authenticatorSelection"] = json!({"userVerification":"discouraged"});
    b.on_save(|edit, source| {
        let snapshot = edit.snapshot(&source).unwrap();
        assert!(edit.snapshot(&source).is_err());
        assert!(source.passkeys(RP.into()).unwrap().is_empty());
        written(&snapshot);
        source.lock();
        Some(snapshot)
    });
    b.approve(0, true);
    let credential = b.register(req);
    let data = URL
        .decode(credential["response"]["authenticatorData"].as_str().unwrap())
        .unwrap();
    assert_eq!(data[32], 0x59);
}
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
    login: String,
    host: Arc<Host>,
    conn: Arc<BrowserConnection>,
    client: Client,
    request: Value,
}

impl Browser {
    fn new() -> Self {
        let (v, login) = setup_vault();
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
            login,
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

    fn creation(&self) -> Value {
        json!({
            "origin":ORIGIN,"keys":self.request["keys"],
            "publicKey":{
                "challenge":URL.encode(CHALLENGE), "rp":{"name":"Example","id":RP},
                "user":{"name":"alice","displayName":"Display","id":URL.encode(b"account")},
                "authenticatorSelection":{"residentKey":"required","userVerification":"required"},
                "pubKeyCredParams":[{"type":"public-key","alg":-7}],
                "extensions":{"credProps":true}
            }
        })
    }

    fn register(&mut self, request: Value) -> Value {
        let (_, reply) = self.client.call(&self.conn, "passkeys-register", request);
        let reply = reply.unwrap();
        assert_eq!(reply["success"], "true");
        reply["response"].clone()
    }

    fn refused(&mut self, request: Value) {
        assert!(self.register(request) == json!({"errorCode":"15"}));
    }

    fn on_save(
        &self,
        save: impl FnOnce(Arc<BrowserPasskeySave>, Arc<Vault>) -> Option<Arc<Vault>> + Send + 'static,
    ) {
        let source = self.v.clone();
        self.host.0.lock().unwrap().save_passkey = Some(Box::new(move |edit| save(edit, source)));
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
    let key = registration_key(reg);
    let signature = DerSignature::try_from(bytes("signature").as_slice()).unwrap();
    assert!(key.verify(&msg, &signature).is_ok());
}

fn registration_key(reg: &PasskeyRegistration) -> VerifyingKey {
    let cose = &reg.authenticator_data[55 + reg.credential_id.len()..];
    let mut point = vec![4];
    point.extend_from_slice(&cose[10..42]);
    point.extend_from_slice(&cose[45..77]);
    VerifyingKey::from_sec1_bytes(&point).unwrap()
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
        assert!(q.create_for.is_none() && q.suggested_index.is_none());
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
