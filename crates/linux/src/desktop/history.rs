//! Earlier versions of an entry: compare, restore, delete.
use super::*;
use crate::saving::Change;
use kpz_ffi::desktop::history;
use passgen::{footer, keep, message};
use zeroize::Zeroizing;

fn when(at: Option<i64>) -> String {
    at.map_or_else(|| history::time_text(None), library::date)
}

const HIDDEN: &str = "••••••••";
/// How long an old password stays readable.
const SHOWN: Duration = Duration::from_secs(30);

struct Version {
    index: u32,
    at: Option<i64>,
    password: bool,
}

struct History {
    ui: std::rc::Weak<Desktop>,
    /// The library the versions were read from. Their numbers count for no other one.
    seen: std::rc::Weak<Library>,
    win: gtk::Window,
    id: String,
    versions: Vec<Version>,
    list: gtk::ListBox,
    changes: gtk::Label,
    value: gtk::Label,
    show: gtk::ToggleButton,
    copy: gtk::Button,
    note: gtk::Label,
    /// Counts reveals, so that an old timer does not hide a new one.
    reveals: Cell<u32>,
}

impl History {
    fn version(&self) -> Option<&Version> {
        let row = self.list.selected_row()?;
        self.versions.get(usize::try_from(row.index()).ok()?)
    }

    /// The app and the database, or start over when the database was replaced meanwhile.
    fn session(&self) -> Option<(Rc<Desktop>, Rc<Library>)> {
        let ui = self.ui.upgrade()?;
        let lib = ui.library.borrow().clone()?;
        if std::rc::Weak::ptr_eq(&self.seen, &Rc::downgrade(&lib)) {
            return Some((ui, lib));
        }
        ui.close_dialog(&self.win);
        ui.history(&self.id);
        None
    }

    /// Show what the current entry has that the chosen version had not.
    fn compare(&self) {
        self.show.set_active(false);
        self.note.set_text("");
        let (Some(version), Some((_, lib))) = (self.version(), self.session()) else {
            return;
        };
        self.show.set_sensitive(version.password);
        self.copy.set_sensitive(version.password);
        self.value
            .set_text(if version.password { HIDDEN } else { "No password" });
        let compared = lib.reader.vault.compare_history(self.id.clone(), version.index);
        self.changes.set_text(&match compared {
            Err(_) => "Cannot compare this version.".to_owned(),
            Ok(c) => match history::compare_lines(&c) {
                lines if lines.is_empty() => "The same as the current entry.".to_owned(),
                lines => lines.join("\n"),
            },
        });
    }

    fn password(&self) -> Option<(Rc<Library>, Zeroizing<String>)> {
        let version = self.version()?;
        let (_, lib) = self.session()?;
        let bytes = lib
            .reader
            .vault
            .reveal_history(self.id.clone(), version.index, "Password".into());
        let bytes = Zeroizing::new(bytes.ok()?);
        let text = Zeroizing::new(std::str::from_utf8(&bytes).ok()?.to_owned());
        Some((lib, text))
    }

    fn toggle(self: &Rc<Self>) {
        self.value.remove_css_class("monospace");
        look::no_hyphens(&self.value);
        if !self.show.is_active() {
            if self.version().is_some_and(|v| v.password) {
                self.value.set_text(HIDDEN);
            }
            return;
        }
        let Some((_, text)) = self.password() else {
            self.show.set_active(false);
            self.note.set_text("Cannot read this version.");
            return;
        };
        self.value.set_text(&text);
        self.value.set_attributes(Some(&look::password_attributes(&text)));
        self.value.add_css_class("monospace");
        let turn = self.reveals.get().wrapping_add(1);
        self.reveals.set(turn);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(SHOWN, move || {
            if let Some(state) = weak.upgrade()
                && state.reveals.get() == turn
            {
                state.show.set_active(false);
            }
        });
    }

    fn copy(&self) {
        let done = self
            .password()
            .is_some_and(|(lib, text)| lib.copy("Old password", &text));
        let seconds = (self.ui.upgrade()).map_or(0, |ui| ui.settings.borrow().clipboard);
        self.note.set_text(&if done {
            look::copied("Old password", seconds)
        } else {
            "Could not copy".to_owned()
        });
    }

    fn change(self: &Rc<Self>, restore: bool) {
        let (Some(version), Some((ui, _))) = (self.version(), self.session()) else {
            return;
        };
        let (index, id) = (version.index, self.id.clone());
        let (question, detail, button) = if restore {
            let text = history::confirm_restore(&when(version.at));
            ("Restore this version?", text, "Restore")
        } else {
            let text = history::confirm_delete(&when(version.at));
            ("Delete this version?", text, "Delete")
        };
        let weak = Rc::downgrade(self);
        ui.ask(question, &detail, button, move |_| {
            let Some(state) = weak.upgrade() else { return };
            let Some((ui, _)) = state.session() else { return };
            state.note.set_text("");
            let change = if restore {
                Change::RestoreHistory { id, index }
            } else {
                Change::DeleteHistory { id, index }
            };
            let begun = ui.commit(change, move |ui, outcome| {
                let Some(state) = weak.upgrade() else { return };
                match outcome {
                    Err(text) => state.note.set_text(text),
                    Ok(()) => {
                        ui.close_dialog(&state.win);
                        // The numbers of the versions changed: read them again.
                        if !restore && !ui.versions(&state.id).is_empty() {
                            ui.history(&state.id);
                        }
                    }
                }
            });
            if !begun {
                state.note.set_text(super::otp::WAIT);
            }
        });
    }
}

impl Desktop {
    fn versions(&self, id: &str) -> Vec<kpz_ffi::HistoryVersion> {
        let lib = self.library.borrow().clone();
        lib.and_then(|lib| lib.reader.vault.entry_history(id.into()).ok())
            .map(history::newest_first)
            .unwrap_or_default()
    }

    pub(super) fn history(self: &Rc<Self>, id: &str) {
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        let versions = self.versions(id);
        if versions.is_empty() {
            self.say("This entry has no earlier versions.");
            return;
        }
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 18);
        form.set_vexpand(true);
        pad(&form, 20);
        page.append(&form);
        let list = gtk::ListBox::new();
        list.add_css_class("sidebar");
        for v in &versions {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let at = label(&when(v.entry.modified), "body");
            at.add_css_class("numeric");
            line.append(&at);
            let names = [v.entry.title.as_deref(), v.entry.user_name.as_deref()];
            let names: Vec<_> = names.into_iter().flatten().filter(|s| !s.is_empty()).collect();
            let names = label(&names.join(" · ").replace('\n', " "), "dim-label");
            names.set_ellipsize(gtk::pango::EllipsizeMode::End);
            line.append(&names);
            list.append(&line);
        }
        let pane = scroll(&list);
        pane.set_vexpand(false);
        pane.set_propagate_natural_height(true);
        pane.set_max_content_height(160);
        look::section(&form, "Earlier versions, newest first").append(&pane);
        let changes = message("body");
        changes.set_yalign(0.);
        changes.add_css_class("row");
        let pane = scroll(&changes);
        pane.set_vexpand(false);
        pane.set_propagate_natural_height(true);
        pane.set_max_content_height(130);
        look::section(&form, "Changed since this version").append(&pane);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        line.add_css_class("row");
        let value = message("body");
        value.set_wrap_mode(gtk::pango::WrapMode::Char);
        look::no_hyphens(&value);
        look::ltr(&value);
        value.set_hexpand(true);
        let show = gtk::ToggleButton::builder()
            .icon_name("view-reveal-symbolic")
            .valign(gtk::Align::Center)
            .build();
        show.add_css_class("flat");
        show.set_tooltip_text(Some("Show or hide the old password"));
        let copy = look::icon_button("edit-copy-symbolic", "Copy the old password");
        line.append(&value);
        line.append(&show);
        line.append(&copy);
        look::section(&form, "Password of this version").append(&line);
        let note = message("dim-label");
        form.append(&note);
        let delete = gtk::Button::with_label("Delete…");
        delete.add_css_class("destructive-action");
        let restore = gtk::Button::with_label("Restore…");
        restore.add_css_class("suggested-action");
        // To look at only: a recovery copy, or an entry in the recycle bin.
        let live = !lib.recovery && lib.reader.vault.entry(id.into()).is_ok_and(|e| !e.in_recycle_bin);
        delete.set_sensitive(live);
        restore.set_sensitive(live);
        page.append(&footer(&delete, Some(&restore)));
        let win = self.dialog("Entry History", (560, 560), &page);
        let state = Rc::new(History {
            ui: Rc::downgrade(self),
            seen: Rc::downgrade(&lib),
            win: win.clone(),
            id: id.to_owned(),
            versions: versions
                .iter()
                .map(|v| Version {
                    index: v.index,
                    at: v.entry.modified,
                    password: (v.entry.fields.iter()).any(|f| f.name == "Password" && f.has_value),
                })
                .collect(),
            list,
            changes,
            value,
            show,
            copy,
            note,
            reveals: Cell::default(),
        });
        keep(&win, &state);
        let weak = Rc::downgrade(&state);
        let on = move |act: fn(&Rc<History>)| {
            let weak = weak.clone();
            move || {
                if let Some(state) = weak.upgrade() {
                    act(&state);
                }
            }
        };
        let act = on(|s| s.compare());
        state.list.connect_row_selected(move |_, _| act());
        let act = on(|s| s.toggle());
        state.show.connect_toggled(move |_| act());
        let act = on(|s| s.copy());
        state.copy.connect_clicked(move |_| act());
        let act = on(|s| s.change(true));
        restore.connect_clicked(move |_| act());
        let act = on(|s| s.change(false));
        delete.connect_clicked(move |_| act());
        // Showing the window may have selected the first row before anyone listened.
        state.list.select_row(state.list.row_at_index(0).as_ref());
        state.list.grab_focus();
        state.compare();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::saving::Target;
    use kpz_ffi::{EntryEdit, SecretString};
    use passgen::tests::{answer, find, press, session, top, until};

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let (_s, ui) = session(app)?;
        let id = ui
            .library
            .borrow()
            .as_ref()
            .and_then(|l| l.row())
            .ok_or("no entry")?
            .id;
        let set = |value: &str| {
            let edit = EntryEdit::SetField {
                name: "Password".into(),
                value: SecretString::new(value.into()),
                protect: None,
            };
            ui.change(Change::Fields(Target::Entry(id.clone()), vec![edit]));
            until(|| !ui.busy.get());
        };
        let before = ui.versions(&id).len();
        set("second");
        // Versions of the same second count as one.
        std::thread::sleep(Duration::from_millis(1100));
        set("third");
        assert!(ui.versions(&id).len() == before + 2);
        let has = |win: &gtk::Window, text: &str| {
            find::<gtk::Label>(win.upcast_ref(), &|l| l.text().contains(text)).is_some()
        };
        let show =
            |win: &gtk::Window| find::<gtk::ToggleButton>(win.upcast_ref(), &|_| true).ok_or("no Show");
        ui.act("history");
        let win = top(&ui)?;
        assert!(has(&win, "Password: changed") && !has(&win, "second"));
        show(&win)?.set_active(true);
        assert!(has(&win, "second"));
        press(&win, "Copy the old password")?;
        assert!(
            ui.window
                .upgrade()
                .is_some_and(|w| w.clipboard().content().is_some())
        );
        let list = find::<gtk::ListBox>(win.upcast_ref(), &|_| true).ok_or("no list")?;
        list.select_row(list.row_at_index(1).as_ref());
        assert!(!has(&win, "second") && !show(&win)?.is_active());

        // Delete the newest version: the list is read again.
        list.select_row(list.row_at_index(0).as_ref());
        press(&win, "Delete…")?;
        answer(&win, "Delete")?;
        until(|| ui.busy.get());
        until(|| !ui.busy.get());
        let next = top(&ui)?;
        assert!(next != win && !win.is_visible() && ui.versions(&id).len() == before + 1);
        show(&next)?.set_active(true);
        assert!(!has(&next, "second") && has(&next, "hunter2"));
        std::thread::sleep(Duration::from_millis(1100));
        press(&next, "Restore…")?;
        answer(&next, "Restore")?;
        until(|| ui.busy.get());
        until(|| !ui.busy.get());
        assert!(ui.dialogs.borrow().is_empty());
        let now = |ui: &Desktop| {
            let lib = ui.library.borrow().clone()?;
            lib.reader.vault.reveal(id.clone(), "Password".into()).ok()
        };
        assert!(now(&ui).is_some_and(|p| p == b"hunter2"));
        ui.act("history");
        let win = top(&ui)?;
        let shown = show(&win)?;
        shown.set_active(true);
        assert!(has(&win, "third"));
        let list = find::<gtk::ListBox>(win.upcast_ref(), &|_| true).ok_or("no list")?;
        ui.lock();
        assert!(
            !win.is_visible() && find::<gtk::Label>(list.upcast_ref(), &|l| !l.text().is_empty()).is_none()
        );
        // In the recycle bin the versions can be read, not changed.
        let path = ui.path.borrow().clone().ok_or("no path")?;
        ui.unlock(path.clone(), SecretBytes::new(b"demopass".to_vec()));
        until(|| ui.library.borrow().is_some());
        ui.change(Change::Delete(id.clone()));
        until(|| !ui.busy.get());
        ui.history(&id);
        let win = top(&ui)?;
        let restore = find::<gtk::Button>(win.upcast_ref(), &|b| b.label().is_some_and(|l| l == "Restore…"));
        assert!(restore.is_some_and(|b| !b.is_sensitive()) && show(&win)?.is_sensitive());
        // A second window does not open the same database again.
        let second = Desktop::with_root(app, Some(path.clone()), ui.root.clone(), None);
        second.unlock(path, SecretBytes::new(b"demopass".to_vec()));
        assert!(second.pending.borrow().is_none() && second.library.borrow().is_none());
        second.window.upgrade().ok_or("no window")?.close();
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
