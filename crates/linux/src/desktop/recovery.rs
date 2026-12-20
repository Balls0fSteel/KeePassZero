use super::*;
use std::path::Path;

impl Desktop {
    pub(super) fn recovery_path(&self, path: &Path) -> bool {
        saving::recovery_path(&self.root, path)
    }

    pub(super) fn recover(self: &Rc<Self>) {
        let Some(win) = self.window.upgrade() else { return };
        let current = self
            .library
            .borrow()
            .as_ref()
            .map(|l| l.reader.source.digest.clone());
        self.clear();
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        pad(&page, 20);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bar.append(&action_button("Back", "win.lock"));
        bar.append(&label("Recover a database", "title-1"));
        bar.append(&action_button("Refresh", "win.recover"));
        page.append(&bar);
        page.append(&label(
            "Unlock a copy to inspect it. Save a Copy creates a new file.",
            "dim-label",
        ));
        let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
        page.append(&scroll(&list));
        win.set_child(Some(&page));
        let weak = Rc::downgrade(self);
        let root = self.root.clone();
        let job = gio::spawn_blocking(move || saving::copies(&root));
        glib::spawn_future_local(async move {
            let Ok(Ok(items)) = job.await else {
                list.append(&label("Could not read the recovery folder.", "error"));
                return;
            };
            if items.is_empty() {
                list.append(&label("No encrypted copies yet.", "heading"));
            }
            for item in items {
                let date = glib::DateTime::from_unix_local(item.modified)
                    .and_then(|d| d.format("%Y-%m-%d  %H:%M:%S"))
                    .unwrap_or_default();
                let kind = if item.pending {
                    "Pending edit"
                } else if item.checkpoint {
                    "Checkpoint"
                } else {
                    "Backup"
                };
                let id = if current.as_ref() == Some(&item.database) {
                    "Current database"
                } else {
                    item.database.get(..10).unwrap_or_default()
                };
                let button = gtk::Button::with_label(&format!(
                    "{date}      {kind}      {id}      {} KiB",
                    item.size.div_ceil(1024)
                ));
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
                list.append(&button);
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
