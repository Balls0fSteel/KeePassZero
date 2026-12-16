//! Read-only vault (M1). Shape to be designed: groups, entries, fields with protection
//! flags, history, attachments, custom icons, tags, times, custom data, deleted objects,
//! `Meta`.

use kpz_kdbx::{CompositeKey, Kdbx};

#[derive(Debug)]
pub struct Vault {
    kdbx: Kdbx,
}

impl Vault {
    /// Open database bytes with the given credentials.
    pub fn open(bytes: &[u8], key: &CompositeKey) -> kpz_kdbx::Result<Self> {
        let kdbx = kpz_kdbx::open(bytes, key)?;
        Ok(Vault { kdbx })
    }

    /// The container this vault was read from.
    pub fn kdbx(&self) -> &Kdbx {
        &self.kdbx
    }
}
