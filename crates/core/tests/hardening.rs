//! Hostile shapes: a file nested as deep as the XML limit allows, and one that expands past
//! the memory budget. Both must be handled on a small stack and refused or opened cleanly,
//! never overflow or exhaust memory (SECURITY_DESIGN.md, M9).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use kpz_core::{NewDatabase, Timestamp, Vault};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::xml::{Document, Element, Value};
use kpz_kdbx::{CompositeKey, Error, Kdbx, SaveOptions};

fn now() -> Timestamp {
    Timestamp::from_unix(1_800_000_000).unwrap()
}

fn key() -> CompositeKey {
    CompositeKey::new().with_password(b"x")
}

fn leaf(name: &str, text: &str) -> Element {
    Element {
        name: name.to_owned(),
        value: Value::text(text),
        ..Element::default()
    }
}

fn base(compression: Compression) -> Vault {
    Vault::create(
        NewDatabase {
            name: "Deep".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(100).unwrap(),
            compression,
        },
        now(),
    )
    .unwrap()
}

/// A file whose root group holds `depth` more groups, each inside the last, built on the
/// element tree because edits refuse to go this deep. Group `n` sits at element depth
/// `3 + n`, so the deepest one the XML limit allows is `MAX_XML_DEPTH - 4` (its Name leaf
/// is the last level).
fn nested_file(depth: usize, compression: Compression) -> Vec<u8> {
    let v = base(compression);
    let mut doc: Document = v.to_document();
    let mut chain: Option<Element> = None;
    for i in (0..depth).rev() {
        let mut g = Element {
            name: "Group".to_owned(),
            ..Element::default()
        };
        // Distinct non-nil UUIDs, as 16 bytes of base64.
        let id = format!("{:0>22}==", i + 1);
        g.children.push(leaf("UUID", &id));
        g.children.push(leaf("Name", "g"));
        g.children.extend(chain.take());
        chain = Some(g);
    }
    let root = doc
        .root
        .children
        .iter_mut()
        .find(|c| c.name == "Root")
        .unwrap()
        .children
        .iter_mut()
        .find(|c| c.name == "Group")
        .unwrap();
    root.children.extend(chain);
    let mut k: Kdbx = v.to_kdbx4();
    k.document = doc;
    kpz_kdbx::save(&k, &key(), &SaveOptions::default()).unwrap()
}

/// Run `f` on a thread with a stack as small as the smallest Swift worker's (512 KiB). An
/// unoptimised build keeps far larger frames than the release build the apps ship, so
/// debug runs get 8 MiB (the main thread's size); `cargo nextest run --release` checks the
/// real figure.
fn small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let size = if cfg!(debug_assertions) {
        8 << 20
    } else {
        512 * 1024
    };
    std::thread::Builder::new()
        .stack_size(size)
        .spawn(f)
        .unwrap()
        .join()
        .expect("overflowed or panicked")
}

#[test]
fn the_deepest_group_nesting_works_on_a_small_stack() {
    let deepest = kpz_core::MAX_GROUP_DEPTH;
    let bytes = nested_file(deepest, Compression::Gzip);
    small_stack(move || {
        let mut v = Vault::open(&bytes, &key()).unwrap();
        assert_eq!(v.groups().len(), deepest + 1);
        let _ = v.search("g", &Default::default());
        let other = Vault::open(&bytes, &key()).unwrap();
        v.merge(&other, now()).unwrap();
        let again = v.save(&key(), &Default::default()).unwrap();
        assert_eq!(Vault::open(&again, &key()).unwrap().groups().len(), deepest + 1);
    });
}

#[test]
fn groups_nested_past_what_edits_allow_are_refused_on_open() {
    // Within the XML limit, so the file is written and read, but the model refuses it.
    let depth = kpz_core::MAX_GROUP_DEPTH + 1;
    let bytes = nested_file(depth, Compression::Gzip);
    small_stack(move || {
        assert_eq!(
            Vault::open(&bytes, &key()).unwrap_err(),
            Error::LimitExceeded("group depth")
        );
    });
}

#[test]
fn the_writer_refuses_a_document_deeper_than_the_xml_limit() {
    let bytes = std::panic::catch_unwind(|| nested_file(kpz_kdbx::limits::MAX_XML_DEPTH, Compression::None));
    assert!(
        bytes.is_err(),
        "nested_file unwraps the save, which must have been refused"
    );
}

#[test]
fn a_hundred_thousand_levels_of_xml_are_refused_without_recursion() {
    small_stack(|| {
        let mut xml = String::from("<KeePassFile>");
        for _ in 0..100_000 {
            xml.push_str("<Group>");
        }
        let mut stream = kpz_kdbx::crypto::inner_stream::InnerStream::new(
            kpz_kdbx::crypto::inner_stream::InnerStreamKind::None,
            &[],
        )
        .unwrap();
        assert_eq!(
            kpz_kdbx::xml::parse(xml.as_bytes(), &mut stream).unwrap_err(),
            Error::LimitExceeded("xml depth")
        );
    });
}
