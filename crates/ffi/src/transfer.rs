//! Import from other password managers and the unencrypted CSV export.

use std::sync::Arc;

use kpz_core::import;
use kpz_kdbx::secret::SecretBytes;

use crate::command::{CommandKind, timestamp, uuid};
use crate::error::VaultError;
use crate::records::ApplyResult;
use crate::vault::Vault;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ImportFormat {
    Csv,
    BitwardenJson,
    OnePassword1pux,
}

/// Why a file cannot be imported. Carries nothing from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum ImportError {
    /// No format we know, or a CSV file without a column of passwords.
    NotRecognized,
    /// An encrypted export: export again without a password.
    Encrypted,
    /// Cut off or broken.
    Damaged,
    TooLarge,
    /// Nothing to import in it.
    Empty,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let core = match self {
            ImportError::NotRecognized => import::ImportError::NotRecognized,
            ImportError::Encrypted => import::ImportError::Encrypted,
            ImportError::Damaged => import::ImportError::Damaged,
            ImportError::TooLarge => import::ImportError::TooLarge,
            ImportError::Empty => import::ImportError::Empty,
        };
        core.fmt(f)
    }
}

impl std::error::Error for ImportError {}

impl From<import::ImportError> for ImportError {
    fn from(e: import::ImportError) -> Self {
        match e {
            import::ImportError::NotRecognized => ImportError::NotRecognized,
            import::ImportError::Encrypted => ImportError::Encrypted,
            import::ImportError::Damaged => ImportError::Damaged,
            import::ImportError::TooLarge => ImportError::TooLarge,
            import::ImportError::Empty => ImportError::Empty,
        }
    }
}

/// An export of another program, read and recognized but not yet in a vault. It holds
/// passwords (wiped when it goes): drop it as soon as the import is done or cancelled.
#[derive(Debug, uniffi::Object)]
pub struct ImportFile(import::ImportFile);

#[uniffi::export]
impl ImportFile {
    /// Read a CSV file with a header line (browsers and most password managers), Bitwarden's
    /// JSON or 1Password's 1PUX. The format is recognized from the content.
    #[uniffi::constructor]
    pub fn read(bytes: SecretBytes) -> Result<Arc<Self>, ImportError> {
        Ok(Arc::new(ImportFile(import::ImportFile::read(bytes.as_bytes())?)))
    }
}

/// What an import would do. Counts only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ImportSummary {
    pub format: ImportFormat,
    /// Entries in the file.
    pub entries: u32,
    /// Of those, entries this vault already has with the same content.
    pub already_here: u32,
    /// Entries with a one-time code.
    pub codes: u32,
    /// What the file holds and does not come along.
    pub left_out_passkeys: u32,
    pub left_out_files: u32,
    pub left_out_old_passwords: u32,
}

#[uniffi::export]
impl Vault {
    /// What `importEntries` would do with `file`.
    pub fn import_summary(&self, file: &ImportFile, now_unix: i64) -> Result<ImportSummary, VaultError> {
        let now = timestamp(now_unix)?;
        let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        self.with(|s| {
            let sum = s.vault.import_summary(&file.0, now)?;
            Ok(ImportSummary {
                format: match sum.format {
                    import::ImportFormat::Csv => ImportFormat::Csv,
                    import::ImportFormat::BitwardenJson => ImportFormat::BitwardenJson,
                    import::ImportFormat::OnePassword1pux => ImportFormat::OnePassword1pux,
                },
                entries: n(sum.entries),
                already_here: n(sum.already_here),
                codes: n(sum.codes),
                left_out_passkeys: n(sum.left_out.passkeys),
                left_out_files: n(sum.left_out.files),
                left_out_old_passwords: n(sum.left_out.old_passwords),
            })
        })
    }

    /// Add the file's entries in a new group `group_name` under `parent_id` (the root group
    /// when `nil`), folders as subgroups. With `skip_existing`, entries the vault already has
    /// with the same content are left out; when that leaves nothing, the vault does not change
    /// and `created_id` is `nil`. One undo step. `created_id` names the new group.
    pub fn import_entries(
        &self,
        file: &ImportFile,
        parent_id: Option<String>,
        group_name: String,
        skip_existing: bool,
        now_unix: i64,
    ) -> Result<ApplyResult, VaultError> {
        let now = timestamp(now_unix)?;
        let parent = parent_id.as_deref().map(uuid).transpose()?;
        self.change(CommandKind::ImportEntries, |s| {
            let group = s
                .vault
                .import(&file.0, parent.as_ref(), &group_name, skip_existing, now)?;
            Ok((group, None))
        })
    }

    /// Every entry outside the recycle bin as CSV. **Not encrypted:** warn the user before
    /// writing it. Custom fields, attachments, passkeys and history are not in it.
    pub fn export_csv(&self) -> Result<SecretBytes, VaultError> {
        self.with(|s| Ok(SecretBytes::new(std::mem::take(&mut *s.vault.export_csv()))))
    }
}
