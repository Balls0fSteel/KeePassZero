//! Passkeys (M6): the platform-authenticator side of WebAuthn, stored in an entry the way
//! KeePassXC stores its passkeys (KDBX.md "Passkeys", D14), so both apps share them.
//!
//! # Storage convention
//!
//! Five string fields of an entry:
//!
//! | Field | Value |
//! |---|---|
//! | `KPEX_PASSKEY_CREDENTIAL_ID` | credential id, base64url without padding |
//! | `KPEX_PASSKEY_PRIVATE_KEY_PEM` | the P-256 private key as PKCS#8 PEM, protected |
//! | `KPEX_PASSKEY_RELYING_PARTY` | relying-party id (a domain) |
//! | `KPEX_PASSKEY_USERNAME` | the account's user name at the relying party |
//! | `KPEX_PASSKEY_USER_HANDLE` | the relying party's user handle, base64url without padding |
//!
//! Reading is lenient: base64url or standard base64, with or without padding; PEM with LF
//! or CRLF line ends. Writing uses exactly the form in the table, LF line ends.
//!
//! # What the authenticator says
//!
//! - **Flags:** user present (UP), and user verified (UV) when the platform or the browser
//!   host verified the user for this request. Backup eligible (BE) and backed up (BS), since the
//!   key lives in a database file the user copies and syncs between devices (a
//!   multi-device credential in WebAuthn's terms). BE never changes for a credential made
//!   here. Registration adds attested credential data (AT).
//! - **Signature counter:** always 0. A synced credential cannot keep a counter that only
//!   goes up across copies; 0 tells the relying party that none is kept.
//! - **AAGUID:** all zeros, which is what "none" attestation carries: it names no
//!   provider, so the relying party learns nothing about the app.
//! - **Attestation:** format "none", an empty statement.
//!
//! The private key never leaves this module except as the protected PEM field it is
//! stored in; callers get authenticator data, signatures and public keys. `Debug` of every
//! type here leaves out ids, names, handles and keys.
//!
//! The few CBOR structures (COSE public key, attestation object) are written by hand: a
//! fixed shape, in the canonical CTAP2 order, with no parsing.

use base64::Engine as _;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use kpz_kdbx::secret::{SecretString, Text};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{DerSignature, SigningKey};
use p256::pkcs8::{DecodePrivateKey as _, EncodePrivateKey as _, EncodePublicKey as _, LineEnding};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::edit::EntryChange;
use crate::model::Entry;
use crate::time::Timestamp;
use crate::tree::{EditError, FieldValue};
use crate::urlmatch::host_of;
use crate::uuid::Uuid;
use crate::vault::Vault;

pub const F_CREDENTIAL_ID: &str = "KPEX_PASSKEY_CREDENTIAL_ID";
pub const F_PRIVATE_KEY: &str = crate::snapshot::PASSKEY_PRIVATE_KEY;
pub const F_RELYING_PARTY: &str = "KPEX_PASSKEY_RELYING_PARTY";
pub const F_USER_NAME: &str = "KPEX_PASSKEY_USERNAME";
pub const F_USER_HANDLE: &str = "KPEX_PASSKEY_USER_HANDLE";

/// Authenticator data flags (WebAuthn, "Authenticator Data").
pub const FLAG_UP: u8 = 0x01;
pub const FLAG_UV: u8 = 0x04;
pub const FLAG_BE: u8 = 0x08;
pub const FLAG_BS: u8 = 0x10;
pub const FLAG_AT: u8 = 0x40;

/// The flags of an assertion; registration adds [`FLAG_AT`]. A key in a database file can
/// be copied and synced, so it is backup eligible (BE), and the file is what the user backs
/// up and syncs, so it also says backed up (BS). BS is not optional here: macOS refuses a
/// provider's new passkey without it ("AuthData is missing a required flag"), after the
/// entry was already saved. BS may change between uses, so passkeys made earlier are fine.
pub const ASSERTION_FLAGS: u8 = FLAG_UP | FLAG_UV | FLAG_BE | FLAG_BS;
/// The AAGUID in registrations: all zeros ("none" attestation).
pub const AAGUID: [u8; 16] = [0; 16];
/// Length of a credential id made here.
pub const CREDENTIAL_ID_LEN: usize = 32;
/// WebAuthn's upper bounds for a credential id and a user handle.
pub const MAX_CREDENTIAL_ID_LEN: usize = 1023;
pub const MAX_USER_HANDLE_LEN: usize = 64;
/// COSE algorithm ES256.
pub const COSE_ALG_ES256: i64 = -7;

/// Why a passkey could not be read, made or used. Holds no content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasskeyError {
    /// The entry has no passkey (no private key field, or it is empty).
    Missing,
    /// The passkey fields are present but unreadable (`&'static str` names which part).
    Malformed(&'static str),
    /// A value passed in is out of range (relying-party id, user handle, client-data hash).
    InvalidInput(&'static str),
    /// The entry already holds a passkey; making another one there would replace it.
    AlreadyPresent,
    /// The OS random generator failed.
    Random,
    Edit(EditError),
}

impl std::fmt::Display for PasskeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PasskeyError::Missing => f.write_str("the entry has no passkey"),
            PasskeyError::Malformed(why) => write!(f, "the passkey is malformed: {why}"),
            PasskeyError::InvalidInput(why) => write!(f, "invalid passkey request: {why}"),
            PasskeyError::AlreadyPresent => f.write_str("the entry already holds a passkey"),
            PasskeyError::Random => f.write_str("the random generator failed"),
            PasskeyError::Edit(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for PasskeyError {}

impl From<EditError> for PasskeyError {
    fn from(e: EditError) -> Self {
        PasskeyError::Edit(e)
    }
}

// ------------------------------------------------------------------ encodings

const LENIENT: GeneralPurposeConfig =
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
const B64URL_LENIENT: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::URL_SAFE, LENIENT);
const B64STD_LENIENT: GeneralPurpose = GeneralPurpose::new(&base64::alphabet::STANDARD, LENIENT);

/// base64url without padding, as the fields are written.
pub fn encode_b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// base64url or standard base64, padding optional, surrounding white space ignored.
pub fn decode_b64(text: &str) -> Option<Vec<u8>> {
    let t = text.trim();
    B64URL_LENIENT
        .decode(t)
        .or_else(|_| B64STD_LENIENT.decode(t))
        .ok()
}

/// Append a CBOR head (major type and argument, shortest form).
fn cbor_head(out: &mut Vec<u8>, major: u8, n: u64) {
    let m = major << 5;
    // Truncating casts are guarded by the range of each arm.
    #[allow(clippy::cast_possible_truncation)]
    match n {
        0..=23 => out.push(m | n as u8),
        24..=0xff => out.extend_from_slice(&[m | 24, n as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(m | 26);
            out.extend_from_slice(&(n as u32).to_be_bytes());
        }
        _ => {
            out.push(m | 27);
            out.extend_from_slice(&n.to_be_bytes());
        }
    }
}

fn cbor_bytes(out: &mut Vec<u8>, b: &[u8]) {
    cbor_head(out, 2, b.len() as u64);
    out.extend_from_slice(b);
}

fn cbor_text(out: &mut Vec<u8>, s: &str) {
    cbor_head(out, 3, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn cbor_int(out: &mut Vec<u8>, v: i64) {
    if v >= 0 {
        cbor_head(out, 0, v.unsigned_abs());
    } else {
        cbor_head(out, 1, v.unsigned_abs() - 1);
    }
}

/// The COSE_Key of a P-256 public key for ES256: `{1: 2, 3: -7, -1: 1, -2: x, -3: y}` in
/// canonical CTAP2 order (77 bytes).
pub fn cose_key(x: &[u8; 32], y: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(77);
    cbor_head(&mut out, 5, 5);
    cbor_int(&mut out, 1); // kty
    cbor_int(&mut out, 2); // EC2
    cbor_int(&mut out, 3); // alg
    cbor_int(&mut out, COSE_ALG_ES256);
    cbor_int(&mut out, -1); // crv
    cbor_int(&mut out, 1); // P-256
    cbor_int(&mut out, -2);
    cbor_bytes(&mut out, x);
    cbor_int(&mut out, -3);
    cbor_bytes(&mut out, y);
    out
}

/// The attestation object for "none" attestation:
/// `{"fmt": "none", "attStmt": {}, "authData": <bytes>}` in canonical CTAP2 order.
pub fn attestation_object_none(auth_data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(auth_data.len() + 32);
    cbor_head(&mut out, 5, 3);
    cbor_text(&mut out, "fmt");
    cbor_text(&mut out, "none");
    cbor_text(&mut out, "attStmt");
    cbor_head(&mut out, 5, 0);
    cbor_text(&mut out, "authData");
    cbor_bytes(&mut out, auth_data);
    out
}

/// A relying-party id in the form stored and hashed: lower case, a valid host name (no
/// scheme, port, path, or IP address). `None` when it is not one.
pub fn normalize_rp_id(rp_id: &str) -> Option<String> {
    let lower = rp_id.trim().to_ascii_lowercase();
    if lower.is_empty() || !lower.is_ascii() {
        return None;
    }
    let host = host_of(&lower)?;
    // `host_of` accepts URLs; an rp id is the bare host, so it must come back unchanged.
    (host == lower && !host.starts_with('[') && host.parse::<std::net::Ipv4Addr>().is_err()).then_some(host)
}

// ------------------------------------------------------------------ records

/// What a passkey is, without its key: enough to list, match and describe it.
#[derive(Clone, PartialEq, Eq)]
pub struct PasskeyInfo {
    pub entry: Uuid,
    pub credential_id: Vec<u8>,
    /// As stored (compare with [`PasskeyInfo::matches_rp`]).
    pub rp_id: String,
    pub user_name: String,
    /// Empty when the entry stores none.
    pub user_handle: Vec<u8>,
}

impl std::fmt::Debug for PasskeyInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasskeyInfo")
            .field("entry", &self.entry)
            .finish_non_exhaustive()
    }
}

impl PasskeyInfo {
    /// The passkey fields of `entry`, the private key only checked for presence.
    /// `Ok(None)` when the entry has no passkey.
    pub fn of(entry: &Entry) -> Result<Option<PasskeyInfo>, PasskeyError> {
        if !crate::snapshot::has_passkey(entry) {
            return Ok(None);
        }
        let id = entry.id();
        let cred = text(entry, F_CREDENTIAL_ID).ok_or(PasskeyError::Malformed("credential id missing"))?;
        let credential_id = decode_b64(&cred).ok_or(PasskeyError::Malformed("credential id"))?;
        if credential_id.is_empty() || credential_id.len() > MAX_CREDENTIAL_ID_LEN {
            return Err(PasskeyError::Malformed("credential id length"));
        }
        let rp_id = text(entry, F_RELYING_PARTY).ok_or(PasskeyError::Malformed("relying party missing"))?;
        let user_name = text(entry, F_USER_NAME).unwrap_or_default();
        let user_handle = match text(entry, F_USER_HANDLE) {
            Some(h) => decode_b64(&h).ok_or(PasskeyError::Malformed("user handle"))?,
            None => Vec::new(),
        };
        if user_handle.len() > MAX_USER_HANDLE_LEN {
            return Err(PasskeyError::Malformed("user handle length"));
        }
        Ok(Some(PasskeyInfo {
            entry: id,
            credential_id,
            rp_id: canonical_rp(&rp_id),
            user_name,
            user_handle,
        }))
    }

    /// Whether this passkey belongs to relying party `rp_id` (exact, ASCII case ignored,
    /// as host names compare).
    pub fn matches_rp(&self, rp_id: &str) -> bool {
        self.rp_id == canonical_rp(rp_id)
    }
}

/// The one form an rp id is compared and hashed in, for ids made here and ids read from
/// other apps alike: trimmed, ASCII lower case, without a trailing dot. (Making a passkey
/// is stricter: [`normalize_rp_id`].)
fn canonical_rp(rp_id: &str) -> String {
    rp_id.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// A passkey with its private key, read from an entry or just made. `Debug` shows nothing
/// of it; the key is wiped on drop.
pub struct Passkey {
    pub info: PasskeyInfo,
    key: SigningKey,
}

impl std::fmt::Debug for Passkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Passkey")
            .field("entry", &self.info.entry)
            .finish_non_exhaustive()
    }
}

/// What a sign-in returns to the system.
#[derive(Clone)]
pub struct Assertion {
    pub credential_id: Vec<u8>,
    pub authenticator_data: Vec<u8>,
    /// ES256, ASN.1 DER.
    pub signature: Vec<u8>,
    pub user_handle: Vec<u8>,
}

impl std::fmt::Debug for Assertion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Assertion").finish_non_exhaustive()
    }
}

/// What a registration returns to the system.
#[derive(Clone)]
pub struct Registration {
    pub credential_id: Vec<u8>,
    /// CBOR, "none" attestation.
    pub attestation_object: Vec<u8>,
    /// With attested credential data (AT).
    pub authenticator_data: Vec<u8>,
}

impl std::fmt::Debug for Registration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registration").finish_non_exhaustive()
    }
}

fn text(entry: &Entry, name: &str) -> Option<String> {
    let f = entry.field(name)?;
    let v = match f.plain() {
        Some(p) => p.to_owned(),
        None => f.reveal().as_str().to_owned(),
    };
    (!v.trim().is_empty()).then_some(v)
}

impl Passkey {
    /// The passkey of `entry` with its key. `Err(Missing)` when it has none.
    pub fn read(entry: &Entry) -> Result<Passkey, PasskeyError> {
        let info = PasskeyInfo::of(entry)?.ok_or(PasskeyError::Missing)?;
        let field = entry.field(F_PRIVATE_KEY).ok_or(PasskeyError::Missing)?;
        let pem = field.reveal();
        let key = SigningKey::from_pkcs8_pem(pem.as_str().trim())
            .map_err(|_| PasskeyError::Malformed("private key"))?;
        Ok(Passkey { info, key })
    }

    /// A new passkey: a P-256 key and a 32-byte credential id from the OS generator.
    /// `rp_id` must be a host name ([`normalize_rp_id`]); `user_handle` 1 to 64 bytes.
    /// The entry id is nil until the passkey is stored.
    pub fn generate(rp_id: &str, user_name: &str, user_handle: &[u8]) -> Result<Passkey, PasskeyError> {
        let rp_id = normalize_rp_id(rp_id).ok_or(PasskeyError::InvalidInput("relying party id"))?;
        if user_handle.is_empty() || user_handle.len() > MAX_USER_HANDLE_LEN {
            return Err(PasskeyError::InvalidInput("user handle length"));
        }
        let key = loop {
            // Rejection sampling: a 32-byte string is a valid scalar unless it is zero or
            // at least the group order (chance about 2^-32).
            let bytes = kpz_kdbx::crypto::random::secret::<32>().map_err(|_| PasskeyError::Random)?;
            if let Ok(k) = SigningKey::from_slice(bytes.as_slice()) {
                break k;
            }
        };
        let credential_id = kpz_kdbx::crypto::random::bytes::<CREDENTIAL_ID_LEN>()
            .map_err(|_| PasskeyError::Random)?
            .to_vec();
        Ok(Passkey {
            info: PasskeyInfo {
                entry: Uuid::default(),
                credential_id,
                rp_id,
                user_name: user_name.to_owned(),
                user_handle: user_handle.to_vec(),
            },
            key,
        })
    }

    /// The five fields of the storage convention, the private key protected.
    pub fn changes(&self) -> Result<Vec<EntryChange>, PasskeyError> {
        let mut pem = self
            .key
            .to_pkcs8_pem(LineEnding::LF)
            .map_err(|_| PasskeyError::Malformed("private key"))?;
        let pem = SecretString::new(std::mem::take(&mut *pem));
        let plain = |name: &str, v: String| EntryChange::SetField {
            name: name.to_owned(),
            value: FieldValue::Plain(Text::new(v)),
        };
        Ok(vec![
            plain(F_CREDENTIAL_ID, encode_b64url(&self.info.credential_id)),
            EntryChange::SetField {
                name: F_PRIVATE_KEY.to_owned(),
                value: FieldValue::Protected(pem),
            },
            plain(F_RELYING_PARTY, self.info.rp_id.clone()),
            plain(F_USER_NAME, self.info.user_name.clone()),
            plain(F_USER_HANDLE, encode_b64url(&self.info.user_handle)),
        ])
    }

    /// The public key's affine coordinates.
    pub fn public_xy(&self) -> ([u8; 32], [u8; 32]) {
        let point = self.key.verifying_key().to_sec1_point(false);
        let mut x = [0u8; 32];
        let mut y = [0u8; 32];
        if let (Some(px), Some(py)) = (point.x(), point.y()) {
            x.copy_from_slice(px.as_slice());
            y.copy_from_slice(py.as_slice());
        }
        (x, y)
    }

    /// The public key as SEC1 uncompressed point bytes (65 bytes, `04 || x || y`).
    pub fn public_key_sec1(&self) -> Vec<u8> {
        self.key.verifying_key().to_sec1_point(false).as_bytes().to_vec()
    }

    /// The COSE_Key of the public key.
    pub fn cose_public_key(&self) -> Vec<u8> {
        let (x, y) = self.public_xy();
        cose_key(&x, &y)
    }

    /// Authenticator data: SHA-256 of the relying-party id, flags, counter 0, and with
    /// `attested` the attested credential data (AAGUID, credential id, COSE key).
    pub fn authenticator_data(&self, attested: bool) -> Vec<u8> {
        self.authenticator_data_for(attested, true)
    }

    fn authenticator_data_for(&self, attested: bool, verified: bool) -> Vec<u8> {
        let rp_hash = Sha256::digest(self.info.rp_id.to_ascii_lowercase().as_bytes());
        let mut out = Vec::with_capacity(37 + if attested { 18 + 1023 + 77 } else { 0 });
        out.extend_from_slice(&rp_hash);
        let flags = if verified {
            ASSERTION_FLAGS
        } else {
            ASSERTION_FLAGS & !FLAG_UV
        };
        out.push(if attested { flags | FLAG_AT } else { flags });
        out.extend_from_slice(&0u32.to_be_bytes());
        if attested {
            out.extend_from_slice(&AAGUID);
            // At most MAX_CREDENTIAL_ID_LEN (checked on read and on make).
            let len = u16::try_from(self.info.credential_id.len()).unwrap_or(u16::MAX);
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(&self.info.credential_id);
            out.extend_from_slice(&self.cose_public_key());
        }
        out
    }

    /// Sign in: authenticator data and an ES256 signature over
    /// `authenticatorData || clientDataHash`. `client_data_hash` must be 32 bytes.
    pub fn assert(&self, client_data_hash: &[u8]) -> Result<Assertion, PasskeyError> {
        self.assert_with_verification(client_data_hash, true)
    }

    /// A browser's explicit account choice proves presence. Set UV only after
    /// separate, successful verification for this specific sign-in.
    pub fn assert_with_verification(
        &self,
        client_data_hash: &[u8],
        verified: bool,
    ) -> Result<Assertion, PasskeyError> {
        if client_data_hash.len() != 32 {
            return Err(PasskeyError::InvalidInput("client data hash length"));
        }
        let authenticator_data = self.authenticator_data_for(false, verified);
        let mut message = Zeroizing::new(Vec::with_capacity(authenticator_data.len() + 32));
        message.extend_from_slice(&authenticator_data);
        message.extend_from_slice(client_data_hash);
        let signature: DerSignature = self.key.sign(&message);
        Ok(Assertion {
            credential_id: self.info.credential_id.clone(),
            authenticator_data,
            signature: signature.as_bytes().to_vec(),
            user_handle: self.info.user_handle.clone(),
        })
    }

    /// The registration answer for this passkey ("none" attestation, counter 0).
    pub fn registration(&self) -> Registration {
        self.registration_with_verification(true)
    }

    /// Registration from the browser has the same verification rules as an
    /// assertion. An explicit Create click alone proves presence only.
    pub fn registration_with_verification(&self, verified: bool) -> Registration {
        let authenticator_data = self.authenticator_data_for(true, verified);
        Registration {
            credential_id: self.info.credential_id.clone(),
            attestation_object: attestation_object_none(&authenticator_data),
            authenticator_data,
        }
    }

    /// SubjectPublicKeyInfo for AuthenticatorAttestationResponse.getPublicKey().
    pub fn public_key_der(&self) -> Result<Vec<u8>, PasskeyError> {
        self.key
            .verifying_key()
            .to_public_key_der()
            .map(|doc| doc.as_bytes().to_vec())
            .map_err(|_| PasskeyError::Malformed("public key"))
    }
}

// ------------------------------------------------------------------ identities

/// The kind of credential an identity offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityKind {
    Password,
    OneTimeCode,
    Passkey,
}

/// One credential identity for the system's identity store: where and as whom, never a
/// secret. `Debug` shows the entry and kind only.
#[derive(Clone, PartialEq, Eq)]
pub struct CredentialIdentity {
    pub entry: Uuid,
    pub kind: IdentityKind,
    /// A host for passwords and one-time codes, the relying-party id for passkeys.
    pub service: String,
    pub user_name: String,
    /// Passkeys only; empty otherwise.
    pub credential_id: Vec<u8>,
    /// Passkeys only; empty otherwise.
    pub user_handle: Vec<u8>,
}

impl std::fmt::Debug for CredentialIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialIdentity")
            .field("entry", &self.entry)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// `URL`, `KP2A_URL` or `KP2A_URL_<digits>`.
fn is_url_field(name: &str) -> bool {
    name == "URL"
        || name == "KP2A_URL"
        || name
            .strip_prefix("KP2A_URL_")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The changes that take the passkey out of `entry`: every field of the convention, also
/// ones only another app writes. Empty when there is none.
pub fn removal_changes(entry: &Entry) -> Vec<EntryChange> {
    entry
        .fields
        .iter()
        .map(|f| f.name())
        .filter(|name| name.starts_with("KPEX_PASSKEY_"))
        .map(|name| EntryChange::RemoveField(name.to_owned()))
        .collect()
}

/// Where to create a passkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasskeyTarget {
    /// A new entry in this group.
    NewEntryIn(Uuid),
    /// This entry, which must not hold a passkey yet.
    Entry(Uuid),
}

impl Vault {
    /// The passkey of `entry` with its key. `Err(Missing)` when it has none or the entry
    /// does not exist.
    pub fn passkey(&self, entry: &Uuid) -> Result<Passkey, PasskeyError> {
        Passkey::read(self.entry(entry).ok_or(PasskeyError::Missing)?)
    }

    /// Passkeys for relying party `rp_id`, in document order, recycle bin and history
    /// left out. Entries with unreadable passkey fields (the key included) are skipped,
    /// so every passkey listed can sign.
    pub fn passkeys(&self, rp_id: &str) -> Vec<PasskeyInfo> {
        self.entries(false)
            .into_iter()
            .filter_map(|i| PasskeyInfo::of(i.entry).ok().flatten().map(|p| (i.entry, p)))
            .filter(|(e, p)| p.matches_rp(rp_id) && Passkey::read(e).is_ok())
            .map(|(_, p)| p)
            .collect()
    }

    /// Make a passkey and store it (one edit). A new entry gets the relying-party id as
    /// title, the user name, and `https://<rp id>` as URL; an existing entry keeps its
    /// fields and gets those only where they are empty. Returns the entry's id and the
    /// passkey. Refuses an entry that already holds a passkey (`AlreadyPresent`).
    pub fn create_passkey(
        &mut self,
        target: PasskeyTarget,
        rp_id: &str,
        user_name: &str,
        user_handle: &[u8],
        now: Timestamp,
    ) -> Result<(Uuid, Passkey), PasskeyError> {
        let mut passkey = Passkey::generate(rp_id, user_name, user_handle)?;
        let mut changes = passkey.changes()?;
        let empty = |e: Option<&Entry>, name: &str| e.and_then(|e| text(e, name)).is_none();
        let id = match target {
            PasskeyTarget::Entry(id) => {
                let e = self.entry(&id).ok_or(EditError::NoSuchEntry)?;
                if crate::snapshot::has_passkey(e) {
                    return Err(PasskeyError::AlreadyPresent);
                }
                id
            }
            PasskeyTarget::NewEntryIn(group) => {
                self.group(&group).ok_or(EditError::NoSuchGroup)?;
                self.add_entry(&group, now)?
            }
        };
        let current = self.entry(&id);
        let plain = |name: &str, v: String| EntryChange::SetField {
            name: name.to_owned(),
            value: FieldValue::Plain(Text::new(v)),
        };
        let rp = passkey.info.rp_id.clone();
        if empty(current, "Title") {
            changes.push(plain("Title", rp.clone()));
        }
        if empty(current, "UserName") && !user_name.is_empty() {
            changes.push(plain("UserName", user_name.to_owned()));
        }
        if empty(current, "URL") {
            changes.push(plain("URL", format!("https://{rp}")));
        }
        // A separate registration must keep the original login in history
        // even if it was edited in this same KDBX second. A tied timestamp
        // would also let the original win a merge with the on-disk file.
        let last = current
            .and_then(|e| e.times.as_ref())
            .and_then(|t| t.last_modification_time.as_ref())
            .and_then(|time| time.value());
        let at = if matches!(target, PasskeyTarget::Entry(_)) && last == Some(now) {
            Timestamp(now.0.saturating_add(1))
        } else {
            now
        };
        self.edit_entry(&id, changes, at)?;
        passkey.info.entry = id;
        Ok((id, passkey))
    }

    /// Identities for the system's identity store (opt-in in the app): for each entry
    /// outside the recycle bin, a password identity per URL host when it has a password, a
    /// one-time-code identity per URL host when it has OTP settings, and a passkey
    /// identity when it holds a passkey. No secret goes in: user names and URLs are taken
    /// only from fields that are not protected, references are not resolved, and the
    /// password and seeds are only checked for presence.
    pub fn credential_identities(&self) -> Vec<CredentialIdentity> {
        let mut out = Vec::new();
        for item in self.entries(false) {
            let e = item.entry;
            let id = e.id();
            // The key itself is not needed (nor decrypted) here. A user name kept in a
            // protected field stays out: only the passkey's ids go to the system then.
            if let Ok(Some(p)) = PasskeyInfo::of(e)
                && e.field(F_PRIVATE_KEY).is_some_and(|f| !f.is_empty())
            {
                let user_name = if e.field(F_USER_NAME).is_some_and(|f| f.is_protected()) {
                    String::new()
                } else {
                    p.user_name
                };
                out.push(CredentialIdentity {
                    entry: id,
                    kind: IdentityKind::Passkey,
                    service: p.rp_id.to_ascii_lowercase(),
                    user_name,
                    credential_id: p.credential_id,
                    user_handle: p.user_handle,
                });
            }
            let mut hosts: Vec<String> = Vec::new();
            for f in &e.fields {
                if !is_url_field(f.name()) {
                    continue;
                }
                if let Some(h) = f.plain().and_then(host_of)
                    && !hosts.contains(&h)
                {
                    hosts.push(h);
                }
            }
            if hosts.is_empty() {
                continue;
            }
            let user_name = e.plain("UserName").unwrap_or_default().to_owned();
            let has_password = e.field("Password").is_some_and(|f| !f.is_empty());
            let has_otp = matches!(crate::otp::settings_of(e), Ok(Some(_)));
            for (kind, wanted) in [
                (IdentityKind::Password, has_password),
                (IdentityKind::OneTimeCode, has_otp),
            ] {
                if !wanted {
                    continue;
                }
                for h in &hosts {
                    out.push(CredentialIdentity {
                        entry: id,
                        kind,
                        service: h.clone(),
                        user_name: user_name.clone(),
                        credential_id: Vec::new(),
                        user_handle: Vec::new(),
                    });
                }
            }
        }
        out
    }
}
