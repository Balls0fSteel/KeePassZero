//! Changing a vault (M2): create a database, add, change, move and delete groups and
//! entries, attachments, history, recycle bin, database settings.
//!
//! No clock (D6): every change takes `now`. Every change to an entry first copies the
//! entry into its history (one copy per [`Vault::edit_entry`] call), then trims history to
//! the limits in `Meta`. Times use the KDBX 4 encoding.

use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::inner_stream::InnerStreamKind;
use kpz_kdbx::crypto::kdf::{Argon2Kind, Kdf};
use kpz_kdbx::header::{Compression, OuterHeader};
use kpz_kdbx::inner_header::InnerHeader;
use kpz_kdbx::secret::{SecretBytes, SecretString, Text};
use kpz_kdbx::xml::Value;
use sha2::{Digest as _, Sha256};

use crate::model::{
    Attachment, AutoType, CustomData, CustomIcons, DeletedObject, DeletedObjects, Entry, Field, Group,
    KeePassFile, MemoryProtection, Meta, Root, Times,
};
use crate::time::{Time, Timestamp};
use crate::tree::{
    DEFAULT_HISTORY_MAX_ITEMS, DEFAULT_HISTORY_MAX_SIZE, EditError, FieldValue, STANDARD_FIELDS, storable,
};
use crate::uuid::Uuid;
use crate::vault::Vault;

/// `Meta/Generator` of databases this app writes.
pub(crate) const GENERATOR: &str = "VaultBadger";
/// Name of a recycle bin created here.
pub(crate) const RECYCLE_BIN_NAME: &str = "Recycle Bin";
/// KeePass's standard icon numbers.
const ICON_FOLDER: u32 = 48;
const ICON_FOLDER_OPEN: u32 = 49;
const ICON_RECYCLE_BIN: u32 = 43;

/// Settings for a new database (KDBX.md, "New databases"). `Debug` leaves out the name.
pub struct NewDatabase {
    /// Database name; also the root group's name.
    pub name: String,
    pub cipher: Cipher,
    pub kdf: Kdf,
    pub compression: Compression,
}

/// One change to an entry. A list of them is applied as one edit (one history copy).
/// `Debug` shows only the kind of change: names, tags and values are user content.
pub enum EntryChange {
    /// Add or replace a field.
    SetField {
        name: String,
        value: FieldValue,
    },
    /// Remove a custom field (standard fields cannot be removed: set them empty).
    RemoveField(String),
    /// Add or replace an attachment.
    SetAttachment {
        name: String,
        data: SecretBytes,
        protected: bool,
    },
    RemoveAttachment(String),
    /// Raw tags string (`;` or `,` separated); `None` removes the element.
    SetTags(Option<String>),
    /// `None` clears expiry.
    SetExpiry(Option<Timestamp>),
    /// The standard icon (`None` keeps it; at most [`MAX_ICON_ID`]) and the custom icon
    /// (`None` removes it; it must exist in `Meta/CustomIcons`).
    SetIcon {
        icon_id: Option<u32>,
        custom_icon: Option<Uuid>,
    },
    /// Text and background colors as `#RRGGBB`; `None` clears a color.
    SetColors {
        foreground: Option<String>,
        background: Option<String>,
    },
    /// Whether password checks look at this entry ([`Vault::health`]).
    SetQualityCheck(bool),
}

/// The highest standard icon number (KeePass has 69 standard icons, 0 to 68).
pub const MAX_ICON_ID: u32 = 68;

impl std::fmt::Debug for NewDatabase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewDatabase")
            .field("cipher", &self.cipher)
            .field("kdf", &self.kdf.describe())
            .field("compression", &self.compression)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for EntryChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EntryChange::SetField { .. } => "SetField(<redacted>)",
            EntryChange::RemoveField(_) => "RemoveField(<redacted>)",
            EntryChange::SetAttachment { .. } => "SetAttachment(<redacted>)",
            EntryChange::RemoveAttachment(_) => "RemoveAttachment(<redacted>)",
            EntryChange::SetTags(_) => "SetTags(<redacted>)",
            EntryChange::SetExpiry(_) => "SetExpiry(..)",
            EntryChange::SetIcon { .. } => "SetIcon(..)",
            EntryChange::SetColors { .. } => "SetColors(..)",
            EntryChange::SetQualityCheck(_) => "SetQualityCheck(..)",
        })
    }
}

/// What a delete did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deletion {
    /// Moved into the recycle bin (created on first use when the bin is enabled).
    MovedToRecycleBin,
    /// Removed for good, with a `DeletedObject` record for each removed entry and group.
    Removed,
}

impl Vault {
    /// A new, empty KDBX 4.1 database (KDBX.md "New databases").
    pub fn create(mut db: NewDatabase, now: Timestamp) -> Result<Vault, EditError> {
        db.name = storable(db.name);
        let t = || Some(Time::kdbx4(now));
        let meta = Meta {
            generator: Some(GENERATOR.to_owned()),
            settings_changed: t(),
            database_name: Some(db.name.clone()),
            database_name_changed: t(),
            database_description: Some(String::new()),
            database_description_changed: t(),
            default_user_name: Some(String::new()),
            default_user_name_changed: t(),
            maintenance_history_days: Some(365),
            color: Some(String::new()),
            master_key_changed: t(),
            master_key_change_rec: Some(-1),
            master_key_change_force: Some(-1),
            memory_protection: Some(MemoryProtection {
                protect_title: Some(false),
                protect_user_name: Some(false),
                protect_password: Some(true),
                protect_url: Some(false),
                protect_notes: Some(false),
                ..MemoryProtection::default()
            }),
            custom_icons: Some(CustomIcons::default()),
            recycle_bin_enabled: Some(true),
            recycle_bin_uuid: Some(Uuid::NIL),
            recycle_bin_changed: t(),
            entry_templates_group: Some(Uuid::NIL),
            entry_templates_group_changed: t(),
            history_max_items: Some(DEFAULT_HISTORY_MAX_ITEMS),
            history_max_size: Some(DEFAULT_HISTORY_MAX_SIZE),
            last_selected_group: Some(Uuid::NIL),
            last_top_visible_group: Some(Uuid::NIL),
            custom_data: Some(CustomData::default()),
            ..Meta::default()
        };
        let mut root = Group::new(Uuid::random()?, &db.name, now);
        root.icon_id = Some(ICON_FOLDER_OPEN);
        root.is_expanded = Some(true);
        let file = KeePassFile {
            attrs: Vec::new(),
            meta: Some(meta),
            root: Root {
                attrs: Vec::new(),
                group: root,
                deleted_objects: Some(DeletedObjects::default()),
                unknown: Vec::new(),
            },
            unknown: Vec::new(),
        };
        Ok(Vault {
            key: kpz_kdbx::secret::SessionKey::new()?,
            header: OuterHeader::new_kdbx41(db.cipher, db.compression, db.kdf),
            inner_header: Some(InnerHeader {
                stream: InnerStreamKind::ChaCha20,
                stream_key: SecretBytes::default(),
                binaries: Vec::new(),
                unknown: Vec::new(),
            }),
            file,
            v3_pool: Vec::new(),
            pool_original: 0,
        })
    }

    /// Add a group under `parent`; returns its UUID.
    pub fn add_group(&mut self, parent: &Uuid, name: &str, now: Timestamp) -> Result<Uuid, EditError> {
        self.group_mut(parent)?;
        if self.group_depth(parent).unwrap_or(0) + 1 > crate::tree::MAX_GROUP_DEPTH {
            return Err(EditError::TooDeep);
        }
        let id = Uuid::random()?;
        let g = Group::new(id, &storable(name.to_owned()), now);
        self.group_mut(parent)?.groups.push(g);
        Ok(id)
    }

    pub fn rename_group(&mut self, group: &Uuid, name: &str, now: Timestamp) -> Result<(), EditError> {
        let g = self.group_mut(group)?;
        g.name = Some(storable(name.to_owned()));
        g.touch(now);
        Ok(())
    }

    /// Add an entry with the five standard fields, empty; returns its UUID.
    pub fn add_entry(&mut self, group: &Uuid, now: Timestamp) -> Result<Uuid, EditError> {
        self.group_mut(group)?;
        let entry = self.blank_entry(now)?;
        let id = entry.id();
        self.group_mut(group)?.entries.push(entry);
        Ok(id)
    }

    /// `add_entry` for a person who fills it in next: with the database's default user name.
    pub fn new_entry(&mut self, group: &Uuid, now: Timestamp) -> Result<Uuid, EditError> {
        let user = self.database_settings().default_user_name;
        let protected = self.protects("UserName");
        let key = self.key.clone();
        let id = self.add_entry(group, now)?;
        if !user.is_empty()
            && let Some(e) = self.group_mut(group)?.entries.iter_mut().find(|e| e.id() == id)
            && let Some(f) = e.fields.iter_mut().find(|f| f.key == "UserName")
        {
            let value = if protected {
                FieldValue::Protected(SecretString::new(user))
            } else {
                FieldValue::Plain(Text::from(user.as_str()))
            };
            f.set(value, &key);
        }
        Ok(id)
    }

    /// An entry with a new UUID and the five standard fields, empty; in no group yet.
    pub(crate) fn blank_entry(&self, now: Timestamp) -> Result<Entry, EditError> {
        let id = Uuid::random()?;
        let key = self.key.clone();
        let fields = STANDARD_FIELDS
            .iter()
            .map(|name| {
                let value = if self.protects(name) {
                    FieldValue::Protected(SecretString::default())
                } else {
                    FieldValue::Plain(Text::default())
                };
                Field::new(name, value, &key)
            })
            .collect();
        Ok(Entry {
            uuid: Some(id),
            icon_id: Some(0),
            foreground_color: Some(String::new()),
            background_color: Some(String::new()),
            override_url: Some(String::new()),
            tags: Some(String::new()),
            times: Some(Times::created(now)),
            fields,
            auto_type: Some(AutoType {
                enabled: Some(true),
                data_transfer_obfuscation: Some(0),
                ..AutoType::default()
            }),
            ..Entry::default()
        })
    }

    /// Apply `changes` to one entry as one edit. The version before goes to history,
    /// unless the entry was last changed in this same second (`now`): then the edit
    /// joins that change.
    pub fn edit_entry(
        &mut self,
        entry: &Uuid,
        mut changes: Vec<EntryChange>,
        now: Timestamp,
    ) -> Result<(), EditError> {
        // Names as they will be stored: they are looked up below.
        for c in &mut changes {
            match c {
                EntryChange::SetField { name, .. } | EntryChange::SetAttachment { name, .. } => {
                    *name = storable(std::mem::take(name));
                }
                EntryChange::SetTags(Some(tags)) => *tags = storable(std::mem::take(tags)),
                _ => {}
            }
        }
        // Check everything first: a refused edit changes nothing.
        if changes.is_empty() {
            self.entry_mut(entry)?;
            return Ok(());
        }
        let adds_attachment = changes
            .iter()
            .any(|c| matches!(c, EntryChange::SetAttachment { .. }));
        if adds_attachment && !self.pool_convertible() {
            return Err(EditError::CannotConvertPool);
        }
        for c in &changes {
            match c {
                EntryChange::SetIcon { icon_id, custom_icon } => {
                    self.check_icon(*icon_id, custom_icon.as_ref())?
                }
                EntryChange::SetColors {
                    foreground,
                    background,
                } if [foreground, background]
                    .into_iter()
                    .flatten()
                    .any(|c| !valid_color(c)) =>
                {
                    return Err(EditError::InvalidValue);
                }
                _ => {}
            }
        }
        {
            let e: &Entry = self.entry_mut(entry)?;
            let mut fields: Vec<&str> = e.fields.iter().map(|f| f.key.as_str()).collect();
            let mut atts: Vec<&str> = e.attachments.iter().map(|a| a.name.as_str()).collect();
            for c in &changes {
                let name = match c {
                    EntryChange::SetField { name, .. } | EntryChange::RemoveField(name) => {
                        Some((name, &fields))
                    }
                    EntryChange::SetAttachment { name, .. } | EntryChange::RemoveAttachment(name) => {
                        Some((name, &atts))
                    }
                    _ => None,
                };
                if let Some((name, list)) = name
                    && list.iter().filter(|n| **n == name.as_str()).count() > 1
                {
                    return Err(EditError::AmbiguousName);
                }
                match c {
                    EntryChange::SetField { name, .. } => fields.push(name.as_str()),
                    EntryChange::RemoveField(name) => {
                        if STANDARD_FIELDS.contains(&name.as_str()) {
                            return Err(EditError::StandardField);
                        }
                        if !fields.contains(&name.as_str()) {
                            return Err(EditError::NoSuchField);
                        }
                        fields.retain(|f| *f != name.as_str());
                    }
                    EntryChange::SetAttachment { name, .. } => atts.push(name.as_str()),
                    EntryChange::RemoveAttachment(name) => {
                        if !atts.contains(&name.as_str()) {
                            return Err(EditError::NoSuchField);
                        }
                        atts.retain(|a| *a != name.as_str());
                    }
                    EntryChange::SetTags(_)
                    | EntryChange::SetExpiry(_)
                    | EntryChange::SetIcon { .. }
                    | EntryChange::SetColors { .. }
                    | EntryChange::SetQualityCheck(_) => {}
                }
            }
        }
        // Attachment data into the pool (deduplicated) before the entry is borrowed.
        let mut resolved = Vec::with_capacity(changes.len());
        for c in changes {
            resolved.push(match c {
                EntryChange::SetAttachment {
                    name,
                    data,
                    protected,
                } => Resolved::Attachment(name, self.pool_add(data, protected)),
                other => Resolved::Other(other),
            });
        }
        let key = self.key.clone();
        let e = self.entry_mut(entry)?;
        // Versions of an entry are told apart by their modification time (KDBX stores
        // seconds; merges in every app match history by it). An edit within the same
        // second as the last change updates that version in place, so no two versions
        // ever share a time.
        let last = e
            .times
            .as_ref()
            .and_then(|t| t.last_modification_time.as_ref())
            .and_then(Time::value);
        if last != Some(now) {
            e.push_history();
        }
        for c in resolved {
            match c {
                Resolved::Attachment(name, index) => {
                    match e.attachments.iter_mut().find(|a| a.name == name) {
                        Some(a) => {
                            a.value_attrs.retain(|(k, _)| k != "Ref");
                            a.value_attrs.push(("Ref".to_owned(), index.to_string()));
                            a.value = Value::None;
                            a.pool_index = Some(index);
                        }
                        None => e.attachments.push(Attachment::new(&name, index)),
                    }
                }
                Resolved::Other(EntryChange::SetField { name, value }) => {
                    match e.fields.iter_mut().find(|f| f.key == name) {
                        Some(f) => f.set(value, &key),
                        None => e.fields.push(Field::new(&name, value, &key)),
                    }
                }
                Resolved::Other(EntryChange::RemoveField(name)) => {
                    e.fields.retain(|f| f.key != name);
                }
                Resolved::Other(EntryChange::RemoveAttachment(name)) => {
                    e.attachments.retain(|a| a.name != name);
                }
                Resolved::Other(EntryChange::SetTags(tags)) => e.tags = tags,
                Resolved::Other(EntryChange::SetExpiry(expiry)) => set_expiry(&mut e.times, expiry),
                Resolved::Other(EntryChange::SetIcon { icon_id, custom_icon }) => {
                    if icon_id.is_some() {
                        e.icon_id = icon_id;
                    }
                    e.custom_icon_uuid = custom_icon;
                }
                Resolved::Other(EntryChange::SetColors {
                    foreground,
                    background,
                }) => {
                    set_color(&mut e.foreground_color, foreground);
                    set_color(&mut e.background_color, background);
                }
                Resolved::Other(EntryChange::SetQualityCheck(on)) => {
                    e.quality_check = Some(on);
                    // The older form would still say "leave out".
                    if on && let Some(d) = &mut e.custom_data {
                        d.items.retain(|i| i.key != crate::health::KNOWN_BAD);
                    }
                }
                // Already resolved above.
                Resolved::Other(EntryChange::SetAttachment { .. }) => {}
            }
        }
        e.touch(now);
        // Prune with the history taken out of the tree (pruning reads the vault's pool).
        let mut holder = Entry {
            history: e.history.take(),
            ..Entry::default()
        };
        self.prune_history(&mut holder);
        self.entry_mut(entry)?.history = holder.history;
        Ok(())
    }

    pub fn move_entry(&mut self, entry: &Uuid, to: &Uuid, now: Timestamp) -> Result<(), EditError> {
        let from = self.entry_parent(entry)?;
        self.group_mut(to)?;
        if from == *to {
            return Ok(());
        }
        let mut e = self.take_entry(entry)?;
        let t = e.times.get_or_insert_with(Times::default);
        t.location_changed = Some(crate::tree::next(t.location_changed.as_ref(), now));
        e.previous_parent_group = Some(from);
        self.group_mut(to)?.entries.push(e);
        Ok(())
    }

    pub fn move_group(&mut self, group: &Uuid, to: &Uuid, now: Timestamp) -> Result<(), EditError> {
        let from = self.group_parent(group)?;
        self.group_mut(to)?;
        if self.is_within(to, group) {
            return Err(EditError::IntoOwnSubgroup);
        }
        if from == *to {
            return Ok(());
        }
        let levels = self.group(group).map_or(1, crate::tree::height);
        if self.group_depth(to).unwrap_or(0) + levels > crate::tree::MAX_GROUP_DEPTH {
            return Err(EditError::TooDeep);
        }
        let mut g = self.take_group(group)?;
        let t = g.times.get_or_insert_with(Times::default);
        t.location_changed = Some(crate::tree::next(t.location_changed.as_ref(), now));
        g.previous_parent_group = Some(from);
        self.group_mut(to)?.groups.push(g);
        Ok(())
    }

    /// Delete an entry: into the recycle bin when enabled and the entry is not already in
    /// it, else for good.
    pub fn delete_entry(&mut self, entry: &Uuid, now: Timestamp) -> Result<Deletion, EditError> {
        let parent = self.entry_parent(entry)?;
        let in_bin = self.bin_group().is_some_and(|b| self.is_within(&parent, &b));
        if self.recycle_bin_enabled() && !in_bin {
            let bin = self.ensure_recycle_bin(now)?;
            self.move_entry(entry, &bin, now)?;
            return Ok(Deletion::MovedToRecycleBin);
        }
        let e = self.take_entry(entry)?;
        let last = crate::merge::touched(e.times.as_ref());
        self.record_deleted(e.uuid.into_iter().collect(), last.max(Some(now)).unwrap_or(now));
        Ok(Deletion::Removed)
    }

    /// Delete a group with its contents, by the same rule as [`Vault::delete_entry`]. The
    /// recycle bin itself, a group holding it, or a group already in it is removed for good;
    /// removing the bin clears `Meta/RecycleBinUUID`.
    pub fn delete_group(&mut self, group: &Uuid, now: Timestamp) -> Result<Deletion, EditError> {
        let parent = self.group_parent(group)?;
        let bin = self.bin_group();
        let holds_bin = bin.is_some_and(|b| self.is_within(&b, group));
        let in_bin = bin.is_some_and(|b| self.is_within(&parent, &b));
        if self.recycle_bin_enabled() && !holds_bin && !in_bin {
            let bin = self.ensure_recycle_bin(now)?;
            self.move_group(group, &bin, now)?;
            return Ok(Deletion::MovedToRecycleBin);
        }
        let g = self.take_group(group)?;
        let mut ids = Vec::new();
        collect_ids(&g, &mut ids);
        self.record_deleted(ids, last_change(&g).max(now));
        if holds_bin {
            let m = self.meta_mut();
            m.recycle_bin_uuid = Some(Uuid::NIL);
            m.recycle_bin_changed = Some(Time::kdbx4(now));
        }
        Ok(Deletion::Removed)
    }

    /// Remove everything in the recycle bin for good.
    pub fn empty_recycle_bin(&mut self, now: Timestamp) -> Result<(), EditError> {
        let Some(bin) = self.bin_group() else {
            return Ok(());
        };
        let g = self.group_mut(&bin)?;
        let entries = std::mem::take(&mut g.entries);
        let groups = std::mem::take(&mut g.groups);
        let mut ids = Vec::new();
        ids.extend(entries.iter().filter_map(|e| e.uuid));
        for c in &groups {
            collect_ids(c, &mut ids);
        }
        let last = entries
            .iter()
            .filter_map(|e| crate::merge::touched(e.times.as_ref()))
            .chain(groups.iter().map(last_change))
            .fold(now, Timestamp::max);
        self.record_deleted(ids, last);
        Ok(())
    }

    /// Change the KDF (a new seed comes with the new parameters). The `KdfParameters`
    /// dictionary as read is kept while the KDF stays of the same kind (its unknown items
    /// are written back) and dropped when the kind changes.
    pub fn set_kdf(&mut self, kdf: Kdf, now: Timestamp) {
        if kdf_kind(&self.header.kdf) != kdf_kind(&kdf) {
            self.header.kdf_parameters = None;
        }
        self.header.kdf = kdf;
        self.settings_changed(now);
    }

    pub fn set_cipher(&mut self, cipher: Cipher, now: Timestamp) {
        self.header.cipher = cipher;
        self.settings_changed(now);
    }

    pub fn set_compression(&mut self, compression: Compression, now: Timestamp) {
        self.header.compression = compression;
        self.settings_changed(now);
    }

    /// Record that the credentials changed (`Meta/MasterKeyChanged`). The new key itself is
    /// passed to the next save.
    pub fn credentials_changed(&mut self, now: Timestamp) {
        self.meta_mut().master_key_changed = Some(Time::kdbx4(now));
    }

    // ------------------------------------------------------------ helpers

    pub(crate) fn meta_mut(&mut self) -> &mut Meta {
        self.file.meta.get_or_insert_with(Meta::default)
    }

    fn settings_changed(&mut self, now: Timestamp) {
        self.meta_mut().settings_changed = Some(Time::kdbx4(now));
    }

    /// Whether a value set for `field` on `entry` should be protected: the entry's
    /// current field is, the database protects that standard field, or the name looks
    /// like a secret ([`crate::model::is_sensitive_name`]). Frontends use this to choose
    /// between [`FieldValue::Plain`] and [`FieldValue::Protected`] unless the user picked.
    pub fn should_protect(&self, entry: &Uuid, field: &str) -> bool {
        self.entry(entry)
            .and_then(|e| e.field(field))
            .is_some_and(crate::model::Field::is_protected)
            || self.protects(field)
            || crate::model::is_sensitive_name(field)
    }

    /// Whether new values of this standard field are protected (Meta/MemoryProtection,
    /// KeePass defaults when absent: only the password).
    pub(crate) fn protects(&self, field: &str) -> bool {
        let mp = self.meta().memory_protection.as_ref();
        let flag =
            |get: fn(&MemoryProtection) -> Option<bool>, default: bool| mp.and_then(get).unwrap_or(default);
        match field {
            "Title" => flag(|m| m.protect_title, false),
            "UserName" => flag(|m| m.protect_user_name, false),
            "Password" => flag(|m| m.protect_password, true),
            "URL" => flag(|m| m.protect_url, false),
            "Notes" => flag(|m| m.protect_notes, false),
            _ => false,
        }
    }

    /// `Meta/RecycleBinEnabled`, on when absent (KeePass's default).
    fn recycle_bin_enabled(&self) -> bool {
        self.meta().recycle_bin_enabled.unwrap_or(true)
    }

    /// The recycle bin's UUID when `Meta` names one and such a group exists (whether or not
    /// the bin is enabled).
    pub(crate) fn bin_group(&self) -> Option<Uuid> {
        let id = self.meta().recycle_bin_uuid.and_then(Uuid::non_nil)?;
        // A bin that names the root group would make every delete permanent and
        // "empty the bin" wipe the database: treat it as no bin.
        (id != self.root_id() && self.uuid_uses(&id).0 > 0).then_some(id)
    }

    /// The UUID for a new recycle bin. It follows from the root group's UUID, so two devices
    /// that each delete something first in their copy of one database make the same bin. This
    /// is an identifier, not a secret. After the bin was deleted for good its record would
    /// speak against a new one of the same UUID on other devices, so that one, like any UUID
    /// in use, gives way to a random one; a merge puts two different bins together.
    pub(crate) fn new_bin_id(&self) -> Result<Uuid, EditError> {
        let root = self.root_id();
        let mut id = [0u8; 16];
        let hash = Sha256::new()
            .chain_update(b"KeePassZero recycle bin\0")
            .chain_update(root.0)
            .finalize();
        for (to, from) in id.iter_mut().zip(hash) {
            *to = from;
        }
        let id = Uuid(id);
        let free = !root.is_nil()
            && !id.is_nil()
            && self.uuid_uses(&id) == (0, 0)
            && !self.deleted_objects().iter().any(|d| d.uuid == Some(id));
        if free { Ok(id) } else { Uuid::random() }
    }

    /// The recycle bin, created under the root group on first use.
    fn ensure_recycle_bin(&mut self, now: Timestamp) -> Result<Uuid, EditError> {
        if let Some(id) = self.bin_group() {
            return Ok(id);
        }
        let root = self.root_id();
        let id = self.new_bin_id()?;
        let mut g = Group::new(id, RECYCLE_BIN_NAME, now);
        g.icon_id = Some(ICON_RECYCLE_BIN);
        g.is_expanded = Some(false);
        g.enable_auto_type = Some(Some(false));
        g.enable_searching = Some(Some(false));
        self.group_mut(&root)?.groups.push(g);
        let m = self.meta_mut();
        m.recycle_bin_uuid = Some(id);
        m.recycle_bin_changed = Some(Time::kdbx4(now));
        Ok(id)
    }

    fn record_deleted(&mut self, ids: Vec<Uuid>, now: Timestamp) {
        let d = self
            .file
            .root
            .deleted_objects
            .get_or_insert_with(DeletedObjects::default);
        d.objects.extend(ids.into_iter().map(|id| DeletedObject {
            uuid: Some(id),
            deletion_time: Some(Time::kdbx4(now)),
            ..DeletedObject::default()
        }));
    }
}

/// Set or clear an expiry time.
pub(crate) fn set_expiry(times: &mut Option<Times>, expiry: Option<Timestamp>) {
    let t = times.get_or_insert_with(Times::default);
    match expiry {
        Some(ts) => {
            t.expires = Some(true);
            t.expiry_time = Some(Time::kdbx4(ts));
        }
        None => t.expires = Some(false),
    }
}

/// `#RRGGBB`, as KeePass writes colors.
pub(crate) fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
}

/// A cleared color stays an empty element when the file had one, else stays absent.
fn set_color(slot: &mut Option<String>, value: Option<String>) {
    *slot = match value {
        Some(c) => Some(c),
        None => slot.as_ref().map(|_| String::new()),
    };
}

enum Resolved {
    Attachment(String, usize),
    Other(EntryChange),
}

/// UUIDs of a group and of every group and current entry inside it, entries first.
/// The latest change of the group or anything in it. Its deletion must not look older, also
/// when another device's clock is ahead.
pub(crate) fn last_change(g: &Group) -> Timestamp {
    let own = crate::merge::touched(g.times.as_ref()).unwrap_or(Timestamp(0));
    let entries = g
        .entries
        .iter()
        .filter_map(|e| crate::merge::touched(e.times.as_ref()));
    entries
        .chain(g.groups.iter().map(last_change))
        .fold(own, Timestamp::max)
}

fn collect_ids(g: &Group, out: &mut Vec<Uuid>) {
    out.extend(g.entries.iter().filter_map(|e| e.uuid));
    for c in &g.groups {
        collect_ids(c, out);
    }
    out.extend(g.uuid);
}

/// Same `$UUID` in KdfParameters: AES-KDF, Argon2d or Argon2id.
fn kdf_kind(kdf: &Kdf) -> Option<Argon2Kind> {
    match kdf {
        Kdf::Aes { .. } => None,
        Kdf::Argon2 { kind, .. } => Some(*kind),
    }
}

impl Group {
    /// A new group as KeePass creates one: folder icon, empty notes, auto-type and search
    /// inherited.
    fn new(id: Uuid, name: &str, now: Timestamp) -> Group {
        Group {
            uuid: Some(id),
            name: Some(name.to_owned()),
            notes: Some(String::new()),
            icon_id: Some(ICON_FOLDER),
            times: Some(Times::created(now)),
            is_expanded: Some(true),
            default_auto_type_sequence: Some(String::new()),
            enable_auto_type: Some(None),
            enable_searching: Some(None),
            last_top_visible_entry: Some(Uuid::NIL),
            ..Group::default()
        }
    }
}
