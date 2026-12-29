use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kpz_ffi::{
    EntryEdit, FieldInfo, SecretString,
    desktop::{
        FIELDS,
        fields::{self, Custom},
        groups, history,
    },
};
use kpz_linux::{
    reader::Reader,
    saving::{Change, Target},
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Default)]
pub(super) struct Input {
    pub value: Zeroizing<String>,
    pub cursor: usize,
}

impl Input {
    pub fn from(text: &str) -> Self {
        Self {
            value: Zeroizing::new(text.to_owned()),
            cursor: text.len(),
        }
    }
    pub fn clear(&mut self) {
        self.value.zeroize();
        self.cursor = 0;
    }
    pub fn before(&self) -> &str {
        self.value.get(..self.cursor).unwrap_or_default()
    }
    pub fn after(&self) -> &str {
        self.value.get(self.cursor..).unwrap_or_default()
    }
    pub fn insert(&mut self, text: &str, notes: bool) -> bool {
        // Most terminals send the line ends of a paste as CR.
        let lines = (notes && text.contains('\r')).then(|| {
            let text = Zeroizing::new(text.replace("\r\n", "\n"));
            Zeroizing::new(text.replace('\r', "\n"))
        });
        let text = lines.as_ref().map_or(text, |t| t.as_str());
        if self.value.len().saturating_add(text.len()) > 1024 * 1024
            || text.chars().any(|c| c.is_control() && !(notes && c == '\n'))
        {
            return false;
        }
        if self.value.capacity() < self.value.len() + text.len() {
            let mut next = Zeroizing::new(String::with_capacity(
                (self.value.len() + text.len())
                    .max(self.value.capacity() * 2)
                    .max(128),
            ));
            next.push_str(&self.value);
            self.value = next;
        }
        self.value.insert_str(self.cursor, text);
        self.cursor += text.len();
        true
    }
    pub fn key(&mut self, key: KeyEvent, notes: bool) -> bool {
        use KeyCode::*;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                Char('u') => self.clear(),
                Char('a') => self.cursor = 0,
                Char('e') => self.cursor = self.value.len(),
                Char('j') if notes => return self.insert("\n", true),
                _ => {}
            }
            return true;
        }
        match key.code {
            Left => self.cursor = self.before().char_indices().next_back().map_or(0, |(i, _)| i),
            Right => self.cursor += self.after().chars().next().map_or(0, char::len_utf8),
            Home => self.cursor = 0,
            End => self.cursor = self.value.len(),
            Backspace if self.cursor > 0 => {
                self.cursor = self.before().char_indices().next_back().map_or(0, |(i, _)| i);
                self.value.remove(self.cursor);
            }
            Delete if self.cursor < self.value.len() => {
                self.value.remove(self.cursor);
            }
            Char(ch) if !key.modifiers.contains(KeyModifiers::ALT) => {
                return self.insert(ch.encode_utf8(&mut [0; 4]), notes);
            }
            _ => {}
        }
        true
    }
}

/// What a line of the entry form stands for.
pub(super) enum Kind {
    Text,
    Tags,
    Expires,
    /// `from`: the stored field (`None` for one added here). `known`: a protected value the
    /// form has seen; one it has not seen stays as it is while the input is blank.
    Custom {
        from: Option<String>,
        protected: bool,
        known: bool,
    },
}

pub(super) struct Field {
    pub name: String,
    pub original: Zeroizing<String>,
    pub secret: bool,
    pub clear: bool,
    pub input: Input,
    pub kind: Kind,
}

impl Field {
    fn new(name: &str, original: &str, secret: bool, kind: Kind) -> Self {
        Self {
            name: name.to_owned(),
            secret,
            clear: false,
            input: Input::from(original),
            original: Zeroizing::new(original.to_owned()),
            kind,
        }
    }
    pub fn multiline(&self) -> bool {
        self.name == "Notes" || matches!(self.kind, Kind::Custom { .. })
    }
}

pub(super) struct Form {
    pub target: Target,
    pub fields: Vec<Field>,
    pub focus: usize,
    pub upgrade: bool,
    pub weak: bool,
    stored: Vec<FieldInfo>,
    tags: Vec<String>,
}

/// The web addresses in `stored` can hold a password.
impl Drop for Form {
    fn drop(&mut self) {
        for field in &mut self.stored {
            field.value.zeroize();
        }
    }
}

fn time(unix: Option<i64>) -> String {
    let text = unix.map(|t| history::time_text(Some(t))).unwrap_or_default();
    text.strip_suffix(" UTC").unwrap_or(&text).to_owned()
}

impl Form {
    pub fn new(r: &Reader, target: Target) -> Option<Self> {
        let info = r.vault.info().ok()?;
        let mut fields = Vec::new();
        let mut stored = Vec::new();
        let mut tags = Vec::new();
        if matches!(target, Target::Group(_) | Target::NewGroup(_)) {
            let original = match &target {
                Target::Group(id) => r.groups.iter().find(|g| &g.id == id)?.name.as_str(),
                _ => "",
            };
            fields.push(Field::new("Group name", original, false, Kind::Text));
        } else {
            let entry = match &target {
                Target::Entry(id) => Some(r.vault.entry(id.clone()).ok()?),
                _ => None,
            };
            // Snapshots leave out a password written inside a web address. The form edits the
            // address as it is stored, so that saving a change to it keeps that password.
            let entry = entry.map(|mut e| {
                for field in &mut e.fields {
                    let url = field.name == "URL" || field.name.starts_with("KP2A_URL");
                    if url
                        && field.value.is_some()
                        && let Ok(value) = r.vault.reveal(e.id.clone(), field.name.clone())
                        && let Ok(value) = String::from_utf8(value)
                    {
                        field.value = Some(value);
                    }
                }
                e
            });
            for name in FIELDS {
                let f = entry
                    .as_ref()
                    .and_then(|e| e.fields.iter().find(|field| field.name == name));
                let secret = name == "Password" || f.is_some_and(|field| field.sensitive);
                let original = match (f, &info.default_user_name) {
                    (Some(field), _) => field.value.as_deref().unwrap_or_default(),
                    // The core starts a new entry with it.
                    (None, Some(user)) if entry.is_none() && name == "UserName" => user,
                    _ => "",
                };
                fields.push(Field::new(name, original, secret, Kind::Text));
            }
            let expires = entry.as_ref().and_then(|e| e.expires_at);
            if let Some(e) = entry {
                stored = e.fields;
                tags = e.tags;
            }
            fields.push(Field::new(
                "Tags",
                &fields::tags_text(&fields::shown_tags(&tags)),
                false,
                Kind::Tags,
            ));
            fields.push(Field::new("Expires", &time(expires), false, Kind::Expires));
            for c in Custom::list(&stored) {
                let known = c.value.is_some();
                let value = c.value.unwrap_or_default();
                let kind = Kind::Custom {
                    from: c.from,
                    protected: c.protected,
                    known,
                };
                fields.push(Field::new(&c.name, &value, c.protected || !known, kind));
            }
        }
        Some(Self {
            target,
            fields,
            focus: 0,
            upgrade: info.needs_upgrade,
            weak: kpz_ffi::kdf_settings_weakness(info.kdf).is_some(),
            stored,
            tags,
        })
    }

    pub fn focused(&mut self) -> Option<&mut Field> {
        self.fields.get_mut(self.focus)
    }

    /// Add a custom field and go to it.
    pub fn add_field(&mut self, raw: &str, protected: bool) -> Result<(), &'static str> {
        let others: Vec<&str> = self.fields.iter().map(|f| f.name.as_str()).collect();
        let name = fields::clean_name(raw, &others)?;
        let kind = Kind::Custom {
            from: None,
            protected,
            known: true,
        };
        self.fields.push(Field::new(&name, "", protected, kind));
        self.focus = self.fields.len() - 1;
        Ok(())
    }

    /// Ctrl+D: mark a protected value or a custom field for removal, or take the mark away.
    pub fn toggle_removal(&mut self) {
        let Some(field) = self.fields.get_mut(self.focus) else {
            return;
        };
        match field.kind {
            Kind::Custom { from: None, .. } => {
                self.fields.remove(self.focus);
                self.focus = self.focus.min(self.fields.len().saturating_sub(1));
            }
            Kind::Custom { .. } => field.clear = !field.clear,
            _ if field.secret => field.clear = !field.clear,
            _ => {}
        }
    }

    /// Ctrl+T: protect a custom field or show it in the clear.
    pub fn toggle_protection(&mut self, r: &Reader) -> Result<(), &'static str> {
        const ONLY: &str = "Only custom fields can be protected or unprotected here";
        let id = match &self.target {
            Target::Entry(id) => Some(id.clone()),
            _ => None,
        };
        let field = self.focused().ok_or(ONLY)?;
        let Kind::Custom {
            from,
            protected,
            known,
        } = &mut field.kind
        else {
            return Err(ONLY);
        };
        if !*known {
            // The core stores name and value together, so the change needs the value.
            let (Some(id), Some(name)) = (id, from.clone()) else {
                return Err(ONLY);
            };
            let bytes = r
                .vault
                .reveal(id, name)
                .map(Zeroizing::new)
                .map_err(|_| "Cannot read that field")?;
            let value = std::str::from_utf8(&bytes).map_err(|_| "Cannot read that field")?;
            field.original = Zeroizing::new(value.to_owned());
            if field.input.value.is_empty() {
                field.input = Input::from(value);
            }
            *known = true;
        }
        *protected = !*protected;
        field.secret = *protected;
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        self.fields.iter().any(|f| {
            f.clear
                || *f.input.value != *f.original
                || match &f.kind {
                    Kind::Custom { from: None, .. } => true,
                    Kind::Custom {
                        from: Some(name),
                        protected,
                        ..
                    } => self
                        .stored
                        .iter()
                        .any(|s| &s.name == name && s.protected != *protected),
                    _ => false,
                }
        })
    }

    /// What to save. `lenient` (a draft while locking) leaves out what cannot be read.
    pub fn change(&self, lenient: bool) -> Result<Option<Change>, &'static str> {
        if !self.dirty() {
            return Ok(None);
        }
        if matches!(self.target, Target::Group(_) | Target::NewGroup(_)) {
            let name = self.fields.first().map_or("", |f| f.input.value.as_str());
            return Ok(Some(Change::Group(
                self.target.clone(),
                groups::clean_name(name)?,
            )));
        }
        let mut changes = Vec::new();
        let mut custom = Vec::new();
        for f in &self.fields {
            let changed = f.clear || *f.input.value != *f.original;
            match &f.kind {
                Kind::Text if changed => changes.push(EntryEdit::SetField {
                    name: f.name.clone(),
                    value: SecretString::new(if f.clear {
                        String::new()
                    } else {
                        f.input.value.to_string()
                    }),
                    protect: None,
                }),
                Kind::Tags if changed => match fields::tag_edit(&self.tags, &f.input.value) {
                    Ok(edit) => changes.extend(edit),
                    Err(_) if lenient => {}
                    Err(e) => return Err(e),
                },
                Kind::Expires if changed => match crate::dates::parse(&f.input.value) {
                    Ok(at) => changes.push(EntryEdit::SetExpiry {
                        expires_at: at.and_then(kpz_core::Timestamp::to_unix),
                    }),
                    Err(_) if lenient => {}
                    Err(e) => return Err(e),
                },
                Kind::Custom {
                    from,
                    protected,
                    known,
                } if !f.clear => custom.push(Custom {
                    name: f.name.clone(),
                    value: (*known || !f.input.value.is_empty()).then(|| f.input.value.clone()),
                    protected: *protected,
                    from: from.clone(),
                }),
                _ => {}
            }
        }
        changes.extend(fields::custom_edits(&self.stored, &custom)?);
        Ok((!changes.is_empty()).then(|| Change::Fields(self.target.clone(), changes)))
    }
}
