//! The paired extension supplies WebAuthn request options and the calling origin.
//! Construct client data locally, as specified by WebAuthn §5.8.1. Never sign a
//! caller-supplied digest or let URL matching for passwords select a passkey.

use std::time::{Duration, Instant};

use kpz_core::passkey::{
    Assertion, MAX_CREDENTIAL_ID_LEN, PasskeyInfo, decode_b64, encode_b64url, normalize_rp_id,
};
use kpz_core::urlmatch::{host_of, registrable_domain, site_of};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const MAX_TIME_MS: u64 = 120_000;
const MAX_CHALLENGE: usize = 65_536;
const MAX_DESCRIPTORS: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    Required,
    Preferred,
    Discouraged,
}

/// Only produced from a validated, paired request. No Debug: it includes site data.
pub struct Request {
    pub origin: String,
    pub rp_id: String,
    pub verification: Verification,
    allow: Vec<Vec<u8>>,
    client_data: String,
    deadline: Instant,
}

impl Request {
    pub(crate) fn parse(inner: &Map<String, Value>) -> Option<Self> {
        let options = inner.get("publicKey")?.as_object()?;
        // This protocol has no way to attest an embedding origin. Do not claim
        // a top-level sign-in for a reported cross-origin frame.
        for map in [inner, options] {
            if map.contains_key("topOrigin")
                || map.get("crossOrigin").is_some_and(|v| v != false)
                || map.contains_key("clientDataJSON")
                || map.contains_key("clientDataHash")
            {
                return None;
            }
        }
        let source = inner.get("origin")?.as_str()?;
        let origin = site_of(source)?;
        if source.strip_suffix('/').unwrap_or(source) != origin {
            return None;
        }
        let host = host_of(&origin)?;
        let rp_id = match options.get("rpId") {
            Some(id) => {
                let id = id.as_str()?;
                if id.trim() != id {
                    return None;
                }
                normalize_rp_id(id)?
            }
            None => host.clone(),
        };
        if !permitted(&origin, &host, &rp_id) {
            return None;
        }

        let challenge = encode_b64url(&binary(options.get("challenge")?, MAX_CHALLENGE)?);
        // Keep WebAuthn's prescribed member order for servers using limited
        // verification. The two interpolated values use restricted ASCII alphabets.
        let client_data = format!(
            r#"{{"type":"webauthn.get","challenge":"{challenge}","origin":"{origin}","crossOrigin":false}}"#
        );
        let mut allow = Vec::new();
        if let Some(descriptors) = options.get("allowCredentials") {
            let descriptors = descriptors.as_array()?;
            if descriptors.len() > MAX_DESCRIPTORS {
                return None;
            }
            for item in descriptors {
                if item.get("type")?.as_str()? != "public-key" {
                    return None;
                }
                // Refuse the whole request on bad input. Dropping every bad ID
                // would turn a restricted request into a discoverable one.
                allow.push(binary(item.get("id")?, MAX_CREDENTIAL_ID_LEN)?);
            }
        }
        let verification = match options.get("userVerification") {
            None => Verification::Preferred,
            Some(v) => match v.as_str()? {
                "required" => Verification::Required,
                "preferred" => Verification::Preferred,
                "discouraged" => Verification::Discouraged,
                _ => return None,
            },
        };
        let timeout = match options.get("timeout") {
            None => MAX_TIME_MS,
            Some(v) => v.as_u64()?.min(MAX_TIME_MS),
        };
        if timeout == 0 {
            return None;
        }
        Some(Self {
            origin,
            rp_id,
            verification,
            allow,
            client_data,
            deadline: Instant::now() + Duration::from_millis(timeout),
        })
    }

    pub fn remaining_ms(&self) -> u32 {
        // The entire timeout is at most two minutes.
        self.deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u32
    }

    pub fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }

    pub fn accepts(&self, info: &PasskeyInfo) -> bool {
        info.matches_rp(&self.rp_id)
            && if self.allow.is_empty() {
                !info.user_handle.is_empty()
            } else {
                self.allow.contains(&info.credential_id)
            }
    }

    pub fn client_data_hash(&self) -> [u8; 32] {
        Sha256::digest(self.client_data.as_bytes()).into()
    }

    pub(crate) fn response(&self, assertion: &Assertion) -> Value {
        let id = encode_b64url(&assertion.credential_id);
        let handle = (!assertion.user_handle.is_empty()).then(|| encode_b64url(&assertion.user_handle));
        json!({
            "type": "public-key",
            "id": id,
            "rawId": id,
            "authenticatorAttachment": "platform",
            "clientExtensionResults": {},
            "response": {
                "clientDataJSON": encode_b64url(self.client_data.as_bytes()),
                "authenticatorData": encode_b64url(&assertion.authenticator_data),
                "signature": encode_b64url(&assertion.signature),
                "userHandle": handle
            }
        })
    }
}

/// A secure web origin, with the local development exception. A parent RP must
/// end on a label boundary and stay within the same registrable domain (private
/// suffixes included). Related-origin delegation would need a network lookup.
fn permitted(origin: &str, host: &str, rp_id: &str) -> bool {
    if host == "localhost" {
        return rp_id == host;
    }
    origin.starts_with("https://")
        && host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && host
            .strip_suffix(rp_id)
            .is_some_and(|p| p.is_empty() || p.ends_with('.'))
        && registrable_domain(host).is_some_and(|site| registrable_domain(rp_id).as_ref() == Some(&site))
}

fn binary(value: &Value, limit: usize) -> Option<Vec<u8>> {
    let bytes = match value {
        Value::String(s) if s.len() <= limit.div_ceil(3) * 4 => decode_b64(s)?,
        Value::Array(values) if values.len() <= limit => values
            .iter()
            .map(|v| u8::try_from(v.as_u64()?).ok())
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    (1..=limit).contains(&bytes.len()).then_some(bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn parse(origin: &str, options: Value) -> Option<Request> {
        Request::parse(json!({"origin":origin, "publicKey":options}).as_object()?)
    }

    #[test]
    fn parent_domains_stop_at_private_and_public_suffixes() {
        for (origin, rp, allowed) in [
            ("https://login.example.co.uk", "example.co.uk", true),
            ("https://login.example.co.uk", "co.uk", false),
            ("https://login.example.co.uk", "ample.co.uk", false),
            ("https://login.user.github.io", "user.github.io", true),
            ("https://user.github.io", "github.io", false),
            ("https://user.github.io", "other.github.io", false),
            ("https://login.example.test:8443", "EXAMPLE.TEST", true),
            ("https://example.test", "login.example.test", false),
            ("https://example.test", "example.test:443", false),
            ("https://example.test", "example.test.", false),
            ("https://example.test", "example.test ", false),
            ("http://example.test", "example.test", false),
            ("https://example.test\\@other.test", "example.test", false),
            ("https://example.test?bad", "example.test", false),
            ("https://bad_label.example.test", "example.test", false),
            ("https://127.0.0.1", "127.0.0.1", false),
            ("http://localhost:8080", "localhost", true),
            ("http://localhost:8080", "example.test", false),
        ] {
            let q = parse(origin, json!({"challenge":"AA", "rpId":rp}));
            assert_eq!(q.is_some(), allowed);
        }
    }

    #[test]
    fn default_rp_is_the_exact_host_and_the_challenge_is_canonical_base64url() {
        let origin = "https://login.example.com";
        for challenge in [json!("/+4="), json!("_-4"), json!([255, 238])] {
            let q = parse(origin, json!({"challenge":challenge, "timeout":500000})).unwrap();
            assert!(q.rp_id == "login.example.com");
            assert!(
                q.client_data
                    == r#"{"type":"webauthn.get","challenge":"_-4","origin":"https://login.example.com","crossOrigin":false}"#
            );
            assert!(q.verification == Verification::Preferred);
            assert!((1..=120_000).contains(&q.remaining_ms()));
        }
    }

    #[test]
    fn bad_or_ambiguous_request_data_cannot_expand_access() {
        for field in [
            json!({"challenge":""}),
            json!({"challenge":"!"}),
            json!({"challenge":[256]}),
            json!({"challenge":"A".repeat(90000)}),
            json!({"clientDataJSON":"AA"}),
            json!({"clientDataHash":"AA"}),
            json!({"crossOrigin":true}),
            json!({"topOrigin":"https://other.example.com"}),
            json!({"userVerification":"optional"}),
            json!({"timeout":0}),
            json!({"allowCredentials":null}),
            json!({"allowCredentials":[{"type":"public-key", "id":""}]}),
            json!({"allowCredentials":[{"type":"public-key", "id":vec![0; MAX_CREDENTIAL_ID_LEN + 1]}]}),
            json!({"allowCredentials":[{"type":"public-key","id":"AA"}, {"type":"other","id":"AB"}]}),
            json!({"allowCredentials":vec![json!({"type":"public-key","id":"AA"}); MAX_DESCRIPTORS + 1]}),
        ] {
            let mut options = json!({"challenge":"AQID"});
            options
                .as_object_mut()
                .unwrap()
                .extend(field.as_object().unwrap().clone());
            assert!(parse("https://example.com", options).is_none());
        }
    }
}
