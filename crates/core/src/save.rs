//! Saving a vault (M2): the model back to a KDBX 4.1 container (D4), and the check that
//! saved bytes open to the same vault (D11, SECURITY_DESIGN.md "Saving" step 3).

use kpz_kdbx::{CompositeKey, Kdbx, SaveOptions};

use crate::vault::Vault;

/// Why a save was refused or failed. Holds no content.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveError {
    /// The vault was read from KDBX 3.1 and the caller did not allow the upgrade to 4.1
    /// (KDBX.md: "after the user agrees").
    UpgradeNotAllowed,
    /// The saved bytes did not open, or opened to different counts.
    VerifyFailed,
    Kdbx(kpz_kdbx::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::UpgradeNotAllowed => f.write_str("saving converts this KDBX 3.1 database to KDBX 4.1"),
            SaveError::VerifyFailed => f.write_str("the saved database did not read back the same"),
            SaveError::Kdbx(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<kpz_kdbx::Error> for SaveError {
    fn from(e: kpz_kdbx::Error) -> Self {
        SaveError::Kdbx(e)
    }
}

/// Choices for [`Vault::save`].
#[derive(Debug, Clone, Default)]
pub struct VaultSaveOptions {
    pub kdbx: SaveOptions,
    /// Allow saving a vault read from KDBX 3.1 (it is always written as 4.1).
    pub allow_upgrade: bool,
}

impl Vault {
    /// Read from a format older than KDBX 4: a save converts it to 4.1.
    pub fn needs_upgrade(&self) -> bool {
        self.header.version.major < 4
    }

    /// The vault as a KDBX 4.1 container, ready for [`kpz_kdbx::save`]: times in the KDBX 4
    /// encoding, binaries in the inner header with references by index, `Meta/HeaderHash`
    /// and `Meta/Binaries` removed, `Meta/Generator` naming this app; everything else as
    /// read (D4).
    pub fn to_kdbx4(&self) -> Kdbx {
        unimplemented!("M2 save")
    }

    /// Serialize and encrypt as KDBX 4.1.
    pub fn save(&self, key: &CompositeKey, options: &VaultSaveOptions) -> Result<Vec<u8>, SaveError> {
        let _ = (key, options);
        unimplemented!("M2 save")
    }

    /// Open `bytes` with `key` and check they hold this vault: same counts, same entry and
    /// group UUIDs. For the safe-save sequence (D11).
    pub fn verify_saved(&self, bytes: &[u8], key: &CompositeKey) -> Result<(), SaveError> {
        let _ = (bytes, key);
        unimplemented!("M2 save")
    }
}
