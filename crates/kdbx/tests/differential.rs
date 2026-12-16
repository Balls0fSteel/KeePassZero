//! Our reading of each fixture must match the `keepass` crate's (dev-dependency only, D3).
//!
//! Compared per entry in document order (entries of a group, then its sub-groups, as the
//! other crate walks them): title, user name, password, URL, notes, every string field,
//! attachment count; and the group names. Mismatches are reported by field name, never by
//! value.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

mod common;

use std::collections::BTreeMap;
use std::io::Cursor;

use common::{EntryView, FIXTURES, Fixture, Flat, flatten};
use keepass::db::GroupRef;
use keepass::{Database, DatabaseKey};

fn open_with_keepass(fx: &Fixture) -> Result<Database, String> {
    let mut key = DatabaseKey::new();
    if let Some(p) = fx.password {
        key = key.with_password(p);
    }
    if let Some(bytes) = fx.key_file_bytes() {
        key = key
            .with_keyfile(&mut Cursor::new(bytes))
            .map_err(|e| format!("key file rejected: {e}"))?;
    }
    Database::parse(&fx.bytes(), key).map_err(|e| format!("{e}"))
}

fn walk(g: GroupRef<'_>, out: &mut Flat) {
    out.groups.push(g.name.clone());
    for e in g.entries() {
        let mut fields = BTreeMap::new();
        for (k, v) in e.fields.iter() {
            let value: &String = v.get();
            if !value.is_empty() {
                fields.insert(k.clone(), value.clone());
            }
        }
        let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
        out.entries.push(EntryView {
            title: get("Title"),
            user: get("UserName"),
            password: get("Password"),
            url: get("URL"),
            notes: get("Notes"),
            attachments: e.attachments().count(),
            fields,
        });
    }
    for sub in g.groups() {
        walk(sub, out);
    }
}

/// Returns `false` when the oracle cannot open the fixture (the test then skips it).
fn compare(fx: &Fixture) -> bool {
    let name = fx.file;
    let theirs_db = match open_with_keepass(fx) {
        Ok(db) => db,
        Err(reason) => {
            println!("SKIP {name}: the keepass crate cannot open it ({reason})");
            return false;
        }
    };
    let mut theirs = Flat {
        groups: Vec::new(),
        entries: Vec::new(),
    };
    walk(theirs_db.root(), &mut theirs);

    let kdbx = fx.open().unwrap_or_else(|e| {
        panic!("fixture {name}: kpz_kdbx::open failed although the keepass crate opened it: {e}")
    });
    let ours = flatten(&kdbx.document, name);

    assert_eq!(
        ours.groups.len(),
        theirs.groups.len(),
        "fixture {name}: group count differs from the keepass crate"
    );
    for (i, (a, b)) in ours.groups.iter().zip(&theirs.groups).enumerate() {
        assert_eq!(
            a, b,
            "fixture {name}: group #{i} name differs from the keepass crate"
        );
    }
    assert_eq!(
        ours.entries.len(),
        theirs.entries.len(),
        "fixture {name}: entry count differs from the keepass crate"
    );
    for (i, (a, b)) in ours.entries.iter().zip(&theirs.entries).enumerate() {
        if let Some(what) = a.first_difference(b) {
            panic!("fixture {name}: entry #{i} (document order): {what} differs from the keepass crate");
        }
    }
    true
}

#[test]
fn matches_keepass_crate_on_every_fixture() {
    let mut compared = 0;
    for fx in FIXTURES.iter().filter(|f| !f.slow) {
        if compare(fx) {
            compared += 1;
        }
    }
    assert!(compared > 0, "the keepass crate opened no fixture at all");
}

#[test]
#[ignore = "about a million AES-KDF rounds: slow in a debug build"]
fn matches_keepass_crate_on_expensive_kdf_fixtures() {
    for fx in FIXTURES.iter().filter(|f| f.slow) {
        compare(fx);
    }
}
