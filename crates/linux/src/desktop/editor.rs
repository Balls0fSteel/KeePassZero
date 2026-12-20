use super::*;
use crate::saving::{Change, Failure, Write};
use kpz_ffi::{
    EntryEdit, SecretString,
    desktop::{FIELDS, same_fields},
};

enum Input {
    Plain(gtk::Entry),
    Secret(gtk::PasswordEntry, gtk::CheckButton),
    Notes(gtk::TextBuffer),
}

struct Field {
    name: &'static str,
    original: String,
    input: Input,
}

impl Field {
    fn new(form: &gtk::Box, name: &'static str, original: String, secret: bool, existing: bool) -> Self {
        let caption = label(if name == "UserName" { "Username" } else { name }, "heading");
        form.append(&caption);
        let input = if secret {
            let entry = gtk::PasswordEntry::new();
            entry.set_placeholder_text(Some(if existing {
                "Leave blank to keep the current value"
            } else {
                "Enter a value"
            }));
            form.append(&entry);
            let clear = gtk::CheckButton::with_label("Clear existing value");
            clear.set_visible(existing);
            let weak = entry.downgrade();
            clear.connect_toggled(move |c| {
                if let Some(e) = weak.upgrade() {
                    e.set_sensitive(!c.is_active());
                }
            });
            form.append(&clear);
            Input::Secret(entry, clear)
        } else if name == "Notes" || original.len() > 60000 || original.contains(['\n', '\r']) {
            let view = gtk::TextView::new();
            view.set_wrap_mode(gtk::WrapMode::WordChar);
            let buffer = view.buffer();
            buffer.set_enable_undo(false);
            buffer.set_text(&original);
            let pane = scroll(&view);
            pane.set_min_content_height(100);
            form.append(&pane);
            Input::Notes(buffer)
        } else {
            let entry = gtk::Entry::new();
            entry.set_enable_undo(false);
            entry.set_text(&original);
            form.append(&entry);
            Input::Plain(entry)
        };
        Self {
            name,
            original,
            input,
        }
    }

    fn change(&self) -> Option<String> {
        let value = match &self.input {
            Input::Plain(entry) => entry.text().to_string(),
            Input::Secret(entry, clear) => {
                if clear.is_active() {
                    return Some(String::new());
                }
                return (!entry.text().is_empty()).then(|| entry.text().to_string());
            }
            Input::Notes(buffer) => buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .to_string(),
        };
        (value != self.original).then_some(value)
    }

    fn wipe(&self) {
        match &self.input {
            Input::Plain(e) => e.set_text(""),
            Input::Secret(e, _) => e.set_text(""),
            Input::Notes(b) => b.set_text(""),
        }
    }
}

pub(super) struct Editor {
    pub(super) win: gtk::Window,
    target: Target,
    fields: Vec<Field>,
    upgrade: Option<gtk::CheckButton>,
    status: gtk::Label,
    saving: Cell<bool>,
    stale: Cell<bool>,
    prior: RefCell<Option<Arc<kpz_ffi::Vault>>>,
}

impl Editor {
    fn change(&self) -> Option<Change> {
        if matches!(self.target, Target::Group(_) | Target::NewGroup(_)) {
            return self
                .fields
                .first()?
                .change()
                .map(|s| Change::Group(self.target.clone(), s));
        }
        let changes: Vec<_> = self
            .fields
            .iter()
            .filter_map(|f| {
                f.change().map(|text| EntryEdit::SetField {
                    name: f.name.to_owned(),
                    value: SecretString::new(text),
                    protect: None,
                })
            })
            .collect();
        (!changes.is_empty()).then(|| Change::Fields(self.target.clone(), changes))
    }

    fn close(&self) {
        gtk::prelude::GtkWindowExt::set_focus(&self.win, None::<&gtk::Widget>);
        for f in &self.fields {
            f.wipe();
        }
        self.win.destroy();
    }

    fn request(&self, lib: &Library, root: PathBuf, change: Change) -> saving::Result<Write> {
        if lib.recovery {
            return Err("Recovery copies are read-only.");
        }
        Ok(Write {
            root,
            source: lib.reader.source.clone(),
            snapshot: if self.stale.get() {
                self.prior.take().ok_or(saving::LOST)?
            } else {
                lib.reader.vault.edit_snapshot().map_err(|_| saving::ENCRYPT)?
            },
            change,
            upgrade: self.upgrade.as_ref().is_some_and(|c| c.is_active()),
        })
    }

    fn submit(self: &Rc<Self>, ui: &Rc<Desktop>, delete: bool) {
        if self.stale.get() {
            self.status
                .set_text("This entry changed. Close to keep a draft, then reopen.");
            return;
        }
        if ui.busy.get() {
            self.status.set_text("Wait for the other save to finish.");
            return;
        }
        if self.upgrade.as_ref().is_some_and(|c| !c.is_active()) {
            self.status.set_text("Confirm the format upgrade first.");
            return;
        }
        let change = if delete {
            let Target::Entry(id) = &self.target else { return };
            Change::Delete(id.clone())
        } else {
            let Some(change) = self.change() else {
                self.status.set_text("Nothing changed.");
                return;
            };
            change
        };
        let Some(lib) = ui.library.borrow().clone() else {
            return;
        };
        let Ok(write) = self.request(&lib, ui.root.clone(), change) else {
            ui.lock();
            ui.show_form(saving::ENCRYPT);
            return;
        };
        ui.busy.set(true);
        self.saving.set(true);
        self.status.set_text("Encrypting and verifying…");
        gtk::prelude::GtkWindowExt::set_focus(&self.win, None::<&gtk::Widget>);
        self.win.set_sensitive(false);
        let guard = self.win.application().map(|a| a.hold());
        let job = gio::spawn_blocking(move || write.commit());
        let weak = Rc::downgrade(ui);
        let source = Rc::downgrade(&lib);
        let editor = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err(Failure::Lock(saving::KEPT)));
            drop(guard);
            let Some(ui) = weak.upgrade() else { return };
            ui.busy.set(false);
            // Lock, close or switching files always wins over a late result.
            if ui.library.borrow().is_none() {
                ui.notify_locked(match &result {
                    Ok(saved) => saved.message,
                    Err(Failure::Lock(text)) => text,
                    Err(Failure::Retry(_)) => saving::LOST,
                });
                return;
            }
            let (Some(editor), Some(old), Some(win)) =
                (editor.upgrade(), source.upgrade(), ui.window.upgrade())
            else {
                return;
            };
            if !ui.library.borrow().as_ref().is_some_and(|l| Rc::ptr_eq(l, &old)) {
                return;
            }
            match result {
                Ok(saved) => {
                    ui.dismiss(&editor, false);
                    for other in ui.editors.borrow().iter() {
                        let same = match &other.target {
                            Target::Entry(id) => {
                                same_fields(&old.reader.vault, &saved.reader.vault, id)
                                    && saved.reader.entries.iter().any(|e| &e.id == id)
                            }
                            Target::Group(id) => {
                                old.reader.groups.iter().find(|g| &g.id == id).map(|g| &g.name)
                                    == saved.reader.groups.iter().find(|g| &g.id == id).map(|g| &g.name)
                            }
                            Target::New(id) | Target::NewGroup(id) => {
                                saved.reader.groups.iter().any(|g| &g.id == id)
                            }
                        };
                        if !same && !other.stale.replace(true) {
                            // Even a remote deletion must leave a base for this draft.
                            other.prior.replace(old.reader.vault.edit_snapshot().ok());
                            other.status.set_text("Changed elsewhere. Close to keep a draft.");
                        }
                    }
                    old.clear();
                    let new = Library::show(&win, saved.reader, false);
                    new.restore_selection(&old);
                    if let Some(id) = saved.selected {
                        new.select(&id);
                    }
                    new.status.set_text(saved.message);
                    ui.library.replace(Some(new));
                }
                Err(Failure::Lock(message)) => {
                    ui.lock();
                    ui.show_form(message);
                }
                Err(Failure::Retry(message)) => {
                    editor.saving.set(false);
                    editor.win.set_sensitive(true);
                    editor.status.set_text(message);
                }
            }
        });
    }
}

impl Desktop {
    pub(super) fn edit(self: &Rc<Self>, action: &str) {
        if self.busy.get() {
            return;
        }
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        let Some(target) = lib.target(action) else {
            lib.status.set_text("Select a group or entry first.");
            return;
        };
        if let Some(open) = self.editors.borrow().iter().find(|e| e.target == target) {
            open.win.present();
            return;
        }
        let Some(parent) = self.window.upgrade() else {
            return;
        };
        let Ok(info) = lib.reader.vault.info() else { return };
        let (title, group) = match &target {
            Target::Entry(_) => ("Edit Entry", false),
            Target::New(_) => ("New Entry", false),
            Target::Group(_) => ("Rename Group", true),
            Target::NewGroup(_) => ("New Group", true),
        };
        let win = gtk::Window::builder()
            .title(title)
            .transient_for(&parent)
            .default_width(490)
            .default_height(if group { 320 } else { 680 })
            .build();
        win.set_application(parent.application().as_ref());
        self.track_activity(&win);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
        pad(&form, 18);
        let mut fields = Vec::new();
        if group {
            let name = if let Target::Group(id) = &target {
                lib.reader
                    .groups
                    .iter()
                    .find(|g| &g.id == id)
                    .map(|g| g.name.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            fields.push(Field::new(&form, "Name", name, false, false));
        } else {
            let entry = if let Target::Entry(id) = &target {
                let Ok(e) = lib.reader.vault.entry(id.clone()) else {
                    return;
                };
                Some(e)
            } else {
                None
            };
            if let Target::New(id) = &target
                && let Some(g) = lib.reader.groups.iter().find(|g| &g.id == id)
            {
                let location = label(&format!("In {}", g.path.join(" / ")), "dim-label");
                location.set_ellipsize(gtk::pango::EllipsizeMode::Start);
                form.append(&location);
            }
            for name in FIELDS {
                let field = entry
                    .as_ref()
                    .and_then(|e| e.fields.iter().find(|f| f.name == name));
                let secret = name == "Password" || field.is_some_and(|f| f.sensitive);
                let text = field.and_then(|f| f.value.clone()).unwrap_or_default();
                fields.push(Field::new(
                    &form,
                    name,
                    text,
                    secret,
                    field.is_some_and(|f| f.has_value),
                ));
            }
        }
        if kpz_ffi::kdf_settings_weakness(info.kdf).is_some() {
            let weak = label("Weak key derivation settings. Saving preserves them.", "warning");
            weak.set_wrap(true);
            form.append(&weak);
        }
        let upgrade = info.needs_upgrade.then(|| {
            let check = gtk::CheckButton::with_label("Upgrade this database from KDBX 3.1 to 4.1 on save");
            if info.missing_header_hash {
                form.append(&label("The old header could not be authenticated.", "warning"));
            }
            form.append(&check);
            check
        });
        page.append(&scroll(&form));
        let status = label(
            "Closing keeps changed fields in Recover. Discard drops them.",
            "dim-label",
        );
        status.set_margin_start(16);
        status.set_wrap(true);
        status.set_max_width_chars(52);
        page.append(&status);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        pad(&bar, 12);
        let discard = gtk::Button::with_label("Discard");
        bar.append(&discard);
        let remove = gtk::Button::with_label("Delete…");
        remove.set_visible(matches!(target, Target::Entry(_)));
        bar.append(&remove);
        let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        space.set_hexpand(true);
        bar.append(&space);
        let save = gtk::Button::with_label("Save");
        save.add_css_class("suggested-action");
        bar.append(&save);
        page.append(&bar);
        win.set_child(Some(&page));
        let editor = Rc::new(Editor {
            win,
            target,
            fields,
            status,
            upgrade,
            saving: Cell::default(),
            stale: Cell::default(),
            prior: RefCell::default(),
        });
        let pair = (Rc::downgrade(self), Rc::downgrade(&editor));
        let resolve = move || Some((pair.0.upgrade()?, pair.1.upgrade()?));
        let get = resolve.clone();
        save.connect_clicked(move |_| {
            if let Some((ui, e)) = get() {
                e.submit(&ui, false);
            }
        });
        let get = resolve.clone();
        discard.connect_clicked(move |_| {
            if let Some((ui, e)) = get() {
                ui.dismiss(&e, false);
            }
        });
        let get = resolve.clone();
        remove.connect_clicked(move |_| {
            let Some((_, e)) = get() else { return };
            let dialog = gtk::AlertDialog::builder()
                .message("Delete this entry?")
                .detail("Unsaved field changes will be discarded. Deletion is permanent if the recycle bin is disabled.")
                .buttons(["Cancel", "Delete"])
                .cancel_button(0)
                .default_button(0)
                .modal(true)
                .build();
            let get = get.clone();
            dialog.choose(Some(&e.win), gio::Cancellable::NONE, move |choice| {
                if matches!(choice, Ok(1)) && let Some((ui, e)) = get() {
                    e.submit(&ui, true);
                }
            });
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let get = resolve.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            if state.contains(gdk::ModifierType::CONTROL_MASK)
                && let Some((ui, e)) = get()
            {
                if key == gdk::Key::l {
                    ui.lock();
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::s {
                    e.submit(&ui, false);
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        editor.win.add_controller(keys);
        editor.win.connect_close_request(move |_| {
            if let Some((ui, e)) = resolve()
                && !e.saving.get()
            {
                ui.dismiss(&e, true);
            }
            glib::Propagation::Stop
        });
        self.editors.borrow_mut().push(editor.clone());
        editor.win.present();
    }

    fn dismiss(self: &Rc<Self>, editor: &Rc<Editor>, keep: bool) {
        self.editors.borrow_mut().retain(|e| !Rc::ptr_eq(e, editor));
        if keep && let Some(lib) = self.library.borrow().as_ref() {
            self.keep_drafts(lib, std::slice::from_ref(editor));
        }
        editor.close();
    }

    pub(super) fn close_editors(self: &Rc<Self>, lib: &Rc<Library>) {
        let editors = self.editors.take();
        self.keep_drafts(lib, &editors);
        for e in editors {
            e.close();
        }
    }

    fn keep_drafts(self: &Rc<Self>, lib: &Rc<Library>, editors: &[Rc<Editor>]) {
        let mut drafts = Vec::new();
        let mut failed = false;
        for e in editors {
            if !e.saving.get()
                && let Some(change) = e.change()
            {
                match e.request(lib, self.root.clone(), change) {
                    Ok(write) => drafts.push(write),
                    Err(_) => failed = true,
                }
            }
        }
        if drafts.is_empty() && !failed {
            return;
        }
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        let weak = Rc::downgrade(self);
        let session = Rc::downgrade(lib);
        let job = gio::spawn_blocking(move || {
            for draft in drafts {
                if draft.draft().is_err() {
                    failed = true;
                }
            }
            if failed { saving::LOST } else { saving::DRAFT }
        });
        glib::spawn_future_local(async move {
            let message = job.await.unwrap_or(saving::LOST);
            drop(guard);
            if let Some(ui) = weak.upgrade() {
                if let Some(lib) = session.upgrade().filter(|l| !l.reader.vault.is_locked()) {
                    lib.status.set_text(message);
                } else if ui.library.borrow().is_none() && ui.pending.borrow().is_none() {
                    ui.notify_locked(message);
                }
            }
        });
    }
}
