//! Import from other programs, unencrypted export, and merging another database.
use super::newdb::{BUSY, note, say};
use super::*;
use crate::saving::Change;
use kpz_ffi::desktop::{DB_LIMIT, attachments, keys, transfer};
use kpz_ffi::{ImportFile, ImportSummary, MergeReport};
use std::sync::OnceLock;

const EXPORTED: &str = "Exported. The file is not encrypted: delete it when you are done.";
const INTERRUPTED: &str = "Interrupted. Check the folder for an unfinished file.";
const MERGE: &str = "Choose another copy of this database with the same master key. What is new or changed there comes in here, also what was deleted there. The other file stays as it is.\n\nThis cannot be undone, but the file as it is now stays in the backups.";

fn merged_text(m: &MergeReport) -> String {
    let counts = [
        ("added", m.entries_added),
        ("changed", m.entries_updated),
        ("moved", m.entries_moved),
        ("deleted", m.entries_deleted),
    ];
    if counts.iter().all(|c| c.1 == 0) {
        return "Merged. The entries are the same; groups, settings or earlier versions were added.".into();
    }
    let counts: Vec<_> = counts
        .iter()
        .map(|(what, count)| format!("{what}: {count}"))
        .collect();
    format!("Merged. Entries {}.", counts.join(", "))
}

impl Desktop {
    /// Read something off the main thread; `then` only runs while the same database is open.
    fn read_file<T: Send + 'static>(
        self: &Rc<Self>,
        lib: &Rc<Library>,
        job: impl FnOnce() -> Result<T, &'static str> + Send + 'static,
        then: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        lib.status.set_text("Reading the file…");
        let job = gio::spawn_blocking(job);
        let (ui, source) = (Rc::downgrade(self), Rc::downgrade(lib));
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err("Cannot read that file."));
            let Some(ui) = ui.upgrade() else { return };
            let now = ui.library.borrow().clone();
            let Some(now) = now else { return };
            if !source.upgrade().is_some_and(|l| Rc::ptr_eq(&l, &now)) {
                now.status
                    .set_text("The database changed meanwhile. Choose the file again.");
                return;
            }
            now.status.set_text("");
            match result {
                Ok(value) => then(&ui, value),
                Err(text) => now.status.set_text(text),
            }
        });
    }

    pub(super) fn import(self: &Rc<Self>) {
        if self.editable().is_none() {
            return;
        }
        let title = "Choose an Export: CSV, Bitwarden JSON or 1Password 1PUX";
        self.pick(title, None, None, |ui, path| ui.import_from(path));
    }

    fn import_from(self: &Rc<Self>, path: PathBuf) {
        let Some(lib) = self.editable() else { return };
        let vault = lib.reader.vault.clone();
        self.read_file(
            &lib,
            move || transfer::read(&path, &vault, saving::now()?),
            |ui, (file, summary)| ui.confirm_import(file, &summary),
        );
    }

    /// The summary first: nothing has changed yet.
    fn confirm_import(self: &Rc<Self>, file: Arc<ImportFile>, summary: &ImportSummary) {
        let form = gtk::Box::new(gtk::Orientation::Vertical, 14);
        let text = note(&transfer::summary_text(summary));
        text.remove_css_class("dim-label");
        form.append(&text);
        let sheet = self.sheet("Import", (480, 300), &form, "Import");
        sheet.ok.set_sensitive(transfer::new_entries(summary) > 0);
        let status = sheet.status.clone();
        sheet.on_ok(self, move |ui, win| {
            say(&status, "");
            let (weak, shown) = (win.downgrade(), status.clone());
            let started = ui.commit(Change::Import(file.clone()), move |ui, outcome| match outcome {
                Ok(()) => {
                    if let Some(win) = weak.upgrade() {
                        ui.close_dialog(&win);
                    }
                    ui.say(transfer::DONE);
                }
                Err(text) => say(&shown, text),
            });
            if !started {
                say(&status, BUSY);
            }
        });
    }

    pub(super) fn export_passwords(self: &Rc<Self>) {
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        let name = if lib.recovery {
            None
        } else {
            lib.reader.source.requested.file_stem()
        };
        let name = name.map_or("export".into(), |s| s.to_string_lossy().into_owned());
        let question = "Export the passwords?";
        let warning = transfer::EXPORT_WARNING.trim_end_matches(question).trim_end();
        self.ask(question, warning, "Export…", move |ui| {
            let kind = Some(("CSV files", "csv"));
            let title = "Export as CSV Under a New Name (Not Encrypted)";
            ui.pick(title, Some(&format!("{name}.csv")), kind, |ui, path| {
                ui.export_to(path);
            });
        });
    }

    /// Also from a recovery copy: this writes nothing to the database.
    fn export_to(self: &Rc<Self>, path: PathBuf) {
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        let source = &lib.reader.source;
        let mut files = vec![source.path.clone(), source.requested.clone()];
        files.extend(self.key.borrow().clone());
        let protected = attachments::Protected {
            files,
            folder: Some(self.root.clone()),
        };
        let vault = lib.reader.vault.clone();
        lib.status.set_text("Writing the export…");
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        let job = gio::spawn_blocking(move || {
            // The text is wiped when it is dropped, whatever happens to the file.
            let csv = vault
                .export_csv()
                .map_err(|_| "Cannot export the passwords. Nothing was written.")?;
            transfer::write_new(&path, csv.as_bytes(), &protected)
        });
        let ui = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err(INTERRUPTED));
            drop(guard);
            let Some(ui) = ui.upgrade() else { return };
            let text = result.err().unwrap_or(EXPORTED);
            if ui.library.borrow().is_some() {
                ui.say(text);
            } else {
                // An unencrypted file is there now: say so on the locked window too.
                ui.notify_locked(text);
            }
        });
    }

    pub(super) fn merge_file(self: &Rc<Self>) {
        if self.editable().is_none() {
            return;
        }
        self.ask("Merge another file?", MERGE, "Choose the File…", |ui| {
            let kind = Some(("KeePass databases", "kdbx"));
            ui.pick("Choose the File to Merge", None, kind, |ui, path| {
                ui.merge_from(path);
            });
        });
    }

    fn merge_from(self: &Rc<Self>, path: PathBuf) {
        let Some(lib) = self.editable() else { return };
        self.read_file(
            &lib,
            move || keys::read(&path, DB_LIMIT),
            |ui, mut bytes| {
                let came = Arc::new(OnceLock::new());
                let change = Change::MergeFile(std::mem::take(bytes.as_mut_vec()), came.clone());
                ui.commit(change, move |ui, outcome| match outcome {
                    Ok(()) => {
                        if let Some(report) = came.get() {
                            ui.say(&merged_text(report));
                        }
                    }
                    Err(text) => ui.say(text),
                });
            },
        );
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::newdb::tests::{click, front, shows, unlocked, until};
    use super::*;
    use crate::saving::tests::{Scratch, read};
    use std::os::unix::fs::PermissionsExt;

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let s = Scratch::new()?;
        let folder = s.db.parent().ok_or("no folder")?.to_owned();
        let ui = unlocked(app, &s)?;
        let said = |text: &str| {
            let lib = ui.library.borrow().clone();
            lib.is_some_and(|l| l.status.text().contains(text))
        };
        let export = folder.join("export.csv");
        std::fs::write(&export, "name,url,username,password\nCame in,,u,p\n").map_err(|_| "write")?;
        for again in [false, true] {
            ui.import_from(export.clone());
            until(|| !ui.dialogs.borrow().is_empty());
            let win = front(&ui)?;
            assert!(shows(&win, "1 entry in the file (CSV)"));
            if again {
                assert!(shows(&win, "nothing to import"));
                ui.close_dialog(&win);
            } else {
                click(&win, "Import")?;
                until(|| ui.dialogs.borrow().is_empty());
                assert!(said("delete it now") && read(&s.db)?.entries.len() == 2);
            }
        }
        std::fs::write(&export, "nothing useful").map_err(|_| "write")?;
        ui.import_from(export.clone());
        until(|| said("cannot be imported"));

        // Never over a file, and private.
        ui.export_to(export.clone());
        until(|| said("already exists"));
        assert!(std::fs::read(&export).is_ok_and(|b| b == b"nothing useful"));
        let new = folder.join("new.csv");
        ui.export_to(new.clone());
        until(|| said("not encrypted"));
        let meta = std::fs::metadata(&new).map_err(|_| "no export")?;
        assert!(meta.permissions().mode() & 0o777 == 0o600 && meta.len() > 0);
        ui.export_to(ui.root.join("inside.csv"));
        until(|| said("Choose another file"));

        let copy = folder.join("other.kdbx");
        let data = s.branch(&read(&s.db)?, "from the copy")?;
        std::fs::write(&copy, data).map_err(|_| "write")?;
        ui.merge_from(copy.clone());
        until(|| said("Entries added: 1, changed: 0"));
        assert!(read(&s.db)?.entries.len() == 3);
        ui.merge_from(copy);
        until(|| said("already here"));
        ui.merge_from(export);
        until(|| said("Nothing was merged"));
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
