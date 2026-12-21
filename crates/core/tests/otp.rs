//! One-time codes: RFC vectors, every convention, precedence, write-back.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use kpz_core::otp::{
    Algorithm, Convention, Encoder, OtpError, OtpKind, OtpSettings, changes_for, code, code_and_advance,
    decode_base32, parse_setup_link, parse_uri, to_uri,
};
use kpz_core::{EntryChange, FieldValue, NewDatabase, OtpTarget, Timestamp, Uuid, Vault};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::{SecretBytes, SecretString};

const SENTINEL: &str = "JBSWY3DPEHPK3PXP";

fn ts(unix: i64) -> Timestamp {
    Timestamp::from_unix(unix).unwrap()
}

fn settings(secret: &[u8], alg: Algorithm, enc: Encoder, kind: OtpKind) -> OtpSettings {
    OtpSettings {
        secret: SecretBytes::new(secret.to_vec()),
        algorithm: alg,
        encoder: enc,
        kind,
        issuer: None,
        account: None,
        convention: Convention::OtpAuthUri,
    }
}

fn text(c: &kpz_core::OtpCode) -> String {
    c.code.as_str().to_owned()
}

fn vault() -> (Vault, Uuid) {
    let now = ts(1_800_000_000);
    let mut v = Vault::create(
        NewDatabase {
            name: "T".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        now,
    )
    .unwrap();
    let root = v.root().id();
    let e = v.add_entry(&root, now).unwrap();
    (v, e)
}

fn set(v: &mut Vault, e: &Uuid, fields: &[(&str, &str)]) {
    let ch = fields
        .iter()
        .map(|(n, val)| EntryChange::SetField {
            name: (*n).to_owned(),
            value: FieldValue::Plain((*val).into()),
        })
        .collect();
    v.edit_entry(e, ch, ts(1_800_000_001)).unwrap();
}

fn apply(v: &mut Vault, e: &Uuid, ch: Vec<EntryChange>) {
    v.edit_entry(e, ch, ts(1_800_000_100)).unwrap();
}

fn now_code(v: &Vault, e: &Uuid, unix: i64) -> String {
    text(&v.otp(e, ts(unix)).unwrap().unwrap())
}

// ------------------------------------------------------------------ RFC vectors

#[test]
fn rfc4226_appendix_d() {
    let expected = [
        "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583", "399871", "520489",
    ];
    for (counter, want) in expected.iter().enumerate() {
        let s = settings(
            b"12345678901234567890",
            Algorithm::Sha1,
            Encoder::Digits(6),
            OtpKind::Hotp {
                counter: counter as u64,
            },
        );
        let c = code(&s, ts(0)).unwrap();
        assert_eq!(c.code.as_str(), *want);
        assert_eq!((c.period, c.remaining), (0, 0));
    }
}

#[test]
fn rfc6238_appendix_b() {
    let sha1 = b"12345678901234567890".to_vec();
    let sha256 = b"12345678901234567890123456789012".to_vec();
    let sha512 = b"1234567890123456789012345678901234567890123456789012345678901234".to_vec();
    let table: [(i64, &str, &str, &str); 6] = [
        (59, "94287082", "46119246", "90693936"),
        (1_111_111_109, "07081804", "68084774", "25091201"),
        (1_111_111_111, "14050471", "67062674", "99943326"),
        (1_234_567_890, "89005924", "91819424", "93441116"),
        (2_000_000_000, "69279037", "90698825", "38618901"),
        (20_000_000_000, "65353130", "77737706", "47863826"),
    ];
    for (t, a, b, c) in table {
        for (alg, key, want) in [
            (Algorithm::Sha1, &sha1, a),
            (Algorithm::Sha256, &sha256, b),
            (Algorithm::Sha512, &sha512, c),
        ] {
            let s = settings(key, alg, Encoder::Digits(8), OtpKind::Totp { period: 30 });
            let got = code(&s, ts(t)).unwrap();
            assert_eq!(got.code.as_str(), want, "t={t} {alg:?}");
            assert_eq!(u64::from(got.remaining), 30 - (t as u64 % 30));
            assert_eq!(got.period, 30);
        }
    }
}

#[test]
fn steam_vector_from_first_principles() {
    // RFC 4226 Appendix D, counter 0: the 31-bit truncated value is 0x4c93cf18 =
    // 1284755224 (its last six decimal digits are the RFC's 755224). Steam writes that
    // integer in base 26, least significant digit first, using the alphabet
    // 23456789BCDFGHJKMNPQRTVWXY (index = value % 26, then value /= 26):
    //   1284755224 % 26 = 6  -> 'G'    49413662 % 26 = 6 -> 'G'    1900525 % 26 = 3 -> '5'
    //   73097 % 26 = 5 -> 'F'          2811 % 26 = 3 -> '5'        108 % 26 = 4 -> '6'
    // so five characters give "GG5F5" and six give "GG5F56".
    let s = settings(
        b"12345678901234567890",
        Algorithm::Sha1,
        Encoder::Steam,
        OtpKind::Hotp { counter: 0 },
    );
    assert_eq!(code(&s, ts(0)).unwrap().code.as_str(), "GG5F5");
    let mut s6 = s.clone();
    s6.encoder = Encoder::SteamLen(6);
    assert_eq!(code(&s6, ts(0)).unwrap().code.as_str(), "GG5F56");
}

// ------------------------------------------------------------------ URIs

#[test]
fn uri_parse_variants() {
    let s = parse_uri("otpauth://totp/Example%20Co:alice%40example.com?secret=gezd gnbv&issuer=Example%20Co&ALGORITHM=sha256&Digits=8&period=60").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.algorithm, Algorithm::Sha256);
    assert_eq!(s.encoder, Encoder::Digits(8));
    assert_eq!(s.kind, OtpKind::Totp { period: 60 });
    assert_eq!(s.issuer.as_deref(), Some("Example Co"));
    assert_eq!(s.account.as_deref(), Some("alice@example.com"));
    assert_eq!(s.secret.as_bytes(), b"12345");

    let d = parse_uri("OTPAUTH://TOTP/x?secret=GEZDGNBV").unwrap();
    assert_eq!(d.algorithm, Algorithm::Sha1);
    assert_eq!(d.encoder, Encoder::Digits(6));
    assert_eq!(d.kind, OtpKind::Totp { period: 30 });
    assert_eq!(d.issuer, None);

    let h = parse_uri("otpauth://hotp/a:b?secret=GEZDGNBV&counter=7").unwrap();
    assert_eq!(h.kind, OtpKind::Hotp { counter: 7 });
    assert_eq!(h.issuer.as_deref(), Some("a"));

    // Colon escaped in the label; the issuer parameter wins over the label prefix.
    let c = parse_uri("otpauth://totp/Old:acct?secret=GEZDGNBV&issuer=New").unwrap();
    assert_eq!(c.issuer.as_deref(), Some("New"));
    assert_eq!(c.account.as_deref(), Some("acct"));

    let st = parse_uri("otpauth://totp/Steam:carol?secret=GEZDGNBV&issuer=Steam&encoder=steam").unwrap();
    assert_eq!(st.encoder, Encoder::Steam);
    let st6 = parse_uri("otpauth://totp/s?secret=GEZDGNBV&encoder=steam&digits=6").unwrap();
    assert_eq!(st6.encoder, Encoder::SteamLen(6));
    let st5 = parse_uri("otpauth://totp/s?secret=GEZDGNBV&encoder=steam&digits=5").unwrap();
    assert_eq!(st5.encoder, Encoder::Steam);
}

#[test]
fn uri_round_trip() {
    for (enc, kind, alg) in [
        (
            Encoder::Digits(7),
            OtpKind::Totp { period: 45 },
            Algorithm::Sha512,
        ),
        (Encoder::Steam, OtpKind::Totp { period: 30 }, Algorithm::Sha1),
        (
            Encoder::SteamLen(6),
            OtpKind::Totp { period: 30 },
            Algorithm::Sha1,
        ),
        (
            Encoder::Digits(10),
            OtpKind::Hotp { counter: 99 },
            Algorithm::Sha256,
        ),
    ] {
        let mut s = settings(&[0, 1, 2, 250, 255, 7, 8], alg, enc, kind);
        s.issuer = Some("A: b&c ü".to_owned());
        s.account = Some("me@x.y".to_owned());
        let u = to_uri(&s);
        let p = parse_uri(u.as_str()).unwrap();
        assert_eq!(p.secret.as_bytes(), s.secret.as_bytes());
        assert_eq!((p.algorithm, p.encoder, p.kind), (alg, enc, kind));
        assert_eq!(p.issuer, s.issuer);
        assert_eq!(p.account, s.account);
    }
    let s = settings(
        b"x",
        Algorithm::Sha1,
        Encoder::Steam,
        OtpKind::Totp { period: 30 },
    );
    assert!(to_uri(&s).as_str().contains("digits=5"));
}

#[test]
fn malformed_and_unsupported() {
    let bad = [
        "",
        "otpauth://",
        "http://totp/x?secret=GEZDGNBV",
        "otpauth://totp/x",
        "otpauth://totp/x?secret=",
        "otpauth://totp/x?secret=1!!",
        "otpauth://totp/x?secret=A",
        "otpauth://totp/x?secret=GEZDGNBV&algorithm=MD5",
        "otpauth://totp/x?secret=GEZDGNBV&digits=abc",
        "otpauth://totp/x?secret=GEZDGNBV&period=x",
        "otpauth://hotp/x?secret=GEZDGNBV&counter=-1",
        "otpauth://foo/x?secret=GEZDGNBV",
        "otpauth://totp/%zz?secret=GEZDGNBV",
        "otpauth://totp/%ff?secret=GEZDGNBV",
        "otpauth://totp/\u{e9}\u{e9}\u{e9}",
        "otpauth:/\u{1F600}",
    ];
    for u in bad {
        assert!(parse_uri(u).is_err(), "{u:?}");
    }
    for u in [
        "otpauth://totp/x?secret=GEZDGNBV&digits=5",
        "otpauth://totp/x?secret=GEZDGNBV&digits=11",
        "otpauth://totp/x?secret=GEZDGNBV&digits=0",
        "otpauth://totp/x?secret=GEZDGNBV&period=0",
        "otpauth://totp/x?secret=GEZDGNBV&period=100000",
    ] {
        assert!(matches!(parse_uri(u), Err(OtpError::Unsupported(_))), "{u}");
    }
    // `code` refuses settings built by hand with bad numbers.
    let s = settings(
        b"k",
        Algorithm::Sha1,
        Encoder::Digits(4),
        OtpKind::Totp { period: 30 },
    );
    assert!(matches!(code(&s, ts(100)), Err(OtpError::Unsupported(_))));
    let s = settings(
        b"k",
        Algorithm::Sha1,
        Encoder::Digits(6),
        OtpKind::Totp { period: 0 },
    );
    assert!(matches!(code(&s, ts(100)), Err(OtpError::Unsupported(_))));
}

#[test]
fn base32_decoder() {
    assert_eq!(decode_base32("MZXW6YTBOI======").unwrap().as_bytes(), b"foobar");
    assert_eq!(decode_base32("mzxw 6ytb oi").unwrap().as_bytes(), b"foobar");
    assert_eq!(decode_base32("MY").unwrap().as_bytes(), b"f");
    assert!(decode_base32("").is_none());
    assert!(decode_base32("MZXW=6YTB").is_none());
    assert!(decode_base32("M1").is_none());
    assert!(decode_base32("MZX").is_none());
}

#[test]
fn times_before_1970() {
    let s = settings(
        b"k",
        Algorithm::Sha1,
        Encoder::Digits(6),
        OtpKind::Totp { period: 30 },
    );
    assert_eq!(code(&s, Timestamp(0)).unwrap_err(), OtpError::BadTime);
    assert_eq!(code(&s, ts(-1)).unwrap_err(), OtpError::BadTime);
    assert!(code(&s, ts(0)).is_ok());
    // HOTP does not depend on the time.
    let h = settings(
        b"k",
        Algorithm::Sha1,
        Encoder::Digits(6),
        OtpKind::Hotp { counter: 0 },
    );
    assert!(code(&h, Timestamp(0)).is_ok());
}

// ------------------------------------------------------------------ conventions

const URI: &str =
    "otpauth://totp/Acme:bob?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Acme&digits=6&period=30";

fn reference(unix: i64) -> String {
    let s = parse_uri(URI).unwrap();
    text(&code(&s, ts(unix)).unwrap())
}

#[test]
fn no_otp_fields() {
    let (v, e) = vault();
    assert!(v.otp_settings(&e).unwrap().is_none());
    assert!(v.otp(&e, ts(100)).unwrap().is_none());
    set_nothing_check(&v);
}

fn set_nothing_check(v: &Vault) {
    assert!(v.otp_settings(&Uuid::random().unwrap()).unwrap().is_none());
}

#[test]
fn reads_otp_attribute() {
    let (mut v, e) = vault();
    set(&mut v, &e, &[("otp", URI)]);
    let s = v.otp_settings(&e).unwrap().unwrap();
    assert_eq!(s.convention, Convention::OtpAuthUri);
    assert_eq!(now_code(&v, &e, 1_700_000_000), reference(1_700_000_000));
}

#[test]
fn reads_timeotp_forms() {
    let key = b"12345678901234567890";
    let want = |alg: &str, len: u8, per: u32| {
        let a = match alg {
            "HMAC-SHA-256" => Algorithm::Sha256,
            "HMAC-SHA-512" => Algorithm::Sha512,
            _ => Algorithm::Sha1,
        };
        let s = settings(key, a, Encoder::Digits(len), OtpKind::Totp { period: per });
        text(&code(&s, ts(1_700_000_000)).unwrap())
    };
    let forms: [(&str, &str); 4] = [
        ("TimeOtp-Secret", "12345678901234567890"),
        ("TimeOtp-Secret-Hex", "3132333435363738393031323334353637383930"),
        ("TimeOtp-Secret-Base32", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
        ("TimeOtp-Secret-Base64", "MTIzNDU2Nzg5MDEyMzQ1Njc4OTA="),
    ];
    for (name, val) in forms {
        let (mut v, e) = vault();
        set(&mut v, &e, &[(name, val)]);
        assert_eq!(
            v.otp_settings(&e).unwrap().unwrap().convention,
            Convention::KeePassTimeOtp
        );
        assert_eq!(
            now_code(&v, &e, 1_700_000_000),
            want("HMAC-SHA-1", 6, 30),
            "{name}"
        );
        set(
            &mut v,
            &e,
            &[
                ("TimeOtp-Length", "8"),
                ("TimeOtp-Period", "60"),
                ("TimeOtp-Algorithm", "HMAC-SHA-512"),
            ],
        );
        assert_eq!(
            now_code(&v, &e, 1_700_000_000),
            want("HMAC-SHA-512", 8, 60),
            "{name}"
        );
    }
}

#[test]
fn reads_hmacotp_forms() {
    let forms: [(&str, &str); 4] = [
        ("HmacOtp-Secret", "12345678901234567890"),
        ("HmacOtp-Secret-Hex", "3132333435363738393031323334353637383930"),
        ("HmacOtp-Secret-Base32", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
        ("HmacOtp-Secret-Base64", "MTIzNDU2Nzg5MDEyMzQ1Njc4OTA="),
    ];
    for (name, val) in forms {
        let (mut v, e) = vault();
        set(&mut v, &e, &[(name, val)]);
        let s = v.otp_settings(&e).unwrap().unwrap();
        assert_eq!(s.convention, Convention::KeePassHmacOtp);
        assert_eq!(s.kind, OtpKind::Hotp { counter: 0 });
        assert_eq!(now_code(&v, &e, 5), "755224");
        set(&mut v, &e, &[("HmacOtp-Counter", "3")]);
        assert_eq!(now_code(&v, &e, 5), "969429");
    }
}

#[test]
fn reads_legacy_pair() {
    let (mut v, e) = vault();
    set(&mut v, &e, &[("TOTP Seed", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ")]);
    let s = v.otp_settings(&e).unwrap().unwrap();
    assert_eq!(s.convention, Convention::LegacySeedSettings);
    assert_eq!(
        (s.encoder, s.kind),
        (Encoder::Digits(6), OtpKind::Totp { period: 30 })
    );
    set(&mut v, &e, &[("TOTP Settings", "60;8")]);
    let s = v.otp_settings(&e).unwrap().unwrap();
    assert_eq!(
        (s.encoder, s.kind),
        (Encoder::Digits(8), OtpKind::Totp { period: 60 })
    );
    set(&mut v, &e, &[("TOTP Settings", "30;S")]);
    assert_eq!(v.otp_settings(&e).unwrap().unwrap().encoder, Encoder::Steam);
    // A URI in the seed field.
    set(&mut v, &e, &[("TOTP Seed", URI)]);
    assert_eq!(now_code(&v, &e, 1_700_000_000), reference(1_700_000_000));
    assert_eq!(
        v.otp_settings(&e).unwrap().unwrap().convention,
        Convention::LegacySeedSettings
    );
}

#[test]
fn precedence() {
    let (mut v, e) = vault();
    set(
        &mut v,
        &e,
        &[
            ("TOTP Seed", "MFRGGZDF"),
            ("HmacOtp-Secret", "hmac"),
            ("TimeOtp-Secret", "time"),
        ],
    );
    assert_eq!(
        v.otp_settings(&e).unwrap().unwrap().convention,
        Convention::KeePassTimeOtp
    );
    set(&mut v, &e, &[("TimeOtp-Secret", "")]);
    assert_eq!(
        v.otp_settings(&e).unwrap().unwrap().convention,
        Convention::KeePassHmacOtp
    );
    set(&mut v, &e, &[("HmacOtp-Secret", "")]);
    assert_eq!(
        v.otp_settings(&e).unwrap().unwrap().convention,
        Convention::LegacySeedSettings
    );
    set(&mut v, &e, &[("otp", URI)]);
    assert_eq!(
        v.otp_settings(&e).unwrap().unwrap().convention,
        Convention::OtpAuthUri
    );
}

#[test]
fn present_but_broken_is_an_error() {
    let (mut v, e) = vault();
    set(
        &mut v,
        &e,
        &[("otp", "otpauth://totp/x?secret=!!"), ("TOTP Seed", "MFRGGZDF")],
    );
    assert!(matches!(v.otp_settings(&e), Err(OtpError::Malformed(_))));
    assert!(v.otp(&e, ts(100)).is_err());

    let (mut v, e) = vault();
    set(&mut v, &e, &[("TimeOtp-Secret-Hex", "xyz")]);
    assert!(v.otp_settings(&e).is_err());
    set(
        &mut v,
        &e,
        &[("TimeOtp-Secret-Hex", "00ff"), ("TimeOtp-Secret", "also")],
    );
    assert!(v.otp_settings(&e).is_err());
    set(&mut v, &e, &[("TimeOtp-Secret", ""), ("TimeOtp-Length", "3")]);
    assert!(matches!(v.otp_settings(&e), Err(OtpError::Unsupported(_))));
    set(
        &mut v,
        &e,
        &[("TimeOtp-Length", "6"), ("TimeOtp-Algorithm", "HMAC-MD5")],
    );
    assert!(v.otp_settings(&e).is_err());
    set(&mut v, &e, &[("TimeOtp-Algorithm", ""), ("TimeOtp-Period", "0")]);
    assert!(matches!(v.otp_settings(&e), Err(OtpError::Unsupported(_))));
}

// ------------------------------------------------------------------ write back

#[test]
fn write_back_round_trips() {
    // Each case: starting fields, a change to the settings, the convention expected after.
    let cases: [(&[(&str, &str)], Convention); 8] = [
        (&[("otp", URI)], Convention::OtpAuthUri),
        (
            &[("TimeOtp-Secret", "12345678901234567890")],
            Convention::KeePassTimeOtp,
        ),
        (
            &[("TimeOtp-Secret-Hex", "3132333435363738393031323334353637383930")],
            Convention::KeePassTimeOtp,
        ),
        (
            &[("TimeOtp-Secret-Base32", "GEZDGNBVGY3TQOJQ")],
            Convention::KeePassTimeOtp,
        ),
        (
            &[("TimeOtp-Secret-Base64", "MTIzNDU2Nzg5MDEyMzQ1Njc4OTA=")],
            Convention::KeePassTimeOtp,
        ),
        (
            &[
                ("HmacOtp-Secret-Base32", "GEZDGNBVGY3TQOJQ"),
                ("HmacOtp-Counter", "4"),
            ],
            Convention::KeePassHmacOtp,
        ),
        (
            &[("TOTP Seed", "GEZDGNBVGY3TQOJQ"), ("TOTP Settings", "30;6")],
            Convention::LegacySeedSettings,
        ),
        (&[("TOTP Seed", URI)], Convention::LegacySeedSettings),
    ];
    for (fields, conv) in cases {
        let (mut v, e) = vault();
        set(&mut v, &e, fields);
        let mut s = v.otp_settings(&e).unwrap().unwrap();
        assert_eq!(s.convention, conv);
        // Unchanged settings write back to the same codes.
        let before = now_code(&v, &e, 1_700_000_000);
        let ch = changes_for(v.entry(&e).unwrap(), &s);
        apply(&mut v, &e, ch);
        assert_eq!(now_code(&v, &e, 1_700_000_000), before);
        assert_eq!(v.otp_settings(&e).unwrap().unwrap().convention, conv);
        // A changed period (and digits where the form allows) reads back.
        if let OtpKind::Totp { .. } = s.kind {
            s.kind = OtpKind::Totp { period: 60 };
            s.encoder = Encoder::Digits(8);
        }
        let ch = changes_for(v.entry(&e).unwrap(), &s);
        apply(&mut v, &e, ch);
        let r = v.otp_settings(&e).unwrap().unwrap();
        assert_eq!(r.convention, conv);
        assert_eq!((r.kind, r.encoder, r.algorithm), (s.kind, s.encoder, s.algorithm));
        assert_eq!(r.secret.as_bytes(), s.secret.as_bytes());
    }
}

#[test]
fn write_back_keeps_secret_form_and_protects() {
    let (mut v, e) = vault();
    set(&mut v, &e, &[("TimeOtp-Secret-Hex", "00ff10")]);
    let s = v.otp_settings(&e).unwrap().unwrap();
    let ch = changes_for(v.entry(&e).unwrap(), &s);
    for c in &ch {
        if let EntryChange::SetField { name, value } = c
            && name.contains("Secret")
        {
            assert_eq!(name, "TimeOtp-Secret-Hex");
            assert!(matches!(value, FieldValue::Protected(_)));
        }
    }
    apply(&mut v, &e, ch);
    let f = v.entry(&e).unwrap().field("TimeOtp-Secret-Hex").unwrap();
    assert!(f.plain().is_none(), "the secret is stored protected");
    assert!(v.entry(&e).unwrap().field("TimeOtp-Secret").is_none());

    // A UTF-8 secret that is no longer UTF-8 moves to base32.
    let (mut v, e) = vault();
    set(&mut v, &e, &[("TimeOtp-Secret", "abc")]);
    let mut s = v.otp_settings(&e).unwrap().unwrap();
    s.secret = SecretBytes::new(vec![0xff, 0xfe, 0x00]);
    let ch = changes_for(v.entry(&e).unwrap(), &s);
    apply(&mut v, &e, ch);
    assert!(v.entry(&e).unwrap().field("TimeOtp-Secret").is_none());
    assert_eq!(
        v.otp_settings(&e).unwrap().unwrap().secret.as_bytes(),
        &[0xff, 0xfe, 0x00]
    );
}

#[test]
fn new_entry_gets_uri_and_unrepresentable_falls_back() {
    let (mut v, e) = vault();
    let mut s = settings(
        b"secret-bytes",
        Algorithm::Sha256,
        Encoder::Steam,
        OtpKind::Totp { period: 30 },
    );
    s.issuer = Some("Steam".to_owned());
    s.account = Some("carol".to_owned());
    let ch = changes_for(v.entry(&e).unwrap(), &s);
    assert_eq!(ch.len(), 1);
    apply(&mut v, &e, ch);
    let f = v.entry(&e).unwrap().field("otp").unwrap();
    assert!(f.plain().is_none(), "protected");
    let r = v.otp_settings(&e).unwrap().unwrap();
    assert_eq!((r.encoder, r.algorithm), (Encoder::Steam, Algorithm::Sha256));

    // Steam does not fit TimeOtp-*: the URI is written and wins.
    let (mut v, e) = vault();
    set(&mut v, &e, &[("TimeOtp-Secret", "abc")]);
    let mut s = v.otp_settings(&e).unwrap().unwrap();
    s.encoder = Encoder::Steam;
    let ch = changes_for(v.entry(&e).unwrap(), &s);
    apply(&mut v, &e, ch);
    assert_eq!(v.otp_settings(&e).unwrap().unwrap().encoder, Encoder::Steam);
}

#[test]
fn hotp_counter_increments() {
    for (fields, start) in [
        (
            &[(
                "otp",
                "otpauth://hotp/x?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=2",
            )][..],
            2u64,
        ),
        (
            &[
                ("HmacOtp-Secret", "12345678901234567890"),
                ("HmacOtp-Counter", "2"),
            ][..],
            2,
        ),
    ] {
        let (mut v, e) = vault();
        set(&mut v, &e, fields);
        for i in 0..3u64 {
            let s = v.otp_settings(&e).unwrap().unwrap();
            let (c, ch) = code_and_advance(v.entry(&e).unwrap(), &s, ts(0)).unwrap();
            let want =
                ["359152", "969429", "338314", "254676", "287922"][usize::try_from(start + i - 2).unwrap()];
            assert_eq!(c.code.as_str(), want);
            assert!(!ch.is_empty());
            apply(&mut v, &e, ch);
            assert_eq!(
                v.otp_settings(&e).unwrap().unwrap().kind,
                OtpKind::Hotp {
                    counter: start + i + 1
                }
            );
        }
    }
    // TOTP: nothing to store.
    let (mut v, e) = vault();
    set(&mut v, &e, &[("otp", URI)]);
    let s = v.otp_settings(&e).unwrap().unwrap();
    let (_, ch) = code_and_advance(v.entry(&e).unwrap(), &s, ts(100)).unwrap();
    assert!(ch.is_empty());
    // Counter overflow is refused.
    let mut h = settings(
        b"k",
        Algorithm::Sha1,
        Encoder::Digits(6),
        OtpKind::Hotp { counter: u64::MAX },
    );
    h.convention = Convention::OtpAuthUri;
    assert!(code_and_advance(v.entry(&e).unwrap(), &h, ts(0)).is_err());
}

// ------------------------------------------------------------------ no secrets in Debug

#[test]
fn debug_has_no_secret() {
    let uri = format!("otpauth://totp/Acme:bob?secret={SENTINEL}&issuer=Acme");
    let s = parse_uri(&uri).unwrap();
    let c = code(&s, ts(1_700_000_000)).unwrap();
    let dbg = format!("{s:?} {c:?} {:?}", c.code);
    assert!(!dbg.contains(SENTINEL));
    assert!(!dbg.contains(c.code.as_str()));
    assert!(!dbg.contains("bob"));
    for e in [
        OtpError::Malformed("x"),
        parse_uri(&format!("otpauth://totp/{SENTINEL}?secret=!{SENTINEL}")).unwrap_err(),
        parse_uri(&format!("otpauth://totp/{SENTINEL}?secret={SENTINEL}&digits=99")).unwrap_err(),
    ] {
        let t = format!("{e:?} {e}");
        assert!(!t.contains(SENTINEL));
    }
    let ch = changes_for(&vault_entry(), &s);
    assert!(!format!("{ch:?}").contains(SENTINEL));
    let _ = SecretString::default();
}

fn vault_entry() -> kpz_core::Entry {
    let (v, e) = vault();
    v.entry(&e).unwrap().clone()
}

// ------------------------------------------------------------------ review fixes

#[test]
fn unknown_encoder_is_unsupported_and_bare_segments_are_skipped() {
    assert!(matches!(
        parse_uri("otpauth://totp/x?secret=GEZDGNBV&encoder=motp"),
        Err(OtpError::Unsupported(_))
    ));
    let s = parse_uri("otpauth://totp/x?secret=GEZDGNBV&encoder=STEAM").unwrap();
    assert_eq!(s.encoder, Encoder::Steam);
    // A segment without `=` is ignored, not read as a key with an empty value.
    let s = parse_uri("otpauth://totp/x?GEZDGNBV&secret=GEZDGNBV&digits").unwrap();
    assert_eq!(s.encoder, Encoder::Digits(6));
    assert!(matches!(
        parse_uri("otpauth://totp/x?secret"),
        Err(OtpError::Malformed(_))
    ));
}

#[test]
fn empty_secret_is_malformed() {
    for kind in [OtpKind::Totp { period: 30 }, OtpKind::Hotp { counter: 0 }] {
        let s = settings(b"", Algorithm::Sha1, Encoder::Digits(6), kind);
        assert!(matches!(code(&s, ts(100)), Err(OtpError::Malformed(_))));
    }
}

#[test]
fn raw_secret_is_kept_only_when_it_is_safe() {
    for (name, prefix, bad) in [
        ("TimeOtp-Secret", "TimeOtp-Secret", "   "),
        ("TimeOtp-Secret", "TimeOtp-Secret", "a\u{1}b"),
        ("HmacOtp-Secret", "HmacOtp-Secret", "   "),
        ("HmacOtp-Secret", "HmacOtp-Secret", "a\nb"),
    ] {
        let (mut v, e) = vault();
        set(&mut v, &e, &[(name, "abc")]);
        let mut s = v.otp_settings(&e).unwrap().unwrap();
        s.secret = SecretBytes::new(bad.as_bytes().to_vec());
        let ch = changes_for(v.entry(&e).unwrap(), &s);
        apply(&mut v, &e, ch);
        let entry = v.entry(&e).unwrap();
        assert!(entry.field(prefix).is_none(), "{bad:?}");
        assert!(entry.field(&format!("{prefix}-Base32")).is_some(), "{bad:?}");
        assert_eq!(
            v.otp_settings(&e).unwrap().unwrap().secret.as_bytes(),
            bad.as_bytes()
        );
    }
    // A plain printable secret stays raw.
    let (mut v, e) = vault();
    set(&mut v, &e, &[("TimeOtp-Secret", "abc")]);
    let s = v.otp_settings(&e).unwrap().unwrap();
    let ch = changes_for(v.entry(&e).unwrap(), &s);
    apply(&mut v, &e, ch);
    assert!(v.entry(&e).unwrap().field("TimeOtp-Secret").is_some());
}

#[test]
fn timeotp_length_guard_is_6_to_8() {
    for (digits, fits) in [(5u8, false), (6, true), (8, true), (9, false), (10, false)] {
        let (mut v, e) = vault();
        set(&mut v, &e, &[("TimeOtp-Secret", "abc")]);
        let mut s = v.otp_settings(&e).unwrap().unwrap();
        s.encoder = Encoder::Digits(digits);
        let ch = changes_for(v.entry(&e).unwrap(), &s);
        let has_length = ch
            .iter()
            .any(|c| matches!(c, EntryChange::SetField { name, .. } if name == "TimeOtp-Length"));
        assert_eq!(has_length, fits, "{digits}");
    }
}

#[test]
fn uri_in_legacy_seed_is_updated_in_place() {
    for uri in [
        "otpauth://hotp/x?secret=GEZDGNBV&counter=3",
        "otpauth://totp/x?secret=GEZDGNBV&algorithm=SHA256",
        "otpauth://totp/x?secret=GEZDGNBV",
    ] {
        let (mut v, e) = vault();
        set(&mut v, &e, &[("TOTP Seed", uri)]);
        let s = v.otp_settings(&e).unwrap().unwrap();
        assert_eq!(s.convention, Convention::LegacySeedSettings);
        let ch = changes_for(v.entry(&e).unwrap(), &s);
        apply(&mut v, &e, ch);
        let entry = v.entry(&e).unwrap();
        assert!(entry.field("otp").is_none(), "{uri}");
        assert!(entry.field("TOTP Settings").is_none(), "{uri}");
        let r = v.otp_settings(&e).unwrap().unwrap();
        assert_eq!((r.kind, r.algorithm), (s.kind, s.algorithm), "{uri}");
    }
}

#[test]
fn encoders_round_trip_through_long_secrets() {
    // Long enough that a growing buffer would have moved several times.
    let secret: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
    let mut s = settings(
        &secret,
        Algorithm::Sha512,
        Encoder::Digits(8),
        OtpKind::Totp { period: 30 },
    );
    s.issuer = Some("Issuer \u{e9}".to_owned());
    s.account = Some("a b@c".to_owned());
    let back = parse_uri(to_uri(&s).as_str()).unwrap();
    assert_eq!(back.secret.as_bytes(), &secret[..]);
    assert_eq!(back.issuer, s.issuer);
    assert_eq!(back.account, s.account);
    for (field, name) in [
        ("TimeOtp-Secret-Hex", "hex"),
        ("TimeOtp-Secret-Base64", "base64"),
        ("TimeOtp-Secret-Base32", "base32"),
    ] {
        let (mut v, e) = vault();
        set(&mut v, &e, &[(field, "AA")]);
        let mut t = v.otp_settings(&e).unwrap().unwrap();
        t.secret = SecretBytes::new(secret.clone());
        t.encoder = Encoder::Digits(8);
        let ch = changes_for(v.entry(&e).unwrap(), &t);
        apply(&mut v, &e, ch);
        assert_eq!(
            v.otp_settings(&e).unwrap().unwrap().secret.as_bytes(),
            &secret[..],
            "{name}"
        );
    }
}

// ------------------------------------------------------------------ setup links

const SETUP: &str = "otpauth://totp/Example:demo%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example";

fn field(v: &Vault, e: &Uuid, name: &str) -> Option<String> {
    let f = v.entry(e).unwrap().field(name)?;
    Some(f.reveal().as_str().to_owned())
}

fn otp_names(v: &Vault, e: &Uuid) -> Vec<String> {
    let mut names: Vec<String> = v
        .entry(e)
        .unwrap()
        .fields
        .iter()
        .map(|f| f.name().to_owned())
        .filter(|n| n.to_ascii_lowercase().contains("otp"))
        .collect();
    names.sort();
    names
}

#[test]
fn setup_link_makes_a_named_entry() {
    let (mut v, _) = vault();
    let now = ts(1_800_000_100);
    let s = parse_setup_link(SETUP).unwrap();
    let group = v.root().id();
    let id = v.set_up_otp(OtpTarget::NewEntryIn(group), &s, now).unwrap();
    assert_eq!(field(&v, &id, "Title").as_deref(), Some("Example"));
    assert_eq!(field(&v, &id, "UserName").as_deref(), Some("demo@example.com"));
    assert!(v.entry(&id).unwrap().field("otp").unwrap().is_protected());
    let expected = code(&parse_uri(SETUP).unwrap(), now).unwrap();
    assert_eq!(text(&v.otp(&id, now).unwrap().unwrap()), text(&expected));
}

#[test]
fn setup_link_replaces_every_older_form_and_keeps_the_rest() {
    let now = ts(1_800_000_100);
    let old = "GEZDGNBVGY3TQOJQ";
    let old_uri = format!("otpauth://totp/x?secret={old}");
    let s = parse_setup_link(SETUP).unwrap();
    let expected = text(&code(&s, now).unwrap());
    // Fields before, one-time-code fields after.
    type Case<'a> = (&'a [(&'a str, &'a str)], &'a [&'a str]);
    let cases: [Case; 5] = [
        (&[("otp", &old_uri)], &["otp"]),
        // Two conventions side by side: the one that is read stays, the stale one goes.
        (
            &[
                ("otp", &old_uri),
                ("TimeOtp-Secret-Base32", old),
                ("TimeOtp-Period", "60"),
            ],
            &["otp"],
        ),
        (
            &[("TimeOtp-Secret-Base32", old), ("TimeOtp-Period", "60")],
            &[
                "TimeOtp-Algorithm",
                "TimeOtp-Length",
                "TimeOtp-Period",
                "TimeOtp-Secret-Base32",
            ],
        ),
        (
            &[("TOTP Seed", old), ("TOTP Settings", "60;8")],
            &["TOTP Seed", "TOTP Settings"],
        ),
        // Unreadable: nothing to keep.
        (&[("otp", "otpauth://totp/x")], &["otp"]),
    ];
    for (before, after) in cases {
        let (mut v, e) = vault();
        set(&mut v, &e, before);
        set(
            &mut v,
            &e,
            &[("Title", "Mine"), ("Password", "kept"), ("PIN", "1234")],
        );
        assert_eq!(v.set_up_otp(OtpTarget::Entry(e), &s, now), Ok(e));
        assert_eq!(otp_names(&v, &e), after);
        assert_eq!(text(&v.otp(&e, now).unwrap().unwrap()), expected);
        for (name, value) in [("Title", "Mine"), ("Password", "kept"), ("PIN", "1234")] {
            assert_eq!(field(&v, &e, name).as_deref(), Some(value));
        }
        assert!(v.entry(&e).unwrap().history.is_some());
    }
}

#[test]
fn setup_link_is_checked_before_use() {
    assert!(matches!(
        parse_setup_link("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1"),
        Err(OtpError::Unsupported(_))
    ));
    for bad in [
        "",
        "https://example.com",
        "otpauth://totp/x",
        "otpauth-migration://offline?data=AA",
    ] {
        assert!(matches!(parse_setup_link(bad), Err(OtpError::Malformed(_))));
    }
    let long = format!("{SETUP}&image={}", "a".repeat(5000));
    assert!(matches!(parse_setup_link(&long), Err(OtpError::Malformed(_))));

    // Names: control and direction characters go, length is bounded, blank is none.
    let tricky = format!(
        "otpauth://totp/%0A?secret={SENTINEL}&issuer=%E2%80%AEEx%00am%0Aple{}",
        "x".repeat(400)
    );
    let s = parse_setup_link(&tricky).unwrap();
    let issuer = s.issuer.unwrap();
    assert!(issuer.starts_with("Examplex"));
    assert_eq!(issuer.chars().count(), 200);
    assert_eq!(s.account, None);
}

#[test]
fn setup_needs_an_existing_target() {
    let (mut v, _) = vault();
    let now = ts(1_800_000_100);
    let s = parse_setup_link(SETUP).unwrap();
    let nowhere = Uuid::from_hex(&"0".repeat(31).chars().chain(['1']).collect::<String>()).unwrap();
    assert!(v.set_up_otp(OtpTarget::Entry(nowhere), &s, now).is_err());
    assert!(v.set_up_otp(OtpTarget::NewEntryIn(nowhere), &s, now).is_err());
}
