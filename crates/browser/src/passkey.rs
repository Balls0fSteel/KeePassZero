//! The paired extension supplies WebAuthn request options and the calling origin.
//! Construct client data locally, as specified by WebAuthn §5.8.1. Never sign a
//! caller-supplied digest or let URL matching for passwords select a passkey.

use std::time::{Duration, Instant};

use kpz_core::passkey::{
    Assertion, COSE_ALG_ES256, MAX_CREDENTIAL_ID_LEN, MAX_USER_HANDLE_LEN, PasskeyInfo, Registration,
    decode_b64, encode_b64url, normalize_rp_id,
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
#[derive(Clone)]
pub struct Ceremony {
    pub origin: String,
    pub rp_id: String,
    pub verification: Verification,
    client_data: String,
    deadline: Instant,
}

impl Ceremony {
    fn parse(
        inner: &Map<String, Value>,
        options: &Map<String, Value>,
        ceremony: &'static str,
        rp: Option<&Value>,
        verification: Option<&Value>,
    ) -> Option<Self> {
        // This protocol has no way to attest an embedding origin. Do not claim
        // a top-level operation for a reported cross-origin frame.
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
        let rp_id = match rp {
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
        // verification. Only the two hard-coded ceremony names below are used.
        let client_data = format!(
            r#"{{"type":"{ceremony}","challenge":"{challenge}","origin":"{origin}","crossOrigin":false}}"#
        );
        let verification = match verification {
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
}

/// Never drop a malformed ID. That could remove a restriction on sign-in or
/// let us create another credential the website explicitly excluded.
fn descriptors(values: Option<&Value>) -> Option<Vec<Vec<u8>>> {
    let Some(values) = values else {
        return Some(Vec::new());
    };
    let values = values.as_array()?;
    if values.len() > MAX_DESCRIPTORS {
        return None;
    }
    values
        .iter()
        .map(|item| {
            if item.get("type")?.as_str()? != "public-key" {
                return None;
            }
            binary(item.get("id")?, MAX_CREDENTIAL_ID_LEN)
        })
        .collect()
}

pub struct Request {
    pub ceremony: Ceremony,
    allow: Vec<Vec<u8>>,
}

impl Request {
    pub(crate) fn parse(inner: &Map<String, Value>) -> Option<Self> {
        let options = inner.get("publicKey")?.as_object()?;
        Some(Self {
            ceremony: Ceremony::parse(
                inner,
                options,
                "webauthn.get",
                options.get("rpId"),
                options.get("userVerification"),
            )?,
            allow: descriptors(options.get("allowCredentials"))?,
        })
    }

    pub fn accepts(&self, info: &PasskeyInfo) -> bool {
        info.matches_rp(&self.ceremony.rp_id)
            && if self.allow.is_empty() {
                !info.user_handle.is_empty()
            } else {
                self.allow.contains(&info.credential_id)
            }
    }

    pub fn client_data_hash(&self) -> [u8; 32] {
        Sha256::digest(self.ceremony.client_data.as_bytes()).into()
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
                "clientDataJSON": encode_b64url(self.ceremony.client_data.as_bytes()),
                "authenticatorData": encode_b64url(&assertion.authenticator_data),
                "signature": encode_b64url(&assertion.signature),
                "userHandle": handle
            }
        })
    }
}

/// An ES256 registration. The relying party's display name is untrusted;
/// the actual origin and RP ID identify the site in the approval dialog.
#[derive(Clone)]
pub struct Creation {
    pub ceremony: Ceremony,
    pub user_name: String,
    pub user_handle: Vec<u8>,
    exclude: Vec<Vec<u8>>,
    cred_props: bool,
}

/// Only public data from a credential the app has confirmed is saved.
pub struct Created {
    pub registration: Registration,
    pub public_key_der: Vec<u8>,
}

/// This is both a local label and a new database field. A site cannot
/// introduce a KeePass field reference, line break or direction override.
fn account_name(user: &Map<String, Value>) -> Option<String> {
    let name = user.get("name")?.as_str()?;
    let display = match user.get("displayName") {
        Some(value) => value.as_str()?,
        None => "",
    };
    let name = if name.trim().is_empty() { display } else { name };
    let unsafe_character = |c: char| {
        c.is_control()
            || matches!(c,
            '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' | '\u{fffe}' | '\u{ffff}')
    };
    if name.len() > 1024 || name.to_ascii_lowercase().contains("{ref:") || name.chars().any(unsafe_character)
    {
        return None;
    }
    Some(name.to_owned())
}

impl Creation {
    pub(crate) fn parse(inner: &Map<String, Value>) -> Option<Self> {
        let options = inner.get("publicKey")?.as_object()?;
        let rp = options.get("rp")?.as_object()?;
        rp.get("name")?.as_str()?;
        let user = options.get("user")?.as_object()?;
        let params = options.get("pubKeyCredParams")?.as_array()?;
        // WebAuthn §5.1.3: an explicitly empty list defaults to ES256 and RS256.
        let es256 = |p: &Value| {
            p.get("type").and_then(Value::as_str) == Some("public-key")
                && p.get("alg").and_then(Value::as_i64) == Some(COSE_ALG_ES256)
        };
        if params.len() > MAX_DESCRIPTORS || (!params.is_empty() && !params.iter().any(es256)) {
            return None;
        }
        let empty = Map::new();
        let object = |key| match options.get(key) {
            Some(v) => v.as_object(),
            None => Some(&empty),
        };
        let selection = object("authenticatorSelection")?;
        // This provider makes discoverable platform credentials. A request
        // specifically for a roaming authenticator must go back to the browser.
        if selection
            .get("authenticatorAttachment")
            .is_some_and(|v| v != "platform")
            || selection
                .get("requireResidentKey")
                .is_some_and(|v| !v.is_boolean())
            || selection
                .get("residentKey")
                .is_some_and(|v| !matches!(v.as_str(), Some("required" | "preferred" | "discouraged")))
            || options.contains_key("rpId")
            || options.contains_key("userVerification")
        {
            return None;
        }
        let extensions = object("extensions")?;
        if extensions
            .get("largeBlob")
            .and_then(|v| v.get("support"))
            .is_some_and(|v| v == "required")
            || extensions
                .get("enforceCredentialProtectionPolicy")
                .is_some_and(|v| v != false)
            || extensions.contains_key("appidExclude")
        {
            return None;
        }
        Some(Self {
            ceremony: Ceremony::parse(
                inner,
                options,
                "webauthn.create",
                rp.get("id"),
                selection.get("userVerification"),
            )?,
            user_name: account_name(user)?,
            user_handle: binary(user.get("id")?, MAX_USER_HANDLE_LEN)?,
            exclude: descriptors(options.get("excludeCredentials"))?,
            cred_props: extensions.get("credProps").is_some_and(|v| v == true),
        })
    }

    pub fn excludes(&self, info: &PasskeyInfo) -> bool {
        info.matches_rp(&self.ceremony.rp_id) && self.exclude.contains(&info.credential_id)
    }

    pub fn has_exclusions(&self) -> bool {
        !self.exclude.is_empty()
    }

    pub(crate) fn response(&self, created: &Created) -> Value {
        let reg = &created.registration;
        let id = encode_b64url(&reg.credential_id);
        let extensions = if self.cred_props {
            json!({"credProps":{"rk":true}})
        } else {
            json!({})
        };
        json!({
            "type": "public-key",
            "id": id, "rawId": id,
            "authenticatorAttachment": "platform",
            "clientExtensionResults": extensions,
            "response": {
                "clientDataJSON": encode_b64url(self.ceremony.client_data.as_bytes()),
                "attestationObject": encode_b64url(&reg.attestation_object),
                "authenticatorData": encode_b64url(&reg.authenticator_data),
                "transports": ["internal"],
                "publicKeyAlgorithm": COSE_ALG_ES256,
                "publicKey": encode_b64url(&created.public_key_der)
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

    fn create(overrides: Value) -> Option<Creation> {
        let mut options = json!({
            "challenge":[255, 238], "rp":{"name":"Example"},
            "user":{"id":[0,1,2],"name":"","displayName":"Demo"}, "pubKeyCredParams":[]
        });
        options.as_object_mut()?.extend(overrides.as_object()?.clone());
        Creation::parse(json!({"origin":"https://login.example.com", "publicKey":options}).as_object()?)
    }

    #[test]
    fn creation_defaults_to_the_origin_host_and_supports_the_default_algorithms() {
        let request = create(json!({})).unwrap();
        assert!(request.user_name == "Demo" && request.user_handle == [0, 1, 2]);
        assert!(!request.has_exclusions());
        assert!(request.ceremony.rp_id == "login.example.com");
        assert!(request.ceremony.verification == Verification::Preferred);
        assert!(
            request.ceremony.client_data
                == r#"{"type":"webauthn.create","challenge":"_-4","origin":"https://login.example.com","crossOrigin":false}"#
        );

        let request = create(json!({
            "rp":{"name":"Untrusted label","id":"example.com"},
            "user":{"name":"Demo","id":vec![255; MAX_USER_HANDLE_LEN]},
            "pubKeyCredParams":[{"type":"public-key","alg":-257},{"type":"public-key","alg":-7}],
            "authenticatorSelection":{"authenticatorAttachment":"platform","residentKey":"required","userVerification":"required"},
            "excludeCredentials":[{"type":"public-key","id":[1,2,3]}],
            "extensions":{"credProps":true,"largeBlob":{"support":"preferred"}}
        })).unwrap();
        assert!(request.ceremony.rp_id == "example.com" && request.has_exclusions() && request.cred_props);
        assert!(request.ceremony.verification == Verification::Required);
    }

    #[test]
    fn creation_refuses_unsafe_or_unsupported_options() {
        for field in [
            json!({"rp":{"name":"Example","id":"com"}}),
            json!({"rp":{"name":"Example","id":"other.test"}}),
            json!({"rpId":"example.com"}),
            json!({"challenge":[]}),
            json!({"clientDataHash":"AA"}),
            json!({"crossOrigin":true}),
            json!({"user":{"name":"Demo","id":""}}),
            json!({"user":{"name":"Demo","id":vec![1; MAX_USER_HANDLE_LEN+1]}}),
            json!({"user":{"name":"Demo\nApprove","id":"AQID"}}),
            json!({"user":{"name":"","displayName":"\u{202e}Demo","id":"AQID"}}),
            json!({"user":{"name":"{ReF:P@T:Other}","id":"AQID"}}),
            json!({"pubKeyCredParams":[{"type":"public-key","alg":-257}]}),
            json!({"pubKeyCredParams":[{"type":"other","alg":-7}]}),
            json!({"pubKeyCredParams":null}),
            json!({"userVerification":"discouraged"}),
            json!({"authenticatorSelection":{"userVerification":"invalid"}}),
            json!({"authenticatorSelection":{"authenticatorAttachment":"cross-platform"}}),
            json!({"authenticatorSelection":{"residentKey":"invalid"}}),
            json!({"extensions":{"largeBlob":{"support":"required"}}}),
            json!({"extensions":{"enforceCredentialProtectionPolicy":true}}),
            json!({"extensions":{"appidExclude":"https://login.example.com"}}),
            json!({"excludeCredentials":[{"type":"public-key","id":"AA"},{"type":"public-key","id":""}]}),
            json!({"excludeCredentials":[{"type":"public-key","id":[256]}]}),
            json!({"excludeCredentials":null}),
        ] {
            assert!(create(field).is_none());
        }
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
            let q = q.ceremony;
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
