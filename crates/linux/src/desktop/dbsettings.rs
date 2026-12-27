//! Database settings: name, recycle bin, history limits, cipher and key derivation.
use super::newdb::{BUSY, input, named, note, say};
use super::*;
use crate::saving::Change;
use kpz_ffi::KdfSettings;
use kpz_ffi::desktop::dbsettings::{
    CIPHER_NAMES, Current, Fields, KDF_NAMES, SettingsChange, build, cipher_index, history_size_text,
    kdf_note, kdf_text, weak_gate,
};

const AES: u32 = 2;

struct Form {
    current: Current,
    /// The weak numbers the form has already warned about.
    warned: RefCell<Option<KdfSettings>>,
    name: gtk::Entry,
    description: gtk::Entry,
    user_name: gtk::Entry,
    recycle_bin: gtk::Switch,
    history_items: gtk::Entry,
    history_size: gtk::Entry,
    cipher: gtk::DropDown,
    kdf: gtk::DropDown,
    memory: gtk::Entry,
    rounds: gtk::Entry,
    lanes: gtk::Entry,
}

impl Form {
    fn new(form: &gtk::Box, current: Current) -> Rc<Self> {
        let s = &current.settings;
        let numbers = kdf_text(&current.kdf);
        let card = look::section(form, "Database");
        let name = input(&card, "Database name", &s.name);
        let description = input(&card, "Description", &s.description);
        let user_name = input(&card, "Default username for new entries", &s.default_user_name);
        let card = look::section(form, "Recycle bin and history");
        let recycle_bin = gtk::Switch::builder().active(s.recycle_bin_enabled).build();
        look::setting(
            &card,
            "Move deleted entries to the recycle bin",
            "",
            Some(recycle_bin.upcast_ref()),
        );
        let items = if s.history_max_items < 0 {
            String::new()
        } else {
            s.history_max_items.to_string()
        };
        let history_items = input(&card, "Versions kept per entry", &items);
        let size = history_size_text(s.history_max_size);
        let history_size = input(&card, "History size per entry (MiB)", &size);
        form.append(&note("Leave a limit blank for no limit."));
        let card = look::section(form, "Encryption");
        let cipher = gtk::DropDown::from_strings(&CIPHER_NAMES);
        cipher.set_selected(cipher_index(current.cipher) as u32);
        named(&card, "Encryption cipher", &cipher);
        let kdf = gtk::DropDown::from_strings(&KDF_NAMES);
        kdf.set_selected(numbers.kind as u32);
        named(&card, "Key derivation function", &kdf);
        let memory = input(&card, "Argon2 memory (MiB)", &numbers.memory_mib);
        let rounds = input(&card, "Argon2 iterations", &numbers.rounds);
        let lanes = input(&card, "Argon2 parallelism", &numbers.lanes);
        form.append(&note(&kdf_note(&current.kdf)));
        // AES-KDF has neither memory nor parallelism.
        let argon = [memory.downgrade(), lanes.downgrade()];
        let title = rounds
            .parent()
            .and_then(|p| p.first_child())
            .and_downcast::<gtk::Label>()
            .map(|l| l.downgrade());
        let update = move |kdf: &gtk::DropDown| {
            if let Some(title) = title.as_ref().and_then(|t| t.upgrade()) {
                title.set_text(if kdf.selected() == AES {
                    "AES-KDF rounds"
                } else {
                    "Argon2 iterations"
                });
            }
            for entry in &argon {
                if let Some(part) = entry.upgrade().and_then(|e| e.parent()) {
                    part.set_visible(kdf.selected() != AES);
                }
            }
        };
        update(&kdf);
        kdf.connect_selected_notify(update);
        Rc::new(Self {
            current,
            warned: RefCell::default(),
            name,
            description,
            user_name,
            recycle_bin,
            history_items,
            history_size,
            cipher,
            kdf,
            memory,
            rounds,
            lanes,
        })
    }

    /// `None`: nothing changed. A text that was not touched is kept exactly, also one that
    /// this form would not accept.
    fn change(&self) -> Result<Option<SettingsChange>, String> {
        let old = &self.current.settings;
        let typed = |entry: &gtk::Entry, old: &str| {
            let text = entry.text();
            (text != old).then(|| text.to_string())
        };
        let name = typed(&self.name, &old.name);
        let description = typed(&self.description, &old.description);
        let user_name = typed(&self.user_name, &old.default_user_name);
        let mut change = build(
            &self.current,
            &Fields {
                name: name.as_deref().unwrap_or_default(),
                description: description.as_deref().unwrap_or_default(),
                user_name: user_name.as_deref().unwrap_or_default(),
                recycle_bin: self.recycle_bin.is_active(),
                history_items: &self.history_items.text(),
                history_size_mib: &self.history_size.text(),
                kdf: self.kdf.selected() as usize,
                memory_mib: &self.memory.text(),
                rounds: &self.rounds.text(),
                lanes: &self.lanes.text(),
                cipher: self.cipher.selected() as usize,
            },
        )?;
        if name.is_none() {
            change.settings.name.clone_from(&old.name);
        }
        if description.is_none() {
            change.settings.description.clone_from(&old.description);
        }
        if user_name.is_none() {
            change
                .settings
                .default_user_name
                .clone_from(&old.default_user_name);
        }
        weak_gate(
            &mut self.warned.borrow_mut(),
            &self.current.kdf,
            change.kdf.as_ref(),
        )?;
        let same = change.settings == *old && change.kdf.is_none() && change.cipher.is_none();
        Ok((!same).then_some(change))
    }
}

impl Desktop {
    pub(super) fn database_settings(self: &Rc<Self>) {
        let Some(lib) = self.editable() else { return };
        let vault = &lib.reader.vault;
        let (Ok(settings), Ok(info)) = (vault.database_settings(), vault.info()) else {
            lib.status.set_text("Cannot read the settings.");
            return;
        };
        let page = gtk::Box::new(gtk::Orientation::Vertical, 18);
        let form = Form::new(
            &page,
            Current {
                settings,
                kdf: info.kdf,
                cipher: info.cipher,
            },
        );
        let sheet = self.sheet("Database Settings", (520, 720), &page, "Save");
        form.name.grab_focus();
        let status = sheet.status.clone();
        sheet.on_ok(self, move |ui, win| {
            say(&status, "");
            let change = match form.change() {
                Ok(Some(change)) => change,
                Ok(None) => return ui.close_dialog(win),
                Err(text) => return say(&status, &text),
            };
            let (weak, shown) = (win.downgrade(), status.clone());
            let started = ui.commit(Change::Settings(change), move |ui, outcome| match outcome {
                Ok(()) => {
                    if let Some(win) = weak.upgrade() {
                        ui.close_dialog(&win);
                    }
                }
                Err(text) => say(&shown, text),
            });
            if !started {
                say(&status, BUSY);
            }
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::newdb::tests::{all, click, entry, front, shows, unlocked, until};
    use super::*;
    use crate::saving::tests::{Scratch, read};

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let s = Scratch::new()?;
        let ui = unlocked(app, &s)?;
        let before = read(&s.db)?.source.identity.clone();
        ui.database_settings();
        let win = front(&ui)?;
        click(&win, "Save")?;
        assert!(ui.dialogs.borrow().is_empty() && read(&s.db)?.source.identity == before);

        ui.database_settings();
        let win = front(&ui)?;
        let name = entry(&win, "Database name")?;
        name.set_text("Renamed here");
        let items = entry(&win, "Versions kept per entry")?;
        items.set_text("many");
        click(&win, "Save")?;
        assert!(shows(&win, "Versions kept: enter a whole number"));
        items.set_text("3");
        // Weak numbers are said once, then saved.
        let lists = all::<gtk::DropDown>(&win);
        let [cipher, kdf] = lists.as_slice() else {
            return Err("lists");
        };
        cipher.set_selected(1);
        kdf.set_selected(0);
        let memory = entry(&win, "Argon2 memory (MiB)")?;
        assert!(memory.parent().is_some_and(|p| p.is_visible()));
        memory.set_text("8");
        entry(&win, "Argon2 iterations")?.set_text("2");
        click(&win, "Save")?;
        assert!(shows(&win, "Press Save again") && !ui.busy.get());
        click(&win, "Save")?;
        until(|| ui.dialogs.borrow().is_empty());
        let info = read(&s.db)?.vault.info().map_err(|_| "info")?;
        assert!(info.name.as_deref() == Some("Renamed here"));
        assert!(info.cipher == kpz_ffi::CipherKind::ChaCha20);
        assert!(matches!(info.kdf, KdfSettings::Argon2id { memory, .. } if memory == 8 << 20));
        let kept = read(&s.db)?.vault.database_settings().map_err(|_| "settings")?;
        assert!(kept.history_max_items == 3);

        ui.database_settings();
        let name = entry(&front(&ui)?, "Database name")?;
        ui.lock();
        assert!(ui.dialogs.borrow().is_empty() && name.text().is_empty());
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
