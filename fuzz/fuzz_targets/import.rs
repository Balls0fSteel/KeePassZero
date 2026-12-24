#![no_main]
//! Exports of other apps (CSV, Bitwarden JSON, 1Password 1PUX): no panic, no hang. What is
//! read goes into a vault that saves and opens again, and which then has every entry of the
//! file. The CSV this vault exports can be read back.

use kpz_core::import::{ImportError, ImportFile};
use kpz_core::{NewDatabase, Timestamp, Vault, VaultSaveOptions};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(file) = ImportFile::read(data) else {
        return;
    };
    let now = Timestamp::from_unix(1_800_000_000).expect("a valid time");
    let mut vault = Vault::create(
        NewDatabase {
            name: "Fuzz".to_owned(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(1).expect("one round"),
            compression: Compression::None,
        },
        now,
    )
    .expect("a new vault");
    if vault.import(&file, None, "Imported", true, now).is_err() {
        return;
    }
    let key = CompositeKey::new().with_password(b"fuzz");
    let bytes = vault
        .save(&key, &VaultSaveOptions::default())
        .expect("an import can be saved");
    let again = Vault::open(&bytes, &key).expect("what was saved opens");
    vault.verify_opened(&again).expect("the save check accepts it");
    let summary = again.import_summary(&file, now).expect("a summary");
    assert_eq!(
        summary.already_here, summary.entries,
        "an entry changed on its way"
    );
    // Empty when the entries have custom fields only, which are not in the CSV.
    match ImportFile::read(&again.export_csv()) {
        Ok(_) | Err(ImportError::Empty) => {}
        Err(e) => panic!("our own export is not readable: {e:?}"),
    }
});
