//! Records the FFI returns: snapshots built from `kpz_core::snapshot`, database info, merge
//! reports, one-time codes, strength estimates.
//!
//! Snapshots carry **no secret values** (D7): a sensitive field appears with its name and
//! flags only, an attachment with its name and size. Values that are not secret (titles,
//! user names, URLs, unprotected notes) are included because the UI shows them, but
//! `Debug` leaves every piece of user content out (AGENTS.md, rule 4).

use kpz_core::snapshot::{AttachmentInfo as CoreAttachment, FieldInfo as CoreField};
use kpz_core::{EntrySnapshot, GroupSnapshot, Timestamp};
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::{Argon2Kind, Kdf};
use kpz_kdbx::header::Compression;

pub(crate) fn unix(t: Option<Timestamp>) -> Option<i64> {
    t.and_then(Timestamp::to_unix)
}

fn id(u: kpz_core::Uuid) -> String {
    u.to_string()
}

/// Redacting `Debug` for records that hold user content: only the listed fields (ids,
/// numbers, flags) are shown.
macro_rules! redacted_debug {
    ($ty:ident { $($field:ident),* $(,)? }) => {
        impl std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($ty))
                    $(.field(stringify!($field), &self.$field))*
                    .finish_non_exhaustive()
            }
        }
    };
}

// ------------------------------------------------------------------ entries and groups

/// One string field of an entry. `value` is `None` for a sensitive field; fetch it with
/// `Vault.reveal`.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct FieldInfo {
    pub name: String,
    /// The file's `Protected` flag.
    pub protected: bool,
    /// Protected, or named like a secret (`Password`, one-time-code seeds, passkey keys).
    pub sensitive: bool,
    pub has_value: bool,
    /// The value of a field that is not sensitive.
    pub value: Option<String>,
}
redacted_debug!(FieldInfo {
    protected,
    sensitive,
    has_value
});

impl From<&CoreField> for FieldInfo {
    fn from(f: &CoreField) -> Self {
        FieldInfo {
            name: f.name.clone(),
            protected: f.protected,
            sensitive: f.sensitive,
            has_value: f.has_value,
            // Belt and braces: the core already leaves sensitive values out.
            value: if f.sensitive { None } else { f.value.clone() },
        }
    }
}

/// An attachment's metadata; its bytes come from `Vault.attachment`.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AttachmentInfo {
    pub name: String,
    /// Bytes, when the reference resolves.
    pub size: Option<u64>,
    pub damaged: bool,
}
redacted_debug!(AttachmentInfo { size, damaged });

impl From<&CoreAttachment> for AttachmentInfo {
    fn from(a: &CoreAttachment) -> Self {
        AttachmentInfo {
            name: a.name.clone(),
            size: a.size.and_then(|s| u64::try_from(s).ok()),
            damaged: a.damaged,
        }
    }
}

/// An entry as a list shows it.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntrySummary {
    pub id: String,
    pub group_id: String,
    pub title: Option<String>,
    pub user_name: Option<String>,
    pub url: Option<String>,
    pub tags: Vec<String>,
    pub icon_id: Option<u32>,
    pub custom_icon_id: Option<String>,
    /// Unix seconds.
    pub modified: Option<i64>,
    /// Unix seconds; set only when the entry expires.
    pub expires_at: Option<i64>,
    /// The `Password` field exists and is not empty.
    pub has_password: bool,
    pub attachment_count: u32,
    pub in_recycle_bin: bool,
    /// One-time-code settings are present (fetch the code with `Vault.totp`).
    pub has_otp: bool,
    /// A passkey is present.
    pub has_passkey: bool,
}
redacted_debug!(EntrySummary {
    id,
    group_id,
    has_password,
    attachment_count,
    in_recycle_bin,
    has_otp,
    has_passkey
});

impl From<&EntrySnapshot> for EntrySummary {
    fn from(s: &EntrySnapshot) -> Self {
        EntrySummary {
            id: id(s.uuid),
            group_id: id(s.group),
            title: s.title.clone(),
            user_name: s.user_name.clone(),
            url: s.url.clone(),
            tags: s.tags.clone(),
            icon_id: s.icon_id,
            custom_icon_id: s.custom_icon.map(id),
            modified: unix(s.modified),
            expires_at: unix(s.expires_at),
            has_password: s.field(kpz_core::snapshot::PASSWORD).is_some_and(|f| f.has_value),
            attachment_count: u32::try_from(s.attachments.len()).unwrap_or(u32::MAX),
            in_recycle_bin: s.in_recycle_bin,
            has_otp: s.has_otp,
            has_passkey: s.has_passkey,
        }
    }
}

/// Everything about one entry except secret values.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntryDetail {
    pub id: String,
    pub group_id: String,
    /// Group names from the root down to the entry's group.
    pub group_path: Vec<String>,
    /// Unprotected values of the standard fields (`None` if missing or protected).
    pub title: Option<String>,
    pub user_name: Option<String>,
    pub url: Option<String>,
    pub notes: Option<String>,
    /// Every string field, standard and custom, in file order.
    pub fields: Vec<FieldInfo>,
    pub attachments: Vec<AttachmentInfo>,
    pub tags: Vec<String>,
    pub icon_id: Option<u32>,
    pub custom_icon_id: Option<String>,
    pub foreground_color: Option<String>,
    pub background_color: Option<String>,
    pub override_url: Option<String>,
    /// Unix seconds.
    pub created: Option<i64>,
    pub modified: Option<i64>,
    pub accessed: Option<i64>,
    pub expires_at: Option<i64>,
    pub usage_count: Option<u64>,
    pub history_count: u32,
    pub in_recycle_bin: bool,
    pub has_otp: bool,
    pub has_passkey: bool,
}
redacted_debug!(EntryDetail {
    id,
    group_id,
    fields,
    attachments,
    history_count,
    in_recycle_bin,
    has_otp,
    has_passkey
});

impl From<&EntrySnapshot> for EntryDetail {
    fn from(s: &EntrySnapshot) -> Self {
        EntryDetail {
            id: id(s.uuid),
            group_id: id(s.group),
            group_path: s.group_path.clone(),
            title: s.title.clone(),
            user_name: s.user_name.clone(),
            url: s.url.clone(),
            notes: s.notes.clone(),
            fields: s.fields.iter().map(FieldInfo::from).collect(),
            attachments: s.attachments.iter().map(AttachmentInfo::from).collect(),
            tags: s.tags.clone(),
            icon_id: s.icon_id,
            custom_icon_id: s.custom_icon.map(id),
            foreground_color: s.foreground_color.clone(),
            background_color: s.background_color.clone(),
            override_url: s.override_url.clone(),
            created: unix(s.created),
            modified: unix(s.modified),
            accessed: unix(s.accessed),
            expires_at: unix(s.expires_at),
            usage_count: s.usage_count,
            history_count: u32::try_from(s.history_count).unwrap_or(u32::MAX),
            in_recycle_bin: s.in_recycle_bin,
            has_otp: s.has_otp,
            has_passkey: s.has_passkey,
        }
    }
}

/// One history version of an entry (`Vault.entryHistory`). `index` addresses it in
/// `revealHistory`, `historyAttachment`, `RestoreHistory` and `DeleteHistory`. Like
/// `EntryDetail`, no secret values; `id`, `group_id` and `group_path` are the entry's
/// current ones, `history_count` is 0.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct HistoryVersion {
    pub index: u32,
    pub entry: EntryDetail,
}
redacted_debug!(HistoryVersion { index, entry });

/// Fields present in both versions whose value or protection changed. The UI
/// derives additions and removals from the two snapshots.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct HistoryComparison {
    pub previous: EntryDetail,
    pub current: EntryDetail,
    pub changed_fields: Vec<String>,
}
redacted_debug!(HistoryComparison { previous, current });

/// A custom icon's metadata; the PNG bytes come from `Vault.customIcon`.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct CustomIconInfo {
    pub id: String,
    pub name: Option<String>,
    /// Bytes of image data; 0 when it did not decode.
    pub size: u64,
    /// Unix seconds.
    pub modified: Option<i64>,
}
redacted_debug!(CustomIconInfo { id, size, modified });

impl From<&kpz_core::CustomIconInfo> for CustomIconInfo {
    fn from(i: &kpz_core::CustomIconInfo) -> Self {
        CustomIconInfo {
            id: id(i.uuid),
            name: i.name.clone(),
            size: u64::try_from(i.size).unwrap_or(u64::MAX),
            modified: unix(i.modified),
        }
    }
}

/// One group, in tree order from `Vault.groups`.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct GroupInfo {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub notes: Option<String>,
    /// Names from the root group down to this group, inclusive.
    pub path: Vec<String>,
    pub depth: u32,
    pub icon_id: Option<u32>,
    pub custom_icon_id: Option<String>,
    pub tags: Vec<String>,
    /// Direct children only.
    pub entry_count: u32,
    pub group_count: u32,
    /// Entries in this group and all its subgroups (history not counted).
    pub total_entry_count: u32,
    pub is_recycle_bin: bool,
    pub in_recycle_bin: bool,
    pub expires_at: Option<i64>,
}
redacted_debug!(GroupInfo {
    id,
    parent_id,
    depth,
    entry_count,
    group_count,
    total_entry_count,
    is_recycle_bin
});

impl From<&GroupSnapshot> for GroupInfo {
    fn from(g: &GroupSnapshot) -> Self {
        let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        GroupInfo {
            id: id(g.uuid),
            parent_id: g.parent.map(id),
            name: g.name.clone(),
            notes: g.notes.clone(),
            path: g.path.clone(),
            depth: n(g.depth),
            icon_id: g.icon_id,
            custom_icon_id: g.custom_icon.map(id),
            tags: g.tags.clone(),
            entry_count: n(g.entry_count),
            group_count: n(g.group_count),
            total_entry_count: n(g.total_entry_count),
            is_recycle_bin: g.is_recycle_bin,
            in_recycle_bin: g.in_recycle_bin,
            expires_at: unix(g.expires_at),
        }
    }
}

/// One tag with the number of entries that carry it, from `Vault.tags`.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagInfo {
    /// As first written in the file; tags differing only in case or diacritics are one.
    pub name: String,
    pub entry_count: u32,
}
redacted_debug!(TagInfo { entry_count });

impl From<kpz_core::TagCount> for TagInfo {
    fn from(t: kpz_core::TagCount) -> Self {
        TagInfo {
            name: t.name,
            entry_count: u32::try_from(t.entries).unwrap_or(u32::MAX),
        }
    }
}

// ------------------------------------------------------------------ unlocking

/// How a vault was opened (`Vault.unlockPath`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UnlockPath {
    /// `open` with credentials, or `create`.
    Credentials,
    /// `openWithQuickUnlock` used the stored transformed key: no KDF ran. The stored
    /// material is still current.
    QuickUnlockWithoutKdf,
    /// `openWithQuickUnlock` found the file's KDF changed (another save renewed the seed)
    /// and ran the KDF on the stored composite key. Store `quickUnlockMaterial()` again.
    QuickUnlockWithKdf,
}

// ------------------------------------------------------------------ database settings

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CipherKind {
    Aes256,
    ChaCha20,
    Twofish,
}

impl From<Cipher> for CipherKind {
    fn from(c: Cipher) -> Self {
        match c {
            Cipher::Aes256Cbc => CipherKind::Aes256,
            Cipher::ChaCha20 => CipherKind::ChaCha20,
            Cipher::TwofishCbc => CipherKind::Twofish,
        }
    }
}

impl From<CipherKind> for Cipher {
    fn from(c: CipherKind) -> Self {
        match c {
            CipherKind::Aes256 => Cipher::Aes256Cbc,
            CipherKind::ChaCha20 => Cipher::ChaCha20,
            CipherKind::Twofish => Cipher::TwofishCbc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CompressionKind {
    Uncompressed,
    Gzip,
}

impl From<Compression> for CompressionKind {
    fn from(c: Compression) -> Self {
        match c {
            Compression::None => CompressionKind::Uncompressed,
            Compression::Gzip => CompressionKind::Gzip,
        }
    }
}

impl From<CompressionKind> for Compression {
    fn from(c: CompressionKind) -> Self {
        match c {
            CompressionKind::Uncompressed => Compression::None,
            CompressionKind::Gzip => Compression::Gzip,
        }
    }
}

/// Key derivation parameters. Seeds and salts are not part of it: a new one is drawn
/// whenever a KDF is set, and on every save (D18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KdfSettings {
    Argon2id {
        /// Bytes.
        memory: u64,
        iterations: u64,
        parallelism: u32,
    },
    Argon2d {
        memory: u64,
        iterations: u64,
        parallelism: u32,
    },
    AesKdf {
        rounds: u64,
    },
}

impl From<&Kdf> for KdfSettings {
    fn from(k: &Kdf) -> Self {
        match k {
            Kdf::Aes { rounds, .. } => KdfSettings::AesKdf { rounds: *rounds },
            Kdf::Argon2 {
                kind,
                iterations,
                memory,
                parallelism,
                ..
            } => match kind {
                Argon2Kind::Id => KdfSettings::Argon2id {
                    memory: *memory,
                    iterations: *iterations,
                    parallelism: *parallelism,
                },
                Argon2Kind::D => KdfSettings::Argon2d {
                    memory: *memory,
                    iterations: *iterations,
                    parallelism: *parallelism,
                },
            },
        }
    }
}

/// Settings for `Vault.create`. Defaults: ChaCha20, gzip, Argon2id with 64 MiB, 2
/// iterations, 2 lanes (KDBX.md "New databases").
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewVaultSettings {
    /// Database name; also the root group's name.
    pub name: String,
    #[uniffi(default = None)]
    pub cipher: Option<CipherKind>,
    #[uniffi(default = None)]
    pub kdf: Option<KdfSettings>,
    #[uniffi(default = None)]
    pub compression: Option<CompressionKind>,
}
redacted_debug!(NewVaultSettings {
    cipher,
    kdf,
    compression
});

pub(crate) const DEFAULT_KDF: KdfSettings = KdfSettings::Argon2id {
    memory: 64 << 20,
    iterations: 2,
    parallelism: 2,
};

/// The database settings sheet: read with `Vault.databaseSettings`, written with
/// `Command.setDatabaseSettings`. Missing elements read as KeePass's defaults.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct DatabaseSettings {
    pub name: String,
    pub description: String,
    pub default_user_name: String,
    pub recycle_bin_enabled: bool,
    /// Versions kept per entry; `-1`: no limit.
    pub history_max_items: i32,
    /// Bytes of history per entry; `-1`: no limit.
    pub history_max_size: i64,
    /// `#RRGGBB`, or empty for none.
    pub color: String,
}
redacted_debug!(DatabaseSettings {
    recycle_bin_enabled,
    history_max_items,
    history_max_size
});

impl From<kpz_core::DatabaseSettings> for DatabaseSettings {
    fn from(s: kpz_core::DatabaseSettings) -> Self {
        DatabaseSettings {
            name: s.name,
            description: s.description,
            default_user_name: s.default_user_name,
            recycle_bin_enabled: s.recycle_bin_enabled,
            history_max_items: s.history_max_items,
            history_max_size: s.history_max_size,
            color: s.color,
        }
    }
}

impl From<DatabaseSettings> for kpz_core::DatabaseSettings {
    fn from(s: DatabaseSettings) -> Self {
        kpz_core::DatabaseSettings {
            name: s.name,
            description: s.description,
            default_user_name: s.default_user_name,
            recycle_bin_enabled: s.recycle_bin_enabled,
            history_max_items: s.history_max_items,
            history_max_size: s.history_max_size,
            color: s.color,
        }
    }
}

/// What `Vault.undo` and `Vault.redo` would do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct UndoState {
    pub can_undo: bool,
    pub can_redo: bool,
    /// The kind of the command an undo reverts (for the menu title).
    pub undo_kind: Option<crate::command::CommandKind>,
    pub redo_kind: Option<crate::command::CommandKind>,
}

/// Database-level facts for the info panel and the settings sheet.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct VaultInfo {
    pub version_major: u16,
    pub version_minor: u16,
    /// The file was KDBX 3.1: saving writes KDBX 4.1 and needs
    /// `SaveOptions.allowUpgrade` (ask the user first).
    pub needs_upgrade: bool,
    /// A KDBX 3.1 file without `Meta/HeaderHash`: its header was not checked against
    /// tampering when it was read. Worth a word in the upgrade question. Always `false`
    /// for KDBX 4 (its header has an HMAC).
    pub missing_header_hash: bool,
    pub cipher: CipherKind,
    pub kdf: KdfSettings,
    pub compression: CompressionKind,
    pub name: Option<String>,
    pub description: Option<String>,
    pub default_user_name: Option<String>,
    pub root_group_id: String,
    pub recycle_bin_id: Option<String>,
    pub recycle_bin_enabled: bool,
    pub group_count: u64,
    pub entry_count: u64,
    pub entries_in_recycle_bin: u64,
    pub history_entry_count: u64,
    pub attachment_count: u64,
    pub damaged_attachment_count: u64,
    pub custom_icon_count: u64,
    pub duplicate_uuid_count: u64,
}
redacted_debug!(VaultInfo {
    version_major,
    version_minor,
    needs_upgrade,
    missing_header_hash,
    cipher,
    kdf,
    compression,
    group_count,
    entry_count,
});

impl VaultInfo {
    pub(crate) fn of(v: &kpz_core::Vault) -> Self {
        let info = v.info();
        let c = info.counts;
        let n = |x: usize| u64::try_from(x).unwrap_or(u64::MAX);
        let meta = v.meta();
        VaultInfo {
            version_major: info.version.major,
            version_minor: info.version.minor,
            needs_upgrade: v.needs_upgrade(),
            missing_header_hash: v.needs_upgrade() && meta.header_hash.is_none(),
            cipher: v.header().cipher.into(),
            kdf: (&v.header().kdf).into(),
            compression: info.compression.into(),
            name: meta.database_name.clone(),
            description: meta.database_description.clone(),
            default_user_name: meta.default_user_name.clone(),
            root_group_id: id(v.root().id()),
            recycle_bin_id: v.recycle_bin().map(id),
            recycle_bin_enabled: meta.recycle_bin_enabled.unwrap_or(true),
            group_count: n(c.groups),
            entry_count: n(c.entries),
            entries_in_recycle_bin: n(c.entries_in_recycle_bin),
            history_entry_count: n(c.history_entries),
            attachment_count: n(c.attachments),
            damaged_attachment_count: n(c.damaged_attachments),
            custom_icon_count: n(c.custom_icons),
            duplicate_uuid_count: n(c.duplicate_uuids),
        }
    }
}

// ------------------------------------------------------------------ results

/// What `Vault.apply` did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ApplyResult {
    /// The vault's revision after the change.
    pub revision: u64,
    /// The new entry or group, for `AddEntry`, `AddGroup`, `DuplicateEntry`,
    /// `AddCustomIcon`, `CreatePasskey` (the entry holding the passkey) and
    /// `SetUpOneTimeCode` into a group.
    pub created_id: Option<String>,
    /// For deletes: whether the object went to the recycle bin or was removed.
    pub deletion: Option<DeletionKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DeletionKind {
    MovedToRecycleBin,
    Removed,
}

impl From<kpz_core::Deletion> for DeletionKind {
    fn from(d: kpz_core::Deletion) -> Self {
        match d {
            kpz_core::Deletion::MovedToRecycleBin => DeletionKind::MovedToRecycleBin,
            kpz_core::Deletion::Removed => DeletionKind::Removed,
        }
    }
}

/// What a merge changed. Counts only.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MergeReport {
    pub entries_added: u64,
    pub entries_updated: u64,
    pub entries_moved: u64,
    pub entries_deleted: u64,
    pub groups_added: u64,
    pub groups_updated: u64,
    pub groups_moved: u64,
    pub groups_deleted: u64,
    pub history_added: u64,
    pub deleted_records: u64,
    pub meta_updated: bool,
    /// Objects left alone because their UUID was not unique.
    pub skipped_ambiguous: u64,
    /// Anything changed; the revision moved on.
    pub changed: bool,
    /// Only for reconcile_file: the incoming file lacks edits in the merged state.
    pub needs_write_back: bool,
    pub revision: u64,
}

impl MergeReport {
    pub(crate) fn of(r: &kpz_core::MergeReport, revision: u64, needs_write_back: bool) -> Self {
        let n = |x: usize| u64::try_from(x).unwrap_or(u64::MAX);
        MergeReport {
            entries_added: n(r.entries_added),
            entries_updated: n(r.entries_updated),
            entries_moved: n(r.entries_moved),
            entries_deleted: n(r.entries_deleted),
            groups_added: n(r.groups_added),
            groups_updated: n(r.groups_updated),
            groups_moved: n(r.groups_moved),
            groups_deleted: n(r.groups_deleted),
            history_added: n(r.history_added),
            deleted_records: n(r.deleted_records),
            meta_updated: r.meta_updated,
            skipped_ambiguous: n(r.skipped_ambiguous),
            changed: r.changed(),
            needs_write_back,
            revision,
        }
    }
}

/// A one-time code. This is a revealed secret, not a snapshot: show or copy it, then drop
/// it.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct OtpCode {
    pub code: String,
    /// TOTP: the period and the seconds left in it. HOTP: both 0.
    pub period: u32,
    pub remaining: u32,
}
redacted_debug!(OtpCode { period, remaining });

/// How closely an entry matched a URL, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MatchLevel {
    Exact,
    Host,
    Domain,
}

impl From<kpz_core::urlmatch::MatchLevel> for MatchLevel {
    fn from(l: kpz_core::urlmatch::MatchLevel) -> Self {
        use kpz_core::urlmatch::MatchLevel as L;
        match l {
            L::Exact => MatchLevel::Exact,
            L::Host => MatchLevel::Host,
            L::Domain => MatchLevel::Domain,
        }
    }
}

impl From<MatchLevel> for kpz_core::urlmatch::MatchLevel {
    fn from(l: MatchLevel) -> Self {
        use kpz_core::urlmatch::MatchLevel as L;
        match l {
            MatchLevel::Exact => L::Exact,
            MatchLevel::Host => L::Host,
            MatchLevel::Domain => L::Domain,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UrlMatch {
    pub entry_id: String,
    pub level: MatchLevel,
}

impl From<&kpz_core::UrlMatch> for UrlMatch {
    fn from(m: &kpz_core::UrlMatch) -> Self {
        UrlMatch {
            entry_id: id(m.entry),
            level: m.level.into(),
        }
    }
}

// ------------------------------------------------------------------ options

/// What `Vault.entries` looks at (see `kpz_core::search`).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct SearchOptions {
    /// Also match the values of sensitive fields.
    #[uniffi(default = false)]
    pub include_protected: bool,
    /// Also return entries inside the recycle bin.
    #[uniffi(default = false)]
    pub include_recycle_bin: bool,
    /// Leave out entries expired at `now_unix` (needs `now_unix`).
    #[uniffi(default = false)]
    pub exclude_expired: bool,
    /// The current time in unix seconds, for `exclude_expired` (the core has no clock, D6).
    #[uniffi(default = None)]
    pub now_unix: Option<i64>,
    /// Only entries of this group. The recycle bin's entries are included when this is the
    /// bin or a group inside it (`VaultInfo.recycleBinId`), whatever `include_recycle_bin`
    /// says. An unknown group gives `NotFound`.
    #[uniffi(default = None)]
    pub group_id: Option<String>,
    /// With `group_id`: also the entries of its subgroups, at any depth.
    #[uniffi(default = false)]
    pub include_subgroups: bool,
    /// Only entries with this tag (whole tag, case and diacritics ignored; see `Vault.tags`).
    #[uniffi(default = None)]
    pub tag: Option<String>,
    /// Only entries with one-time-code settings (the "One-Time Codes" list).
    #[uniffi(default = false)]
    pub has_otp: bool,
    /// Only entries with a passkey (the "Passkeys" list).
    #[uniffi(default = false)]
    pub has_passkey: bool,
    /// Only entries that expire at or before this time, Unix seconds; already expired ones
    /// included (the "Expiring" list: now plus N days).
    #[uniffi(default = None)]
    pub expires_before_unix: Option<i64>,
}

impl SearchOptions {
    /// The core's options; a malformed group id is `InvalidArgument`, an out-of-range time
    /// too.
    pub(crate) fn to_core(&self) -> Result<kpz_core::SearchOptions, crate::VaultError> {
        let group = self.group_id.as_deref().map(crate::command::uuid).transpose()?;
        let expires_before = self
            .expires_before_unix
            .map(crate::command::timestamp)
            .transpose()?;
        Ok(kpz_core::SearchOptions {
            include_protected: self.include_protected,
            include_recycle_bin: self.include_recycle_bin,
            exclude_expired: self.exclude_expired,
            now: self.now_unix.and_then(kpz_core::Timestamp::from_unix),
            group,
            include_subgroups: self.include_subgroups,
            tag: self.tag.clone(),
            has_otp: self.has_otp,
            has_passkey: self.has_passkey,
            expires_before,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MatchOptions {
    #[uniffi(default = false)]
    pub include_recycle_bin: bool,
    /// Require at least this level (`nil`: any match).
    #[uniffi(default = None)]
    pub min_level: Option<MatchLevel>,
}

impl From<&MatchOptions> for kpz_core::MatchOptions {
    fn from(o: &MatchOptions) -> Self {
        kpz_core::MatchOptions {
            include_recycle_bin: o.include_recycle_bin,
            min_level: o.min_level.map(Into::into),
        }
    }
}

/// Choices for `Vault.save`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SaveOptions {
    /// Allow writing a database read from KDBX 3.1 (always written as 4.1).
    #[uniffi(default = false)]
    pub allow_upgrade: bool,
    /// Draw a new KDF seed (D18). Leave on unless quick unlock or a hardware key needs
    /// the old one.
    #[uniffi(default = true)]
    pub renew_kdf_seed: bool,
}

impl Default for SaveOptions {
    fn default() -> Self {
        SaveOptions {
            allow_upgrade: false,
            renew_kdf_seed: true,
        }
    }
}

// ------------------------------------------------------------------ passkeys and identities

/// A passkey as the AutoFill extension lists it: no private key. Ids and handles are raw
/// bytes (Swift `Data`), as the system's passkey types take them.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PasskeyInfo {
    pub entry_id: String,
    pub credential_id: Vec<u8>,
    pub user_name: String,
    /// Empty when the entry stores none.
    pub user_handle: Vec<u8>,
    pub rp_id: String,
}
redacted_debug!(PasskeyInfo { entry_id });

impl From<kpz_core::PasskeyInfo> for PasskeyInfo {
    fn from(p: kpz_core::PasskeyInfo) -> Self {
        PasskeyInfo {
            entry_id: id(p.entry),
            credential_id: p.credential_id,
            user_name: p.user_name,
            user_handle: p.user_handle,
            rp_id: p.rp_id,
        }
    }
}

/// A passkey sign-in for the system (`ASPasskeyAssertionCredential`). The signature is
/// ES256 in ASN.1 DER over `authenticator_data || client_data_hash`.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PasskeyAssertion {
    pub credential_id: Vec<u8>,
    pub authenticator_data: Vec<u8>,
    pub signature: Vec<u8>,
    pub user_handle: Vec<u8>,
}
redacted_debug!(PasskeyAssertion {});

/// A passkey registration for the system (`ASPasskeyRegistrationCredential`): "none"
/// attestation, the attestation object in CBOR.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PasskeyRegistration {
    pub credential_id: Vec<u8>,
    pub attestation_object: Vec<u8>,
    pub authenticator_data: Vec<u8>,
}
redacted_debug!(PasskeyRegistration {});

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CredentialKind {
    Password,
    OneTimeCode,
    Passkey,
}

impl From<kpz_core::IdentityKind> for CredentialKind {
    fn from(k: kpz_core::IdentityKind) -> Self {
        match k {
            kpz_core::IdentityKind::Password => CredentialKind::Password,
            kpz_core::IdentityKind::OneTimeCode => CredentialKind::OneTimeCode,
            kpz_core::IdentityKind::Passkey => CredentialKind::Passkey,
        }
    }
}

/// One identity for the system's credential identity store: no secret values.
/// `service` is a host (passwords, one-time codes) or the relying-party id (passkeys).
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct CredentialIdentity {
    pub entry_id: String,
    pub kind: CredentialKind,
    pub service: String,
    pub user_name: String,
    /// Passkeys only.
    pub credential_id: Option<Vec<u8>>,
    /// Passkeys only.
    pub user_handle: Option<Vec<u8>>,
}
redacted_debug!(CredentialIdentity { entry_id, kind });

impl From<kpz_core::CredentialIdentity> for CredentialIdentity {
    fn from(c: kpz_core::CredentialIdentity) -> Self {
        let passkey = c.kind == kpz_core::IdentityKind::Passkey;
        CredentialIdentity {
            entry_id: id(c.entry),
            kind: c.kind.into(),
            service: c.service,
            user_name: c.user_name,
            credential_id: passkey.then_some(c.credential_id),
            user_handle: passkey.then_some(c.user_handle),
        }
    }
}
