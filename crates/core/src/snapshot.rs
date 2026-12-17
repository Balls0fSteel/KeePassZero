//! Snapshots for the CLI and later the FFI (D7): plain records without secret values.
//!
//! A sensitive field (protected, or named like a secret) appears with its name and whether
//! it has a value, never its value or length; [`crate::Vault::reveal`] fetches it on demand. Unprotected values (titles, user
//! names, URLs) are included, since the UI shows them, but `Debug` redacts them all.
//!
//! A URL can carry a password in its user info (`https://alice:pw@host/`). Snapshots drop
//! that part from the `URL` field, the override URL and the extra URL fields (`KP2A_URL*`),
//! keeping the user name (`https://alice@host/`); `reveal` still gives the stored value.

use std::borrow::Cow;

use crate::model::{Entry, Group, split_tags};
use crate::time::Timestamp;
use crate::uuid::Uuid;
use crate::vault::{EntryItem, GroupItem, Vault};

pub const TITLE: &str = "Title";
pub const USER_NAME: &str = "UserName";
pub const PASSWORD: &str = "Password";
pub const URL: &str = "URL";
pub const NOTES: &str = "Notes";
/// The field that marks a passkey (KeePassXC's convention, D14).
pub const PASSKEY_PRIVATE_KEY: &str = "KPEX_PASSKEY_PRIVATE_KEY_PEM";

/// Whether `entry` holds a passkey (a non-empty [`PASSKEY_PRIVATE_KEY`] field). Looks at
/// the name and emptiness only.
pub fn has_passkey(entry: &Entry) -> bool {
    entry
        .fields
        .iter()
        .any(|f| f.name() == PASSKEY_PRIVATE_KEY && !f.is_empty())
}

#[derive(Clone, PartialEq, Eq)]
pub struct FieldInfo {
    pub name: String,
    /// The file's `Protected` flag, as read.
    pub protected: bool,
    /// Protected, or named like a secret (`Password`, OTP seeds, passkey keys; see
    /// [`crate::model::is_sensitive_name`]). Its value is fetched with `reveal`.
    pub sensitive: bool,
    pub has_value: bool,
    /// The value of a field that is not sensitive; `None` for a sensitive one.
    pub value: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct AttachmentInfo {
    pub name: String,
    /// Bytes, when the reference resolves.
    pub size: Option<usize>,
    pub damaged: bool,
}

#[derive(Clone)]
pub struct EntrySnapshot {
    pub uuid: Uuid,
    pub group: Uuid,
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
    pub custom_icon: Option<Uuid>,
    pub foreground_color: Option<String>,
    pub background_color: Option<String>,
    pub override_url: Option<String>,
    pub created: Option<Timestamp>,
    pub modified: Option<Timestamp>,
    pub accessed: Option<Timestamp>,
    /// Set only when the entry expires.
    pub expires_at: Option<Timestamp>,
    pub usage_count: Option<u64>,
    pub history_count: usize,
    pub in_recycle_bin: bool,
    /// One-time-code settings are present ([`crate::otp::has_otp`]).
    pub has_otp: bool,
    /// A passkey is present ([`has_passkey`]).
    pub has_passkey: bool,
}

#[derive(Clone)]
pub struct GroupSnapshot {
    pub uuid: Uuid,
    pub parent: Option<Uuid>,
    pub name: String,
    pub notes: Option<String>,
    /// Names from the root group down to this group, inclusive.
    pub path: Vec<String>,
    pub depth: usize,
    pub icon_id: Option<u32>,
    pub custom_icon: Option<Uuid>,
    pub tags: Vec<String>,
    /// Direct children only.
    pub entry_count: usize,
    pub group_count: usize,
    /// Entries in this group and all its subgroups.
    pub total_entry_count: usize,
    pub is_recycle_bin: bool,
    pub in_recycle_bin: bool,
    pub expires_at: Option<Timestamp>,
}

fn plain(e: &Entry, name: &str) -> Option<String> {
    e.plain(name).map(str::to_owned)
}

/// Fields whose values are URLs: `URL` and the extra URLs (`KP2A_URL`, `KP2A_URL_1`, ...).
fn is_url_field(name: &str) -> bool {
    name == URL || name.starts_with("KP2A_URL")
}

/// A field's value as a snapshot shows it: URLs without a password.
fn shown(name: &str, value: &str) -> String {
    if is_url_field(name) {
        without_password(value).into_owned()
    } else {
        value.to_owned()
    }
}

/// `url` with the password part of its user info removed: `https://alice:pw@host/` gives
/// `https://alice@host/`, and so does `alice:pw@host` without a scheme. The user info is
/// what comes before the last `@` of the authority (after `://`, or from the start when
/// there is none), which ends at the first `/`, `?` or `#`. Opaque URIs that put a `:`
/// before an `@` for other reasons (`mailto:alice@host`) are left alone.
pub fn without_password(url: &str) -> Cow<'_, str> {
    const OPAQUE: [&str; 8] = ["mailto", "tel", "sms", "sip", "sips", "xmpp", "news", "urn"];
    // `://` counts only after a scheme (`https`, `ftp`, `web+x`), not later in the text
    // (`alice:pw@host/?next=https://...`).
    let is_scheme = |s: &str| {
        s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    };
    let start = match url.find("://").filter(|&i| url.get(..i).is_some_and(is_scheme)) {
        Some(i) => i.saturating_add(3),
        None => {
            let scheme = url.split(':').next().unwrap_or_default();
            if OPAQUE.iter().any(|o| scheme.eq_ignore_ascii_case(o)) {
                return Cow::Borrowed(url);
            }
            0
        }
    };
    let Some(after) = url.get(start..) else {
        return Cow::Borrowed(url);
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
    let Some(at) = authority.rfind('@') else {
        return Cow::Borrowed(url);
    };
    let Some(colon) = authority.get(..at).and_then(|info| info.find(':')) else {
        return Cow::Borrowed(url);
    };
    let (Some(head), Some(tail)) = (
        url.get(..start.saturating_add(colon)),
        url.get(start.saturating_add(at)..),
    ) else {
        return Cow::Borrowed(url);
    };
    Cow::Owned(format!("{head}{tail}"))
}

fn owned(v: Vec<&str>) -> Vec<String> {
    v.into_iter().map(str::to_owned).collect()
}

impl EntrySnapshot {
    pub(crate) fn new(vault: &Vault, item: &EntryItem<'_>) -> Self {
        let e = item.entry;
        let times = e.times.as_ref();
        let ts = |f: fn(&crate::model::Times) -> Option<&crate::time::Time>| {
            times.and_then(f).and_then(|t| t.value())
        };
        EntrySnapshot {
            uuid: e.id(),
            group: item.group.id(),
            group_path: owned(item.path.clone()),
            title: plain(e, TITLE),
            user_name: plain(e, USER_NAME),
            url: e.plain(URL).map(|u| shown(URL, u)),
            notes: plain(e, NOTES),
            fields: e
                .fields
                .iter()
                .map(|f| FieldInfo {
                    name: f.name().to_owned(),
                    protected: f.is_protected(),
                    sensitive: f.is_sensitive(),
                    has_value: !f.is_empty(),
                    value: f.plain().map(|v| shown(f.name(), v)),
                })
                .collect(),
            attachments: e
                .attachments
                .iter()
                .map(|a| AttachmentInfo {
                    name: a.name.clone(),
                    size: vault.binary_data(a).map(|d| d.len()),
                    damaged: a.is_damaged(),
                })
                .collect(),
            tags: owned(e.tags()),
            icon_id: e.icon_id,
            custom_icon: e.custom_icon_uuid.and_then(Uuid::non_nil),
            foreground_color: e.foreground_color.clone(),
            background_color: e.background_color.clone(),
            override_url: e
                .override_url
                .as_deref()
                .map(|u| without_password(u).into_owned()),
            created: ts(|t| t.creation_time.as_ref()),
            modified: ts(|t| t.last_modification_time.as_ref()),
            accessed: ts(|t| t.last_access_time.as_ref()),
            expires_at: e.expiry().and_then(|t| t.value()),
            usage_count: times.and_then(|t| t.usage_count),
            history_count: e.history().len(),
            in_recycle_bin: item.in_recycle_bin,
            has_otp: crate::otp::has_otp(e),
            has_passkey: has_passkey(e),
        }
    }

    pub fn field(&self, name: &str) -> Option<&FieldInfo> {
        self.fields.iter().find(|f| f.name == name)
    }
}

/// Entries in `g` and all its subgroups (not history).
fn total_entries(g: &Group) -> usize {
    g.groups
        .iter()
        .fold(g.entries.len(), |n, c| n.saturating_add(total_entries(c)))
}

impl GroupSnapshot {
    pub(crate) fn new(item: &GroupItem<'_>, recycle_bin: Option<Uuid>) -> Self {
        let g: &Group = item.group;
        let expires_at = g
            .times
            .as_ref()
            .filter(|t| t.expires == Some(true))
            .and_then(|t| t.expiry_time.as_ref())
            .and_then(|t| t.value());
        GroupSnapshot {
            uuid: g.id(),
            parent: item.parent.map(Group::id),
            name: g.name().to_owned(),
            notes: g.notes.clone(),
            path: owned(item.path.clone()),
            depth: item.depth,
            icon_id: g.icon_id,
            custom_icon: g.custom_icon_uuid.and_then(Uuid::non_nil),
            tags: owned(g.tags()),
            entry_count: g.entries.len(),
            group_count: g.groups.len(),
            total_entry_count: total_entries(g),
            is_recycle_bin: recycle_bin.is_some() && g.uuid == recycle_bin,
            in_recycle_bin: item.in_recycle_bin,
            expires_at,
        }
    }
}

impl std::fmt::Debug for FieldInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FieldInfo")
            .field("protected", &self.protected)
            .field("sensitive", &self.sensitive)
            .field("has_value", &self.has_value)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for AttachmentInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachmentInfo")
            .field("size", &self.size)
            .field("damaged", &self.damaged)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for EntrySnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntrySnapshot")
            .field("uuid", &self.uuid)
            .field("fields", &self.fields)
            .field("attachments", &self.attachments)
            .field("history_count", &self.history_count)
            .field("has_otp", &self.has_otp)
            .field("has_passkey", &self.has_passkey)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for GroupSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupSnapshot")
            .field("uuid", &self.uuid)
            .field("depth", &self.depth)
            .field("entry_count", &self.entry_count)
            .field("group_count", &self.group_count)
            .field("total_entry_count", &self.total_entry_count)
            .finish_non_exhaustive()
    }
}

/// Split a tags string as KeePass apps write it (`,` or `;` separated).
pub fn tags(raw: &str) -> Vec<String> {
    owned(split_tags(raw))
}
