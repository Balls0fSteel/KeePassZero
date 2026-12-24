//! Inputs: credentials and the edit commands `Vault.apply` takes. `Debug` never shows a
//! value, name or key.

use kpz_core::{EntryChange, FieldValue, GroupChange, Timestamp, Uuid, otp, passkey};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::kdf::{Argon2Kind, Kdf};
use kpz_kdbx::secret::{SecretBytes, SecretString, Text};

use crate::error::VaultError;
use crate::records::{CipherKind, CompressionKind, DatabaseSettings, KdfSettings};

/// What opens a database. The bytes are lifted straight into wiped buffers
/// ([`crate::secret`]), so they are wiped however the call ends; the Swift `Data` the
/// caller passed is the caller's to drop.
///
/// A hardware-key part (challenge-response, D15) comes in M7 as a callback interface the
/// platform implements; it will be one more optional member here.
#[derive(Clone, Default, uniffi::Record)]
pub struct Credentials {
    /// The password as UTF-8 bytes, exactly as typed (no normalization).
    #[uniffi(default = None)]
    pub password: Option<SecretBytes>,
    /// The key file's whole contents, in any form KeePass apps accept.
    #[uniffi(default = None)]
    pub key_file: Option<SecretBytes>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("password", &self.password.is_some())
            .field("key_file", &self.key_file.is_some())
            .finish()
    }
}

impl Credentials {
    /// The composite key. The raw bytes are wiped when `self` drops, on every path.
    pub(crate) fn into_key(self) -> Result<CompositeKey, VaultError> {
        let mut key = CompositeKey::new();
        if let Some(p) = &self.password {
            key = key.with_password(p.as_bytes());
        }
        if let Some(k) = &self.key_file {
            key = key.with_key_file(k.as_bytes())?;
        }
        Ok(key)
    }
}

/// One change to an entry, mirroring `kpz_core::EntryChange`. A list of them is applied as
/// one edit: one history copy. Values and attachment bytes are wiped on drop from the
/// moment they are lifted ([`crate::secret`]), also when the edit is refused.
#[derive(Clone, uniffi::Enum)]
pub enum EntryEdit {
    /// Add or replace a string field. `protect`: `nil` lets the vault decide
    /// (`Vault::should_protect`: the field is protected now, the database protects that
    /// standard field, or the name looks like a secret).
    SetField {
        name: String,
        value: SecretString,
        protect: Option<bool>,
    },
    /// Remove a custom field (standard fields cannot be removed: set them empty).
    RemoveField {
        name: String,
    },
    /// Add or replace an attachment.
    SetAttachment {
        name: String,
        data: SecretBytes,
        protected: bool,
    },
    RemoveAttachment {
        name: String,
    },
    /// The raw tags string (`;` or `,` separated); `nil` removes the element.
    SetTags {
        tags: Option<String>,
    },
    /// Unix seconds; `nil` clears the expiry.
    SetExpiry {
        expires_at: Option<i64>,
    },
    /// `icon_id`: a standard icon, 0 to 68 (`nil` keeps the current one).
    /// `custom_icon_id`: a custom icon of this database (`Vault.customIcons`); `nil`
    /// removes the custom icon, so the standard one shows.
    SetIcon {
        icon_id: Option<u32>,
        custom_icon_id: Option<String>,
    },
    /// Colors as `#RRGGBB`; `nil` clears one.
    SetColors {
        foreground: Option<String>,
        background: Option<String>,
    },
    /// Make the code of this `otpauth://` link the entry's only one-time code, in the
    /// convention the entry already uses. Get the link from `oneTimeCodeLink`.
    SetOneTimeCode {
        uri: SecretString,
    },
    /// Remove the one-time code, in whatever fields it is kept.
    RemoveOneTimeCode,
    /// Remove the passkey. It cannot be made again: the site has to accept a new one.
    RemovePasskey,
    /// Whether password checks (`Vault.health`) look at this entry. Stored in the file, so
    /// other apps respect it, too.
    SetPasswordChecked {
        checked: bool,
    },
}

impl std::fmt::Debug for EntryEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EntryEdit::SetField { .. } => "SetField(<redacted>)",
            EntryEdit::RemoveField { .. } => "RemoveField(<redacted>)",
            EntryEdit::SetAttachment { .. } => "SetAttachment(<redacted>)",
            EntryEdit::RemoveAttachment { .. } => "RemoveAttachment(<redacted>)",
            EntryEdit::SetTags { .. } => "SetTags(<redacted>)",
            EntryEdit::SetExpiry { .. } => "SetExpiry(..)",
            EntryEdit::SetIcon { .. } => "SetIcon(..)",
            EntryEdit::SetColors { .. } => "SetColors(..)",
            EntryEdit::SetOneTimeCode { .. } => "SetOneTimeCode(<redacted>)",
            EntryEdit::RemoveOneTimeCode => "RemoveOneTimeCode",
            EntryEdit::RemovePasskey => "RemovePasskey",
            EntryEdit::SetPasswordChecked { .. } => "SetPasswordChecked(..)",
        })
    }
}

impl EntryEdit {
    /// The core changes for entry `id` as it is in `vault`.
    pub(crate) fn into_changes(
        self,
        vault: &kpz_core::Vault,
        id: &Uuid,
    ) -> Result<Vec<EntryChange>, VaultError> {
        let entry = || vault.entry(id).ok_or(VaultError::NotFound);
        Ok(vec![match self {
            EntryEdit::SetOneTimeCode { uri } => {
                let settings = otp::parse_setup_link(uri.as_str())?;
                return Ok(otp::setup_changes(entry()?, &settings));
            }
            EntryEdit::RemoveOneTimeCode => return Ok(otp::removal_changes(entry()?)),
            EntryEdit::RemovePasskey => return Ok(passkey::removal_changes(entry()?)),
            EntryEdit::SetField {
                name,
                value,
                protect: choice,
            } => {
                let value = if choice.unwrap_or_else(|| vault.should_protect(id, &name)) {
                    FieldValue::Protected(value)
                } else {
                    FieldValue::Plain(Text::from(value.as_str()))
                };
                EntryChange::SetField { name, value }
            }
            EntryEdit::RemoveField { name } => EntryChange::RemoveField(name),
            EntryEdit::SetAttachment {
                name,
                data,
                protected,
            } => EntryChange::SetAttachment {
                name,
                data,
                protected,
            },
            EntryEdit::RemoveAttachment { name } => EntryChange::RemoveAttachment(name),
            EntryEdit::SetTags { tags } => EntryChange::SetTags(tags),
            EntryEdit::SetExpiry { expires_at } => {
                EntryChange::SetExpiry(expires_at.map(timestamp).transpose()?)
            }
            EntryEdit::SetIcon {
                icon_id,
                custom_icon_id,
            } => EntryChange::SetIcon {
                icon_id,
                custom_icon: custom_icon_id.as_deref().map(uuid).transpose()?,
            },
            EntryEdit::SetColors {
                foreground,
                background,
            } => EntryChange::SetColors {
                foreground,
                background,
            },
            EntryEdit::SetPasswordChecked { checked } => EntryChange::SetQualityCheck(checked),
        }])
    }
}

/// One change to a group, mirroring `kpz_core::GroupChange`. A list of them is applied as
/// one edit.
#[derive(Clone, uniffi::Enum)]
pub enum GroupEdit {
    SetName {
        name: String,
    },
    SetNotes {
        notes: String,
    },
    /// As `EntryEdit.setIcon`.
    SetIcon {
        icon_id: Option<u32>,
        custom_icon_id: Option<String>,
    },
    /// The raw tags string; `nil` removes the element.
    SetTags {
        tags: Option<String>,
    },
    /// Unix seconds; `nil` clears the expiry.
    SetExpiry {
        expires_at: Option<i64>,
    },
}

impl std::fmt::Debug for GroupEdit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GroupEdit::SetName { .. } => "SetName(<redacted>)",
            GroupEdit::SetNotes { .. } => "SetNotes(<redacted>)",
            GroupEdit::SetIcon { .. } => "SetIcon(..)",
            GroupEdit::SetTags { .. } => "SetTags(<redacted>)",
            GroupEdit::SetExpiry { .. } => "SetExpiry(..)",
        })
    }
}

impl GroupEdit {
    pub(crate) fn into_change(self) -> Result<GroupChange, VaultError> {
        Ok(match self {
            GroupEdit::SetName { name } => GroupChange::SetName(name),
            GroupEdit::SetNotes { notes } => GroupChange::SetNotes(notes),
            GroupEdit::SetIcon {
                icon_id,
                custom_icon_id,
            } => GroupChange::SetIcon {
                icon_id,
                custom_icon: custom_icon_id.as_deref().map(uuid).transpose()?,
            },
            GroupEdit::SetTags { tags } => GroupChange::SetTags(tags),
            GroupEdit::SetExpiry { expires_at } => {
                GroupChange::SetExpiry(expires_at.map(timestamp).transpose()?)
            }
        })
    }
}

/// One edit for `Vault.apply`. Ids are the 32-hex-digit UUIDs the snapshots carry.
#[derive(Clone, uniffi::Enum)]
pub enum Command {
    AddGroup {
        parent_id: String,
        name: String,
    },
    RenameGroup {
        group_id: String,
        name: String,
    },
    /// Name, notes, icon, tags, expiry: one edit, one new modification time.
    EditGroup {
        group_id: String,
        changes: Vec<GroupEdit>,
    },
    MoveGroup {
        group_id: String,
        to_parent_id: String,
    },
    /// Into the recycle bin when it is enabled, otherwise removed for good.
    DeleteGroup {
        group_id: String,
    },
    /// A new entry with the five standard fields, empty. Fill it with `EditEntry`.
    AddEntry {
        group_id: String,
    },
    /// `AddEntry` for a person who fills it in next: it starts with the database's default
    /// user name.
    NewEntry {
        group_id: String,
    },
    EditEntry {
        entry_id: String,
        changes: Vec<EntryEdit>,
    },
    MoveEntry {
        entry_id: String,
        to_group_id: String,
    },
    DeleteEntry {
        entry_id: String,
    },
    /// A copy with a new id right after the entry, without history; `created_id` names it.
    DuplicateEntry {
        entry_id: String,
    },
    /// Make history version `index` (`Vault.entryHistory`) the current version; the
    /// current version goes to history first.
    RestoreHistory {
        entry_id: String,
        index: u32,
    },
    /// Remove history version `index`.
    DeleteHistory {
        entry_id: String,
        index: u32,
    },
    EmptyRecycleBin,
    /// Name, description, default user name, recycle bin, history limits, color. Only the
    /// settings that differ are written, each with its `*Changed` time.
    SetDatabaseSettings {
        settings: DatabaseSettings,
    },
    /// A PNG image of at most 256 KiB as a new custom icon; `created_id` names it (an
    /// icon with the same bytes is reused).
    AddCustomIcon {
        png: Vec<u8>,
        name: Option<String>,
    },
    /// Remove a custom icon; groups and entries that showed it fall back to their
    /// standard icon.
    RemoveCustomIcon {
        icon_id: String,
    },
    /// A new seed comes with the new parameters. Not undoable: clears undo and redo, as
    /// do `SetCipher`, `SetCompression` and `ChangeCredentials`.
    SetKdf {
        kdf: KdfSettings,
    },
    SetCipher {
        cipher: CipherKind,
    },
    SetCompression {
        compression: CompressionKind,
    },
    /// New credentials for the next save; records `MasterKeyChanged`.
    ChangeCredentials {
        credentials: Credentials,
    },
    /// Make a passkey (new P-256 key, random 32-byte credential id) and store it in the
    /// KeePassXC fields: in a new entry of `group_id`, or in the existing entry
    /// `entry_id` (exactly one of the two; an entry that already holds a passkey is
    /// refused). `rp_id` is the relying party's domain, `user_handle` 1 to 64 bytes.
    /// `created_id` names the entry; `Vault.passkeyRegistration` gives the answer for the
    /// system. Undoable.
    CreatePasskey {
        group_id: Option<String>,
        entry_id: Option<String>,
        rp_id: String,
        user_name: String,
        user_handle: Vec<u8>,
    },
    /// Store the one-time code of an `otpauth://` setup link (check it with
    /// `oneTimeCodeSetup` first): in a new entry of `group_id` named after the link, or in
    /// the existing entry `entry_id` (exactly one of the two), where it replaces a code the
    /// entry has. `created_id` names a new entry. Undoable.
    SetUpOneTimeCode {
        group_id: Option<String>,
        entry_id: Option<String>,
        uri: SecretString,
    },
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.kind())
    }
}

/// What kind of command an undo or redo step would revert or repeat. Names the kind
/// only, never what it touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CommandKind {
    AddGroup,
    RenameGroup,
    EditGroup,
    MoveGroup,
    DeleteGroup,
    AddEntry,
    EditEntry,
    MoveEntry,
    DeleteEntry,
    DuplicateEntry,
    RestoreHistory,
    DeleteHistory,
    EmptyRecycleBin,
    SetDatabaseSettings,
    AddCustomIcon,
    RemoveCustomIcon,
    SetKdf,
    SetCipher,
    SetCompression,
    ChangeCredentials,
    CreatePasskey,
    SetUpOneTimeCode,
    /// `Vault.importEntries`.
    ImportEntries,
}

impl CommandKind {
    /// Changes of the key or the outer header (KDF, cipher, compression, credentials) are
    /// not undoable: undo restores content only, and the key bookkeeping of the vault
    /// follows these.
    pub(crate) fn undoable(self) -> bool {
        !matches!(
            self,
            CommandKind::SetKdf
                | CommandKind::SetCipher
                | CommandKind::SetCompression
                | CommandKind::ChangeCredentials
        )
    }
}

impl Command {
    pub fn kind(&self) -> CommandKind {
        match self {
            Command::AddGroup { .. } => CommandKind::AddGroup,
            Command::RenameGroup { .. } => CommandKind::RenameGroup,
            Command::EditGroup { .. } => CommandKind::EditGroup,
            Command::MoveGroup { .. } => CommandKind::MoveGroup,
            Command::DeleteGroup { .. } => CommandKind::DeleteGroup,
            Command::AddEntry { .. } | Command::NewEntry { .. } => CommandKind::AddEntry,
            Command::EditEntry { .. } => CommandKind::EditEntry,
            Command::MoveEntry { .. } => CommandKind::MoveEntry,
            Command::DeleteEntry { .. } => CommandKind::DeleteEntry,
            Command::DuplicateEntry { .. } => CommandKind::DuplicateEntry,
            Command::RestoreHistory { .. } => CommandKind::RestoreHistory,
            Command::DeleteHistory { .. } => CommandKind::DeleteHistory,
            Command::EmptyRecycleBin => CommandKind::EmptyRecycleBin,
            Command::SetDatabaseSettings { .. } => CommandKind::SetDatabaseSettings,
            Command::AddCustomIcon { .. } => CommandKind::AddCustomIcon,
            Command::RemoveCustomIcon { .. } => CommandKind::RemoveCustomIcon,
            Command::SetKdf { .. } => CommandKind::SetKdf,
            Command::SetCipher { .. } => CommandKind::SetCipher,
            Command::SetCompression { .. } => CommandKind::SetCompression,
            Command::ChangeCredentials { .. } => CommandKind::ChangeCredentials,
            Command::CreatePasskey { .. } => CommandKind::CreatePasskey,
            Command::SetUpOneTimeCode { .. } => CommandKind::SetUpOneTimeCode,
        }
    }
}

/// Unix seconds to a KDBX time; years before 1 are refused.
pub(crate) fn timestamp(unix: i64) -> Result<Timestamp, VaultError> {
    Timestamp::from_unix(unix)
        .filter(|t| *t >= Timestamp::YEAR_ONE)
        .ok_or(VaultError::InvalidArgument)
}

pub(crate) fn uuid(id: &str) -> Result<kpz_core::Uuid, VaultError> {
    kpz_core::Uuid::from_hex(id).ok_or(VaultError::InvalidArgument)
}

/// A KDF with a fresh seed, checked against what a read accepts. Parameters out of range
/// give `InvalidArgument`.
pub(crate) fn kdf(settings: KdfSettings) -> Result<Kdf, VaultError> {
    kdf_inner(settings).map_err(|e| match e {
        kpz_kdbx::Error::Unsupported(_) | kpz_kdbx::Error::LimitExceeded(_) => VaultError::InvalidArgument,
        other => other.into(),
    })
}

fn kdf_inner(settings: KdfSettings) -> kpz_kdbx::Result<Kdf> {
    Ok(match settings {
        KdfSettings::Argon2id {
            memory,
            iterations,
            parallelism,
        } => Kdf::new_argon2id(memory, iterations, parallelism)?,
        KdfSettings::Argon2d {
            memory,
            iterations,
            parallelism,
        } => {
            let k = Kdf::Argon2 {
                kind: Argon2Kind::D,
                salt: kpz_kdbx::crypto::random::bytes::<32>()?.to_vec(),
                iterations,
                memory,
                parallelism,
                version: 0x13,
                secret: None,
                assoc: None,
            };
            k.check()?;
            k
        }
        KdfSettings::AesKdf { rounds } => Kdf::new_aes(rounds)?,
    })
}
