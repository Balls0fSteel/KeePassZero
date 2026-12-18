//! URL matching: host extraction, registrable domains and `Vault::match_url`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use kpz_core::urlmatch::{MatchLevel, MatchOptions, host_of, registrable_domain};
use kpz_core::{EntryChange, FieldValue, NewDatabase, Timestamp, Vault};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::SecretString;
use proptest::prelude::*;

#[test]
fn host_of_table() {
    let cases: &[(&str, Option<&str>)] = &[
        ("example.com", Some("example.com")),
        ("example.com/login", Some("example.com")),
        ("https://Example.COM:8443/x", Some("example.com")),
        ("//host/path", Some("host")),
        ("  https://example.com/  ", Some("example.com")),
        ("https://user:pw@example.com/", Some("example.com")),
        ("user:pw@example.com", Some("example.com")),
        ("user@example.com", Some("example.com")),
        ("https://good.com@evil.com/", Some("evil.com")), // privacy-check: allow
        ("https://good.com:443@evil.com/", Some("evil.com")), // privacy-check: allow
        ("example.com:8443", Some("example.com")),
        ("example.com:8443/x?y#z", Some("example.com")),
        ("localhost:8080", Some("localhost")),
        ("http://localhost", Some("localhost")),
        ("http://192.0.2.10:8080/a", Some("192.0.2.10")),
        ("192.0.2.10", Some("192.0.2.10")),
        ("http://[::1]:8080/", Some("[::1]")),
        ("[2001:DB8:0:0:0:0:0:1]", Some("[2001:db8::1]")),
        ("https://example.com./", Some("example.com")),
        ("https://www.example.com", Some("www.example.com")),
        ("HTTPS://WWW.EXAMPLE.COM", Some("www.example.com")),
        ("https://example.com?x=1", Some("example.com")),
        ("https://example.com#frag", Some("example.com")),
        ("https://example.com\\path", Some("example.com")),
        ("ftp://files.example.com/x", Some("files.example.com")),
        ("https://sub_domain.example.com", Some("sub_domain.example.com")),
        ("https://bücher.example/", Some("xn--bcher-kva.example")),
        ("münchen.de", Some("xn--mnchen-3ya.de")),
        ("https://BÜCHER.example", Some("xn--bcher-kva.example")),
        ("пример.рф", Some("xn--e1afmkfd.xn--p1ai")),
        ("xn--bcher-kva.example", Some("xn--bcher-kva.example")),
        ("example。com", Some("example.com")),
        ("https://example.com:", Some("example.com")),
        ("", None),
        ("   ", None),
        ("https://", None),
        ("https:///path", None),
        ("androidapp://com.example.app", None),
        ("mailto:a@example.com", None),
        ("file:///etc/passwd", None),
        ("javascript:alert(1)", None),
        ("data:text/html,<b>x</b>", None),
        ("https://exa%6dple.com/", None),
        ("https://example.com%2f.evil.net/", None),
        ("https://exa mple.com", None),
        ("https://example.com:99999", None),
        ("https://example.com:80a", None),
        ("https://example.com:0", None),
        ("https://a..b", None),
        ("https://.example.com", None),
        ("https://example.com..", None),
        ("http://[::1", None),
        ("http://[zzz]/", None),
        ("http://[::1]x", None),
        ("http://999.1.1.1/", None),
        ("http://192.0.2.1.5/", None),
        ("http://192.0.2.08/", None),
        // Not a number (`g`), so a name, as in browsers.
        ("http://192.0.2.0xg/", Some("192.0.2.0xg")),
        ("http://192.0.2.256/", None),
        ("http://192.0.65536/", None),
        ("http://4294967296/", None),
        ("http://99999999999999999999999/", None),
        ("http://example.0x1/", None),
        ("http://evil.0.0x1/", None),
        ("http://example.123/", None),
        ("http://example.0x/", None),
        ("a@b@", None),
        ("https://ex<ample.com", None),
        ("https://exa\u{0}mple.com", None),
        ("::", None),
    ];
    for (input, want) in cases {
        assert_eq!(host_of(input).as_deref(), *want, "input {input:?}");
    }
}

#[test]
fn ipv4_forms_follow_whatwg() {
    // Every spelling a browser reads as 192.0.2.1 comes back in dotted form.
    for input in [
        "http://192.0.2.1/",
        "http://192.0.2.0x1/",
        "http://192.0.2.0X1/",
        "http://0xc0.0.2.1/",
        "http://0300.0.02.01/",
        "http://0300.0x0.002.1/",
        "http://192.0.513/",
        "http://192.513/",
        "http://3221225985/",
        "http://0xc0000201/",
        "http://030000001001/",
        "http://192.0.2.1./",
        "192.0.2.0x1",
    ] {
        assert_eq!(host_of(input).as_deref(), Some("192.0.2.1"), "input {input:?}");
    }
    assert_eq!(host_of("http://0x/").as_deref(), Some("0.0.0.0"));
    assert_eq!(host_of("http://198.51.100.0x/").as_deref(), Some("198.51.100.0"));
    for input in [
        "192.0.2.0x1",
        "0xc0.0.2.1",
        "3221225985",
        "example.0x1",
        "a.b.0x1",
    ] {
        assert_eq!(registrable_domain(input), None, "input {input:?}");
    }
}

#[test]
fn hex_and_short_ipv4_match_only_the_same_address() {
    use MatchLevel::Exact;
    // Review finding 3: a hex last label used to pass as a name with the registrable
    // domain `0.0x1`, so one address's credential went to another.
    assert_eq!(level_for("http://192.0.2.0x1", "http://198.51.100.0x1"), None);
    assert_eq!(level_for("http://192.0.2.0x1", "http://203.0.113.0x1"), None);
    assert_eq!(level_for("http://192.0.2.0x1", "http://evil.0.0x1"), None);
    assert_eq!(level_for("http://192.0.2.0x1", "http://evil.2.0x1"), None);
    assert_eq!(level_for("http://example.0x1", "http://evil.example.0x1"), None);
    // The same address in other spellings is the same host.
    assert_eq!(level_for("http://192.0.2.0x1", "http://192.0.2.1/"), Some(Exact));
    assert_eq!(level_for("http://192.0.2.1", "http://3221225985/"), Some(Exact));
    assert_eq!(level_for("http://0300.0.2.1", "http://192.0.513/"), Some(Exact));
    assert_eq!(level_for("http://192.0.2.1", "http://192.0.2.2"), None);
}

#[test]
fn known_scheme_is_never_user_info() {
    // Review finding 1: `http:user@example.com` was read as user info `http:user` on a
    // bare domain, so an https credential went to plain http (and to `ftp:`, `sip:`).
    for input in [
        "http:user@example.com/login", // privacy-check: allow
        "HTTPS:user@example.com",      // privacy-check: allow
        "ftp:x@example.com",           // privacy-check: allow
        "ws:x@example.com",            // privacy-check: allow
        "ssh:x@example.com",           // privacy-check: allow
        "mailto:x@example.com",        // privacy-check: allow
        "file:x@example.com",          // privacy-check: allow
        "http:example.com",
        "https:example.com/login",
        "http:\\example.com",
    ] {
        assert_eq!(host_of(input), None, "input {input:?}");
    }
    // Unknown scheme: a stored URL is read leniently as `user:pw@host`.
    assert_eq!(host_of("sip:alice@example.com").as_deref(), Some("example.com")); // privacy-check: allow
    assert_eq!(host_of("user:pw@example.com").as_deref(), Some("example.com")); // privacy-check: allow
    for req in [
        "http:user@example.com/login", // privacy-check: allow
        "ftp:x@example.com",           // privacy-check: allow
        "sip:alice@example.com",       // privacy-check: allow
        "xmpp:alice@example.com",      // privacy-check: allow
        "acct:alice@example.com",      // privacy-check: allow
        "ws:x@example.com",            // privacy-check: allow
        "https:example.com",
    ] {
        assert_eq!(level_for("https://example.com", req), None, "request {req:?}");
        assert_eq!(level_for("example.com", req), None, "request {req:?}");
    }
}

#[test]
fn requests_without_scheme_carry_no_user_info() {
    use MatchLevel::Exact;
    for req in [
        "user@example.com",         // privacy-check: allow
        "user:pw@example.com",      // privacy-check: allow
        "//user@example.com/",      // privacy-check: allow
        "good.example@example.com", // privacy-check: allow
    ] {
        assert_eq!(level_for("https://example.com", req), None, "request {req:?}");
    }
    // With a scheme, user info is fine and the host decides.
    assert_eq!(
        level_for("https://example.com", "https://user@example.com/"), // privacy-check: allow
        Some(Exact)
    );
    // Stored side stays lenient: users type `user@host`.
    assert_eq!(level_for("user@example.com", "https://example.com/"), Some(Exact)); // privacy-check: allow
    assert_eq!(level_for("user@example.com", "example.com"), Some(Exact)); // privacy-check: allow
}

#[test]
fn non_web_schemes_never_match_a_bare_domain() {
    use MatchLevel::{Exact, Host};
    // Review finding 2.
    for stored in [
        "ssh://example.com",
        "ftp://example.com",
        "ftps://example.com",
        "sftp://example.com",
        "ws://example.com",
        "wss://example.com",
        "ssh://example.com:22",
    ] {
        assert_eq!(level_for(stored, "example.com"), None, "stored {stored:?}");
        assert_eq!(level_for(stored, "www.example.com"), None, "stored {stored:?}");
        assert_eq!(level_for(stored, "example.com:22"), None, "stored {stored:?}");
    }
    // https may be Exact for a bare domain; http at most Host, below https.
    assert_eq!(level_for("https://example.com", "example.com"), Some(Exact));
    assert_eq!(level_for("http://example.com", "example.com"), Some(Host));
    assert_eq!(level_for("http://example.com/x", "example.com"), Some(Host));
    let (v, ids) = with_urls(&["http://example.com", "https://example.com"]);
    assert_eq!(levels(&v, "example.com"), vec![(ids[1], Exact), (ids[0], Host)]);
}

#[test]
fn backslash_ends_the_authority() {
    use MatchLevel::Exact;
    // Review finding 7.
    for input in [
        "example.com:\\@evil.example", // privacy-check: allow
        "http:\\@evil.example",        // privacy-check: allow
        "https:\\example.com",
    ] {
        assert_eq!(host_of(input), None, "input {input:?}");
    }
    for input in [
        "https://example.com\\@evil.example", // privacy-check: allow
        "example.com\\@evil.example",         // privacy-check: allow
    ] {
        assert_eq!(host_of(input).as_deref(), Some("example.com"), "input {input:?}");
    }
    assert_eq!(host_of("example.com:8443\\x").as_deref(), Some("example.com"));
    for req in [
        "example.com:\\@evil.example", // privacy-check: allow
        "http:\\@evil.example",        // privacy-check: allow
    ] {
        assert_eq!(level_for("https://example.com", req), None, "request {req:?}");
        assert_eq!(level_for("https://evil.example", req), None, "request {req:?}");
    }
    assert_eq!(
        level_for("https://example.com/a", "https://example.com\\a\\b"),
        Some(Exact)
    );
}

#[test]
fn dot_segments_are_removed_before_the_path_test() {
    use MatchLevel::{Exact, Host};
    // Review finding 11.
    let cases: &[(&str, &str, MatchLevel)] = &[
        (
            "https://example.com/app1",
            "https://example.com/app1/../app2",
            Host,
        ),
        (
            "https://example.com/app1",
            "https://example.com/app1/%2e%2e/app2",
            Host,
        ),
        (
            "https://example.com/app1",
            "https://example.com/app1/%2E./app2",
            Host,
        ),
        (
            "https://example.com/app1",
            "https://example.com/app1/.%2e/app2",
            Host,
        ),
        (
            "https://example.com/app1",
            "https://example.com/app1\\..\\app2",
            Host,
        ),
        ("https://example.com/app1", "https://example.com/app1/..", Host),
        (
            "https://example.com/app1",
            "https://example.com/app1/x/../../app2",
            Host,
        ),
        ("https://example.com/app1", "https://example.com/app1/./x", Exact),
        (
            "https://example.com/app1",
            "https://example.com/app1/%2e/x",
            Exact,
        ),
        (
            "https://example.com/app1",
            "https://example.com/app2/../app1/x",
            Exact,
        ),
        (
            "https://example.com/app1",
            "https://example.com/../../app1",
            Exact,
        ),
        (
            "https://example.com/app1/../app2",
            "https://example.com/app2/x",
            Exact,
        ),
        (
            "https://example.com/app1/../app2",
            "https://example.com/app1/x",
            Host,
        ),
        ("https://example.com/app1/.", "https://example.com/app1/x", Exact),
        // Not dot segments: names that only contain dots.
        (
            "https://example.com/app1",
            "https://example.com/app1/.../x",
            Exact,
        ),
        ("https://example.com/app1", "https://example.com/app1/..x", Exact),
    ];
    for (stored, req, want) in cases {
        assert_eq!(
            level_for(stored, req),
            Some(*want),
            "stored {stored:?}, request {req:?}"
        );
    }
    let exact_only = |stored: &str, req: &str| {
        let (v, _) = with_urls(&[stored]);
        v.match_url(
            req,
            &MatchOptions {
                include_recycle_bin: false,
                min_level: Some(MatchLevel::Exact),
            },
        )
        .len()
    };
    assert_eq!(
        exact_only("https://example.com/app1", "https://example.com/app1/../app2"),
        0
    );
    assert_eq!(
        exact_only("https://example.com/app1", "https://example.com/app1/ok"),
        1
    );
}

#[test]
fn punycode_vectors() {
    // RFC 3492 section 7.1 (A..F) are not hostnames; known IDNA examples instead.
    assert_eq!(host_of("bücher.de").unwrap(), "xn--bcher-kva.de");
    assert_eq!(host_of("例え.jp").unwrap(), "xn--r8jz45g.jp");
    assert_eq!(host_of("ドメイン名例.jp").unwrap(), "xn--eckwd4c7cu47r2wf.jp");
    assert_eq!(host_of("日本語.jp").unwrap(), "xn--wgv71a119e.jp");
    // Mixed ASCII and non-ASCII in one label, several non-ASCII characters.
    assert_eq!(host_of("a-ü-b.example").unwrap(), "xn--a--b-1ra.example");
}

#[test]
fn registrable_domain_table() {
    let cases: &[(&str, Option<&str>)] = &[
        ("example.com", Some("example.com")),
        ("www.example.com", Some("example.com")),
        ("a.b.c.example.com", Some("example.com")),
        ("EXAMPLE.com.", Some("example.com")),
        ("login.example.co.uk", Some("example.co.uk")),
        ("example.co.uk", Some("example.co.uk")),
        ("co.uk", None),
        ("com", None),
        ("uk", None),
        ("alice.github.io", Some("alice.github.io")),
        ("x.alice.github.io", Some("alice.github.io")),
        ("github.io", None),
        ("foo.blogspot.com", Some("foo.blogspot.com")),
        ("www.foo.blogspot.com", Some("foo.blogspot.com")),
        ("blogspot.com", None),
        ("127.0.0.1", None),
        ("198.51.100.255", None),
        ("[::1]", None),
        ("::1", None),
        ("localhost", None),
        ("intranet", None),
        ("example.unknowntld", Some("example.unknowntld")),
        ("a.example.unknowntld", Some("example.unknowntld")),
        ("bücher.example", Some("xn--bcher-kva.example")),
        ("shop.bücher.example", Some("xn--bcher-kva.example")),
        ("пример.рф", Some("xn--e1afmkfd.xn--p1ai")),
        ("www.пример.рф", Some("xn--e1afmkfd.xn--p1ai")),
        ("рф", None),
        ("", None),
        ("a..b", None),
        ("exa mple.com", None),
        ("example.com:80", None),
    ];
    for (input, want) in cases {
        assert_eq!(registrable_domain(input).as_deref(), *want, "input {input:?}");
    }
}

// ---------------------------------------------------------------- vault matching

fn now() -> Timestamp {
    Timestamp::from_unix(1_800_000_000).unwrap()
}

fn vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Urls".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        now(),
    )
    .unwrap()
}

fn set(name: &str, value: &str) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Plain(value.into()),
    }
}

/// Adds an entry with these `(field, value)` pairs; returns its UUID.
fn add(v: &mut Vault, fields: &[(&str, &str)]) -> kpz_core::Uuid {
    let root = v.root().id();
    let e = v.add_entry(&root, now()).unwrap();
    let changes = fields.iter().map(|(n, val)| set(n, val)).collect();
    v.edit_entry(&e, changes, now()).unwrap();
    e
}

fn with_urls(urls: &[&str]) -> (Vault, Vec<kpz_core::Uuid>) {
    let mut v = vault();
    let ids = urls.iter().map(|u| add(&mut v, &[("URL", u)])).collect();
    (v, ids)
}

fn levels(v: &Vault, url: &str) -> Vec<(kpz_core::Uuid, MatchLevel)> {
    v.match_url(url, &MatchOptions::default())
        .into_iter()
        .map(|m| (m.entry, m.level))
        .collect()
}

fn level_for(urls: &str, request: &str) -> Option<MatchLevel> {
    let (v, ids) = with_urls(&[urls]);
    let found = levels(&v, request);
    assert!(found.len() <= 1);
    found.first().map(|(id, l)| {
        assert_eq!(*id, ids[0]);
        *l
    })
}

#[test]
fn levels_exact_host_domain() {
    use MatchLevel::{Domain, Exact, Host};
    let cases: &[(&str, &str, Option<MatchLevel>)] = &[
        ("https://example.com/", "https://example.com/", Some(Exact)),
        ("https://example.com", "https://example.com/login", Some(Exact)),
        (
            "https://example.com/login",
            "https://example.com/login/step2",
            Some(Exact),
        ),
        ("https://example.com/log", "https://example.com/login", Some(Host)),
        ("https://example.com/login", "https://example.com/", Some(Host)),
        ("https://example.com/a", "https://example.com/b", Some(Host)),
        ("https://example.com", "https://www.example.com", Some(Domain)),
        ("https://www.example.com", "https://example.com", Some(Domain)),
        ("https://a.example.com", "https://b.example.com", Some(Domain)),
        ("example.com", "https://example.com/x", Some(Exact)),
        ("example.com", "http://example.com/x", Some(Exact)),
        ("EXAMPLE.com/", "example.com", Some(Exact)),
        ("https://example.com/login", "example.com", Some(Host)),
        ("https://example.com", "example.com", Some(Exact)),
        ("https://example.com", "login.example.com", Some(Domain)),
        (
            "https://user:pw@example.com:443/x",
            "https://example.com/x",
            Some(Exact),
        ),
        ("https://example.com.", "https://example.com", Some(Exact)),
        (
            "https://bücher.example",
            "https://xn--bcher-kva.example/",
            Some(Exact),
        ),
        (
            "https://xn--bcher-kva.example",
            "https://shop.bücher.example",
            Some(Domain),
        ),
        (
            "https://login.example.co.uk",
            "https://shop.example.co.uk",
            Some(Domain),
        ),
        ("example.com", "example.com:8443", Some(Host)),
    ];
    for (stored, req, want) in cases {
        assert_eq!(
            level_for(stored, req),
            *want,
            "stored {stored:?}, request {req:?}"
        );
    }
}

#[test]
fn cross_domain_negatives() {
    let cases: &[(&str, &str)] = &[
        ("https://example.com", "https://example.com.evil.net"),
        ("https://example.com", "https://evil-example.com"),
        ("https://example.com", "https://evilexample.com"),
        ("https://example.com", "https://example.com@evil.net"), // privacy-check: allow
        ("https://example.com", "https://example.org"),
        ("https://example.com", "https://example.co"),
        ("https://example.co.uk", "https://other.co.uk"),
        ("https://a.github.io", "https://b.github.io"),
        ("https://a.blogspot.com", "https://b.blogspot.com"),
        ("https://github.io", "https://a.github.io"),
        ("https://a.example.unknowntld", "https://b.unknowntld"),
        ("https://127.0.0.1", "https://example.com"),
        ("https://example.com", "https://127.0.0.1"),
        ("https://127.0.0.1", "https://127.0.0.2"),
        ("http://[::1]", "http://[::2]"),
        ("http://localhost", "http://example.localhost"),
        ("http://localhost", "http://other"),
        ("http://intranet", "http://intranet.example.com"),
        ("https://example.com", "androidapp://example.com"),
        ("https://example.com", ""),
        ("", "https://example.com"),
        ("https://example.com", "mailto:a@example.com"),
        ("https://example.com", "https://exa%6dple.com"),
    ];
    for (stored, req) in cases {
        assert_eq!(level_for(stored, req), None, "stored {stored:?}, request {req:?}");
    }
}

#[test]
fn ips_and_single_label_hosts_match_exactly() {
    use MatchLevel::{Exact, Host};
    assert_eq!(
        level_for("http://192.0.2.1/admin", "http://192.0.2.1/admin"),
        Some(Exact)
    );
    assert_eq!(
        level_for("http://192.0.2.1/admin", "http://192.0.2.1/"),
        Some(Host)
    );
    assert_eq!(level_for("http://[::1]:8080", "http://[::1]:8080/x"), Some(Exact));
    assert_eq!(level_for("http://[::1]:8080", "http://[::1]:9090/x"), None);
    assert_eq!(level_for("http://192.0.2.1:80", "http://192.0.2.1:81"), None);
    assert_eq!(
        level_for("http://localhost:3000", "http://localhost:3000/x"),
        Some(Exact)
    );
    assert_eq!(level_for("localhost", "http://localhost:3000/x"), Some(Host));
    assert_eq!(level_for("http://localhost:3000", "http://localhost:4000"), None);
    assert_eq!(level_for("http://nas", "http://nas/x"), Some(Exact));
}

#[test]
fn ports() {
    use MatchLevel::{Domain, Exact, Host};
    // Default ports count as explicit for their scheme.
    assert_eq!(
        level_for("https://example.com:443/", "https://example.com/"),
        Some(Exact)
    );
    assert_eq!(
        level_for("https://example.com/", "https://example.com:443/"),
        Some(Exact)
    );
    assert_eq!(
        level_for("http://example.com:80/", "http://example.com/"),
        Some(Exact)
    );
    assert_eq!(
        level_for("https://example.com:8443/", "https://example.com:8443/x"),
        Some(Exact)
    );
    // Different ports: no Host or Exact; the registrable domain still agrees.
    assert_eq!(
        level_for("https://example.com:8443/", "https://example.com/"),
        Some(Domain)
    );
    assert_eq!(
        level_for("https://example.com/", "https://example.com:8443/"),
        Some(Domain)
    );
    assert_eq!(
        level_for("https://example.com:8443", "https://example.com:9443"),
        Some(Domain)
    );
    // A stored host without port, requested with an explicit non-default port, via bare domain.
    assert_eq!(level_for("example.com", "example.com:8443"), Some(Host));
    assert_eq!(level_for("https://example.com:8443", "example.com"), Some(Host));
}

#[test]
fn schemes() {
    use MatchLevel::{Domain, Exact, Host};
    // Downgrade: https stored, http requested, never offered, at any level.
    assert_eq!(level_for("https://example.com/", "http://example.com/"), None);
    assert_eq!(level_for("https://example.com/", "http://www.example.com/"), None);
    assert_eq!(level_for("https://example.com/", "http://example.com:443/"), None);
    // Upgrade: http stored, https requested: Host and Domain, not Exact.
    assert_eq!(
        level_for("http://example.com/", "https://example.com/"),
        Some(Host)
    );
    assert_eq!(
        level_for("http://example.com/", "https://www.example.com/"),
        Some(Domain)
    );
    // Stored without scheme matches http and https requests, not other schemes.
    assert_eq!(level_for("example.com", "http://example.com"), Some(Exact));
    assert_eq!(level_for("example.com", "https://example.com"), Some(Exact));
    assert_eq!(level_for("example.com", "ftp://example.com"), None);
    // Other schemes match themselves only.
    assert_eq!(level_for("ftp://example.com", "ftp://example.com/x"), Some(Exact));
    assert_eq!(level_for("ftp://example.com", "https://example.com"), None);
    assert_eq!(level_for("https://example.com", "ftp://example.com"), None);
    assert_eq!(level_for("ssh://example.com", "http://example.com"), None);
    // Scheme case does not matter.
    assert_eq!(
        level_for("HTTPS://example.com", "https://example.com"),
        Some(Exact)
    );
}

#[test]
fn best_level_and_ordering_with_document_order() {
    let (v, ids) = with_urls(&[
        "https://www.example.com",   // 0: Domain
        "https://example.com/login", // 1: Host (request is /)
        "https://other.net",         // 2: no match
        "https://example.com",       // 3: Exact
        "example.com",               // 4: Exact
        "https://shop.example.com",  // 5: Domain
        "https://example.com/other", // 6: Host
    ]);
    let got = levels(&v, "https://example.com/");
    use MatchLevel::{Domain, Exact, Host};
    assert_eq!(
        got,
        vec![
            (ids[3], Exact),
            (ids[4], Exact),
            (ids[1], Host),
            (ids[6], Host),
            (ids[0], Domain),
            (ids[5], Domain),
        ]
    );
}

#[test]
fn min_level_filters() {
    let (v, ids) = with_urls(&[
        "https://example.com",
        "https://example.com/x",
        "https://www.example.com",
    ]);
    let run = |min| {
        v.match_url(
            "https://example.com/",
            &MatchOptions {
                include_recycle_bin: false,
                min_level: min,
            },
        )
        .into_iter()
        .map(|m| m.entry)
        .collect::<Vec<_>>()
    };
    assert_eq!(run(None), vec![ids[0], ids[1], ids[2]]);
    assert_eq!(run(Some(MatchLevel::Domain)), vec![ids[0], ids[1], ids[2]]);
    assert_eq!(run(Some(MatchLevel::Host)), vec![ids[0], ids[1]]);
    assert_eq!(run(Some(MatchLevel::Exact)), vec![ids[0]]);
}

#[test]
fn bare_domain_and_full_url_requests_agree() {
    let (v, ids) = with_urls(&["https://www.example.com/login", "https://example.com"]);
    for req in [
        "example.com",
        "https://example.com",
        "https://example.com/",
        "EXAMPLE.COM.",
    ] {
        let got = levels(&v, req);
        assert_eq!(got.first().map(|m| m.0), Some(ids[1]), "request {req:?}");
        assert_eq!(got.len(), 2, "request {req:?}");
    }
}

#[test]
fn extra_urls() {
    let mut v = vault();
    let e = add(
        &mut v,
        &[
            ("URL", "https://example.com"),
            ("KP2A_URL", "https://other.org/login"),
            ("KP2A_URL_1", "https://third.net"),
            ("KP2A_URL_12", "app.fourth.io"),
            ("KP2A_URL_x", "https://nope.example"),
            ("KP2A_URL_", "https://nope2.example"),
            ("NOT_KP2A_URL", "https://nope3.example"),
        ],
    );
    let plain = add(&mut v, &[("URL", "https://unrelated.example")]);
    for (req, level) in [
        ("https://example.com", Some(MatchLevel::Exact)),
        ("https://other.org/login", Some(MatchLevel::Exact)),
        ("https://other.org/", Some(MatchLevel::Host)),
        ("https://www.third.net", Some(MatchLevel::Domain)),
        ("https://app.fourth.io/x", Some(MatchLevel::Exact)),
        ("https://nope.example", None),
        ("https://nope2.example", None),
        ("https://nope3.example", None),
    ] {
        let got = levels(&v, req);
        assert_eq!(got.first().map(|m| m.1), level, "request {req:?}");
        if level.is_some() {
            assert_eq!(got[0].0, e);
        }
    }
    assert_eq!(levels(&v, "unrelated.example")[0].0, plain);
}

#[test]
fn best_over_several_urls_of_one_entry() {
    let mut v = vault();
    let e = add(
        &mut v,
        &[
            ("URL", "https://www.example.com"),
            ("KP2A_URL", "https://example.com/"),
        ],
    );
    assert_eq!(levels(&v, "https://example.com/x"), vec![(e, MatchLevel::Exact)]);
}

#[test]
fn protected_url_field_still_matches() {
    let mut v = vault();
    let root = v.root().id();
    let e = v.add_entry(&root, now()).unwrap();
    v.edit_entry(
        &e,
        vec![EntryChange::SetField {
            name: "URL".to_owned(),
            value: FieldValue::Protected(SecretString::new("https://example.com".to_owned())),
        }],
        now(),
    )
    .unwrap();
    assert_eq!(levels(&v, "example.com"), vec![(e, MatchLevel::Exact)]);
}

#[test]
fn recycle_bin_and_history() {
    let mut v = vault();
    let kept = add(&mut v, &[("URL", "https://example.com")]);
    let gone = add(&mut v, &[("URL", "https://example.com")]);
    v.delete_entry(&gone, Timestamp::from_unix(1_800_001_000).unwrap())
        .unwrap();

    assert_eq!(levels(&v, "https://example.com"), vec![(kept, MatchLevel::Exact)]);
    let with_bin = v.match_url(
        "https://example.com",
        &MatchOptions {
            include_recycle_bin: true,
            min_level: None,
        },
    );
    let ids: Vec<_> = with_bin.iter().map(|m| m.entry).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&kept) && ids.contains(&gone));

    // History: the old URL lives only in a history copy, so it does not match.
    let t2 = Timestamp::from_unix(1_800_002_000).unwrap();
    v.edit_entry(&kept, vec![set("URL", "https://changed.example")], t2)
        .unwrap();
    assert!(levels(&v, "https://example.com").is_empty());
    assert_eq!(
        levels(&v, "https://changed.example"),
        vec![(kept, MatchLevel::Exact)]
    );
    assert_eq!(v.entry(&kept).unwrap().history().len(), 1);
}

#[test]
fn unusable_requests_give_nothing() {
    let (v, _) = with_urls(&["https://example.com", "example.com", ""]);
    for req in [
        "",
        "   ",
        "androidapp://com.example",
        "javascript:x",
        "https://",
        "%%%",
        "https://a b",
    ] {
        assert!(levels(&v, req).is_empty(), "request {req:?}");
    }
}

#[test]
fn empty_and_missing_url_fields_never_match() {
    let mut v = vault();
    add(&mut v, &[("Title", "no url")]);
    add(&mut v, &[("URL", "")]);
    add(&mut v, &[("URL", "   ")]);
    assert!(levels(&v, "example.com").is_empty());
    assert!(levels(&v, "localhost").is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn random_strings_never_panic(s in "\\PC{0,80}") {
        let h = host_of(&s);
        let _ = registrable_domain(&s);
        if let Some(h) = h {
            // A host we returned is stable: extracting it again gives the same host.
            if !h.starts_with('[') {
                prop_assert_eq!(host_of(&h), Some(h.clone()));
            }
        }
    }

    #[test]
    fn urlish_strings_never_panic(s in "[a-zA-Z0-9:/@\\[\\]\\.%?#\\\\ _\u{e4}\u{4e2d}\u{3002}-]{0,60}") {
        let _ = host_of(&s);
        let _ = registrable_domain(&s);
        let (v, _) = with_urls(&["https://example.com"]);
        let _ = v.match_url(&s, &MatchOptions::default());
    }
}

#[test]
fn site_of_uses_the_matcher_parser() {
    use kpz_core::urlmatch::site_of;
    // The matcher reads a backslash as the end of the authority, so the host here is good.com. // privacy-check: allow
    assert_eq!(
        site_of("https://good.com\\@evil.com/").as_deref(), // privacy-check: allow
        Some("https://good.com")
    );
    assert_eq!(
        site_of("http://A.Example.com:8080/x?y#z").as_deref(),
        Some("http://a.example.com:8080")
    );
    assert_eq!(
        site_of("https://good.com@evil.com/").as_deref(), // privacy-check: allow
        Some("https://evil.com")
    );
    assert!(site_of("example.com").is_none());
    assert!(site_of("ftp://example.com/").is_none());
    assert!(site_of("https://").is_none());
    assert!(site_of("https://a b/").is_none());
}
