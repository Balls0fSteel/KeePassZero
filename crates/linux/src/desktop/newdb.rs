//! A new database, and a new master key for the open one.
use super::*;
use crate::saving::{Change, Hardware};
use kpz_ffi::desktop::{keys, passgen};
use kpz_ffi::{NewVaultSettings, SaveOptions, Vault, YubiKeyOtp};
use kpz_store::StoreError;
use std::path::Path;
use zeroize::Zeroizing;

const EXISTS: &str = "That file already exists. Choose a new name.";
const WRITE_FAILED: &str =
    "Cannot write the new file. Choose a new name in a writable folder on a local drive.";
const FULL_PATH: &str = "Use Choose… or type a full path that starts with a slash.";
const INTERRUPTED: &str = "Interrupted. Try again.";
pub(super) const BUSY: &str = "Wait for the other save to finish.";
const LOSS: &str = "Nobody, including KeePassZero, can open the database if the password or the key file is lost. Keep a copy of the key file apart from the database.";

/// A dialog with a form that scrolls, a line for errors, and Cancel and the main button.
pub(super) struct Sheet {
    pub(super) win: gtk::Window,
    pub(super) status: gtk::Label,
    pub(super) ok: gtk::Button,
}

impl Sheet {
    /// What the main button does. The closure must not keep the window or the button.
    pub(super) fn on_ok(&self, ui: &Rc<Desktop>, act: impl Fn(&Rc<Desktop>, &gtk::Window) + 'static) {
        let (ui, win) = (Rc::downgrade(ui), self.win.downgrade());
        self.ok.connect_clicked(move |_| {
            if let (Some(ui), Some(win)) = (ui.upgrade(), win.upgrade()) {
                act(&ui, &win);
            }
        });
    }
}

/// The error line of a sheet; without a text it takes no room.
pub(super) fn say(status: &gtk::Label, text: &str) {
    status.set_text(text);
    status.set_visible(!text.is_empty());
}

/// A text that wraps, for notes in a form.
pub(super) fn note(text: &str) -> gtk::Label {
    let l = label(&text.replace("\r\n", "\n"), "dim-label");
    l.set_wrap(true);
    l.set_max_width_chars(56);
    l
}

/// An entry under its name.
pub(super) fn input(form: &gtk::Box, name: &str, text: &str) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_enable_undo(false);
    entry.set_text(text);
    entry.set_activates_default(true);
    named(form, name, &entry);
    entry
}

pub(super) fn named(form: &gtk::Box, name: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let part = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let title = label(name, "heading");
    title.set_mnemonic_widget(Some(widget));
    part.append(&title);
    part.append(widget);
    form.append(&part);
    part
}

/// A path that can be typed or chosen.
fn file_row(entry: &gtk::Entry, name: &str) -> (gtk::Box, gtk::Button) {
    entry.update_property(&[gtk::accessible::Property::Label(name)]);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    entry.set_hexpand(true);
    entry.set_activates_default(true);
    let choose = gtk::Button::with_label("Choose…");
    row.append(entry);
    row.append(&choose);
    (row, choose)
}

/// The password and key file part of both forms.
struct KeyForm {
    password: gtk::Entry,
    repeat: gtk::Entry,
    show: gtk::CheckButton,
    strength: gtk::Label,
    mode: gtk::DropDown,
    path: gtk::Entry,
}

fn secret_entry() -> gtk::Entry {
    let entry = gtk::Entry::with_buffer(&gtk::PasswordEntryBuffer::new());
    entry.set_enable_undo(false);
    entry.set_visibility(false);
    entry.set_input_purpose(gtk::InputPurpose::Password);
    entry.set_activates_default(true);
    entry
}

impl KeyForm {
    fn new(ui: &Rc<Desktop>, form: &gtk::Box, new: &str, key: Option<&Path>) -> Rc<Self> {
        let keys = Rc::new(Self {
            password: secret_entry(),
            repeat: secret_entry(),
            show: gtk::CheckButton::with_label("Show"),
            strength: label(passgen::empty_text(false), "dim-label"),
            mode: gtk::DropDown::from_strings(&["None", "Use an existing key file", "Create a new key file"]),
            path: gtk::Entry::new(),
        });
        named(form, new, &keys.password);
        named(form, "Repeat the password", &keys.repeat);
        keys.strength.set_wrap(true);
        keys.strength.set_max_width_chars(56);
        form.append(&keys.strength);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        keys.show.set_hexpand(true);
        row.append(&keys.show);
        let generate = gtk::Button::with_label("Generate Passphrase");
        row.append(&generate);
        form.append(&row);
        named(form, "Key file", &keys.mode);
        let (files, choose) = file_row(&keys.path, "Key file path");
        form.append(&files);

        let weak = Rc::downgrade(&keys);
        keys.show.connect_toggled(move |b| {
            if let Some(k) = weak.upgrade() {
                k.password.set_visibility(b.is_active());
                k.repeat.set_visibility(b.is_active());
            }
        });
        let weak = keys.strength.downgrade();
        keys.password.connect_changed(move |e| {
            let Some(strength) = weak.upgrade() else { return };
            let text = e.text();
            strength.set_text(&if text.is_empty() {
                passgen::empty_text(false).to_owned()
            } else {
                let bytes = SecretBytes::new(text.as_bytes().to_vec());
                passgen::strength_text(&kpz_ffi::estimate_strength(bytes))
            });
        });
        let weak = Rc::downgrade(&keys);
        generate.connect_clicked(move |_| {
            if let Some(k) = weak.upgrade() {
                k.generate();
            }
        });
        let (files, path) = (files.downgrade(), keys.path.downgrade());
        let update = move |mode: &gtk::DropDown| {
            if let (Some(files), Some(path)) = (files.upgrade(), path.upgrade()) {
                files.set_visible(mode.selected() != 0);
                path.set_placeholder_text(Some(if mode.selected() == 2 {
                    "Where to save the new key file"
                } else {
                    "The key file to use"
                }));
            }
        };
        if let Some(key) = key {
            keys.path.set_text(&key.to_string_lossy());
            keys.mode.set_selected(1);
        }
        update(&keys.mode);
        keys.mode.connect_selected_notify(update);
        let (ui, weak) = (Rc::downgrade(ui), Rc::downgrade(&keys));
        choose.connect_clicked(move |_| {
            let (Some(ui), Some(k)) = (ui.upgrade(), weak.upgrade()) else {
                return;
            };
            let (title, name) = if k.mode.selected() == 2 {
                ("Save New Key File", Some("Key file.keyx"))
            } else {
                ("Choose Key File", None)
            };
            let path = k.path.downgrade();
            ui.pick(title, name, None, move |_, chosen| {
                if let Some(path) = path.upgrade() {
                    path.set_text(&chosen.to_string_lossy());
                }
            });
        });
        keys
    }

    /// Words, because a master password is typed often. They are shown to be written down.
    fn generate(&self) {
        let words = passgen::Settings {
            passphrase: true,
            ..Default::default()
        };
        let made = words
            .profile()
            .ok()
            .and_then(|p| kpz_ffi::generate_password(p).ok());
        let text = made.as_ref().and_then(|b| std::str::from_utf8(b.as_bytes()).ok());
        let Some(text) = text else {
            self.strength.set_text("Cannot generate a password.");
            return;
        };
        self.password.set_text(text);
        self.repeat.set_text(text);
        self.show.set_active(true);
        // It is made of dictionary words on purpose: that is no weakness here.
        let mut strength = kpz_ffi::estimate_strength(SecretBytes::new(text.as_bytes().to_vec()));
        strength.weaknesses.clear();
        self.strength.set_text(&format!(
            "{}. Write it down before you go on.",
            passgen::strength_text(&strength)
        ));
    }

    fn check(&self, avoid: Option<&Path>, hardware: bool) -> Result<keys::KeyRequest, String> {
        let password = Zeroizing::new(self.password.text().to_string());
        let repeat = Zeroizing::new(self.repeat.text().to_string());
        let path = self.path.text();
        let mode = self.mode.selected() as usize;
        if mode != 0 && !path.trim().is_empty() && !Path::new(path.trim()).is_absolute() {
            return Err(FULL_PATH.into());
        }
        let fields = keys::KeyFields {
            password: &password,
            repeat: &repeat,
            mode,
            key_path: &path,
        };
        keys::check_key(&fields, avoid, hardware)
    }

    /// The new key file is on disk now: another try has to use that one.
    fn key_file_made(&self) {
        if self.mode.selected() == 2 {
            self.mode.set_selected(1);
        }
    }
}

/// What becomes of the hardware key with a new master key.
#[derive(Clone)]
struct Plan {
    name: &'static str,
    /// The slot to use from now on.
    slot: Option<u8>,
    /// The key that protects the database now stays.
    keep: bool,
}

impl Plan {
    /// The choices, the present state first. `current` is the slot in use.
    fn list(current: Option<u8>) -> Vec<Self> {
        let plan = |name, slot, keep| Self { name, slot, keep };
        match current {
            None => vec![
                plan("None", None, false),
                plan("YubiKey, slot 2 (usual)", Some(2), false),
                plan("YubiKey, slot 1", Some(1), false),
            ],
            slot => vec![
                plan("Keep the current key", slot, true),
                plan("Another YubiKey, slot 2 (usual)", Some(2), false),
                plan("Another YubiKey, slot 1", Some(1), false),
                plan("Remove the hardware key", None, false),
            ],
        }
    }

    /// Put the choice into a form. The result reads it.
    fn choose(form: &gtk::Box, current: Option<u8>) -> impl Fn() -> Option<Self> + 'static {
        let plans = Self::list(current);
        let names: Vec<_> = plans.iter().map(|p| p.name).collect();
        let choice = gtk::DropDown::from_strings(&names);
        named(form, "Hardware key", &choice);
        let about = note("");
        form.append(&about);
        let (text, list) = (about.downgrade(), plans.clone());
        let update = move |choice: &gtk::DropDown| {
            if let (Some(text), Some(plan)) = (text.upgrade(), list.get(choice.selected() as usize)) {
                say(&text, plan.note());
            }
        };
        update(&choice);
        choice.connect_selected_notify(update);
        move || plans.get(choice.selected() as usize).cloned()
    }

    fn note(&self) -> &'static str {
        match (self.slot, self.keep) {
            (None, _) => "",
            (_, true) => "Plug the key in. You may have to touch it more than once.",
            _ => {
                "Plug in only the key to use from now on. The slot needs an HMAC-SHA1 secret. You may have to touch the key more than once. If you lose it, nobody can open the database, so keep a second key with the same secret."
            }
        }
    }

    /// `None` when this build cannot use the slot.
    fn key(&self) -> Option<(Hardware, Option<u8>)> {
        let Some(slot) = self.slot else {
            return Some((Hardware::None, None));
        };
        let device = hwkey::key(slot)?;
        let hardware = if self.keep {
            Hardware::Keep(device)
        } else {
            Hardware::New(device)
        };
        Some((hardware, Some(slot)))
    }
}

/// A new database, already checked.
struct Request {
    path: PathBuf,
    name: String,
    key: keys::KeyRequest,
    device: Option<Arc<YubiKeyOtp>>,
}

fn check_new(
    path: &str,
    name: &str,
    root: &Path,
    form: &KeyForm,
    device: Option<Arc<YubiKeyOtp>>,
) -> Result<Request, String> {
    let path = keys::nonempty_path(path).ok_or("Choose the new database file.")?;
    if !path.is_absolute() {
        return Err(FULL_PATH.into());
    }
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kdbx")) {
        return Err("The file name must end in .kdbx.".into());
    }
    if keys::exists(&path) {
        return Err(EXISTS.into());
    }
    if !keys::folder_ok(&path) {
        return Err("The folder does not exist.".into());
    }
    if saving::recovery_path(root, &path) {
        return Err("Choose another folder. That one holds recovery copies.".into());
    }
    let name = keys::clean_name(name, &path)?;
    let key = form.check(Some(&path), device.is_some())?;
    Ok(Request {
        path,
        name,
        key,
        device,
    })
}

/// Runs on a worker. The file is read back and opened before it gets its name, and it never
/// replaces one. An error also says whether the new key file was already made.
fn create(request: Request, token: &Arc<CancelToken>) -> Result<(), (bool, &'static str)> {
    let made = matches!(request.key.key, keys::KeyChoice::Create(_));
    let (credentials, _) = keys::credentials(request.key).map_err(|e| (false, e))?;
    let fail = |text| (made, text);
    let settings = NewVaultSettings {
        name: request.name,
        cipher: None,
        kdf: None,
        compression: None,
    };
    let now = saving::now().map_err(|_| fail(WRITE_FAILED))?;
    let vault = match request.device {
        None => Vault::create(settings, credentials, now),
        Some(device) => Vault::create_with_hardware_key(settings, credentials, device, now),
    }
    .map_err(|_| fail("Cannot create a database with these credentials."))?;
    let bytes = vault
        .save(SaveOptions::default(), Some(token.clone()))
        .map_err(|e| fail(hwkey::describe(&e).unwrap_or("Cannot encrypt the new database.")))?;
    kpz_store::save_new(&request.path, &bytes, |readback| {
        vault.verify_saved(readback.to_vec(), Some(token.clone())).is_ok()
    })
    .map_err(|e| match e {
        StoreError::Exists => fail(EXISTS),
        _ => fail(WRITE_FAILED),
    })?;
    vault.lock();
    Ok(())
}

/// What to ask when a key has no password: what then opens the database, and the button.
fn no_password(request: &keys::KeyRequest, hardware: bool) -> Option<(&'static str, &'static str)> {
    if request.password.is_some() {
        return None;
    }
    Some(match (request.key == keys::KeyChoice::None, hardware) {
        (true, _) => ("hardware key", "Use Only the Hardware Key"),
        (false, true) => ("key file, the hardware key", "Use No Password"),
        (false, false) => ("key file", "Use Only the Key File"),
    })
}

impl Desktop {
    pub(super) fn sheet(
        self: &Rc<Self>,
        title: &str,
        size: (i32, i32),
        form: &gtk::Box,
        button: &str,
    ) -> Sheet {
        pad(form, 20);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&scroll(form));
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let status = label("", "error");
        status.set_wrap(true);
        status.set_max_width_chars(56);
        status.set_margin_top(12);
        status.set_margin_start(20);
        status.set_margin_end(20);
        status.set_visible(false);
        page.append(&status);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        pad(&bar, 12);
        bar.set_margin_end(20);
        bar.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        let ok = gtk::Button::with_label(button);
        ok.add_css_class("suggested-action");
        bar.append(&cancel);
        bar.append(&ok);
        page.append(&bar);
        let win = self.dialog(title, size, &page);
        win.set_default_widget(Some(&ok));
        let (ui, weak) = (Rc::downgrade(self), win.downgrade());
        cancel.connect_clicked(move |_| {
            if let (Some(ui), Some(win)) = (ui.upgrade(), weak.upgrade()) {
                ui.close_dialog(&win);
            }
        });
        Sheet { win, status, ok }
    }

    /// Run `then` for a checked key, after `question` when there is no password.
    fn accept_key(
        self: &Rc<Self>,
        win: &gtk::Window,
        question: Option<(&str, &str)>,
        then: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        let Some((what, button)) = question else {
            return then(self);
        };
        let weak = win.downgrade();
        self.ask(
            "Use no password?",
            &format!("Anyone who gets the {what} and the database can open it."),
            button,
            move |ui| {
                if weak.upgrade().is_some_and(|w| ui.dialogs.borrow().contains(&w)) {
                    then(ui);
                }
            },
        );
    }

    /// Hold the dialog and work on another thread. `done` does not run once the dialog is
    /// gone; `late` gets the result then.
    fn work<T: Send + 'static>(
        self: &Rc<Self>,
        win: &gtk::Window,
        job: impl FnOnce(&Arc<CancelToken>) -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, Option<T>) + 'static,
        late: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        win.set_sensitive(false);
        let token = Arc::new(CancelToken::new());
        let stop = token.clone();
        // Locking ends the key derivation.
        self.asking.borrow().connect_cancelled(move |_| stop.cancel());
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        let job = gio::spawn_blocking(move || job(&token));
        let (weak, win) = (Rc::downgrade(self), win.downgrade());
        glib::spawn_future_local(async move {
            let result = job.await.ok();
            drop(guard);
            let Some(ui) = weak.upgrade() else { return };
            let open = win
                .upgrade()
                .filter(|w| ui.dialogs.borrow().iter().any(|d| d == w));
            if let Some(win) = open {
                win.set_sensitive(true);
                done(&ui, result);
            } else if let Some(result) = result {
                late(&ui, result);
            }
        });
    }

    pub(super) fn new_database(self: &Rc<Self>) {
        let form = gtk::Box::new(gtk::Orientation::Vertical, 14);
        form.append(&note(&format!("Creates a new KDBX 4.1 database. {LOSS}")));
        if self.library.borrow().is_some() {
            form.append(&note("The open database locks when the new one is ready."));
        }
        let path = gtk::Entry::new();
        path.set_placeholder_text(Some("A new .kdbx name"));
        let (row, choose) = file_row(&path, "Database file");
        named(&form, "Database file", &row);
        let name = input(&form, "Database name", "");
        name.set_placeholder_text(Some("Blank: the file name"));
        let keys = KeyForm::new(self, &form, "Master password", None);
        let hardware = Plan::choose(&form, None);
        let sheet = self.sheet("New Database", (520, 760), &form, "Create");
        choose.grab_focus();

        let (ui, weak) = (Rc::downgrade(self), path.downgrade());
        choose.connect_clicked(move |_| {
            let Some(ui) = ui.upgrade() else { return };
            let weak = weak.clone();
            let kind = Some(("KeePass databases", "kdbx"));
            ui.pick(
                "Save New Database",
                Some("Passwords.kdbx"),
                kind,
                move |_, mut file| {
                    if file.extension().is_none() {
                        file.set_extension("kdbx");
                    }
                    if let Some(path) = weak.upgrade() {
                        path.set_text(&file.to_string_lossy());
                    }
                },
            );
        });
        let status = sheet.status.clone();
        sheet.on_ok(self, move |ui, win| {
            say(&status, "");
            let Some((device, slot)) = hardware().and_then(|plan| plan.key()) else {
                return say(&status, INTERRUPTED);
            };
            let device = match device {
                Hardware::None => None,
                Hardware::Keep(device) | Hardware::New(device) => Some(device),
            };
            let request = match check_new(&path.text(), &name.text(), &ui.root, &keys, device) {
                Ok(request) => request,
                Err(text) => return say(&status, &text),
            };
            let (keys, status, weak) = (keys.clone(), status.clone(), win.downgrade());
            let busy = status.clone();
            let question = no_password(&request.key, slot.is_some());
            ui.accept_key(win, question, move |ui| {
                let Some(win) = weak.upgrade() else { return };
                let (path, key) = (request.path.clone(), request.key.key.path());
                let done = move |ui: &Rc<Self>, result| match result {
                    Some(Ok(())) => {
                        ui.settings.borrow_mut().set_key_slot(&path, slot);
                        ui.slot.replace(Some((path.clone(), slot)));
                        ui.path.replace(Some(path));
                        ui.key.replace(key);
                        ui.lock();
                        ui.notify_locked("The new database is saved. Unlock it with its master key.");
                    }
                    Some(Err((made, text))) => {
                        if made {
                            keys.key_file_made();
                        }
                        say(&status, text);
                    }
                    None => say(&status, INTERRUPTED),
                };
                if slot.is_some() {
                    say(&busy, hwkey::TOUCH);
                }
                ui.work(
                    &win,
                    move |token| create(request, token),
                    done,
                    |ui, result| {
                        ui.notify_locked(match result {
                            Ok(()) => "The new database is saved. Open it to use it.",
                            Err(_) => "The new database was not created.",
                        });
                    },
                );
            });
        });
    }

    pub(super) fn change_key(self: &Rc<Self>) {
        if self.editable().is_none() {
            return;
        }
        let form = gtk::Box::new(gtk::Orientation::Vertical, 14);
        form.append(&note(
            "The database is saved with the new key at once. Older backups still open with the old key.",
        ));
        form.append(&note(LOSS));
        let current = self.key.borrow().clone();
        let keys = KeyForm::new(self, &form, "New master password", current.as_deref());
        let slot = (self.path.borrow().as_ref()).and_then(|path| self.slot(path));
        let keyed = self
            .library
            .borrow()
            .as_ref()
            .is_some_and(|l| saving::keyed(&l.reader.vault));
        let hardware = Plan::choose(&form, keyed.then_some(slot.unwrap_or(2)));
        let sheet = self.sheet("Change Master Key", (520, 680), &form, "Change");
        keys.password.grab_focus();
        let status = sheet.status.clone();
        sheet.on_ok(self, move |ui, win| {
            say(&status, "");
            let Some((device, slot)) = hardware().and_then(|plan| plan.key()) else {
                return say(&status, INTERRUPTED);
            };
            let request = match keys.check(None, slot.is_some()) {
                Ok(request) => request,
                Err(text) => return say(&status, &text),
            };
            let (keys, status, weak) = (keys.clone(), status.clone(), win.downgrade());
            let question = no_password(&request, slot.is_some());
            ui.accept_key(win, question, move |ui| {
                let Some(win) = weak.upgrade() else { return };
                let creates = matches!(request.key, keys::KeyChoice::Create(_));
                let done = move |ui: &Rc<Self>, result| match result {
                    Some(Ok((credentials, path))) => {
                        keys.key_file_made();
                        ui.save_key(&weak, status, Change::Key(credentials, device), (path, slot));
                    }
                    Some(Err(text)) => say(&status, text),
                    None => say(&status, INTERRUPTED),
                };
                ui.work(
                    &win,
                    move |_| keys::credentials(request),
                    done,
                    move |ui, result| {
                        if creates && result.is_ok() {
                            ui.notify_locked(
                                "The new key file is saved, but the master key was not changed.",
                            );
                        }
                    },
                );
            });
        });
    }

    fn save_key(
        self: &Rc<Self>,
        win: &glib::WeakRef<gtk::Window>,
        status: gtk::Label,
        change: Change,
        next: (Option<PathBuf>, Option<u8>),
    ) {
        let (win, shown) = (win.clone(), status.clone());
        // Also a save that ends after the app has locked leaves the right key file chosen.
        self.next_key.replace(Some(next));
        if matches!(&change, Change::Key(_, h) if !matches!(h, Hardware::None)) {
            say(&status, hwkey::TOUCH);
        }
        let started = self.commit(change, move |ui, outcome| match outcome {
            Ok(()) => {
                if let Some(win) = win.upgrade() {
                    ui.close_dialog(&win);
                }
                ui.say("The master key is changed. Older backups open with the old key.");
            }
            Err(text) => say(&shown, text),
        });
        if !started {
            self.next_key.take();
            say(&status, BUSY);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::reader::Reader;
    use crate::saving::tests::Scratch;

    type Test = Result<(), &'static str>;

    pub(in crate::desktop) fn until(condition: impl Fn() -> bool) {
        let start = Instant::now();
        while !condition() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "GTK operation timed out"
            );
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(in crate::desktop) fn all<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> Vec<T> {
        let mut found: Vec<T> = widget
            .upcast_ref::<gtk::Widget>()
            .clone()
            .downcast()
            .into_iter()
            .collect();
        let mut next = widget.first_child();
        while let Some(child) = next {
            found.extend(all(&child));
            next = child.next_sibling();
        }
        found
    }

    pub(in crate::desktop) fn click(widget: &impl IsA<gtk::Widget>, text: &str) -> Test {
        let buttons = all::<gtk::Button>(widget);
        let button = buttons.iter().find(|b| b.label().as_deref() == Some(text));
        button.ok_or("no such button")?.emit_clicked();
        Ok(())
    }

    /// The entry below this name.
    pub(in crate::desktop) fn entry(win: &gtk::Window, name: &str) -> Result<gtk::Entry, &'static str> {
        let title = all::<gtk::Label>(win).into_iter().find(|l| l.text() == name);
        let part = title.and_then(|l| l.parent()).ok_or("no such field")?;
        all::<gtk::Entry>(&part).into_iter().next().ok_or("no such entry")
    }

    pub(in crate::desktop) fn shows(widget: &impl IsA<gtk::Widget>, text: &str) -> bool {
        all::<gtk::Label>(widget)
            .iter()
            .any(|l| l.is_visible() && l.text().contains(text))
    }

    pub(in crate::desktop) fn front(ui: &Desktop) -> Result<gtk::Window, &'static str> {
        ui.dialogs.borrow().last().cloned().ok_or("no dialog")
    }

    pub(in crate::desktop) fn unlocked(
        app: &gtk::Application,
        s: &Scratch,
    ) -> Result<Rc<Desktop>, &'static str> {
        let ui = Desktop::with_root(app, Some(s.db.clone()), s.root.join("r"), None);
        ui.unlock(s.db.clone(), SecretBytes::new(b"demopass".to_vec()));
        until(|| ui.pending.borrow().is_none());
        assert!(ui.library.borrow().is_some());
        Ok(ui)
    }

    fn opens(path: &Path, key: Option<&Path>, password: &[u8]) -> bool {
        let password = SecretBytes::new(password.to_vec());
        Reader::open(path, key, password, Arc::new(CancelToken::new())).is_ok()
    }

    /// Answer the question that is open.
    fn answer(text: &str) -> Test {
        let find = || {
            gtk::Window::list_toplevels()
                .iter()
                .flat_map(all::<gtk::Button>)
                .find(|b| b.label().as_deref() == Some(text))
        };
        until(|| find().is_some());
        find().ok_or("no question")?.emit_clicked();
        Ok(())
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Test {
        let s = Scratch::new()?;
        let folder = s.db.parent().ok_or("no folder")?.to_owned();
        let (path, key) = (folder.join("New.kdbx"), folder.join("New.keyx"));
        // Without an open database every problem shows in the dialog.
        let ui = Desktop::with_root(app, None, s.root.join("r"), None);
        ui.new_database();
        let win = front(&ui)?;
        let file = entry(&win, "Database file")?;
        for (typed, problem) in [
            ("", "Choose the new database file"),
            ("New.kdbx", "full path"),
            (&*folder.join("New.txt").to_string_lossy(), "must end in .kdbx"),
            (&*s.db.to_string_lossy(), "already exists"),
            (&*folder.join("no/New.kdbx").to_string_lossy(), "folder does not"),
            (&*path.to_string_lossy(), "Enter a password"),
        ] {
            file.set_text(typed);
            click(&win, "Create")?;
            assert!(shows(&win, problem));
        }
        let password = entry(&win, "Master password")?;
        let repeat = entry(&win, "Repeat the password")?;
        password.set_text("one");
        repeat.set_text("two");
        click(&win, "Create")?;
        assert!(shows(&win, "The two passwords differ") && shows(&win, "Strength:"));
        click(&win, "Generate Passphrase")?;
        assert!(password.text().len() > 20 && password.text() == repeat.text());
        assert!(gtk::prelude::EntryExt::is_visible(&password) && shows(&win, "Write it down"));
        password.set_text("made here");
        repeat.set_text("made here");
        let mode = all::<gtk::DropDown>(&win)
            .into_iter()
            .next()
            .ok_or("no key file choice")?;
        mode.set_selected(2);
        let key_path = all::<gtk::Entry>(&win).pop().ok_or("no key path")?;
        key_path.set_text(&key.to_string_lossy());
        click(&win, "Create")?;
        assert!(!win.is_sensitive());
        until(|| ui.dialogs.borrow().is_empty());
        assert!(password.text().is_empty() && key_path.text().is_empty());
        assert!(opens(&path, Some(&key), b"made here") && !opens(&path, None, b"made here"));
        assert!(*ui.path.borrow() == Some(path.clone()) && *ui.key.borrow() == Some(key.clone()));
        ui.unlock(path.clone(), SecretBytes::new(b"made here".to_vec()));
        until(|| ui.pending.borrow().is_none());
        assert!(ui.library.borrow().is_some());

        // The key file in use is offered again; a blank password is a question.
        ui.change_key();
        let win = front(&ui)?;
        assert!(all::<gtk::DropDown>(&win).iter().any(|m| m.selected() == 1));
        click(&win, "Change")?;
        answer("Use Only the Key File")?;
        until(|| ui.dialogs.borrow().is_empty());
        assert!(opens(&path, Some(&key), b"") && !opens(&path, Some(&key), b"made here"));
        ui.change_key();
        let win = front(&ui)?;
        for name in ["New master password", "Repeat the password"] {
            entry(&win, name)?.set_text("no key file");
        }
        let mode = all::<gtk::DropDown>(&win)
            .into_iter()
            .next()
            .ok_or("no key file choice")?;
        mode.set_selected(0);
        click(&win, "Change")?;
        until(|| ui.dialogs.borrow().is_empty());
        assert!(opens(&path, None, b"no key file") && ui.key.borrow().is_none());

        // A database that needs a hardware key from the start.
        let plug = crate::hwkey::fake::Plug::new(false);
        hwkey::TEST.set(Some(plug.clone()));
        ui.new_database();
        let win = front(&ui)?;
        let keyed = folder.join("Keyed.kdbx");
        entry(&win, "Database file")?.set_text(&keyed.to_string_lossy());
        all::<gtk::DropDown>(&win)
            .pop()
            .ok_or("no hardware choice")?
            .set_selected(1);
        click(&win, "Create")?;
        answer("Use Only the Hardware Key")?;
        until(|| ui.dialogs.borrow().is_empty());
        assert!(!opens(&keyed, None, b"") && ui.slot(&keyed) == Some(2));
        ui.unlock(keyed, SecretBytes::new(Vec::new()));
        until(|| ui.pending.borrow().is_none());
        assert!(ui.library.borrow().is_some());
        ui.lock();
        hwkey::TEST.set(None);

        // An unusual cost is asked about, and Yes goes on without asking for the password.
        let costly = folder.join("Costly.kdbx");
        std::fs::write(&costly, crate::reader::tests::costly()?).map_err(|_| "no file")?;
        ui.unlock(costly, SecretBytes::new(b"any".to_vec()));
        until(|| ui.pending.borrow().is_none());
        assert!(ui.library.borrow().is_none());
        answer("Unlock Anyway")?;
        until(|| ui.pending.borrow().is_some());
        ui.lock();
        until(|| ui.pending.borrow().is_none());
        ui.path.replace(Some(path.clone()));

        // The key of a database cannot be a database: its next save would change the key.
        let fields = keys::KeyFields {
            password: "",
            repeat: "",
            mode: 1,
            key_path: &path.to_string_lossy(),
        };
        assert!(keys::check_key(&fields, None, false).is_err());

        // Locking stops a creation and wipes the form.
        ui.new_database();
        let win = front(&ui)?;
        let password = entry(&win, "Master password")?;
        let second = folder.join("Second.kdbx");
        entry(&win, "Database file")?.set_text(&second.to_string_lossy());
        password.set_text("never");
        entry(&win, "Repeat the password")?.set_text("never");
        click(&win, "Create")?;
        ui.lock();
        assert!(ui.dialogs.borrow().is_empty() && password.text().is_empty());
        until(|| {
            ui.notice
                .upgrade()
                .is_some_and(|n| n.text().contains("new database"))
        });
        assert!(!second.exists() && *ui.path.borrow() == Some(path));
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
