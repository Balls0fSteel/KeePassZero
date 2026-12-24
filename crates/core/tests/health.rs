//! The password health report: weak, reused, expired, and entries left out by the user.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use kpz_core::{EntryChange, Expiry, FieldValue, NewDatabase, Timestamp, Uuid, Vault, VaultSaveOptions};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::SecretString;

const NOW: Timestamp = Timestamp(63_900_000_000);
const DAY: i64 = 86_400;
const STRONG: &str = "vK7#qLz9!mWx2$RtB4";
const STRONG_2: &str = "Hn3&pYc8*fJd6@GsQ1";

fn vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Test".into(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(10).unwrap(),
            compression: Compression::None,
        },
        NOW,
    )
    .unwrap()
}

fn add(v: &mut Vault, password: &str, expiry: Option<i64>) -> Uuid {
    let root = v.root().id();
    let id = v.add_entry(&root, NOW).unwrap();
    v.edit_entry(
        &id,
        vec![
            EntryChange::SetField {
                name: "Password".into(),
                value: FieldValue::Protected(SecretString::new(password.into())),
            },
            EntryChange::SetExpiry(expiry.map(|d| Timestamp(NOW.0 + d * DAY))),
        ],
        NOW,
    )
    .unwrap();
    id
}

#[test]
fn finds_weak_reused_and_expired() {
    let mut v = vault();
    let weak = add(&mut v, "password1", None);
    let a = add(&mut v, STRONG, None);
    let b = add(&mut v, STRONG, None);
    let old = add(&mut v, STRONG_2, Some(-1));
    let soon = add(&mut v, "Zt5^wNb7(kEa3)UxM9", Some(10));
    let _fine = add(&mut v, "Lq8%dVr2+hSo4=CiP6", Some(100));
    let _empty = add(&mut v, "", None);
    let _reference = add(&mut v, "{REF:P@I:00000000000000000000000000000000}", None);

    let r = v.health(NOW, 30).unwrap();
    assert_eq!(r.checked, 6);
    assert!(r.excluded.is_empty());
    let ids: Vec<Uuid> = r.items.iter().map(|i| i.entry).collect();
    assert_eq!(ids.len(), 5);
    assert_eq!(ids[0], weak, "the weakest comes first");
    let item = |id: Uuid| r.items.iter().find(|i| i.entry == id).unwrap();
    assert!(item(weak).weak.is_some());
    assert_eq!(item(a).reused_with, 1);
    assert_eq!(item(a).reuse_group, item(b).reuse_group);
    assert!(item(a).weak.is_none());
    assert_eq!(item(old).expiry, Some(Expiry::Expired));
    assert_eq!(item(soon).expiry, Some(Expiry::Soon));
}

#[test]
fn the_recycle_bin_does_not_count() {
    let mut v = vault();
    let a = add(&mut v, STRONG, None);
    add(&mut v, STRONG, None);
    v.delete_entry(&a, NOW).unwrap();
    assert!(v.health(NOW, 30).unwrap().items.is_empty());
}

#[test]
fn an_entry_can_be_left_out_and_taken_back() {
    let mut v = vault();
    let pin = add(&mut v, "1234", None);
    v.edit_entry(&pin, vec![EntryChange::SetQualityCheck(false)], NOW)
        .unwrap();
    // The choice is in the file, for other apps too.
    let key = CompositeKey::new().with_password(b"x");
    let bytes = v.save(&key, &VaultSaveOptions::default()).unwrap();
    let mut v = Vault::open(&bytes, &key).unwrap();
    let r = v.health(NOW, 30).unwrap();
    assert!(r.items.is_empty());
    assert_eq!(r.excluded, [pin]);
    v.edit_entry(&pin, vec![EntryChange::SetQualityCheck(true)], NOW)
        .unwrap();
    assert_eq!(v.health(NOW, 30).unwrap().items.len(), 1);
}
