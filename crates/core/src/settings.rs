//! Group appearance and notes, database settings and custom icons (M5).
//!
//! No clock (D6): every change takes `now`. Each change sets the time KeePass apps merge
//! it by: a group's `LastModificationTime`, the `*Changed` time of a database setting,
//! an icon's `LastModificationTime`.

use crate::edit::{MAX_ICON_ID, set_expiry};
use crate::model::{CustomIcon, CustomIcons, DeletedObject, DeletedObjects, Group};
use crate::time::{Time, Timestamp};
use crate::tree::{DEFAULT_HISTORY_MAX_ITEMS, DEFAULT_HISTORY_MAX_SIZE, EditError, storable};
use crate::uuid::Uuid;
use crate::vault::Vault;

/// The largest custom icon accepted, in bytes. Icons are small pictures; frontends scale
/// a larger image down before adding it.
pub const MAX_CUSTOM_ICON_BYTES: usize = 256 * 1024;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// One change to a group. A list of them is applied as one edit. `Debug` shows only the
/// kind of change.
pub enum GroupChange {
    SetName(String),
    SetNotes(String),
    /// As [`crate::EntryChange::SetIcon`].
    SetIcon {
        icon_id: Option<u32>,
        custom_icon: Option<Uuid>,
    },
    /// Raw tags string; `None` removes the element.
    SetTags(Option<String>),
    /// `None` clears expiry.
    SetExpiry(Option<Timestamp>),
}

impl std::fmt::Debug for GroupChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GroupChange::SetName(_) => "SetName(<redacted>)",
            GroupChange::SetNotes(_) => "SetNotes(<redacted>)",
            GroupChange::SetIcon { .. } => "SetIcon(..)",
            GroupChange::SetTags(_) => "SetTags(<redacted>)",
            GroupChange::SetExpiry(_) => "SetExpiry(..)",
        })
    }
}

/// The database settings an editor shows. Missing elements read as KeePass's defaults.
/// `Debug` shows the numbers and flags only.
#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseSettings {
    pub name: String,
    pub description: String,
    pub default_user_name: String,
    pub recycle_bin_enabled: bool,
    /// `-1`: no limit.
    pub history_max_items: i32,
    /// Bytes; `-1`: no limit.
    pub history_max_size: i64,
    /// `#RRGGBB`, or empty for none.
    pub color: String,
}

impl std::fmt::Debug for DatabaseSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseSettings")
            .field("recycle_bin_enabled", &self.recycle_bin_enabled)
            .field("history_max_items", &self.history_max_items)
            .field("history_max_size", &self.history_max_size)
            .finish_non_exhaustive()
    }
}

/// A custom icon's metadata; the image comes from [`Vault::custom_icon_data`].
#[derive(Clone, PartialEq, Eq)]
pub struct CustomIconInfo {
    pub uuid: Uuid,
    pub name: Option<String>,
    /// Bytes of image data; 0 when the data did not decode.
    pub size: usize,
    pub modified: Option<Timestamp>,
}

impl std::fmt::Debug for CustomIconInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomIconInfo")
            .field("uuid", &self.uuid)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Vault {
    /// Refuse a standard icon number above [`MAX_ICON_ID`] and a custom icon that does not
    /// exist.
    pub(crate) fn check_icon(&self, icon_id: Option<u32>, custom: Option<&Uuid>) -> Result<(), EditError> {
        if icon_id.is_some_and(|i| i > MAX_ICON_ID) {
            return Err(EditError::InvalidValue);
        }
        if let Some(id) = custom
            && self.custom_icon(id).is_none()
        {
            return Err(EditError::NoSuchIcon);
        }
        Ok(())
    }

    fn custom_icon(&self, id: &Uuid) -> Option<&CustomIcon> {
        self.meta().custom_icons.as_ref()?.get(id)
    }

    /// Apply `changes` to one group as one edit; its modification time becomes `now`.
    /// Everything is checked first: a refused edit changes nothing.
    pub fn edit_group(
        &mut self,
        group: &Uuid,
        changes: Vec<GroupChange>,
        now: Timestamp,
    ) -> Result<(), EditError> {
        self.group_mut(group)?;
        for c in &changes {
            if let GroupChange::SetIcon { icon_id, custom_icon } = c {
                self.check_icon(*icon_id, custom_icon.as_ref())?;
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        let g = self.group_mut(group)?;
        for c in changes {
            match c {
                GroupChange::SetName(name) => g.name = Some(storable(name)),
                GroupChange::SetNotes(notes) => g.notes = Some(storable(notes)),
                GroupChange::SetIcon { icon_id, custom_icon } => {
                    if icon_id.is_some() {
                        g.icon_id = icon_id;
                    }
                    g.custom_icon_uuid = custom_icon;
                }
                GroupChange::SetTags(tags) => g.tags = tags.map(storable),
                GroupChange::SetExpiry(expiry) => set_expiry(&mut g.times, expiry),
            }
        }
        g.touch(now);
        Ok(())
    }

    // ------------------------------------------------------------ database settings

    pub fn database_settings(&self) -> DatabaseSettings {
        let m = self.meta();
        DatabaseSettings {
            name: m.database_name.clone().unwrap_or_default(),
            description: m.database_description.clone().unwrap_or_default(),
            default_user_name: m.default_user_name.clone().unwrap_or_default(),
            recycle_bin_enabled: m.recycle_bin_enabled.unwrap_or(true),
            history_max_items: m.history_max_items.unwrap_or(DEFAULT_HISTORY_MAX_ITEMS),
            history_max_size: m.history_max_size.unwrap_or(DEFAULT_HISTORY_MAX_SIZE),
            color: m.color.clone().unwrap_or_default(),
        }
    }

    /// Write the settings that differ from the current ones, each with its `*Changed` time
    /// (`DatabaseNameChanged`, `DatabaseDescriptionChanged`, `DefaultUserNameChanged`,
    /// `RecycleBinChanged`) and `SettingsChanged` for any change. History limits below `-1`
    /// and a color that is neither empty nor `#RRGGBB` are refused. Lower history limits
    /// apply from each entry's next edit; existing history is not trimmed here.
    pub fn set_database_settings(&mut self, s: &DatabaseSettings, now: Timestamp) -> Result<(), EditError> {
        if s.history_max_items < -1
            || s.history_max_size < -1
            || !(s.color.is_empty() || crate::edit::valid_color(&s.color))
        {
            return Err(EditError::InvalidValue);
        }
        let s = &DatabaseSettings {
            name: storable(s.name.clone()),
            description: storable(s.description.clone()),
            default_user_name: storable(s.default_user_name.clone()),
            ..s.clone()
        };
        let old = self.database_settings();
        if old == *s {
            return Ok(());
        }
        let t = || Some(Time::kdbx4(now));
        let m = self.meta_mut();
        if old.name != s.name {
            m.database_name = Some(s.name.clone());
            m.database_name_changed = t();
        }
        if old.description != s.description {
            m.database_description = Some(s.description.clone());
            m.database_description_changed = t();
        }
        if old.default_user_name != s.default_user_name {
            m.default_user_name = Some(s.default_user_name.clone());
            m.default_user_name_changed = t();
        }
        if old.recycle_bin_enabled != s.recycle_bin_enabled {
            m.recycle_bin_enabled = Some(s.recycle_bin_enabled);
            m.recycle_bin_changed = t();
        }
        if old.history_max_items != s.history_max_items {
            m.history_max_items = Some(s.history_max_items);
        }
        if old.history_max_size != s.history_max_size {
            m.history_max_size = Some(s.history_max_size);
        }
        if old.color != s.color {
            m.color = Some(s.color.clone());
        }
        m.settings_changed = t();
        Ok(())
    }

    // ------------------------------------------------------------ custom icons

    /// Every custom icon in `Meta/CustomIcons` order (icons without a UUID left out).
    pub fn custom_icons(&self) -> Vec<CustomIconInfo> {
        self.meta()
            .custom_icons
            .as_ref()
            .map(|c| {
                c.icons
                    .iter()
                    .filter_map(|i| {
                        Some(CustomIconInfo {
                            uuid: i.uuid?,
                            name: i.name.clone(),
                            size: i.data.as_ref().map_or(0, Vec::len),
                            modified: i.last_modification_time.as_ref().and_then(Time::value),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A custom icon's image bytes (PNG in practice).
    pub fn custom_icon_data(&self, id: &Uuid) -> Option<&[u8]> {
        self.custom_icon(id)?.data.as_deref()
    }

    /// Add a PNG image as a custom icon and return its UUID. Data that is not a PNG or is
    /// larger than [`MAX_CUSTOM_ICON_BYTES`] is refused. When an icon with exactly these
    /// bytes exists, its UUID is returned and nothing changes.
    pub fn add_custom_icon(
        &mut self,
        data: Vec<u8>,
        name: Option<String>,
        now: Timestamp,
    ) -> Result<Uuid, EditError> {
        if data.len() > MAX_CUSTOM_ICON_BYTES || !data.starts_with(&PNG_SIGNATURE) {
            return Err(EditError::InvalidValue);
        }
        if let Some(existing) = self
            .meta()
            .custom_icons
            .as_ref()
            .and_then(|c| c.icons.iter().find(|i| i.data.as_ref() == Some(&data)))
            .and_then(|i| i.uuid)
        {
            return Ok(existing);
        }
        let id = Uuid::random()?;
        self.meta_mut()
            .custom_icons
            .get_or_insert_with(CustomIcons::default)
            .icons
            .push(CustomIcon {
                uuid: Some(id),
                data: Some(data),
                name: name.map(storable),
                last_modification_time: Some(Time::kdbx4(now)),
                ..CustomIcon::default()
            });
        Ok(id)
    }

    /// Remove a custom icon. Current groups and entries that show it go back to their
    /// standard icon (their times are left alone: this is a clean-up, not an edit of
    /// them); history versions are left as they were. A deletion record keeps a merge from
    /// bringing the icon back from an older copy.
    pub fn remove_custom_icon(&mut self, id: &Uuid, now: Timestamp) -> Result<(), EditError> {
        let icons = self
            .file
            .meta
            .as_mut()
            .and_then(|m| m.custom_icons.as_mut())
            .ok_or(EditError::NoSuchIcon)?;
        let before = icons.icons.len();
        icons.icons.retain(|i| i.uuid.as_ref() != Some(id));
        if icons.icons.len() == before {
            return Err(EditError::NoSuchIcon);
        }
        fn clear(g: &mut Group, id: &Uuid) {
            if g.custom_icon_uuid.as_ref() == Some(id) {
                g.custom_icon_uuid = None;
            }
            for e in &mut g.entries {
                if e.custom_icon_uuid.as_ref() == Some(id) {
                    e.custom_icon_uuid = None;
                }
            }
            for c in &mut g.groups {
                clear(c, id);
            }
        }
        clear(&mut self.file.root.group, id);
        self.file
            .root
            .deleted_objects
            .get_or_insert_with(DeletedObjects::default)
            .objects
            .push(DeletedObject {
                uuid: Some(*id),
                deletion_time: Some(Time::kdbx4(now)),
                ..DeletedObject::default()
            });
        Ok(())
    }
}
