//! Small forms: a path, a new field, the generator, settings, a master key. Each checks its
//! input with the rules the desktop apps share, then asks or saves.
use super::{App, Input, Outcome, Page, Then};
use kpz_ffi::{
    CancelToken, EntryEdit, KdfSettings, NewVaultSettings, SaveOptions, SecretBytes, Vault,
    desktop::{
        attachments, dbsettings, keys,
        looks::{BACKUPS_MAX, BACKUPS_MIN},
        otpsetup, passgen, transfer,
    },
};
use kpz_linux::{reader::Reader, saving::Change};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) enum Kind {
    /// A custom field for the entry form.
    FieldName,
    Generator,
    Settings {
        current: Box<dbsettings::Current>,
        warned: Option<KdfSettings>,
    },
    Key,
    Create,
    Import,
    Csv,
    Attach(String),
    SaveAttachment {
        id: String,
        name: String,
    },
    /// `replace`: the entry has a code.
    Code {
        id: String,
        replace: bool,
    },
    /// The app's own settings, shared with the GTK app.
    Preferences,
}

pub(super) enum Cell {
    Text {
        input: Input,
        secret: bool,
        hint: &'static str,
    },
    Choice {
        options: &'static [&'static str],
        at: usize,
    },
}

pub(super) struct Sheet {
    pub kind: Kind,
    pub rows: Vec<(&'static str, Cell)>,
    pub focus: usize,
    pub notes: Vec<String>,
}

const YES_NO: &[&str] = &["Yes", "No"];
const KEY_FILE: &[&str] = &["No key file", "Use an existing file", "Make a new file"];
const EXISTS: &str = "That file already exists. Choose a new name.";
const LOST_KEY: &str =
    "Nobody, including VaultBadger, can open the database if the password or the key file is lost.";

const NO_PASSWORD: [&str; 2] = [
    "Use no password?",
    "Anyone who gets the key file and the database can open it.",
];

/// A new database, already checked.
pub(super) struct New {
    path: PathBuf,
    name: String,
    key: keys::KeyRequest,
    /// The path and key file for the unlock form.
    login: [String; 2],
}

fn text(name: &'static str, value: &str, hint: &'static str) -> (&'static str, Cell) {
    let input = Input::from(value);
    (
        name,
        Cell::Text {
            input,
            secret: false,
            hint,
        },
    )
}
fn secret(name: &'static str) -> (&'static str, Cell) {
    let input = Input::default();
    (
        name,
        Cell::Text {
            input,
            secret: true,
            hint: "",
        },
    )
}
fn choice(name: &'static str, options: &'static [&'static str], at: usize) -> (&'static str, Cell) {
    (name, Cell::Choice { options, at })
}
fn yes(name: &'static str, on: bool) -> (&'static str, Cell) {
    choice(name, YES_NO, usize::from(!on))
}

impl Sheet {
    /// `key`: the key file of the open database, or blank.
    pub fn new(kind: Kind, generator: &passgen::Settings, key: &str) -> Self {
        let mut notes: Vec<String> = Vec::new();
        let rows = match &kind {
            Kind::FieldName => vec![text("Field name", "", ""), yes("Protected", false)],
            Kind::Generator => {
                let g = generator;
                notes.push("Fills the field hidden. Show it after saving with p or c.".into());
                vec![
                    choice("Kind", &["Characters", "Words"], usize::from(g.passphrase)),
                    text("Length", &g.length.to_string(), ""),
                    yes("a-z", g.lower),
                    yes("A-Z", g.upper),
                    yes("0-9", g.digits),
                    yes("Symbols", g.symbols),
                    yes("No lookalikes", g.lookalikes),
                    text("Words", &g.words.to_string(), ""),
                    text("Separator", &g.separator, ""),
                    yes("Capitalize", g.capitalize),
                    yes("Add a digit", g.add_digit),
                ]
            }
            Kind::Settings { current, .. } => {
                let (s, kdf) = (&current.settings, dbsettings::kdf_text(&current.kdf));
                let items = u32::try_from(s.history_max_items)
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                if let Some(weak) = kpz_ffi::kdf_settings_weakness(current.kdf) {
                    notes.push(dbsettings::weakness_text(weak).into());
                }
                notes.push("Change the numbers when you change the derivation. Memory and lanes are for Argon2 only.".into());
                vec![
                    text("Name", &s.name, ""),
                    text("Description", &s.description, ""),
                    text("Default user", &s.default_user_name, ""),
                    yes("Recycle bin", s.recycle_bin_enabled),
                    text("Versions kept", &items, " No limit"),
                    text(
                        "History MiB",
                        &dbsettings::history_size_text(s.history_max_size),
                        " No limit",
                    ),
                    choice(
                        "Cipher",
                        &dbsettings::CIPHER_NAMES,
                        dbsettings::cipher_index(current.cipher),
                    ),
                    choice("Derivation", &dbsettings::KDF_NAMES, kdf.kind),
                    text("Memory MiB", &kdf.memory_mib, ""),
                    text("Rounds", &kdf.rounds, ""),
                    text("Lanes", &kdf.lanes, ""),
                ]
            }
            Kind::Key => {
                notes.push(LOST_KEY.into());
                vec![
                    secret("New password"),
                    secret("Repeat"),
                    choice("Key file", KEY_FILE, usize::from(!key.is_empty())),
                    text("Key file path", key, " Only with a key file"),
                ]
            }
            Kind::Create => {
                notes.push(LOST_KEY.into());
                vec![
                    text("New file", "", " Path of the new database"),
                    text("Name", "", " The file name"),
                    secret("Password"),
                    secret("Repeat"),
                    choice("Key file", KEY_FILE, 0),
                    text("Key file path", "", " Only with a key file"),
                ]
            }
            Kind::Import => {
                notes.push("CSV, Bitwarden JSON or 1Password 1PUX. You see a summary first.".into());
                vec![text("Exported file", "", " Path to file")]
            }
            Kind::Csv => {
                notes.push("The exported file is NOT encrypted.".into());
                vec![text("New CSV file", "", " Destination path")]
            }
            Kind::Attach(_) => vec![text("File to add", "", " Path to file, up to 16 MiB")],
            Kind::SaveAttachment { name, .. } => {
                vec![text(
                    "New file",
                    &attachments::suggested_file_name(name),
                    " Destination path",
                )]
            }
            // Filled from the settings by `open_sheet`.
            Kind::Preferences => Vec::new(),
            Kind::Code { replace, .. } => {
                notes.push("Paste the otpauth:// link or the setup key the site shows.".into());
                let mut rows = vec![secret("Link or key")];
                if *replace {
                    rows.insert(0, choice("Action", &["Replace the code", "Remove the code"], 0));
                }
                rows
            }
        };
        Self {
            kind,
            rows,
            focus: 0,
            notes,
        }
    }

    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::FieldName => "New field",
            Kind::Generator => "Generate password",
            Kind::Settings { .. } => "Database settings",
            Kind::Key => "Change master key",
            Kind::Create => "New database",
            Kind::Import => "Import",
            Kind::Csv => "Export CSV",
            Kind::Attach(_) => "Add attachment",
            Kind::SaveAttachment { .. } => "Save attachment",
            Kind::Code { .. } => "One-time code",
            Kind::Preferences => "Preferences",
        }
    }

    pub fn text(&self, name: &str) -> &str {
        match self.rows.iter().find(|r| r.0 == name) {
            Some((_, Cell::Text { input, .. })) => &input.value,
            _ => "",
        }
    }
    fn at(&self, name: &str) -> usize {
        match self.rows.iter().find(|r| r.0 == name) {
            Some((_, Cell::Choice { at, .. })) => *at,
            _ => 0,
        }
    }
    fn yes(&self, name: &str) -> bool {
        self.at(name) == 0
    }

    /// Left, right and space on a choice. `false` when the focused line is a text.
    pub fn turn(&mut self, forward: bool) -> bool {
        let Some((_, Cell::Choice { options, at })) = self.rows.get_mut(self.focus) else {
            return false;
        };
        let n = options.len();
        *at = (*at + if forward { 1 } else { n - 1 }) % n;
        true
    }

    pub fn use_existing_key(&mut self) {
        if let Some((_, Cell::Choice { at, .. })) = self.rows.iter_mut().find(|r| r.0 == "Key file") {
            *at = 1;
        }
    }

    pub fn generator(&self) -> Result<passgen::Settings, &'static str> {
        let number = |name| passgen::number(self.text(name)).ok_or("Enter whole numbers.");
        Ok(passgen::Settings {
            passphrase: self.at("Kind") == 1,
            length: number("Length")?,
            lower: self.yes("a-z"),
            upper: self.yes("A-Z"),
            digits: self.yes("0-9"),
            symbols: self.yes("Symbols"),
            lookalikes: self.yes("No lookalikes"),
            words: number("Words")?,
            separator: self.text("Separator").to_owned(),
            capitalize: self.yes("Capitalize"),
            add_digit: self.yes("Add a digit"),
        })
    }

    fn path(&self, name: &str) -> Result<PathBuf, &'static str> {
        absolute(self.text(name)).ok_or("Enter a path first.")
    }

    /// The password pair and the key file choice, checked.
    fn key(&self, password: &str, avoid: Option<&Path>) -> Result<keys::KeyRequest, String> {
        let path = absolute(self.text("Key file path"));
        let path = match &path {
            Some(p) => p.to_str().ok_or("Paths must be UTF-8.")?,
            None => "",
        };
        keys::check_key(
            &keys::KeyFields {
                password: self.text(password),
                repeat: self.text("Repeat"),
                mode: self.at("Key file"),
                key_path: path,
            },
            avoid,
            false,
        )
    }
}

fn absolute(text: &str) -> Option<PathBuf> {
    std::path::absolute(keys::nonempty_path(text)?).ok()
}

/// Make a new database file and open it. A worker calls it.
fn create(
    path: &Path,
    name: String,
    key: keys::KeyRequest,
    root: &Path,
    token: Arc<CancelToken>,
) -> Result<Reader, &'static str> {
    const FAILED: &str = "Cannot create the database. Choose a new file in a writable folder.";
    let password = key
        .password
        .clone()
        .unwrap_or_else(|| SecretBytes::new(Vec::new()));
    let (credentials, key_file) = keys::credentials(key)?;
    let settings = NewVaultSettings {
        name,
        cipher: None,
        kdf: None,
        compression: None,
    };
    let vault = Vault::create(settings, credentials, super::now()).map_err(|_| FAILED)?;
    let bytes = vault.save(SaveOptions::default(), None).map_err(|_| FAILED)?;
    let id =
        kpz_store::save_new(path, &bytes, |b| vault.verify_saved(b.to_vec(), None).is_ok()).map_err(|e| {
            match e {
                kpz_store::StoreError::Exists => EXISTS,
                _ => FAILED,
            }
        })?;
    // Without a checkpoint the first unlock makes one.
    let _ = crate::write::remember_new(path, &bytes, &id);
    vault.lock();
    Reader::open_live(path, key_file.as_deref(), password, token, root)
}

impl App {
    pub(super) fn open_sheet(&mut self, kind: Kind) {
        let key = self.login.get(1).map_or("", |k| k.value.as_str());
        let mut sheet = Sheet::new(kind, &self.generator, key);
        if matches!(sheet.kind, Kind::Preferences) {
            self.settings.refresh();
            let s = &self.settings;
            sheet.rows = vec![
                text("Lock after", &s.idle.unwrap_or(0).to_string(), ""),
                text("Clear clipboard", &s.clipboard.to_string(), ""),
                yes("Recent files", s.remember),
                text("Backups to keep", &s.backups.to_string(), ""),
                yes("Search hidden", s.search_hidden),
            ];
            sheet.notes = vec![
                "Lock after: minutes without a key or click, 0 for never. Clear clipboard: seconds, 5 to 600."
                    .into(),
                "Recent files keeps where databases are, never a password or key file.".into(),
                "Backups to keep: 1 to 100 of each database. Search hidden: also in passwords and other protected fields."
                    .into(),
                "The GTK app uses the same settings.".into(),
            ];
        }
        self.sheet = Some(sheet);
        self.go(Page::Sheet);
    }

    pub(super) fn create(&mut self, new: New) {
        let New {
            path,
            name,
            key,
            login,
        } = new;
        let token = Arc::new(CancelToken::new());
        self.cancel = Some(token.clone());
        let root = self.root.clone();
        self.work("Creating and verifying...", move || {
            Outcome::Open(create(&path, name, key, &root, token), Some(login))
        });
    }

    pub(super) fn close_sheet(&mut self) {
        self.sheet = None;
        self.page = if self.form.is_some() {
            Page::Edit
        } else if self.list.is_some() {
            Page::List
        } else if self.reader.is_some() {
            self.back
        } else {
            Page::Login
        };
    }

    pub(super) fn submit_sheet(&mut self) {
        let Some(mut sheet) = self.sheet.take() else {
            return;
        };
        let result = self.run_sheet(&mut sheet);
        // Kept until the change is saved, so that a failure can be corrected.
        self.sheet = Some(sheet);
        match result {
            Ok(true) => self.close_sheet(),
            Ok(false) => {}
            Err(message) => self.message = message.into(),
        }
    }

    /// `true`: done with the sheet.
    fn run_sheet(&mut self, sheet: &mut Sheet) -> Result<bool, String> {
        match &sheet.kind {
            Kind::Preferences => return self.change_preferences(sheet),
            Kind::FieldName => {
                let form = self.form.as_mut().ok_or("")?;
                form.add_field(sheet.text("Field name"), sheet.yes("Protected"))?;
                return Ok(true);
            }
            Kind::Generator => {
                let settings = sheet.generator()?;
                let made = kpz_ffi::generate_password(settings.profile()?)
                    .map_err(|_| "Cannot generate a password with these settings.")?;
                let value =
                    std::str::from_utf8(made.as_bytes()).map_err(|_| "Cannot generate a password.")?;
                let field = self.form.as_mut().and_then(|f| f.focused()).ok_or("")?;
                field.clear = false;
                field.input = Input::from(value);
                self.generator = settings;
                self.message = "New password in the form. Ctrl+S saves it.".into();
                return Ok(true);
            }
            Kind::Create => {
                let mut path = sheet.path("New file")?;
                if path.extension().is_none() {
                    path.set_extension("kdbx");
                }
                if keys::exists(&path) {
                    return Err(EXISTS.into());
                }
                if !keys::folder_ok(&path) {
                    return Err("The folder for the new database does not exist.".into());
                }
                let name = keys::clean_name(sheet.text("Name"), &path)?;
                let key = sheet.key("Password", Some(&path))?;
                let shown = |p: &Path| p.to_str().map(str::to_owned).ok_or("Paths must be UTF-8.");
                let login = [
                    shown(&path)?,
                    key.key.path().map(|p| shown(&p)).transpose()?.unwrap_or_default(),
                ];
                let ask = key.password.is_none();
                let new = New {
                    path,
                    name,
                    key,
                    login,
                };
                if ask {
                    self.ask(NO_PASSWORD, Then::Create(Box::new(new)));
                } else {
                    self.create(new);
                }
            }
            Kind::Key => {
                let r = self.reader.as_ref().ok_or("")?;
                let request = sheet.key("New password", Some(&r.source.path))?;
                let mut lines = vec!["Change the master key?"];
                if request.password.is_none() {
                    lines.extend(NO_PASSWORD);
                }
                let used = self.login.get(1).is_some_and(|k| !k.value.is_empty());
                if used && request.key == keys::KeyChoice::None {
                    lines.push("Stop using the key file?");
                    lines.push("Afterwards the new password alone opens the database.");
                }
                lines.push("Backups and Recover copies made until now still open with the old one.");
                lines.extend(self.upgrade_lines());
                self.ask(lines, Then::Key(request));
            }
            Kind::Settings { .. } => return self.change_settings(sheet),
            Kind::Import => {
                let path = sheet.path("Exported file")?;
                if !path.is_file() {
                    return Err(attachments::UNREADABLE.into());
                }
                let vault = self.reader.as_ref().ok_or("")?.vault.clone();
                self.work("Reading the exported file...", move || {
                    Outcome::Import(transfer::read(&path, &vault, super::now()))
                });
            }
            Kind::Csv => {
                let path = sheet.path("New CSV file")?;
                if keys::exists(&path) {
                    return Err(transfer::EXISTS.into());
                }
                self.ask([transfer::EXPORT_WARNING], Then::Csv(path));
            }
            Kind::Attach(id) => {
                let path = sheet.path("File to add")?;
                if !path.is_file() {
                    return Err(attachments::UNREADABLE.into());
                }
                let name = attachments::name_for(&path)?;
                let vault = &self.reader.as_ref().ok_or("")?.vault;
                let entry = vault.entry(id.clone()).map_err(|_| "Cannot read this entry")?;
                attachments::check_new(&entry.attachments, &name)?;
                let mut data = attachments::read_bounded(&path, attachments::LIMIT)?;
                let edit = EntryEdit::SetAttachment {
                    name,
                    data: SecretBytes::new(std::mem::take(&mut *data)),
                    protected: false,
                };
                self.propose(Change::Edit(id.clone(), vec![edit]), []);
            }
            Kind::SaveAttachment { id, name } => {
                let path = sheet.path("New file")?;
                if keys::exists(&path) {
                    return Err(EXISTS.into());
                }
                let then = Then::Attachment {
                    id: id.clone(),
                    name: name.clone(),
                    path,
                };
                self.ask([attachments::WARNING], then);
            }
            Kind::Code { id, replace } => {
                const KEPT: &str = "The old code stays in the entry history.";
                if *replace && sheet.at("Action") == 1 {
                    self.propose(
                        Change::Edit(id.clone(), vec![EntryEdit::RemoveOneTimeCode]),
                        ["Remove the one-time code?", KEPT],
                    );
                    return Ok(false);
                }
                let uri = otpsetup::read(sheet.text("Link or key"))?.uri;
                let change = Change::Edit(id.clone(), vec![EntryEdit::SetOneTimeCode { uri }]);
                if *replace {
                    self.propose(change, ["Replace the one-time code?", KEPT]);
                } else {
                    self.propose(change, []);
                }
            }
        }
        Ok(false)
    }

    fn change_preferences(&mut self, sheet: &Sheet) -> Result<bool, String> {
        let number = |name| sheet.text(name).trim().parse::<u32>().ok();
        // The ranges the settings file takes.
        let idle = number("Lock after")
            .filter(|n| *n <= 720)
            .ok_or("Lock after takes 0 to 720 minutes.")?;
        let clipboard = number("Clear clipboard")
            .filter(|n| (5..=600).contains(n))
            .ok_or("Clear clipboard takes 5 to 600 seconds.")?;
        let remember = sheet.yes("Recent files");
        let backups = number("Backups to keep")
            .filter(|n| (BACKUPS_MIN..=BACKUPS_MAX).contains(n))
            .ok_or("Backups to keep takes 1 to 100.")?;
        let search_hidden = sheet.yes("Search hidden");
        let search_changed = search_hidden != self.settings.search_hidden;
        let saved = self.settings.change(|s| {
            s.idle = (idle > 0).then_some(idle);
            s.clipboard = clipboard;
            s.remember = remember;
            s.backups = backups;
            s.search_hidden = search_hidden;
        });
        if search_changed {
            let row = self.row().map(|e| e.id.clone());
            self.filter();
            self.selected = row
                .and_then(|row| self.hits.iter().position(|e| e.id == row))
                .unwrap_or(0);
        }
        if remember {
            self.remember_opened();
        }
        self.close_sheet();
        self.message = if saved {
            "Preferences saved".into()
        } else {
            "Could not save the preferences. They count until you quit.".into()
        };
        Ok(false)
    }

    fn change_settings(&mut self, sheet: &mut Sheet) -> Result<bool, String> {
        let Kind::Settings { current, .. } = &sheet.kind else {
            return Ok(true);
        };
        let change = dbsettings::build(
            current,
            &dbsettings::Fields {
                name: sheet.text("Name"),
                description: sheet.text("Description"),
                user_name: sheet.text("Default user"),
                recycle_bin: sheet.yes("Recycle bin"),
                history_items: sheet.text("Versions kept"),
                history_size_mib: sheet.text("History MiB"),
                kdf: sheet.at("Derivation"),
                memory_mib: sheet.text("Memory MiB"),
                rounds: sheet.text("Rounds"),
                lanes: sheet.text("Lanes"),
                cipher: sheet.at("Cipher"),
            },
        )?;
        if change.settings == current.settings && change.kdf.is_none() && change.cipher.is_none() {
            return Err("Nothing changed".into());
        }
        if let Kind::Settings { current, warned } = &mut sheet.kind {
            dbsettings::weak_gate(warned, &current.kdf, change.kdf.as_ref())?;
        }
        self.propose(Change::Settings(change), []);
        Ok(false)
    }
}
