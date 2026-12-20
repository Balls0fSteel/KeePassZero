use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kpz_ffi::{EntryEdit, SecretString, desktop::FIELDS};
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

pub(super) struct Field {
    pub name: &'static str,
    pub original: String,
    pub secret: bool,
    pub clear: bool,
    pub input: Input,
}

pub(super) struct Form {
    pub target: Target,
    pub fields: Vec<Field>,
    pub focus: usize,
    pub upgrade: bool,
    pub weak: bool,
    pub unchecked_header: bool,
}

impl Form {
    pub fn new(r: &Reader, target: Target) -> Option<Self> {
        let info = r.vault.info().ok()?;
        let mut fields = Vec::new();
        if matches!(target, Target::Group(_) | Target::NewGroup(_)) {
            let original = match &target {
                Target::Group(id) => r.groups.iter().find(|g| &g.id == id)?.name.clone(),
                _ => String::new(),
            };
            fields.push(Field {
                name: "Group name",
                secret: false,
                clear: false,
                input: Input::from(&original),
                original,
            });
        } else {
            let entry = match &target {
                Target::Entry(id) => Some(r.vault.entry(id.clone()).ok()?),
                _ => None,
            };
            for name in FIELDS {
                let f = entry
                    .as_ref()
                    .and_then(|e| e.fields.iter().find(|field| field.name == name));
                let secret = name == "Password" || f.is_some_and(|field| field.sensitive);
                let original = f.and_then(|field| field.value.clone()).unwrap_or_default();
                fields.push(Field {
                    name,
                    secret,
                    clear: false,
                    input: Input::from(&original),
                    original,
                });
            }
        }
        Some(Self {
            target,
            fields,
            focus: 0,
            upgrade: info.needs_upgrade,
            weak: kpz_ffi::kdf_settings_weakness(info.kdf).is_some(),
            unchecked_header: info.missing_header_hash,
        })
    }
    pub fn dirty(&self) -> bool {
        self.fields
            .iter()
            .any(|f| f.clear || *f.input.value != f.original)
    }
    pub fn change(&self) -> Option<Change> {
        if matches!(self.target, Target::Group(_) | Target::NewGroup(_)) {
            let f = self.fields.first()?;
            return (*f.input.value != f.original)
                .then(|| Change::Group(self.target.clone(), f.input.value.to_string()));
        }
        let changes: Vec<_> = self
            .fields
            .iter()
            .filter(|f| f.clear || *f.input.value != f.original)
            .map(|f| EntryEdit::SetField {
                name: f.name.into(),
                value: SecretString::new(if f.clear {
                    String::new()
                } else {
                    f.input.value.to_string()
                }),
                protect: None,
            })
            .collect();
        (!changes.is_empty()).then(|| Change::Fields(self.target.clone(), changes))
    }
}
