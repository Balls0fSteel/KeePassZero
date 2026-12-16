//! The typed, owned model of a KDBX document (read side, M1).
//!
//! Every object keeps what it does not model: its attributes (`attrs`) and its unknown
//! child elements (`unknown`, in document order). Known leaves are `Option` so that an
//! element missing from the file stays missing. See [`crate::xmlutil`] for the rule that
//! decides what is "known". `to_element` rebuilds the tree: known elements in KeePass's
//! order, then the unknown ones.
//!
//! `Debug` of every type here is redacted: it shows UUIDs and counts, never titles, names,
//! user names, URLs, notes, custom data or field values.

use kpz_kdbx::secret::SecretString;
use kpz_kdbx::xml::{Element, Value};

use crate::time::Time;
use crate::uuid::Uuid;
use crate::xmlutil::{
    Attrs, Out, is_composite, leaf, node, p_bool, p_nullable_bool, p_num, p_string, p_time, p_uuid,
    plain_text, put, put_with,
};

macro_rules! redacted_debug {
    ($($t:ty),* $(,)?) => {$(
        impl std::fmt::Debug for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($t), " { <redacted> }"))
            }
        }
    )*};
}

redacted_debug!(
    Times,
    CustomData,
    CustomDataItem,
    AutoType,
    AutoTypeAssociation,
    MemoryProtection,
    CustomIcons,
    CustomIcon,
    Meta,
    DeletedObjects,
    DeletedObject,
    KeePassFile,
    Root,
    History,
);

/// Split a tags string on `,` and `;`, trimmed, empty parts dropped.
pub fn split_tags(raw: &str) -> Vec<&str> {
    raw.split([',', ';'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect()
}

// ---------------------------------------------------------------- Times

#[derive(Clone, Default)]
pub struct Times {
    pub attrs: Attrs,
    pub last_modification_time: Option<Time>,
    pub creation_time: Option<Time>,
    pub last_access_time: Option<Time>,
    pub expiry_time: Option<Time>,
    pub expires: Option<bool>,
    pub usage_count: Option<u64>,
    pub location_changed: Option<Time>,
    pub unknown: Vec<Element>,
}

impl Times {
    pub(crate) fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut t = Times {
            attrs: e.attrs,
            ..Times::default()
        };
        for c in e.children {
            let u = &mut t.unknown;
            match c.name.as_str() {
                "LastModificationTime" => put(&mut t.last_modification_time, c, u, p_time),
                "CreationTime" => put(&mut t.creation_time, c, u, p_time),
                "LastAccessTime" => put(&mut t.last_access_time, c, u, p_time),
                "ExpiryTime" => put(&mut t.expiry_time, c, u, p_time),
                "Expires" => put(&mut t.expires, c, u, p_bool),
                "UsageCount" => put(&mut t.usage_count, c, u, p_num),
                "LocationChanged" => put(&mut t.location_changed, c, u, p_time),
                _ => u.push(c),
            }
        }
        Ok(t)
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.time("LastModificationTime", &self.last_modification_time);
        o.time("CreationTime", &self.creation_time);
        o.time("LastAccessTime", &self.last_access_time);
        o.time("ExpiryTime", &self.expiry_time);
        o.bool("Expires", &self.expires);
        o.num("UsageCount", &self.usage_count);
        o.time("LocationChanged", &self.location_changed);
        o.unknown(&self.unknown);
        node("Times", &self.attrs, o.0)
    }
}

// ---------------------------------------------------------------- Custom data

/// `CustomData` of the database, a group or an entry. Values may hold plugin keys (e.g.
/// browser associations); treat them as sensitive.
#[derive(Clone, Default)]
pub struct CustomData {
    pub attrs: Attrs,
    pub items: Vec<CustomDataItem>,
    pub unknown: Vec<Element>,
}

#[derive(Clone, Default)]
pub struct CustomDataItem {
    pub attrs: Attrs,
    pub key: String,
    pub value: Option<String>,
    /// KDBX 4.1, database-level items only.
    pub last_modification_time: Option<Time>,
    pub unknown: Vec<Element>,
}

impl CustomData {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|i| i.key == key)
            .and_then(|i| i.value.as_deref())
    }

    pub(crate) fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut d = CustomData {
            attrs: e.attrs,
            ..CustomData::default()
        };
        for c in e.children {
            if c.name == "Item" {
                match CustomDataItem::from_element(c) {
                    Ok(i) => d.items.push(i),
                    Err(c) => d.unknown.push(c),
                }
            } else {
                d.unknown.push(c);
            }
        }
        Ok(d)
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.0.extend(self.items.iter().map(CustomDataItem::to_element));
        o.unknown(&self.unknown);
        node("CustomData", &self.attrs, o.0)
    }
}

impl CustomDataItem {
    fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e)
            || !e
                .children
                .iter()
                .any(|c| c.name == "Key" && plain_text(c).is_some())
        {
            return Err(e);
        }
        let mut key = None;
        let mut i = CustomDataItem {
            attrs: e.attrs,
            ..CustomDataItem::default()
        };
        for c in e.children {
            let u = &mut i.unknown;
            match c.name.as_str() {
                "Key" => put(&mut key, c, u, p_string),
                "Value" => put(&mut i.value, c, u, p_string),
                "LastModificationTime" => put(&mut i.last_modification_time, c, u, p_time),
                _ => u.push(c),
            }
        }
        i.key = key.unwrap_or_default();
        Ok(i)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.0.push(leaf("Key", self.key.clone()));
        o.text("Value", &self.value);
        o.time("LastModificationTime", &self.last_modification_time);
        o.unknown(&self.unknown);
        node("Item", &self.attrs, o.0)
    }
}

// ---------------------------------------------------------------- Entry parts

/// One string field of an entry (`<String><Key/><Value/></String>`).
#[derive(Clone)]
pub struct Field {
    pub attrs: Attrs,
    pub key: String,
    /// Attributes of the `Value` element as read (`Protected="True"` among them).
    pub value_attrs: Attrs,
    pub(crate) value: Value,
    pub unknown: Vec<Element>,
}

impl Field {
    pub fn name(&self) -> &str {
        &self.key
    }

    /// Protected in the file (`Protected="True"`) or held as a protected value.
    pub fn is_protected(&self) -> bool {
        matches!(self.value, Value::Protected(_) | Value::ProtectedBytes(_))
            || self
                .value_attrs
                .iter()
                .any(|(k, v)| k == "Protected" && v.eq_ignore_ascii_case("true"))
    }

    /// The value, unless the field is protected (then use [`Field::reveal`]).
    pub fn plain(&self) -> Option<&str> {
        if self.is_protected() {
            return None;
        }
        match &self.value {
            Value::Text(t) => Some(t),
            Value::None => Some(""),
            Value::Protected(_) | Value::ProtectedBytes(_) => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        match &self.value {
            Value::None => true,
            Value::Text(t) => t.is_empty(),
            Value::Protected(s) => s.is_empty(),
            Value::ProtectedBytes(b) => b.is_empty(),
        }
    }

    /// Byte length of the value.
    pub fn len(&self) -> usize {
        match &self.value {
            Value::None => 0,
            Value::Text(t) => t.len(),
            Value::Protected(s) => s.len(),
            Value::ProtectedBytes(b) => b.len(),
        }
    }

    /// A copy of the value, protected or not, in a zeroizing container.
    pub fn reveal(&self) -> SecretString {
        match &self.value {
            Value::None => SecretString::default(),
            Value::Text(t) => SecretString::new(t.clone()),
            Value::Protected(s) => s.clone(),
            // Not text: a damaged field. Shown with replacement characters; the tree keeps
            // the exact bytes.
            Value::ProtectedBytes(b) => SecretString::new(String::from_utf8_lossy(b.as_bytes()).into_owned()),
        }
    }

    fn from_element(e: Element) -> Result<Self, Element> {
        let key_ok = e.children.iter().filter(|c| c.name == "Key").count() == 1
            && e.children
                .iter()
                .any(|c| c.name == "Key" && plain_text(c).is_some());
        let value_ok = e.children.iter().filter(|c| c.name == "Value").count() == 1
            && e.children
                .iter()
                .any(|c| c.name == "Value" && c.children.is_empty());
        if !is_composite(&e) || !key_ok || !value_ok {
            return Err(e);
        }
        let mut f = Field {
            attrs: e.attrs,
            key: String::new(),
            value_attrs: Vec::new(),
            value: Value::None,
            unknown: Vec::new(),
        };
        for c in e.children {
            match c.name.as_str() {
                "Key" => f.key = plain_text(&c).unwrap_or_default().to_owned(),
                "Value" => {
                    f.value_attrs = c.attrs;
                    f.value = c.value;
                }
                _ => f.unknown.push(c),
            }
        }
        Ok(f)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.0.push(leaf("Key", self.key.clone()));
        o.0.push(Element {
            name: "Value".to_owned(),
            attrs: self.value_attrs.clone(),
            value: self.value.clone(),
            children: Vec::new(),
        });
        o.unknown(&self.unknown);
        node("String", &self.attrs, o.0)
    }
}

impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Field")
            .field("protected", &self.is_protected())
            .finish_non_exhaustive()
    }
}

/// One attachment of an entry: `<Binary><Key>name</Key><Value Ref="n"/></Binary>`.
#[derive(Clone)]
pub struct Attachment {
    pub attrs: Attrs,
    pub name: String,
    /// Attributes of the `Value` element as read (`Ref` among them).
    pub value_attrs: Attrs,
    /// Text of the `Value` element, normally empty (data lives in the binary pool).
    pub value: Value,
    pub unknown: Vec<Element>,
    /// Index into the vault's binary pool, when the reference resolves.
    pub(crate) pool_index: Option<usize>,
}

impl Attachment {
    /// The `Ref` attribute as written.
    pub fn reference(&self) -> Option<&str> {
        self.value_attrs
            .iter()
            .find(|(k, _)| k == "Ref")
            .map(|(_, v)| v.as_str())
    }

    /// The reference does not resolve to a readable binary.
    pub fn is_damaged(&self) -> bool {
        self.pool_index.is_none()
    }

    fn from_element(e: Element) -> Result<Self, Element> {
        let key_ok = e.children.iter().filter(|c| c.name == "Key").count() == 1
            && e.children
                .iter()
                .any(|c| c.name == "Key" && plain_text(c).is_some());
        let value_ok = e.children.iter().filter(|c| c.name == "Value").count() == 1
            && e.children
                .iter()
                .any(|c| c.name == "Value" && c.children.is_empty());
        if !is_composite(&e) || !key_ok || !value_ok {
            return Err(e);
        }
        let mut a = Attachment {
            attrs: e.attrs,
            name: String::new(),
            value_attrs: Vec::new(),
            value: Value::None,
            unknown: Vec::new(),
            pool_index: None,
        };
        for c in e.children {
            match c.name.as_str() {
                "Key" => a.name = plain_text(&c).unwrap_or_default().to_owned(),
                "Value" => {
                    a.value_attrs = c.attrs;
                    a.value = c.value;
                }
                _ => a.unknown.push(c),
            }
        }
        Ok(a)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.0.push(leaf("Key", self.name.clone()));
        o.0.push(Element {
            name: "Value".to_owned(),
            attrs: self.value_attrs.clone(),
            value: self.value.clone(),
            children: Vec::new(),
        });
        o.unknown(&self.unknown);
        node("Binary", &self.attrs, o.0)
    }
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachment")
            .field("pool_index", &self.pool_index)
            .finish_non_exhaustive()
    }
}

/// Per-entry auto-type settings, kept for other apps (we do not perform auto-type).
#[derive(Clone, Default)]
pub struct AutoType {
    pub attrs: Attrs,
    pub enabled: Option<bool>,
    pub data_transfer_obfuscation: Option<i64>,
    pub default_sequence: Option<String>,
    pub associations: Vec<AutoTypeAssociation>,
    pub unknown: Vec<Element>,
}

#[derive(Clone, Default)]
pub struct AutoTypeAssociation {
    pub attrs: Attrs,
    pub window: Option<String>,
    pub keystroke_sequence: Option<String>,
    pub unknown: Vec<Element>,
}

impl AutoType {
    fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut a = AutoType {
            attrs: e.attrs,
            ..AutoType::default()
        };
        for c in e.children {
            let u = &mut a.unknown;
            match c.name.as_str() {
                "Enabled" => put(&mut a.enabled, c, u, p_bool),
                "DataTransferObfuscation" => put(&mut a.data_transfer_obfuscation, c, u, p_num),
                "DefaultSequence" => put(&mut a.default_sequence, c, u, p_string),
                "Association" if is_composite(&c) => {
                    let mut s = AutoTypeAssociation {
                        attrs: c.attrs,
                        ..AutoTypeAssociation::default()
                    };
                    for cc in c.children {
                        let u = &mut s.unknown;
                        match cc.name.as_str() {
                            "Window" => put(&mut s.window, cc, u, p_string),
                            "KeystrokeSequence" => put(&mut s.keystroke_sequence, cc, u, p_string),
                            _ => u.push(cc),
                        }
                    }
                    a.associations.push(s);
                }
                _ => u.push(c),
            }
        }
        Ok(a)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.bool("Enabled", &self.enabled);
        o.num("DataTransferObfuscation", &self.data_transfer_obfuscation);
        o.text("DefaultSequence", &self.default_sequence);
        for s in &self.associations {
            let mut a = Out::default();
            a.text("Window", &s.window);
            a.text("KeystrokeSequence", &s.keystroke_sequence);
            a.unknown(&s.unknown);
            o.0.push(node("Association", &s.attrs, a.0));
        }
        o.unknown(&self.unknown);
        node("AutoType", &self.attrs, o.0)
    }
}

/// `<History>`: earlier versions of an entry, oldest first as stored.
#[derive(Clone, Default)]
pub struct History {
    pub attrs: Attrs,
    pub entries: Vec<Entry>,
    pub unknown: Vec<Element>,
}

// ---------------------------------------------------------------- Entry

#[derive(Clone, Default)]
pub struct Entry {
    pub attrs: Attrs,
    pub uuid: Option<Uuid>,
    pub icon_id: Option<u32>,
    pub custom_icon_uuid: Option<Uuid>,
    pub foreground_color: Option<String>,
    pub background_color: Option<String>,
    pub override_url: Option<String>,
    /// KDBX 4.1: `False` excludes the password from quality checks.
    pub quality_check: Option<bool>,
    /// Raw tags string; see [`Entry::tags`].
    pub tags: Option<String>,
    /// KDBX 4.1.
    pub previous_parent_group: Option<Uuid>,
    pub times: Option<Times>,
    pub fields: Vec<Field>,
    pub attachments: Vec<Attachment>,
    pub auto_type: Option<AutoType>,
    pub custom_data: Option<CustomData>,
    pub history: Option<History>,
    pub unknown: Vec<Element>,
}

impl Entry {
    /// UUID, or nil when missing.
    pub fn id(&self) -> Uuid {
        self.uuid.unwrap_or(Uuid::NIL)
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == name)
    }

    /// Plain value of a standard or custom field, `None` if missing or protected.
    pub fn plain(&self, name: &str) -> Option<&str> {
        self.field(name).and_then(Field::plain)
    }

    pub fn tags(&self) -> Vec<&str> {
        self.tags.as_deref().map(split_tags).unwrap_or_default()
    }

    pub fn history(&self) -> &[Entry] {
        self.history.as_ref().map_or(&[], |h| h.entries.as_slice())
    }

    pub fn attachment(&self, name: &str) -> Option<&Attachment> {
        self.attachments.iter().find(|a| a.name == name)
    }

    /// The entry expires and has an expiry time.
    pub fn expiry(&self) -> Option<&Time> {
        let t = self.times.as_ref()?;
        if t.expires == Some(true) {
            t.expiry_time.as_ref()
        } else {
            None
        }
    }

    pub(crate) fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut x = Entry {
            attrs: e.attrs,
            ..Entry::default()
        };
        for c in e.children {
            let u = &mut x.unknown;
            match c.name.as_str() {
                "UUID" => put(&mut x.uuid, c, u, p_uuid),
                "IconID" => put(&mut x.icon_id, c, u, p_num),
                "CustomIconUUID" => put(&mut x.custom_icon_uuid, c, u, p_uuid),
                "ForegroundColor" => put(&mut x.foreground_color, c, u, p_string),
                "BackgroundColor" => put(&mut x.background_color, c, u, p_string),
                "OverrideURL" => put(&mut x.override_url, c, u, p_string),
                "QualityCheck" => put(&mut x.quality_check, c, u, p_bool),
                "Tags" => put(&mut x.tags, c, u, p_string),
                "PreviousParentGroup" => put(&mut x.previous_parent_group, c, u, p_uuid),
                "Times" => put_with(&mut x.times, c, u, Times::from_element),
                "String" => match Field::from_element(c) {
                    Ok(f) => x.fields.push(f),
                    Err(c) => u.push(c),
                },
                "Binary" => match Attachment::from_element(c) {
                    Ok(a) => x.attachments.push(a),
                    Err(c) => u.push(c),
                },
                "AutoType" => put_with(&mut x.auto_type, c, u, AutoType::from_element),
                "CustomData" => put_with(&mut x.custom_data, c, u, CustomData::from_element),
                "History" => put_with(&mut x.history, c, u, |h| {
                    if !is_composite(&h) {
                        return Err(h);
                    }
                    let mut hist = History {
                        attrs: h.attrs,
                        ..History::default()
                    };
                    for he in h.children {
                        if he.name == "Entry" {
                            match Entry::from_element(he) {
                                Ok(old) => hist.entries.push(old),
                                Err(he) => hist.unknown.push(he),
                            }
                        } else {
                            hist.unknown.push(he);
                        }
                    }
                    Ok(hist)
                }),
                _ => u.push(c),
            }
        }
        Ok(x)
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.uuid("UUID", &self.uuid);
        o.num("IconID", &self.icon_id);
        o.uuid("CustomIconUUID", &self.custom_icon_uuid);
        o.text("ForegroundColor", &self.foreground_color);
        o.text("BackgroundColor", &self.background_color);
        o.text("OverrideURL", &self.override_url);
        o.bool("QualityCheck", &self.quality_check);
        o.text("Tags", &self.tags);
        o.uuid("PreviousParentGroup", &self.previous_parent_group);
        o.el(self.times.as_ref().map(Times::to_element));
        o.0.extend(self.fields.iter().map(Field::to_element));
        o.0.extend(self.attachments.iter().map(Attachment::to_element));
        o.el(self.auto_type.as_ref().map(AutoType::to_element));
        o.el(self.custom_data.as_ref().map(CustomData::to_element));
        if let Some(h) = &self.history {
            let mut ho = Out::default();
            ho.0.extend(h.entries.iter().map(Entry::to_element));
            ho.unknown(&h.unknown);
            o.0.push(node("History", &h.attrs, ho.0));
        }
        o.unknown(&self.unknown);
        node("Entry", &self.attrs, o.0)
    }
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("uuid", &self.uuid)
            .field("fields", &self.fields.len())
            .field("attachments", &self.attachments.len())
            .field("history", &self.history().len())
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------- Group

#[derive(Clone, Default)]
pub struct Group {
    pub attrs: Attrs,
    pub uuid: Option<Uuid>,
    pub name: Option<String>,
    pub notes: Option<String>,
    pub icon_id: Option<u32>,
    pub custom_icon_uuid: Option<Uuid>,
    pub times: Option<Times>,
    pub is_expanded: Option<bool>,
    pub default_auto_type_sequence: Option<String>,
    /// `Some(None)` is `null`: inherit from the parent.
    pub enable_auto_type: Option<Option<bool>>,
    /// `Some(None)` is `null`: inherit from the parent.
    pub enable_searching: Option<Option<bool>>,
    pub last_top_visible_entry: Option<Uuid>,
    /// KDBX 4.1.
    pub previous_parent_group: Option<Uuid>,
    /// KDBX 4.1. Raw tags string; see [`Group::tags`].
    pub tags: Option<String>,
    pub custom_data: Option<CustomData>,
    pub entries: Vec<Entry>,
    pub groups: Vec<Group>,
    pub unknown: Vec<Element>,
}

impl Group {
    /// UUID, or nil when missing.
    pub fn id(&self) -> Uuid {
        self.uuid.unwrap_or(Uuid::NIL)
    }

    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    pub fn tags(&self) -> Vec<&str> {
        self.tags.as_deref().map(split_tags).unwrap_or_default()
    }

    pub(crate) fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut g = Group {
            attrs: e.attrs,
            ..Group::default()
        };
        for c in e.children {
            let u = &mut g.unknown;
            match c.name.as_str() {
                "UUID" => put(&mut g.uuid, c, u, p_uuid),
                "Name" => put(&mut g.name, c, u, p_string),
                "Notes" => put(&mut g.notes, c, u, p_string),
                "IconID" => put(&mut g.icon_id, c, u, p_num),
                "CustomIconUUID" => put(&mut g.custom_icon_uuid, c, u, p_uuid),
                "Times" => put_with(&mut g.times, c, u, Times::from_element),
                "IsExpanded" => put(&mut g.is_expanded, c, u, p_bool),
                "DefaultAutoTypeSequence" => put(&mut g.default_auto_type_sequence, c, u, p_string),
                "EnableAutoType" => put(&mut g.enable_auto_type, c, u, p_nullable_bool),
                "EnableSearching" => put(&mut g.enable_searching, c, u, p_nullable_bool),
                "LastTopVisibleEntry" => put(&mut g.last_top_visible_entry, c, u, p_uuid),
                "PreviousParentGroup" => put(&mut g.previous_parent_group, c, u, p_uuid),
                "Tags" => put(&mut g.tags, c, u, p_string),
                "CustomData" => put_with(&mut g.custom_data, c, u, CustomData::from_element),
                "Entry" => match Entry::from_element(c) {
                    Ok(x) => g.entries.push(x),
                    Err(c) => u.push(c),
                },
                "Group" => match Group::from_element(c) {
                    Ok(x) => g.groups.push(x),
                    Err(c) => u.push(c),
                },
                _ => u.push(c),
            }
        }
        Ok(g)
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.uuid("UUID", &self.uuid);
        o.text("Name", &self.name);
        o.text("Notes", &self.notes);
        o.num("IconID", &self.icon_id);
        o.uuid("CustomIconUUID", &self.custom_icon_uuid);
        o.el(self.times.as_ref().map(Times::to_element));
        o.bool("IsExpanded", &self.is_expanded);
        o.text("DefaultAutoTypeSequence", &self.default_auto_type_sequence);
        o.nullable_bool("EnableAutoType", &self.enable_auto_type);
        o.nullable_bool("EnableSearching", &self.enable_searching);
        o.uuid("LastTopVisibleEntry", &self.last_top_visible_entry);
        o.uuid("PreviousParentGroup", &self.previous_parent_group);
        o.text("Tags", &self.tags);
        o.el(self.custom_data.as_ref().map(CustomData::to_element));
        o.0.extend(self.entries.iter().map(Entry::to_element));
        o.0.extend(self.groups.iter().map(Group::to_element));
        o.unknown(&self.unknown);
        node("Group", &self.attrs, o.0)
    }
}

impl std::fmt::Debug for Group {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Group")
            .field("uuid", &self.uuid)
            .field("entries", &self.entries.len())
            .field("groups", &self.groups.len())
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------- Meta

#[derive(Clone, Default)]
pub struct MemoryProtection {
    pub attrs: Attrs,
    pub protect_title: Option<bool>,
    pub protect_user_name: Option<bool>,
    pub protect_password: Option<bool>,
    pub protect_url: Option<bool>,
    pub protect_notes: Option<bool>,
    pub unknown: Vec<Element>,
}

impl MemoryProtection {
    fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut m = MemoryProtection {
            attrs: e.attrs,
            ..MemoryProtection::default()
        };
        for c in e.children {
            let u = &mut m.unknown;
            match c.name.as_str() {
                "ProtectTitle" => put(&mut m.protect_title, c, u, p_bool),
                "ProtectUserName" => put(&mut m.protect_user_name, c, u, p_bool),
                "ProtectPassword" => put(&mut m.protect_password, c, u, p_bool),
                "ProtectURL" => put(&mut m.protect_url, c, u, p_bool),
                "ProtectNotes" => put(&mut m.protect_notes, c, u, p_bool),
                _ => u.push(c),
            }
        }
        Ok(m)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.bool("ProtectTitle", &self.protect_title);
        o.bool("ProtectUserName", &self.protect_user_name);
        o.bool("ProtectPassword", &self.protect_password);
        o.bool("ProtectURL", &self.protect_url);
        o.bool("ProtectNotes", &self.protect_notes);
        o.unknown(&self.unknown);
        node("MemoryProtection", &self.attrs, o.0)
    }
}

#[derive(Clone, Default)]
pub struct CustomIcons {
    pub attrs: Attrs,
    pub icons: Vec<CustomIcon>,
    pub unknown: Vec<Element>,
}

#[derive(Clone, Default)]
pub struct CustomIcon {
    pub attrs: Attrs,
    pub uuid: Option<Uuid>,
    /// Image bytes (PNG in practice), decoded from base64.
    pub data: Option<Vec<u8>>,
    /// KDBX 4.1.
    pub name: Option<String>,
    /// KDBX 4.1.
    pub last_modification_time: Option<Time>,
    pub unknown: Vec<Element>,
}

impl CustomIcons {
    pub fn get(&self, uuid: &Uuid) -> Option<&CustomIcon> {
        self.icons.iter().find(|i| i.uuid.as_ref() == Some(uuid))
    }

    fn from_element(e: Element) -> Result<Self, Element> {
        use base64::Engine as _;
        if !is_composite(&e) {
            return Err(e);
        }
        let mut s = CustomIcons {
            attrs: e.attrs,
            ..CustomIcons::default()
        };
        for c in e.children {
            if c.name != "Icon" || !is_composite(&c) {
                s.unknown.push(c);
                continue;
            }
            let mut i = CustomIcon {
                attrs: c.attrs,
                ..CustomIcon::default()
            };
            for cc in c.children {
                let u = &mut i.unknown;
                match cc.name.as_str() {
                    "UUID" => put(&mut i.uuid, cc, u, p_uuid),
                    "Data" => put(&mut i.data, cc, u, |t| {
                        base64::engine::general_purpose::STANDARD.decode(t.trim()).ok()
                    }),
                    "Name" => put(&mut i.name, cc, u, p_string),
                    "LastModificationTime" => put(&mut i.last_modification_time, cc, u, p_time),
                    _ => u.push(cc),
                }
            }
            s.icons.push(i);
        }
        Ok(s)
    }

    fn to_element(&self) -> Element {
        use base64::Engine as _;
        let mut o = Out::default();
        for i in &self.icons {
            let mut io = Out::default();
            io.uuid("UUID", &i.uuid);
            if let Some(d) = &i.data {
                io.0.push(leaf("Data", base64::engine::general_purpose::STANDARD.encode(d)));
            }
            io.text("Name", &i.name);
            io.time("LastModificationTime", &i.last_modification_time);
            io.unknown(&i.unknown);
            o.0.push(node("Icon", &i.attrs, io.0));
        }
        o.unknown(&self.unknown);
        node("CustomIcons", &self.attrs, o.0)
    }
}

#[derive(Clone, Default)]
pub struct Meta {
    pub attrs: Attrs,
    pub generator: Option<String>,
    /// KDBX 3.1: base64 SHA-256 of the outer header.
    pub header_hash: Option<String>,
    pub settings_changed: Option<Time>,
    pub database_name: Option<String>,
    pub database_name_changed: Option<Time>,
    pub database_description: Option<String>,
    pub database_description_changed: Option<Time>,
    pub default_user_name: Option<String>,
    pub default_user_name_changed: Option<Time>,
    pub maintenance_history_days: Option<u32>,
    pub color: Option<String>,
    pub master_key_changed: Option<Time>,
    pub master_key_change_rec: Option<i64>,
    pub master_key_change_force: Option<i64>,
    pub master_key_change_force_once: Option<bool>,
    pub memory_protection: Option<MemoryProtection>,
    pub custom_icons: Option<CustomIcons>,
    pub recycle_bin_enabled: Option<bool>,
    pub recycle_bin_uuid: Option<Uuid>,
    pub recycle_bin_changed: Option<Time>,
    pub entry_templates_group: Option<Uuid>,
    pub entry_templates_group_changed: Option<Time>,
    pub history_max_items: Option<i32>,
    pub history_max_size: Option<i64>,
    pub last_selected_group: Option<Uuid>,
    pub last_top_visible_group: Option<Uuid>,
    /// KDBX 3.1 binary pool, kept as read; decoded into the vault's pool on open.
    pub binaries: Option<Element>,
    pub custom_data: Option<CustomData>,
    pub unknown: Vec<Element>,
}

impl Meta {
    /// The recycle bin's group, when enabled (missing `RecycleBinEnabled` counts as on).
    pub fn recycle_bin(&self) -> Option<Uuid> {
        if self.recycle_bin_enabled == Some(false) {
            return None;
        }
        self.recycle_bin_uuid.and_then(Uuid::non_nil)
    }

    pub(crate) fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut m = Meta {
            attrs: e.attrs,
            ..Meta::default()
        };
        for c in e.children {
            let u = &mut m.unknown;
            match c.name.as_str() {
                "Generator" => put(&mut m.generator, c, u, p_string),
                "HeaderHash" => put(&mut m.header_hash, c, u, p_string),
                "SettingsChanged" => put(&mut m.settings_changed, c, u, p_time),
                "DatabaseName" => put(&mut m.database_name, c, u, p_string),
                "DatabaseNameChanged" => put(&mut m.database_name_changed, c, u, p_time),
                "DatabaseDescription" => put(&mut m.database_description, c, u, p_string),
                "DatabaseDescriptionChanged" => put(&mut m.database_description_changed, c, u, p_time),
                "DefaultUserName" => put(&mut m.default_user_name, c, u, p_string),
                "DefaultUserNameChanged" => put(&mut m.default_user_name_changed, c, u, p_time),
                "MaintenanceHistoryDays" => put(&mut m.maintenance_history_days, c, u, p_num),
                "Color" => put(&mut m.color, c, u, p_string),
                "MasterKeyChanged" => put(&mut m.master_key_changed, c, u, p_time),
                "MasterKeyChangeRec" => put(&mut m.master_key_change_rec, c, u, p_num),
                "MasterKeyChangeForce" => put(&mut m.master_key_change_force, c, u, p_num),
                "MasterKeyChangeForceOnce" => put(&mut m.master_key_change_force_once, c, u, p_bool),
                "MemoryProtection" => {
                    put_with(&mut m.memory_protection, c, u, MemoryProtection::from_element)
                }
                "CustomIcons" => put_with(&mut m.custom_icons, c, u, CustomIcons::from_element),
                "RecycleBinEnabled" => put(&mut m.recycle_bin_enabled, c, u, p_bool),
                "RecycleBinUUID" => put(&mut m.recycle_bin_uuid, c, u, p_uuid),
                "RecycleBinChanged" => put(&mut m.recycle_bin_changed, c, u, p_time),
                "EntryTemplatesGroup" => put(&mut m.entry_templates_group, c, u, p_uuid),
                "EntryTemplatesGroupChanged" => put(&mut m.entry_templates_group_changed, c, u, p_time),
                "HistoryMaxItems" => put(&mut m.history_max_items, c, u, p_num),
                "HistoryMaxSize" => put(&mut m.history_max_size, c, u, p_num),
                "LastSelectedGroup" => put(&mut m.last_selected_group, c, u, p_uuid),
                "LastTopVisibleGroup" => put(&mut m.last_top_visible_group, c, u, p_uuid),
                "Binaries" => put_with(&mut m.binaries, c, u, Ok),
                "CustomData" => put_with(&mut m.custom_data, c, u, CustomData::from_element),
                _ => u.push(c),
            }
        }
        Ok(m)
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.text("Generator", &self.generator);
        o.text("HeaderHash", &self.header_hash);
        o.time("SettingsChanged", &self.settings_changed);
        o.text("DatabaseName", &self.database_name);
        o.time("DatabaseNameChanged", &self.database_name_changed);
        o.text("DatabaseDescription", &self.database_description);
        o.time("DatabaseDescriptionChanged", &self.database_description_changed);
        o.text("DefaultUserName", &self.default_user_name);
        o.time("DefaultUserNameChanged", &self.default_user_name_changed);
        o.num("MaintenanceHistoryDays", &self.maintenance_history_days);
        o.text("Color", &self.color);
        o.time("MasterKeyChanged", &self.master_key_changed);
        o.num("MasterKeyChangeRec", &self.master_key_change_rec);
        o.num("MasterKeyChangeForce", &self.master_key_change_force);
        o.bool("MasterKeyChangeForceOnce", &self.master_key_change_force_once);
        o.el(self.memory_protection.as_ref().map(MemoryProtection::to_element));
        o.el(self.custom_icons.as_ref().map(CustomIcons::to_element));
        o.bool("RecycleBinEnabled", &self.recycle_bin_enabled);
        o.uuid("RecycleBinUUID", &self.recycle_bin_uuid);
        o.time("RecycleBinChanged", &self.recycle_bin_changed);
        o.uuid("EntryTemplatesGroup", &self.entry_templates_group);
        o.time("EntryTemplatesGroupChanged", &self.entry_templates_group_changed);
        o.num("HistoryMaxItems", &self.history_max_items);
        o.num("HistoryMaxSize", &self.history_max_size);
        o.uuid("LastSelectedGroup", &self.last_selected_group);
        o.uuid("LastTopVisibleGroup", &self.last_top_visible_group);
        o.el(self.binaries.clone());
        o.el(self.custom_data.as_ref().map(CustomData::to_element));
        o.unknown(&self.unknown);
        node("Meta", &self.attrs, o.0)
    }
}

// ---------------------------------------------------------------- Deleted objects

#[derive(Clone, Default)]
pub struct DeletedObjects {
    pub attrs: Attrs,
    pub objects: Vec<DeletedObject>,
    pub unknown: Vec<Element>,
}

#[derive(Clone, Default)]
pub struct DeletedObject {
    pub attrs: Attrs,
    pub uuid: Option<Uuid>,
    pub deletion_time: Option<Time>,
    pub unknown: Vec<Element>,
}

impl DeletedObjects {
    fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut d = DeletedObjects {
            attrs: e.attrs,
            ..DeletedObjects::default()
        };
        for c in e.children {
            if c.name != "DeletedObject" || !is_composite(&c) {
                d.unknown.push(c);
                continue;
            }
            let mut o = DeletedObject {
                attrs: c.attrs,
                ..DeletedObject::default()
            };
            for cc in c.children {
                let u = &mut o.unknown;
                match cc.name.as_str() {
                    "UUID" => put(&mut o.uuid, cc, u, p_uuid),
                    "DeletionTime" => put(&mut o.deletion_time, cc, u, p_time),
                    _ => u.push(cc),
                }
            }
            d.objects.push(o);
        }
        Ok(d)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        for d in &self.objects {
            let mut c = Out::default();
            c.uuid("UUID", &d.uuid);
            c.time("DeletionTime", &d.deletion_time);
            c.unknown(&d.unknown);
            o.0.push(node("DeletedObject", &d.attrs, c.0));
        }
        o.unknown(&self.unknown);
        node("DeletedObjects", &self.attrs, o.0)
    }
}

// ---------------------------------------------------------------- Document

/// `KeePassFile/Root`.
#[derive(Clone)]
pub struct Root {
    pub attrs: Attrs,
    pub group: Group,
    pub deleted_objects: Option<DeletedObjects>,
    pub unknown: Vec<Element>,
}

/// The whole `KeePassFile` element.
#[derive(Clone)]
pub struct KeePassFile {
    pub attrs: Attrs,
    /// `Some` when the file has a `Meta` element.
    pub meta: Option<Meta>,
    pub root: Root,
    pub unknown: Vec<Element>,
}

impl KeePassFile {
    /// Only a missing `Root` or root group fails; everything else odd is kept.
    pub(crate) fn from_element(e: Element) -> kpz_kdbx::Result<Self> {
        if e.name != "KeePassFile" || !is_composite(&e) {
            return Err(kpz_kdbx::Error::damaged("xml: root element is not KeePassFile"));
        }
        let mut meta = None;
        let mut root_el = None;
        let mut unknown = Vec::new();
        for c in e.children {
            match c.name.as_str() {
                "Meta" => put_with(&mut meta, c, &mut unknown, Meta::from_element),
                "Root" if root_el.is_none() && is_composite(&c) => root_el = Some(c),
                _ => unknown.push(c),
            }
        }
        let root_el = root_el.ok_or(kpz_kdbx::Error::damaged("xml: missing Root"))?;
        let mut group = None;
        let mut deleted = None;
        let mut root_unknown = Vec::new();
        for c in root_el.children {
            let u = &mut root_unknown;
            match c.name.as_str() {
                "Group" => put_with(&mut group, c, u, Group::from_element),
                "DeletedObjects" => put_with(&mut deleted, c, u, DeletedObjects::from_element),
                _ => u.push(c),
            }
        }
        let group = group.ok_or(kpz_kdbx::Error::damaged("xml: missing root group"))?;
        Ok(KeePassFile {
            attrs: e.attrs,
            meta,
            root: Root {
                attrs: root_el.attrs,
                group,
                deleted_objects: deleted,
                unknown: root_unknown,
            },
            unknown,
        })
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.el(self.meta.as_ref().map(Meta::to_element));
        let mut r = Out::default();
        r.0.push(self.root.group.to_element());
        r.el(self.root.deleted_objects.as_ref().map(DeletedObjects::to_element));
        r.unknown(&self.root.unknown);
        o.0.push(node("Root", &self.root.attrs, r.0));
        o.unknown(&self.unknown);
        node("KeePassFile", &self.attrs, o.0)
    }
}
