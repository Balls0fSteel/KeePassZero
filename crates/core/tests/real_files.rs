//! The model on the real fixture corpus: counts, samples, attachments, redaction, and the
//! lossless rebuild (D4) of every file's document.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../kdbx/tests/common/mod.rs"]
mod common;

use common::{FIXTURES, Fixture};
use kpz_core::Vault;
use kpz_kdbx::xml::{Element, Value};

fn count(e: &Element) -> usize {
    1 + e.children.iter().map(count).sum::<usize>()
}

/// Order among differently named siblings is not significant here (the M2 writer puts known
/// elements in KeePass's order); order among same-named siblings is kept by the stable sort.
fn normalize(e: &Element) -> Element {
    let mut children: Vec<Element> = e.children.iter().map(normalize).collect();
    children.sort_by(|a, b| a.name.cmp(&b.name));
    Element {
        name: e.name.clone(),
        attrs: e.attrs.clone(),
        value: match &e.value {
            Value::Text(t) if t.is_empty() => Value::None,
            // Booleans are written in KeePass's spelling; `false` and `False` mean the same
            // (D4: lossless in meaning, not in bytes).
            Value::Text(t)
                if ["true", "false", "null"]
                    .iter()
                    .any(|b| t.eq_ignore_ascii_case(b)) =>
            {
                Value::text(t.to_ascii_lowercase())
            }
            v => v.clone(),
        },
        children,
    }
}

/// Path and kind of the first difference, without any value (for failure messages).
fn first_difference(a: &Element, b: &Element, path: &str) -> Option<String> {
    let here = format!("{path}/{}", a.name);
    if a.name != b.name {
        return Some(format!("{here}: name differs ({})", b.name));
    }
    if a.attrs != b.attrs {
        let names = |e: &Element| {
            e.attrs
                .iter()
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
                .join(",")
        };
        return Some(format!(
            "{here}: attributes differ [{}] vs [{}]",
            names(a),
            names(b)
        ));
    }
    if a.value != b.value {
        let kind = |v: &Value| match v {
            Value::None => "none".to_owned(),
            Value::Text(t) => format!("text({} bytes)", t.len()),
            Value::Protected(_) => "protected".to_owned(),
            Value::ProtectedBytes(_) => "protected bytes".to_owned(),
            Value::SealedText(_) => "sealed text".to_owned(),
        };
        return Some(format!(
            "{here}: value differs {} vs {}",
            kind(&a.value),
            kind(&b.value)
        ));
    }
    if a.children.len() != b.children.len() {
        return Some(format!(
            "{here}: {} vs {} children",
            a.children.len(),
            b.children.len()
        ));
    }
    a.children
        .iter()
        .zip(&b.children)
        .find_map(|(x, y)| first_difference(x, y, &here))
}

fn check(fx: &Fixture) {
    let name = fx.file;
    let kdbx = fx.open().unwrap_or_else(|e| panic!("{name}: {e}"));
    let original = kdbx.document.clone();
    let vault = Vault::from_kdbx(kdbx).unwrap_or_else(|e| panic!("{name}: model: {e}"));

    // Lossless: every element of the file is in the model and comes back out.
    let rebuilt = vault.to_document();
    assert_eq!(
        count(&original.root),
        count(&rebuilt.root),
        "{name}: element count after rebuild"
    );
    if let Some(d) = first_difference(&normalize(&original.root), &normalize(&rebuilt.root), "") {
        panic!("{name}: rebuilt document differs at {d}");
    }

    // Counts as listed in the manifest.
    let c = vault.counts();
    assert_eq!(c.groups, fx.groups, "{name}: groups");
    assert_eq!(c.entries, fx.entries, "{name}: entries");
    assert_eq!(c.damaged_attachments, 0, "{name}: damaged attachments");

    // Samples: (title, user name) pairs exist as one entry.
    let snaps = vault.entry_snapshots(true);
    for (title, user) in fx.samples {
        let found = snaps.iter().any(|s| {
            let t = s.title.as_deref().unwrap_or("");
            let u = match s.user_name.as_deref() {
                Some(u) => u.to_owned(),
                // A protected user name is fetched explicitly.
                None => vault
                    .reveal(&s.uuid, "UserName")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default(),
            };
            t == *title && u == *user
        });
        assert!(found, "{name}: a sample (title, user name) pair is missing");
    }

    // Every attachment of a current entry resolves to bytes.
    for s in &snaps {
        for a in &s.attachments {
            assert!(a.size.is_some(), "{name}: an attachment has no data");
            assert!(
                vault.attachment_data(&s.uuid, &a.name).is_some(),
                "{name}: attachment_data"
            );
        }
    }

    check_sealed(&vault, name);

    // Debug output of the vault and its snapshots holds no user content.
    let debug = format!("{vault:?} {:?} {:#?}", vault.counts(), vault.info());
    let mut forbidden: Vec<String> = Vec::new();
    if let Some(p) = fx.password.filter(|p| p.len() >= 4) {
        forbidden.push(p.to_owned());
    }
    for (title, user) in fx.samples {
        for s in [title, user] {
            if s.len() >= 4 {
                forbidden.push((*s).to_owned());
            }
        }
    }
    for f in &forbidden {
        assert!(
            !debug.contains(f.as_str()),
            "{name}: Debug output holds user content (length {})",
            f.len()
        );
    }
}

/// D12: every sealed value in the vault is sealed under its key, every sensitive field
/// holds its value sealed (no plaintext), other fields hold none, and no ciphertext holds
/// the plaintext of a sensitive value.
fn check_sealed(vault: &Vault, name: &str) {
    let doc = vault.to_document();
    let mut sealed = Vec::new();
    doc.root.for_each_value(&mut |v| {
        if let Some(s) = v.sealed() {
            sealed.push(s.clone());
        }
    });
    assert!(
        sealed.iter().all(|s| vault.seals(s)),
        "{name}: a value is sealed under another key"
    );
    let mut secrets = Vec::new();
    for item in vault.entries(true) {
        for e in std::iter::once(item.entry).chain(item.entry.history()) {
            for f in &e.fields {
                if f.is_sensitive() {
                    assert!(
                        f.is_empty() || f.sealed().is_some(),
                        "{name}: a sensitive field holds plaintext"
                    );
                    if f.len() >= 4 {
                        secrets.push(f.reveal());
                    }
                } else {
                    assert!(f.sealed().is_none(), "{name}: a plain field is sealed");
                }
            }
        }
    }
    for s in &secrets {
        let needle = s.as_str().as_bytes();
        for c in &sealed {
            assert!(
                !c.ciphertext().windows(needle.len()).any(|w| w == needle),
                "{name}: a ciphertext holds a plaintext secret"
            );
        }
    }
}

#[test]
fn every_fixture_builds_a_lossless_vault() {
    for fx in FIXTURES.iter().filter(|f| !f.slow) {
        check(fx);
    }
}

#[test]
#[ignore = "about a million AES-KDF rounds; run in release (CI does)"]
fn slow_fixtures_build_a_lossless_vault() {
    for fx in FIXTURES.iter().filter(|f| f.slow) {
        check(fx);
    }
}

#[test]
fn attachments_of_the_generated_fixture() {
    let fx = common::fixture("gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx");
    let vault = Vault::from_kdbx(fx.open().unwrap()).unwrap();
    let sizes: Vec<usize> = vault
        .entry_snapshots(true)
        .iter()
        .flat_map(|s| s.attachments.iter().map(|a| a.size.unwrap()))
        .collect();
    assert_eq!(sizes.len(), 2, "two attachments");
    assert!(sizes.contains(&0), "one attachment is empty");
}
