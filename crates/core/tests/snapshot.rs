//! Snapshots leave secrets out: the password part of URLs, and fields of other apps'
//! shapes that hold a secret stay sealed in memory.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../kdbx/tests/common/mod.rs"]
mod common;

use kpz_core::snapshot::without_password;
use kpz_core::{EntryChange, FieldValue, NewDatabase, Timestamp, Uuid, Vault, VaultSaveOptions};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::xml::{Element, Value};

fn now() -> Timestamp {
    Timestamp::from_unix(1_800_000_000).unwrap()
}

fn vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Demo DB".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression: Compression::Gzip,
        },
        now(),
    )
    .unwrap()
}

fn plain(name: &str, v: &str) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value: FieldValue::Plain(v.into()),
    }
}

// ------------------------------------------------------------------ URLs

#[test]
fn url_password_is_dropped() {
    let cases = [
        (
            "https://alice:SENTINEL-pw@example.com/", // privacy-check: allow
            "https://alice@example.com/",             // privacy-check: allow
        ),
        (
            "https://alice:SENTINEL-pw@example.com", // privacy-check: allow
            "https://alice@example.com",             // privacy-check: allow
        ),
        (
            "ftp://alice:p@ss:w@host:21/x?y=1", // privacy-check: allow
            "ftp://alice@host:21/x?y=1",        // privacy-check: allow
        ),
        (
            "https://:SENTINEL-pw@host/", // privacy-check: allow
            "https://@host/",             // privacy-check: allow
        ),
        (
            "alice:SENTINEL-pw@example.com/path", // privacy-check: allow
            "alice@example.com/path",             // privacy-check: allow
        ),
        (
            "alice:SENTINEL-pw@example.com", // privacy-check: allow
            "alice@example.com",             // privacy-check: allow
        ),
        (
            "alice:SENTINEL-pw@example.com/?next=https://example.org/", // privacy-check: allow
            "alice@example.com/?next=https://example.org/",             // privacy-check: allow
        ),
    ];
    for (input, want) in cases {
        assert_eq!(without_password(input), want);
    }
    for same in [
        "https://alice@example.com/",      // privacy-check: allow
        "https://example.com:8443/a:b@c",  // privacy-check: allow
        "https://example.com/p?x=a:b@c#f", // privacy-check: allow
        "mailto:alice@example.com",        // privacy-check: allow
        "example.com:8080",
        "https://example.com/",
        "",
        "cmd://notepad.exe",
    ] {
        assert_eq!(without_password(same), same);
    }
}

#[test]
fn snapshots_show_urls_without_password() {
    let mut v = vault();
    let root = v.root().id();
    let id = v.add_entry(&root, now()).unwrap();
    let url = "https://alice:SENTINEL-pw@example.com/login"; // privacy-check: allow
    let shown = "https://alice@example.com/login"; // privacy-check: allow
    let extra = "alice:SENTINEL-pw2@example.org"; // privacy-check: allow
    v.edit_entry(
        &id,
        vec![
            plain("URL", url),
            plain("KP2A_URL", extra),
            plain("KP2A_URL_1", url),
            plain("Other", url),
        ],
        now(),
    )
    .unwrap();
    set_override_url(&mut v, &id, url);
    let s = v.entry_snapshot(&id).unwrap();
    assert_eq!(s.url.as_deref(), Some(shown));
    assert_eq!(s.override_url.as_deref(), Some(shown));
    assert_eq!(s.field("URL").unwrap().value.as_deref(), Some(shown));
    let extra_shown = "alice@example.org"; // privacy-check: allow
    assert_eq!(s.field("KP2A_URL").unwrap().value.as_deref(), Some(extra_shown));
    assert_eq!(s.field("KP2A_URL_1").unwrap().value.as_deref(), Some(shown));
    // Only URL fields are rewritten.
    assert_eq!(s.field("Other").unwrap().value.as_deref(), Some(url));
    for snap in v
        .entry_snapshots(true)
        .iter()
        .chain(&v.search_snapshots("", &Default::default()))
    {
        let fields: Vec<_> = snap
            .fields
            .iter()
            .filter(|f| f.name != "Other")
            .filter_map(|f| f.value.as_deref())
            .chain(snap.url.as_deref())
            .chain(snap.override_url.as_deref())
            .collect();
        assert!(fields.iter().all(|f| !f.contains("SENTINEL")));
    }
    // `reveal` still gives the stored value.
    assert_eq!(v.reveal(&id, "URL").unwrap().as_str(), url);
    assert_eq!(v.reveal(&id, "KP2A_URL").unwrap().as_str(), extra);
}

/// The model has no edit for `OverrideURL`: set it through the document.
fn set_override_url(v: &mut Vault, id: &Uuid, url: &str) {
    let mut k = v.to_kdbx4();
    let entry = find_entry(&mut k.document.root, id).unwrap();
    entry.children.retain(|c| c.name != "OverrideURL");
    entry.children.push(Element {
        name: "OverrideURL".to_owned(),
        attrs: Vec::new(),
        value: Value::text(url),
        children: Vec::new(),
    });
    *v = Vault::from_kdbx(k).unwrap();
}

fn find_entry<'a>(e: &'a mut Element, id: &Uuid) -> Option<&'a mut Element> {
    let b64 = id.to_base64();
    if e.name == "Entry"
        && e.children
            .iter()
            .any(|c| c.name == "UUID" && c.text() == Some(b64.as_str()))
    {
        return Some(e);
    }
    e.children.iter_mut().find_map(|c| find_entry(c, id))
}

// ------------------------------------------------------------------ odd field shapes

fn leaf(name: &str, attrs: &[(&str, &str)], text: &str) -> Element {
    Element {
        name: name.to_owned(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        value: Value::text(text),
        children: Vec::new(),
    }
}

fn string(stray: &str, children: Vec<Element>) -> Element {
    Element {
        name: "String".to_owned(),
        attrs: Vec::new(),
        value: Value::text(stray),
        children,
    }
}

/// `String` elements the model does not take as fields, so they stay unknown.
fn odd_strings() -> Vec<Element> {
    vec![
        // Two values.
        string(
            "",
            vec![
                leaf("Key", &[], "Password"),
                leaf("Value", &[], "SENTINEL-two-a"),
                leaf("Value", &[], "SENTINEL-two-b"),
            ],
        ),
        // A key with an attribute.
        string(
            "",
            vec![
                leaf("Key", &[("Note", "x")], "TOTP Seed"),
                leaf("Value", &[], "SENTINEL-attr"),
            ],
        ),
        // Stray text in the String element.
        string(
            "stray",
            vec![leaf("Key", &[], "otp"), leaf("Value", &[], "SENTINEL-stray")],
        ),
        // Not a secret: stays text.
        string(
            "",
            vec![
                leaf("Key", &[], "Colour"),
                leaf("Value", &[], "blue-1"),
                leaf("Value", &[], "blue-2"),
            ],
        ),
    ]
}

/// Every value below `e`, depth-first.
fn values(e: &Element) -> Vec<&Value> {
    let mut out = vec![&e.value];
    for c in &e.children {
        out.extend(values(c));
    }
    out
}

#[test]
fn odd_fields_named_like_secrets_are_sealed() {
    let mut v = vault();
    let root = v.root().id();
    let id = v.add_entry(&root, now()).unwrap();
    let mut k = v.to_kdbx4();
    let entry = find_entry(&mut k.document.root, &id).unwrap();
    entry.children.extend(odd_strings());
    let doc = k.document.clone();
    let v = Vault::from_kdbx(k).unwrap();

    let e = v.entry(&id).unwrap();
    let odd: Vec<&Element> = e
        .unknown
        .iter()
        .map(|u| &u.element)
        .filter(|el| el.name == "String")
        .collect();
    assert_eq!(odd.len(), 4, "the odd shapes stay unknown");
    for el in &odd[..3] {
        for c in el.children.iter().filter(|c| c.name == "Value") {
            let Value::SealedText(s) = &c.value else {
                panic!("a secret value of an odd field is not sealed");
            };
            assert!(v.seals(s));
        }
    }
    assert!(matches!(odd[2].value, Value::SealedText(_)), "stray text");
    assert!(odd[2].children[0].text() == Some("otp"), "the key stays text");
    assert!(
        odd[3]
            .children
            .iter()
            .filter(|c| c.name == "Value")
            .all(|c| matches!(c.value, Value::Text(_)))
    );
    let debug = format!("{e:?} {:?} {:?}", e.unknown, v.root());
    assert!(!debug.contains("SENTINEL"));
    assert!(!debug.contains("blue"));

    // Saved and opened again, they read back as written: the same plain text, stray text
    // beside the children included.
    let mut k = v.to_kdbx4();
    k.document = doc;
    let want = odd_strings();
    let v = Vault::from_kdbx(k).unwrap();
    let key = common::build_key(Some("test password"), None, "odd");
    let bytes = v.save(&key, &VaultSaveOptions::default()).unwrap();
    v.verify_saved(&bytes, &key).unwrap();
    let back = Vault::open(&bytes, &key).unwrap();
    let mut doc = back.to_document();
    let saved = find_entry(&mut doc.root, &id).unwrap();
    let saved: Vec<&Element> = saved.children.iter().filter(|c| c.name == "String").collect();
    for w in &want {
        let got = saved
            .iter()
            .find(|s| s.children.len() == w.children.len() && s.children[0] == w.children[0])
            .unwrap();
        // Equal means the same plain text: a value written protected would read back as
        // `Protected` and differ.
        assert!(**got == *w, "an odd field changed on save");
        assert!(values(got).iter().all(|v| !matches!(v, Value::Protected(_))));
    }
}
