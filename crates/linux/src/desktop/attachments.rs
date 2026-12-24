//! Attachments of an entry: list, save a copy, add, remove.
use super::*;
use crate::saving::Change;
use kpz_ffi::{
    AttachmentInfo, EntryEdit,
    desktop::attachments::{self, Protected},
};
use passgen::{footer, keep, message};
use std::path::Path;
use zeroize::Zeroizing;

/// Where the progress of a copy is told.
type Tell = Rc<dyn Fn(&Desktop, &str)>;

struct Attachments {
    ui: std::rc::Weak<Desktop>,
    win: gtk::Window,
    id: String,
    list: gtk::Box,
    note: gtk::Label,
    add: gtk::Button,
}

impl Attachments {
    fn fill(self: &Rc<Self>) {
        self.add.grab_focus();
        while let Some(child) = self.list.first_child() {
            shell::wipe(&child);
            self.list.remove(&child);
        }
        let Some(ui) = self.ui.upgrade() else { return };
        let files = ui.attached(&self.id);
        if files.is_empty() {
            self.list.append(&label("No attachments", "dim-label"));
        }
        for file in files {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&gtk::Image::from_icon_name("mail-attachment-symbolic"));
            let text = message("body");
            text.set_text(&attachments::describe(&file));
            text.set_hexpand(true);
            line.append(&text);
            let save = gtk::Button::with_label("Save…");
            save.set_valign(gtk::Align::Center);
            save.set_sensitive(!file.damaged);
            let remove = gtk::Button::with_label("Remove…");
            remove.set_valign(gtk::Align::Center);
            line.append(&save);
            line.append(&remove);
            self.list.append(&line);
            let (weak, name) = (Rc::downgrade(self), file.name.clone());
            save.connect_clicked(move |_| {
                let Some((state, ui)) = weak.upgrade().and_then(|s| Some((s.clone(), s.ui.upgrade()?)))
                else {
                    return;
                };
                ui.save_copy(&state.id, &name, state.tell());
            });
            let weak = Rc::downgrade(self);
            remove.connect_clicked(move |_| {
                if let Some(state) = weak.upgrade() {
                    state.remove(&file.name);
                }
            });
        }
    }

    /// Tell in this dialog, or in the main window once it is closed.
    fn tell(self: &Rc<Self>) -> Tell {
        let weak = Rc::downgrade(self);
        Rc::new(move |ui, text| match weak.upgrade() {
            Some(state) => state.note.set_text(text),
            None => ui.say(text),
        })
    }

    fn remove(self: &Rc<Self>, name: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        let (weak, name) = (Rc::downgrade(self), name.to_owned());
        ui.ask(
            "Remove this attachment?",
            attachments::confirm_remove(),
            "Remove",
            move |_| {
                if let Some(state) = weak.upgrade() {
                    state.commit(EntryEdit::RemoveAttachment { name }, "Attachment removed.");
                }
            },
        );
    }

    fn commit(self: &Rc<Self>, edit: EntryEdit, done: &'static str) {
        let Some(ui) = self.ui.upgrade() else { return };
        self.note.set_text("");
        let weak = Rc::downgrade(self);
        let change = Change::Edit(self.id.clone(), vec![edit]);
        let begun = ui.commit(change, move |_, outcome| {
            let Some(state) = weak.upgrade() else { return };
            if outcome.is_ok() {
                state.fill();
            }
            state.note.set_text(outcome.err().unwrap_or(done));
        });
        if !begun {
            self.note.set_text(super::otp::WAIT);
        }
    }

    /// Read a file off the main thread and store it in the entry.
    fn add(self: &Rc<Self>, path: PathBuf) {
        let Some(ui) = self.ui.upgrade() else { return };
        let name = attachments::name_for(&path).and_then(|name| {
            attachments::check_new(&ui.attached(&self.id), &name)?;
            Ok(name)
        });
        let name = match name {
            Ok(name) => name,
            Err(text) => return self.note.set_text(text),
        };
        self.note.set_text("Reading the file…");
        self.win.set_sensitive(false);
        let job = gio::spawn_blocking(move || attachments::read_bounded(&path, attachments::LIMIT));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err(attachments::UNREADABLE));
            // Locking destroyed the dialog.
            let Some(state) = weak.upgrade() else { return };
            state.win.set_sensitive(true);
            match result {
                Err(text) => state.note.set_text(text),
                Ok(mut bytes) => {
                    let edit = EntryEdit::SetAttachment {
                        name,
                        data: SecretBytes::new(std::mem::take(&mut *bytes)),
                        protected: false,
                    };
                    state.commit(edit, "Attachment added.");
                }
            }
        });
    }
}

impl Desktop {
    /// The attachments the entry has now.
    fn attached(&self, id: &str) -> Vec<AttachmentInfo> {
        let lib = self.library.borrow().clone();
        lib.and_then(|lib| lib.reader.vault.entry(id.into()).ok())
            .map(|e| e.attachments)
            .unwrap_or_default()
    }

    pub(super) fn attachments(self: &Rc<Self>, id: &str) {
        if self.library.borrow().is_none() {
            return;
        }
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        pad(&page, 20);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
        page.append(&scroll(&list));
        let note = message("dim-label");
        page.append(&note);
        let add = gtk::Button::with_label("Add…");
        let close = gtk::Button::with_label("Close");
        page.append(&footer(&[&add], &[&close]));
        let win = self.dialog("Attachments", (500, 380), &page);
        let state = Rc::new(Attachments {
            ui: Rc::downgrade(self),
            win: win.clone(),
            id: id.to_owned(),
            list,
            note,
            add,
        });
        keep(&win, &state);
        state.fill();
        let weak = Rc::downgrade(&state);
        state.add.connect_clicked(move |_| {
            let weak = weak.clone();
            if let Some(ui) = weak.upgrade().and_then(|s| s.ui.upgrade()) {
                ui.pick("Add Attachment", None, None, move |_, path| {
                    if let Some(state) = weak.upgrade() {
                        state.add(path);
                    }
                });
            }
        });
        let weak = Rc::downgrade(&state);
        close.connect_clicked(move |_| {
            if let Some(state) = weak.upgrade()
                && let Some(ui) = state.ui.upgrade()
            {
                ui.close_dialog(&state.win);
            }
        });
    }

    pub(super) fn save_attachment(self: &Rc<Self>, id: &str, name: &str) {
        self.save_copy(id, name, Rc::new(|ui, text| ui.say(text)));
    }

    fn save_copy(self: &Rc<Self>, id: &str, name: &str, tell: Tell) {
        let (id, name) = (id.to_owned(), name.to_owned());
        self.ask(
            "Save an unencrypted copy?",
            attachments::WARNING,
            "Save Copy",
            move |ui| {
                let suggested = attachments::suggested_file_name(&name);
                ui.pick("Save Attachment", Some(&suggested), None, move |ui, path| {
                    ui.write_copy(&id, &name, &path, tell);
                });
            },
        );
    }

    fn write_copy(self: &Rc<Self>, id: &str, name: &str, path: &Path, tell: Tell) {
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        let bytes = lib.reader.vault.attachment(id.into(), name.into());
        let Ok(bytes) = bytes.map(Zeroizing::new) else {
            return tell(self, "Cannot read this attachment.");
        };
        let source = &lib.reader.source;
        let mut files = vec![source.path.clone(), source.requested.clone()];
        files.extend(self.key.borrow().clone());
        let protected = Protected {
            files,
            folder: Some(self.root.clone()),
        };
        tell(self, "Writing the copy…");
        // Closing the window does not cut a copy short.
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        let path = path.to_owned();
        let job = gio::spawn_blocking(move || attachments::save_checked(&path, &bytes, &protected));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err(attachments::UNSAVED));
            drop(guard);
            let Some(ui) = weak.upgrade() else { return };
            let text = result.err().unwrap_or("Copy saved. It is not encrypted.");
            if ui.library.borrow().is_some() {
                tell(&ui, text);
            } else {
                ui.notify_locked(text);
            }
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::saving::tests::read;
    use passgen::tests::{answer, find, press, session, top, unlock, until};

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let (s, ui) = session(app)?;
        let id = ui
            .library
            .borrow()
            .as_ref()
            .and_then(|l| l.row())
            .ok_or("no entry")?
            .id;
        let folder = s.db.parent().ok_or("no folder")?.to_owned();
        let has = |win: &gtk::Window, text: &str| {
            find::<gtk::Label>(win.upcast_ref(), &|l| l.text().contains(text)).is_some()
        };
        ui.act("attachments");
        let win = top(&ui)?;
        assert!(has(&win, "No attachments"));
        // The file dialogs are left out: the dialog gets the chosen path directly.
        let state = Rc::new(Attachments {
            ui: Rc::downgrade(&ui),
            win: win.clone(),
            id: id.clone(),
            list: gtk::Box::new(gtk::Orientation::Vertical, 0),
            note: label("", "body"),
            add: gtk::Button::new(),
        });
        let file = folder.join("made up.txt");
        std::fs::write(&file, b"demo bytes").map_err(|_| "write")?;
        state.add(folder.join("missing.txt"));
        until(|| state.note.text() == attachments::UNREADABLE);
        let large = folder.join("large.bin");
        std::fs::File::create(&large)
            .and_then(|f| f.set_len(attachments::LIMIT + 1))
            .map_err(|_| "large")?;
        state.add(large);
        until(|| state.note.text() == attachments::TOO_BIG);
        state.add(file.clone());
        until(|| state.note.text() == "Attachment added.");
        assert!(find::<gtk::Label>(state.list.upcast_ref(), &|l| l.text().contains("10 B")).is_some());
        let stored = read(&s.db)?.vault.attachment(id.clone(), "made up.txt".into());
        assert!(stored.is_ok_and(|b| b == b"demo bytes"));
        state.add(file.clone());
        assert!(state.note.text().contains("already has an attachment"));

        // A copy goes to a new file, never over the database.
        let copy = folder.join("copy.txt");
        ui.write_copy(&id, "made up.txt", &copy, state.tell());
        until(|| state.note.text().starts_with("Copy saved"));
        assert!(std::fs::read(&copy).is_ok_and(|b| b == b"demo bytes"));
        for path in [s.db.clone(), s.root.join("copy.txt")] {
            state.note.set_text("");
            ui.write_copy(&id, "made up.txt", &path, state.tell());
            until(|| state.note.text() == attachments::PROTECTED);
        }
        assert!(read(&s.db).is_ok());
        ui.write_copy(&id, "absent", &copy, state.tell());
        assert!(state.note.text() == "Cannot read this attachment.");

        ui.close_dialog(&win);
        ui.act("attachments");
        let win = top(&ui)?;
        assert!(has(&win, "made up.txt"));
        press(&win, "Remove…")?;
        answer(&win, "Remove")?;
        until(|| has(&win, "Attachment removed."));
        assert!(has(&win, "No attachments") && ui.attached(&id).is_empty());
        ui.lock();
        assert!(!win.is_visible());
        // Locking while a file is read: nothing is stored.
        unlock(&ui)?;
        let before = read(&s.db)?;
        ui.act("attachments");
        let late = Rc::downgrade(&state);
        state.add(file);
        ui.lock();
        drop(state);
        until(|| late.upgrade().is_none());
        assert!(read(&s.db)?.source.identity == before.source.identity);
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
