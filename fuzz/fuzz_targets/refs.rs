#![no_main]
//! Field references and placeholders: no panic, no hang and bounded output on any text.
//! The input is split at NUL bytes into up to three parts: the notes of entry A, the
//! (protected) password of entry B, and a text resolved in the context of entry A.

use kpz_core::refs::MAX_OUTPUT;
use kpz_core::{EntryChange, FieldValue, NewDatabase, Timestamp, Vault};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_kdbx::secret::SecretString;
use libfuzzer_sys::fuzz_target;

fn set(name: &str, value: FieldValue) -> EntryChange {
    EntryChange::SetField {
        name: name.to_owned(),
        value,
    }
}

fn plain(name: &str, v: &str) -> EntryChange {
    set(name, FieldValue::Plain(v.to_owned()))
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let mut parts = text.splitn(3, '\0');
    let notes = parts.next().unwrap_or("");
    let password = parts.next().unwrap_or("");
    let query = parts.next().unwrap_or(notes);

    let Some(now) = Timestamp::from_unix(1_800_000_000) else {
        return;
    };
    let Ok(kdf) = Kdf::new_aes(1) else {
        return;
    };
    let Ok(mut v) = Vault::create(
        NewDatabase {
            name: "Fuzz".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf,
            compression: Compression::None,
        },
        now,
    ) else {
        return;
    };
    let root = v.root().id();
    let (Ok(a), Ok(b)) = (v.add_entry(&root, now), v.add_entry(&root, now)) else {
        return;
    };
    let _ = v.edit_entry(
        &a,
        vec![plain("Title", "Alpha"), plain("UserName", "a"), plain("Notes", notes)],
        now,
    );
    let _ = v.edit_entry(
        &b,
        vec![
            plain("Title", "Beta"),
            plain("URL", "https://www.example.com:8443/p?q=1#f"),
            set(
                "Password",
                FieldValue::Protected(SecretString::new(password.to_owned())),
            ),
        ],
        now,
    );

    let Some(entry) = v.entry(&a) else {
        return;
    };
    // The text being resolved is kept whole; everything it pulls in stays within the limit.
    let out = v.resolve_text(entry, query);
    assert!(out.as_str().len() <= MAX_OUTPUT + query.len());
    if let Some(n) = v.resolve(&a, "Notes") {
        assert!(n.as_str().len() <= MAX_OUTPUT + notes.len());
    }
    let _ = kpz_core::refs::has_references(query);
});
