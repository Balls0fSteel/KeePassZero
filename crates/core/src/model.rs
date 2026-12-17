//! The typed, owned model of a KDBX document (read side, M1).
//!
//! Every object keeps what it does not model: its attributes (`attrs`) and its unknown
//! child elements (`unknown`, in document order). Known leaves are `Option` so that an
//! element missing from the file stays missing. See [`crate::xmlutil`] for the rule that
//! decides what is "known". `to_element` rebuilds the tree: known elements in KeePass's
//! order, each unknown element put back among its same-named siblings where it was read
//! ([`Unknown::after`]), and unknown elements of names the model does not know at the end.
//!
//! `Debug` of every type here is redacted: it shows UUIDs and counts, never titles, names,
//! user names, URLs, notes, custom data or field values.
//!
//! Secrets in memory (D12): see [`crate::vault::Vault`] for the sealing invariant. In
//! short, every sealed value in the model is sealed under the vault's session key, and a
//! field's value is sealed exactly when the field is sensitive ([`Field::is_sensitive`]).

use kpz_kdbx::secret::{Sealed, SecretString, SessionKey, Text};
use kpz_kdbx::xml::{Element, Value};

use crate::time::Time;
use crate::uuid::Uuid;
pub use crate::xmlutil::Unknown;
use crate::xmlutil::{
    Attrs, Out, Sink, decode_base64, is_composite, leaf, node, p_bool, p_nullable_bool, p_num, p_string,
    p_text, p_time, p_uuid, plain_text, push_with, put, put_with,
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

/// Field names that hold secrets whether or not the file protects them: the password,
/// one-time-password seeds in the forms KeePassXC and KeePass 2.x write (KDBX.md, D14), and
/// passkey private keys. ASCII case is ignored. `TOTP Settings` (period and digits) is not
/// secret.
pub fn is_sensitive_name(name: &str) -> bool {
    const EXACT: &[&str] = &["Password", "otp", "TOTP Seed", "KPEX_PASSKEY_PRIVATE_KEY_PEM"];
    const PREFIX: &[&str] = &["TimeOtp-Secret", "HmacOtp-Secret"];
    EXACT.iter().any(|n| name.eq_ignore_ascii_case(n))
        || PREFIX.iter().any(|p| {
            name.get(..p.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(p))
        })
}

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
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            let u = &mut sink;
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
        t.unknown = sink.finish();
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
        node("Times", &self.attrs, o.finish(&self.unknown))
    }
}

// ---------------------------------------------------------------- Custom data

/// `CustomData` of the database, a group or an entry. Values may hold plugin keys (e.g.
/// browser associations); treat them as sensitive.
#[derive(Clone, Default)]
pub struct CustomData {
    pub attrs: Attrs,
    pub items: Vec<CustomDataItem>,
    pub unknown: Vec<Unknown>,
}

#[derive(Clone, Default)]
pub struct CustomDataItem {
    pub attrs: Attrs,
    pub key: String,
    /// Wiped on drop: plugin data such as browser keys.
    pub value: Option<Text>,
    /// KDBX 4.1, database-level items only.
    pub last_modification_time: Option<Time>,
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            if c.name == "Item" {
                push_with(&mut d.items, c, &mut sink, CustomDataItem::from_element);
            } else {
                sink.push(c);
            }
        }
        d.unknown = sink.finish();
        Ok(d)
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.0.extend(self.items.iter().map(CustomDataItem::to_element));
        node("CustomData", &self.attrs, o.finish(&self.unknown))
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
        let mut sink = Sink::default();
        for c in e.children {
            let u = &mut sink;
            match c.name.as_str() {
                "Key" => put(&mut key, c, u, p_string),
                "Value" => put(&mut i.value, c, u, p_text),
                "LastModificationTime" => put(&mut i.last_modification_time, c, u, p_time),
                _ => u.push(c),
            }
        }
        i.unknown = sink.finish();
        i.key = key.unwrap_or_default();
        Ok(i)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.0.push(leaf("Key", self.key.clone()));
        o.text("Value", &self.value);
        o.time("LastModificationTime", &self.last_modification_time);
        node("Item", &self.attrs, o.finish(&self.unknown))
    }
}

// ---------------------------------------------------------------- Entry parts

/// One string field of an entry (`<String><Key/><Value/></String>`).
///
/// Invariant (D12): the value is sealed ([`Value::Protected`], [`Value::ProtectedBytes`]
/// or [`Value::SealedText`], under the vault's session key) exactly when the field is
/// sensitive; other fields hold [`Value::Text`] or [`Value::None`]. A sensitive field
/// that is empty may hold `None`. [`Field::reveal`] opens a sealed value on demand.
#[derive(Clone)]
pub struct Field {
    pub attrs: Attrs,
    pub key: String,
    /// Attributes of the `Value` element as read (`Protected="True"` among them).
    pub value_attrs: Attrs,
    pub(crate) value: Value,
    pub unknown: Vec<Unknown>,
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

    /// Protected, or named like a secret (see [`is_sensitive_name`]): its value stays out
    /// of snapshots and [`Field::plain`] whatever the file's flag says. The flag itself is
    /// not changed, so a save writes the field as it was read.
    pub fn is_sensitive(&self) -> bool {
        self.is_protected() || is_sensitive_name(&self.key)
    }

    /// The value, unless the field is sensitive (then use [`Field::reveal`]).
    pub fn plain(&self) -> Option<&str> {
        if self.is_sensitive() {
            return None;
        }
        match &self.value {
            Value::Text(t) => Some(t),
            Value::None => Some(""),
            Value::Protected(_) | Value::ProtectedBytes(_) | Value::SealedText(_) => None,
        }
    }

    /// Whether the value is empty (a sealed value is not opened).
    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    /// Byte length of the value (a sealed value is not opened).
    pub fn len(&self) -> usize {
        self.value.len()
    }

    /// A copy of the value, protected or not, in a zeroizing container. A sealed value is
    /// opened here, on demand.
    pub fn reveal(&self) -> SecretString {
        match &self.value {
            Value::None => SecretString::default(),
            Value::Text(t) => SecretString::new(t.as_str().to_owned()),
            // `ProtectedBytes` is not text: a damaged field. Shown with replacement
            // characters; the tree keeps the exact bytes.
            Value::Protected(s) | Value::ProtectedBytes(s) | Value::SealedText(s) => s.open_string(),
        }
    }

    /// The sealed value, when the field holds one (D12; for checks, never plaintext).
    pub fn sealed(&self) -> Option<&Sealed> {
        self.value.sealed()
    }

    /// Bring the value into the invariant form under `key`: sealed exactly when the field
    /// is sensitive, sealed values under `key`.
    pub(crate) fn seal(&mut self, key: &SessionKey) {
        let sensitive = self.is_sensitive();
        match &self.value {
            Value::Text(t) if sensitive => self.value = Value::SealedText(Sealed::text(key, t)),
            Value::SealedText(s) if !sensitive => {
                self.value = Value::Text(Text::from(s.open_string().as_str()));
            }
            _ => self.value.reseal(key),
        }
        seal_unknown(&mut self.unknown, key);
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
        let mut sink = Sink::default();
        for c in e.children {
            match c.name.as_str() {
                "Key" => {
                    sink.known("Key");
                    f.key = plain_text(&c).unwrap_or_default().to_owned();
                }
                "Value" => {
                    sink.known("Value");
                    f.value_attrs = c.attrs;
                    f.value = c.value;
                }
                _ => sink.push(c),
            }
        }
        f.unknown = sink.finish();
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
        node("String", &self.attrs, o.finish(&self.unknown))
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
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            match c.name.as_str() {
                "Key" => {
                    sink.known("Key");
                    a.name = plain_text(&c).unwrap_or_default().to_owned();
                }
                "Value" => {
                    sink.known("Value");
                    a.value_attrs = c.attrs;
                    a.value = c.value;
                }
                _ => sink.push(c),
            }
        }
        a.unknown = sink.finish();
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
        node("Binary", &self.attrs, o.finish(&self.unknown))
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
    pub unknown: Vec<Unknown>,
}

#[derive(Clone, Default)]
pub struct AutoTypeAssociation {
    pub attrs: Attrs,
    pub window: Option<String>,
    pub keystroke_sequence: Option<String>,
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            let u = &mut sink;
            match c.name.as_str() {
                "Enabled" => put(&mut a.enabled, c, u, p_bool),
                "DataTransferObfuscation" => put(&mut a.data_transfer_obfuscation, c, u, p_num),
                "DefaultSequence" => put(&mut a.default_sequence, c, u, p_string),
                "Association" if is_composite(&c) => {
                    let mut s = AutoTypeAssociation {
                        attrs: c.attrs,
                        ..AutoTypeAssociation::default()
                    };
                    let mut sink2 = Sink::default();
                    for cc in c.children {
                        let u2 = &mut sink2;
                        match cc.name.as_str() {
                            "Window" => put(&mut s.window, cc, u2, p_string),
                            "KeystrokeSequence" => put(&mut s.keystroke_sequence, cc, u2, p_string),
                            _ => u2.push(cc),
                        }
                    }
                    s.unknown = sink2.finish();
                    a.associations.push(s);
                    u.known("Association");
                }
                _ => u.push(c),
            }
        }
        a.unknown = sink.finish();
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
            o.0.push(node("Association", &s.attrs, a.finish(&s.unknown)));
        }
        node("AutoType", &self.attrs, o.finish(&self.unknown))
    }
}

/// `<History>`: earlier versions of an entry, oldest first as stored.
#[derive(Clone, Default)]
pub struct History {
    pub attrs: Attrs,
    pub entries: Vec<Entry>,
    pub unknown: Vec<Unknown>,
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
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            let u = &mut sink;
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
                "String" => push_with(&mut x.fields, c, u, Field::from_element),
                "Binary" => push_with(&mut x.attachments, c, u, Attachment::from_element),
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
                    let mut hsink = Sink::default();
                    for he in h.children {
                        if he.name == "Entry" {
                            push_with(&mut hist.entries, he, &mut hsink, Entry::from_element);
                        } else {
                            hsink.push(he);
                        }
                    }
                    hist.unknown = hsink.finish();
                    Ok(hist)
                }),
                _ => u.push(c),
            }
        }
        x.unknown = sink.finish();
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
            o.0.push(node("History", &h.attrs, ho.finish(&h.unknown)));
        }
        node("Entry", &self.attrs, o.finish(&self.unknown))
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
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            let u = &mut sink;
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
                "Entry" => push_with(&mut g.entries, c, u, Entry::from_element),
                "Group" => push_with(&mut g.groups, c, u, Group::from_element),
                _ => u.push(c),
            }
        }
        g.unknown = sink.finish();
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
        node("Group", &self.attrs, o.finish(&self.unknown))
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
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            let u = &mut sink;
            match c.name.as_str() {
                "ProtectTitle" => put(&mut m.protect_title, c, u, p_bool),
                "ProtectUserName" => put(&mut m.protect_user_name, c, u, p_bool),
                "ProtectPassword" => put(&mut m.protect_password, c, u, p_bool),
                "ProtectURL" => put(&mut m.protect_url, c, u, p_bool),
                "ProtectNotes" => put(&mut m.protect_notes, c, u, p_bool),
                _ => u.push(c),
            }
        }
        m.unknown = sink.finish();
        Ok(m)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.bool("ProtectTitle", &self.protect_title);
        o.bool("ProtectUserName", &self.protect_user_name);
        o.bool("ProtectPassword", &self.protect_password);
        o.bool("ProtectURL", &self.protect_url);
        o.bool("ProtectNotes", &self.protect_notes);
        node("MemoryProtection", &self.attrs, o.finish(&self.unknown))
    }
}

#[derive(Clone, Default)]
pub struct CustomIcons {
    pub attrs: Attrs,
    pub icons: Vec<CustomIcon>,
    pub unknown: Vec<Unknown>,
}

#[derive(Clone, Default)]
pub struct CustomIcon {
    pub attrs: Attrs,
    pub uuid: Option<Uuid>,
    /// Image bytes (PNG in practice), decoded from base64.
    pub data: Option<Vec<u8>>,
    /// The `Data` text as read, written back while it still matches `data`.
    pub(crate) data_text: Option<String>,
    /// KDBX 4.1.
    pub name: Option<String>,
    /// KDBX 4.1.
    pub last_modification_time: Option<Time>,
    pub unknown: Vec<Unknown>,
}

impl CustomIcons {
    pub fn get(&self, uuid: &Uuid) -> Option<&CustomIcon> {
        self.icons.iter().find(|i| i.uuid.as_ref() == Some(uuid))
    }

    fn from_element(e: Element) -> Result<Self, Element> {
        if !is_composite(&e) {
            return Err(e);
        }
        let mut s = CustomIcons {
            attrs: e.attrs,
            ..CustomIcons::default()
        };
        let mut sink = Sink::default();
        for c in e.children {
            if c.name != "Icon" || !is_composite(&c) {
                sink.push(c);
                continue;
            }
            let mut i = CustomIcon {
                attrs: c.attrs,
                ..CustomIcon::default()
            };
            let mut sink2 = Sink::default();
            for cc in c.children {
                let u = &mut sink2;
                match cc.name.as_str() {
                    "UUID" => put(&mut i.uuid, cc, u, p_uuid),
                    "Data" => {
                        let text = plain_text(&cc).map(str::to_owned);
                        put(&mut i.data, cc, u, decode_base64);
                        if i.data.is_some() && i.data_text.is_none() {
                            i.data_text = text;
                        }
                    }
                    "Name" => put(&mut i.name, cc, u, p_string),
                    "LastModificationTime" => put(&mut i.last_modification_time, cc, u, p_time),
                    _ => u.push(cc),
                }
            }
            i.unknown = sink2.finish();
            s.icons.push(i);
            sink.known("Icon");
        }
        s.unknown = sink.finish();
        Ok(s)
    }

    fn to_element(&self) -> Element {
        use base64::Engine as _;
        let mut o = Out::default();
        for i in &self.icons {
            let mut io = Out::default();
            io.uuid("UUID", &i.uuid);
            if let Some(d) = &i.data {
                // The text as read (it may be wrapped) while it still decodes to `data`.
                let text = match &i.data_text {
                    Some(t) if decode_base64(t).as_ref() == Some(d) => t.clone(),
                    _ => base64::engine::general_purpose::STANDARD.encode(d),
                };
                io.0.push(leaf("Data", text));
            }
            io.text("Name", &i.name);
            io.time("LastModificationTime", &i.last_modification_time);
            o.0.push(node("Icon", &i.attrs, io.finish(&i.unknown)));
        }
        node("CustomIcons", &self.attrs, o.finish(&self.unknown))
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
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            let u = &mut sink;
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
        m.unknown = sink.finish();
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
        node("Meta", &self.attrs, o.finish(&self.unknown))
    }
}

// ---------------------------------------------------------------- Deleted objects

#[derive(Clone, Default)]
pub struct DeletedObjects {
    pub attrs: Attrs,
    pub objects: Vec<DeletedObject>,
    pub unknown: Vec<Unknown>,
}

#[derive(Clone, Default)]
pub struct DeletedObject {
    pub attrs: Attrs,
    pub uuid: Option<Uuid>,
    pub deletion_time: Option<Time>,
    pub unknown: Vec<Unknown>,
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
        let mut sink = Sink::default();
        for c in e.children {
            if c.name != "DeletedObject" || !is_composite(&c) {
                sink.push(c);
                continue;
            }
            let mut o = DeletedObject {
                attrs: c.attrs,
                ..DeletedObject::default()
            };
            let mut sink2 = Sink::default();
            for cc in c.children {
                let u = &mut sink2;
                match cc.name.as_str() {
                    "UUID" => put(&mut o.uuid, cc, u, p_uuid),
                    "DeletionTime" => put(&mut o.deletion_time, cc, u, p_time),
                    _ => u.push(cc),
                }
            }
            o.unknown = sink2.finish();
            d.objects.push(o);
            sink.known("DeletedObject");
        }
        d.unknown = sink.finish();
        Ok(d)
    }

    fn to_element(&self) -> Element {
        let mut o = Out::default();
        for d in &self.objects {
            let mut c = Out::default();
            c.uuid("UUID", &d.uuid);
            c.time("DeletionTime", &d.deletion_time);
            o.0.push(node("DeletedObject", &d.attrs, c.finish(&d.unknown)));
        }
        node("DeletedObjects", &self.attrs, o.finish(&self.unknown))
    }
}

// ---------------------------------------------------------------- Document

/// `KeePassFile/Root`.
#[derive(Clone)]
pub struct Root {
    pub attrs: Attrs,
    pub group: Group,
    pub deleted_objects: Option<DeletedObjects>,
    pub unknown: Vec<Unknown>,
}

/// The whole `KeePassFile` element.
#[derive(Clone)]
pub struct KeePassFile {
    pub attrs: Attrs,
    /// `Some` when the file has a `Meta` element.
    pub meta: Option<Meta>,
    pub root: Root,
    pub unknown: Vec<Unknown>,
}

impl KeePassFile {
    /// Only a missing `Root` or root group fails; everything else odd is kept.
    pub(crate) fn from_element(e: Element) -> kpz_kdbx::Result<Self> {
        if e.name != "KeePassFile" || !is_composite(&e) {
            return Err(kpz_kdbx::Error::damaged("xml: root element is not KeePassFile"));
        }
        let mut meta = None;
        let mut root_el = None;
        let mut sink = Sink::default();
        for c in e.children {
            match c.name.as_str() {
                "Meta" => put_with(&mut meta, c, &mut sink, Meta::from_element),
                "Root" if root_el.is_none() && is_composite(&c) => {
                    sink.known("Root");
                    root_el = Some(c);
                }
                _ => sink.push(c),
            }
        }
        let root_el = root_el.ok_or(kpz_kdbx::Error::damaged("xml: missing Root"))?;
        let mut group = None;
        let mut deleted = None;
        let mut root_sink = Sink::default();
        for c in root_el.children {
            let u = &mut root_sink;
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
                unknown: root_sink.finish(),
            },
            unknown: sink.finish(),
        })
    }

    pub(crate) fn to_element(&self) -> Element {
        let mut o = Out::default();
        o.el(self.meta.as_ref().map(Meta::to_element));
        let mut r = Out::default();
        r.0.push(self.root.group.to_element());
        r.el(self.root.deleted_objects.as_ref().map(DeletedObjects::to_element));
        o.0.push(node("Root", &self.root.attrs, r.finish(&self.root.unknown)));
        node("KeePassFile", &self.attrs, o.finish(&self.unknown))
    }
}

// ---------------------------------------------------------------- sealing (D12)

/// Elements of other apps (and shapes the model does not take) into the invariant: sealed
/// values under `key`, and the text of a `String` element whose `Key` names a secret
/// sealed too ([`seal_odd_fields`]).
fn seal_unknown(unknown: &mut [Unknown], key: &SessionKey) {
    for u in unknown {
        u.element.reseal(key);
        seal_odd_fields(&mut u.element, key);
    }
}

/// A `String` element kept whole because its shape is odd (two `Value`s, a `Key` with an
/// attribute, stray text) still holds a secret when a `Key` of it names one
/// ([`is_sensitive_name`]): every text in it except the `Key`s is sealed as
/// [`Value::SealedText`], which the writer writes back as the same plain text. Other
/// elements are searched for such `String`s at any depth.
fn seal_odd_fields(e: &mut Element, key: &SessionKey) {
    let secret = e.name == "String"
        && e.children
            .iter()
            .any(|c| c.name == "Key" && c.text().is_some_and(is_sensitive_name));
    if !secret {
        for c in &mut e.children {
            seal_odd_fields(c, key);
        }
        return;
    }
    seal_text(&mut e.value, key);
    for c in e.children.iter_mut().filter(|c| c.name != "Key") {
        seal_all_text(c, key);
    }
}

fn seal_all_text(e: &mut Element, key: &SessionKey) {
    seal_text(&mut e.value, key);
    for c in &mut e.children {
        seal_all_text(c, key);
    }
}

fn seal_text(v: &mut Value, key: &SessionKey) {
    if let Value::Text(t) = v {
        *v = Value::SealedText(Sealed::text(key, t));
    }
}

fn seal_custom_data(d: &mut Option<CustomData>, key: &SessionKey) {
    if let Some(d) = d {
        seal_unknown(&mut d.unknown, key);
        for i in &mut d.items {
            seal_unknown(&mut i.unknown, key);
        }
    }
}

fn seal_times(t: &mut Option<Times>, key: &SessionKey) {
    if let Some(t) = t {
        seal_unknown(&mut t.unknown, key);
    }
}

impl Entry {
    /// Every value of the entry and its history into the sealing invariant under `key`
    /// (see [`Field::seal`]); values sealed under another key are sealed again.
    pub(crate) fn seal(&mut self, key: &SessionKey) {
        seal_times(&mut self.times, key);
        for f in &mut self.fields {
            f.seal(key);
        }
        for a in &mut self.attachments {
            a.value.reseal(key);
            seal_unknown(&mut a.unknown, key);
        }
        if let Some(a) = &mut self.auto_type {
            seal_unknown(&mut a.unknown, key);
            for s in &mut a.associations {
                seal_unknown(&mut s.unknown, key);
            }
        }
        seal_custom_data(&mut self.custom_data, key);
        if let Some(h) = &mut self.history {
            seal_unknown(&mut h.unknown, key);
            for e in &mut h.entries {
                e.seal(key);
            }
        }
        seal_unknown(&mut self.unknown, key);
    }
}

impl Group {
    /// The group, its entries and its subgroups into the sealing invariant under `key`.
    pub(crate) fn seal(&mut self, key: &SessionKey) {
        seal_times(&mut self.times, key);
        seal_custom_data(&mut self.custom_data, key);
        for e in &mut self.entries {
            e.seal(key);
        }
        for g in &mut self.groups {
            g.seal(key);
        }
        seal_unknown(&mut self.unknown, key);
    }
}

impl KeePassFile {
    /// The whole document into the sealing invariant under `key`.
    pub(crate) fn seal(&mut self, key: &SessionKey) {
        if let Some(m) = &mut self.meta {
            if let Some(p) = &mut m.memory_protection {
                seal_unknown(&mut p.unknown, key);
            }
            if let Some(icons) = &mut m.custom_icons {
                seal_unknown(&mut icons.unknown, key);
                for i in &mut icons.icons {
                    seal_unknown(&mut i.unknown, key);
                }
            }
            if let Some(b) = &mut m.binaries {
                b.reseal(key);
            }
            seal_custom_data(&mut m.custom_data, key);
            seal_unknown(&mut m.unknown, key);
        }
        self.root.group.seal(key);
        if let Some(d) = &mut self.root.deleted_objects {
            seal_unknown(&mut d.unknown, key);
            for o in &mut d.objects {
                seal_unknown(&mut o.unknown, key);
            }
        }
        seal_unknown(&mut self.root.unknown, key);
        seal_unknown(&mut self.unknown, key);
    }
}
