//! Set up, change or remove the one-time code of an entry.
use super::*;
use crate::saving::Change;
use kpz_ffi::desktop::otpsetup;
use kpz_ffi::{
    EntryEdit, OneTimeCodeSettings, OtpCode, SecretString, one_time_code_preview, read_one_time_code,
};
use passgen::{footer, keep, message, show_button};
use zeroize::Zeroizing;

const NAMELESS: &str = "This names no service, so it cannot name a new entry. Use One-Time Code… in the menu of the entry it belongs to.";

/// Why a change of a dialog did not start.
pub(super) const WAIT: &str = "Wait for the other save to finish, then try again.";

/// What the code is for.
enum For {
    Entry(String),
    /// A new entry in this group, named by the link.
    New(String),
}

struct Setup {
    ui: std::rc::Weak<Desktop>,
    win: gtk::Window,
    of: For,
    /// The code the entry has now.
    current: Option<gtk::Label>,
    paste: gtk::PasswordEntry,
    preview: gtk::Label,
    note: gtk::Label,
    save: gtk::Button,
    checked: RefCell<Option<(SecretString, OneTimeCodeSettings)>>,
}

/// The digits and the time they have left, without the words before them.
fn digits(code: Option<OtpCode>) -> Zeroizing<String> {
    let line = otpsetup::line(code.as_ref());
    if let Some(code) = code {
        drop(Zeroizing::new(code.code));
    }
    match line.split_once(": ") {
        Some((_, rest)) => Zeroizing::new(rest.to_owned()),
        None => line,
    }
}

impl Setup {
    fn tick(&self) {
        let now = glib::real_time() / 1_000_000;
        if let Some(text) = &self.current
            && let For::Entry(id) = &self.of
            && let Some(lib) = self.ui.upgrade().and_then(|ui| ui.library.borrow().clone())
        {
            let code = lib.reader.vault.totp(id.clone(), now).ok().flatten();
            text.set_text(&digits(code));
        }
        if let Some((_, settings)) = self.checked.borrow().as_ref() {
            let code = one_time_code_preview(settings.clone(), now).ok();
            self.preview.set_text(&digits(code));
        }
    }

    /// Check what is in the box and show the code it gives.
    fn read(&self) {
        let typed = Zeroizing::new(self.paste.text().to_string());
        self.preview.set_text("No code yet");
        self.note.set_text("");
        self.checked.take();
        if !typed.trim().is_empty() {
            let found = otpsetup::read(&typed).and_then(|setup| {
                let settings = read_one_time_code(setup.uri.clone()).map_err(|_| otpsetup::UNREADABLE)?;
                if let Some(name) = &setup.name {
                    self.note.set_text(&format!("For {name}"));
                } else if matches!(self.of, For::New(_)) {
                    return Err(NAMELESS);
                }
                Ok((setup.uri, settings))
            });
            match found {
                Ok(found) => drop(self.checked.replace(Some(found))),
                Err(text) => self.note.set_text(text),
            }
        }
        self.save.set_sensitive(self.checked.borrow().is_some());
        self.tick();
    }

    fn edit(self: &Rc<Self>, edit: EntryEdit) {
        if let For::Entry(id) = &self.of {
            self.commit(Change::Edit(id.clone(), vec![edit]));
        }
    }

    fn commit(self: &Rc<Self>, change: Change) {
        let Some(ui) = self.ui.upgrade() else { return };
        let weak = Rc::downgrade(self);
        let begun = ui.commit(change, move |ui, outcome| {
            let Some(state) = weak.upgrade() else { return };
            match outcome {
                Ok(()) => ui.close_dialog(&state.win),
                Err(text) => state.note.set_text(text),
            }
        });
        if !begun {
            self.note.set_text(WAIT);
        }
    }

    fn store(self: &Rc<Self>) {
        let uri = self.checked.borrow().as_ref().map(|c| c.0.clone());
        let (Some(uri), Some(ui)) = (uri, self.ui.upgrade()) else {
            return;
        };
        if let For::New(group) = &self.of {
            let group = group.clone();
            return self.commit(Change::NewCode { group, uri });
        }
        let edit = EntryEdit::SetOneTimeCode { uri };
        if self.current.is_none() {
            return self.edit(edit);
        }
        let weak = Rc::downgrade(self);
        ui.ask(
            "Replace the one-time code?",
            "The old one stays in the entry's history.",
            "Replace",
            move |_| {
                if let Some(state) = weak.upgrade() {
                    state.edit(edit);
                }
            },
        );
    }

    fn remove(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else { return };
        let weak = Rc::downgrade(self);
        ui.ask(
            "Remove the one-time code from this entry?",
            "If the website still asks for codes, turn them off there first. The code stays in the entry's history.",
            "Remove",
            move |_| {
                if let Some(state) = weak.upgrade() {
                    state.edit(EntryEdit::RemoveOneTimeCode);
                }
            },
        );
    }
}

impl Desktop {
    pub(super) fn one_time_code(self: &Rc<Self>, id: &str) {
        let entry = self
            .library
            .borrow()
            .as_ref()
            .map(|l| l.reader.vault.entry(id.into()));
        let Some(Ok(entry)) = entry else { return };
        self.code_dialog(For::Entry(id.to_owned()), entry.has_otp);
    }

    /// A new entry for the code of a setup link, in the group that is shown.
    pub(super) fn new_from_code(self: &Rc<Self>) {
        let target = self.library.borrow().as_ref().and_then(|l| l.target("new"));
        if let Some(Target::New(group)) = target {
            self.code_dialog(For::New(group), false);
        }
    }

    fn code_dialog(self: &Rc<Self>, of: For, has_otp: bool) {
        let new = matches!(of, For::New(_));
        let mut remover = None;
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 18);
        form.set_vexpand(true);
        pad(&form, 20);
        page.append(&form);
        let code = |title: &str| {
            let text = message("body");
            text.add_css_class("row");
            text.add_css_class("numeric");
            look::section(&form, title).append(&text);
            text
        };
        let current = has_otp.then(|| code("Code now"));
        let part = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let paste = gtk::PasswordEntry::new();
        paste.set_hexpand(true);
        line.append(&paste);
        line.append(&show_button(&paste, "the setup key"));
        let name = if has_otp {
            "Replace it with"
        } else {
            "Setup link or key"
        };
        super::newdb::named(&look::section(&part, ""), name, &line);
        paste.update_property(&[gtk::accessible::Property::Label(name)]);
        let hint = message("caption");
        hint.set_max_width_chars(52);
        hint.set_text(
            "Paste the setup link (otpauth://) or the setup key that the website shows beside the QR code.",
        );
        part.append(&hint);
        form.append(&part);
        let preview = code("New code, to compare before you save");
        let note = message("dim-label");
        form.append(&note);
        if has_otp {
            let remove = gtk::Button::with_label("Remove…");
            remove.add_css_class("destructive-action");
            page.append(&footer(&remove, None));
            remover = Some(remove);
        }
        let title = if new {
            "New Entry from a Code Link"
        } else {
            "One-Time Code"
        };
        let win = self.dialog(title, (480, 440), &page);
        let save = self.decide(
            &win,
            match (new, has_otp) {
                (true, _) => "Add Entry",
                (_, true) => "Replace…",
                _ => "Save",
            },
        );
        let state = Rc::new(Setup {
            ui: Rc::downgrade(self),
            win: win.clone(),
            of,
            current,
            paste,
            preview,
            note,
            save,
            checked: RefCell::default(),
        });
        keep(&win, &state);
        let weak = Rc::downgrade(&state);
        let on = move |act: fn(&Rc<Setup>)| {
            let weak = weak.clone();
            move || {
                if let Some(state) = weak.upgrade() {
                    act(&state);
                }
            }
        };
        let act = on(|s| s.read());
        state.paste.connect_changed(move |_| act());
        let act = on(|s| s.store());
        state.paste.connect_activate(move |_| act());
        let act = on(|s| s.store());
        state.save.connect_clicked(move |_| act());
        let act = on(|s| s.remove());
        if let Some(remove) = remover {
            remove.connect_clicked(move |_| act());
        }
        let weak = Rc::downgrade(&state);
        glib::timeout_add_local(Duration::from_secs(1), move || match weak.upgrade() {
            Some(state) => {
                state.tick();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        state.read();
        state.paste.grab_focus();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use passgen::tests::{answer, find, press, session, top, until};

    const KEY: &str = "JBSW Y3DP EHPK 3PXP";
    const LINK: &str = "otpauth://totp/Example:demo?secret=GEZDGNBVGY3TQOJQ&issuer=Example&digits=8";

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let (_s, ui) = session(app)?;
        let row = || {
            ui.library
                .borrow()
                .as_ref()
                .and_then(|l| l.row())
                .ok_or("no entry")
        };
        let link = |ui: &Desktop, id: &str| {
            let lib = ui.library.borrow().clone()?;
            let settings = lib.reader.vault.one_time_code_settings(id.into()).ok()??;
            Some((settings.key.as_str().to_owned(), settings.digits))
        };
        let paste = |win: &gtk::Window, text: &str| -> Result<gtk::PasswordEntry, &'static str> {
            let entry = find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true).ok_or("no box")?;
            entry.set_text(text);
            Ok(entry)
        };
        let has = |win: &gtk::Window, text: &str| {
            find::<gtk::Label>(win.upcast_ref(), &|l| l.text().contains(text)).is_some()
        };
        let id = row()?.id;
        assert!(!row()?.has_otp);
        ui.act("otp");
        let win = top(&ui)?;
        let save = |win: &gtk::Window, name: &str| {
            find::<gtk::Button>(win.upcast_ref(), &|b| b.label().as_deref() == Some(name)).ok_or("no Save")
        };
        assert!(!save(&win, "Save")?.is_sensitive());
        paste(&win, "123456")?;
        assert!(has(&win, otpsetup::UNREADABLE) && !save(&win, "Save")?.is_sensitive());
        paste(&win, KEY)?;
        assert!(has(&win, "s left)") && !has(&win, otpsetup::UNREADABLE));
        press(&win, "Save")?;
        assert!(ui.busy.get());
        until(|| !ui.busy.get());
        assert!(ui.dialogs.borrow().is_empty() && row()?.has_otp);
        assert!(link(&ui, &id).is_some_and(|(key, digits)| key == KEY.replace(' ', "") && digits == 6));

        ui.act("otp");
        let win = top(&ui)?;
        paste(&win, LINK)?;
        assert!(has(&win, "For Example"));
        press(&win, "Replace…")?;
        answer(&win, "Replace")?;
        until(|| ui.dialogs.borrow().is_empty());
        assert!(link(&ui, &id).is_some_and(|(_, digits)| digits == 8));

        ui.act("otp");
        let win = top(&ui)?;
        press(&win, "Remove…")?;
        answer(&win, "Remove")?;
        until(|| ui.dialogs.borrow().is_empty());
        assert!(!row()?.has_otp);

        ui.act("otp");
        let win = top(&ui)?;
        let entry = paste(&win, KEY)?;
        let state =
            find::<gtk::Label>(win.upcast_ref(), &|l| l.text().contains("s left)")).ok_or("no code")?;
        ui.lock();
        assert!(entry.text().is_empty() && state.text().is_empty() && !win.is_visible());
        passgen::tests::unlock(&ui)?;
        // A new entry from a link: the link has to name it.
        let count = |ui: &Desktop| ui.library.borrow().as_ref().map_or(0, |l| l.reader.entries.len());
        let before = count(&ui);
        ui.act("new-code");
        let win = top(&ui)?;
        paste(&win, KEY)?;
        assert!(has(&win, NAMELESS) && !save(&win, "Add Entry")?.is_sensitive());
        paste(&win, LINK)?;
        press(&win, "Add Entry")?;
        until(|| !ui.busy.get() && ui.dialogs.borrow().is_empty());
        assert!(count(&ui) == before + 1);
        assert!(row()?.has_otp && row()?.title.as_deref() == Some("Example"));
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
