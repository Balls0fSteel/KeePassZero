use super::*;
use std::path::Path;

impl Desktop {
    pub(super) fn recovery_path(&self, path: &Path) -> bool {
        saving::recovery_path(&self.root, path)
    }

    /// The words for the way to the copies, with the edits that never reached their file.
    pub(super) fn recover_text(&self) -> String {
        let waiting = saving::copies(&self.root).map_or(0, |c| c.iter().filter(|c| c.pending).count());
        match waiting {
            0 => "Recover a Backup…".to_owned(),
            1 => "Recover… (1 unsaved edit)".to_owned(),
            n => format!("Recover… ({n} unsaved edits)"),
        }
    }

    pub(super) fn recover(self: &Rc<Self>) {
        let Some(win) = self.window.upgrade() else { return };
        let current = self
            .library
            .borrow()
            .as_ref()
            .map(|l| l.reader.source.digest.clone());
        self.clear();
        let back = look::icon_button("go-previous-symbolic", "Back");
        back.set_action_name(Some("win.lock"));
        let refresh = look::icon_button("view-refresh-symbolic", "Refresh");
        refresh.set_action_name(Some("win.recover"));
        win.set_title(Some("Recover a Backup"));
        self.fill_header(None, &[back.upcast_ref()], &[refresh.upcast_ref()]);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 14);
        pad(&list, 24);
        look::clamp(&list, 620);
        win.set_child(Some(&scroll(&list)));
        let weak = Rc::downgrade(self);
        let root = self.root.clone();
        let job = gio::spawn_blocking(move || saving::copies(&root));
        glib::spawn_future_local(async move {
            let Ok(Ok(items)) = job.await else {
                list.append(&label("Could not read the recovery folder.", "error"));
                return;
            };
            if items.is_empty() {
                list.append(&look::empty(
                    "document-open-recent-symbolic",
                    "No encrypted copies yet",
                    "Every save keeps the file as it was before. Those copies are listed here.",
                ));
                return;
            }
            let about = "These copies are encrypted. Unlock one with the password it had then, look at it, and use Save a Copy to get it back as a new file.";
            let about = newdb::note(about);
            about.set_max_width_chars(70);
            list.append(&about);
            let card = look::section(&list, "Newest first");
            for item in items {
                let date = glib::DateTime::from_unix_local(item.modified)
                    .and_then(|d| d.format("%Y-%m-%d %H:%M:%S"))
                    .unwrap_or_default();
                let kind = if item.pending {
                    "Pending edit"
                } else if item.checkpoint {
                    "Checkpoint"
                } else {
                    "Backup"
                };
                let id = if current.as_ref() == Some(&item.database) {
                    "Current database".to_owned()
                } else {
                    format!("Database {}", item.database.get(..10).unwrap_or_default())
                };
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                row.append(&gtk::Image::from_icon_name(if item.pending {
                    "document-edit-symbolic"
                } else {
                    "document-open-recent-symbolic"
                }));
                let text = gtk::Box::new(gtk::Orientation::Vertical, 1);
                text.set_hexpand(true);
                let name = label(&date, "heading");
                name.add_css_class("numeric");
                text.append(&name);
                text.append(&label(&id, "caption"));
                row.append(&text);
                let size = item.size.div_ceil(1024);
                row.append(&label(&format!("{kind} · {size} KiB"), "caption"));
                let button = gtk::Button::builder().child(&row).build();
                button.add_css_class("row");
                let weak = weak.clone();
                button.connect_clicked(move |b| {
                    let Some(ui) = weak.upgrade() else { return };
                    if b.root().is_none() {
                        return;
                    }
                    ui.path.replace(Some(item.path.clone()));
                    ui.key.take();
                    ui.lock();
                });
                card.append(&button);
            }
        });
    }

    pub(super) fn export(self: &Rc<Self>) {
        let Some(win) = self.window.upgrade() else { return };
        let Some(lib) = self.library.borrow().clone().filter(|l| l.recovery) else {
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title("Save Recovered Database")
            .modal(true)
            .build();
        dialog.set_initial_name(Some("Recovered.kdbx"));
        let weak = Rc::downgrade(&lib);
        let app = win.application();
        dialog.save(Some(&win), gio::Cancellable::NONE, move |result| {
            let (Ok(file), Some(lib)) = (result, weak.upgrade()) else {
                return;
            };
            let Some(dest) = file.path() else {
                lib.status.set_text("Choose a local file.");
                return;
            };
            if lib.reader.vault.is_locked() {
                return;
            }
            let source = lib.reader.source.clone();
            let guard = app.map(|a| a.hold());
            lib.status.set_text("Checking recovery copy…");
            let job =
                gio::spawn_blocking(move || kpz_ffi::desktop::recover(&source.path, &source.identity, &dest));
            glib::spawn_future_local(async move {
                let result = job.await;
                drop(guard);
                if let Some(lib) = weak.upgrade() {
                    lib.status.set_text(match result {
                        Ok(Ok(())) => "Recovered to a new file. Open it to edit.",
                        Ok(Err(text)) => text,
                        _ => "Recovery interrupted. Check the destination.",
                    });
                }
            });
        });
    }
}
