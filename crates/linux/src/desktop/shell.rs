//! What every window and action shares: saving a change, modal dialogs, questions and file
//! dialogs. Locking closes all of them and wipes what they show.
use super::*;
use crate::saving::{Change, Failure, Write};
use kpz_ffi::desktop::same_fields;

pub(super) type Outcome = std::result::Result<(), &'static str>;

/// Empty every text a window shows, so that nothing stays in its widgets.
pub(super) fn wipe(widget: &gtk::Widget) {
    if let Some(text) = widget.downcast_ref::<gtk::Label>() {
        text.set_text("");
        return;
    }
    if let Some(view) = widget.downcast_ref::<gtk::TextView>() {
        view.buffer().set_text("");
        return;
    }
    if let Some(edit) = widget.dynamic_cast_ref::<gtk::Editable>() {
        edit.set_text("");
        return;
    }
    let mut next = widget.first_child();
    while let Some(child) = next {
        next = child.next_sibling();
        wipe(&child);
    }
}

fn close(win: &gtk::Window) {
    gtk::prelude::GtkWindowExt::set_focus(win, None::<&gtk::Widget>);
    if let Some(child) = win.child() {
        wipe(&child);
    }
    win.destroy();
}

const SAVING: &str = "Encrypting and verifying…";

pub(super) fn saving_text(vault: &kpz_ffi::Vault, change: Option<&Change>) -> &'static str {
    let asks = matches!(
        change,
        Some(Change::Key(
            _,
            saving::Hardware::New(_) | saving::Hardware::Keep(_)
        ))
    );
    if asks || saving::keyed(vault) {
        hwkey::TOUCH
    } else {
        SAVING
    }
}

impl Desktop {
    /// The unlocked database, unless a save is running or it is a recovery copy.
    pub(super) fn editable(self: &Rc<Self>) -> Option<Rc<Library>> {
        let lib = self.library.borrow().clone()?;
        if lib.recovery {
            lib.status.set_text("Recovery copies are read-only.");
            return None;
        }
        if self.busy.get() {
            lib.status.set_text("Wait for the other save to finish.");
            return None;
        }
        Some(lib)
    }

    pub(super) fn say(&self, text: &str) {
        if let Some(lib) = self.library.borrow().as_ref() {
            lib.status.set_text(text);
        }
    }

    /// A modal window over the main one (or over the newest dialog). It closes on Escape and
    /// on lock, which also wipes every text in it. Close it with `close_dialog`.
    pub(super) fn dialog(
        self: &Rc<Self>,
        title: &str,
        (width, height): (i32, i32),
        child: &impl IsA<gtk::Widget>,
    ) -> gtk::Window {
        let win = gtk::Window::builder()
            .title(title)
            .modal(true)
            .default_width(width)
            .default_height(look::fit(self.window.upgrade().as_ref(), height))
            .child(child)
            .build();
        win.add_css_class("kpz");
        win.set_titlebar(Some(&gtk::HeaderBar::new()));
        if let Some(main) = self.window.upgrade() {
            win.set_application(main.application().as_ref());
            let over = self.dialogs.borrow().last().cloned();
            win.set_transient_for(Some(&over.unwrap_or_else(|| main.upcast())));
        }
        self.track_activity(&win);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (ui, weak) = (Rc::downgrade(self), win.downgrade());
        keys.connect_key_pressed(move |_, key, _, state| {
            let (Some(ui), Some(win)) = (ui.upgrade(), weak.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            if ui.lock_or_quit(key, state) {
            } else if key == gdk::Key::Escape && win.is_sensitive() {
                ui.close_dialog(&win);
            } else {
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        });
        win.add_controller(keys);
        let ui = Rc::downgrade(self);
        win.connect_close_request(move |win| {
            // A dialog that is saving is insensitive and stays until the result is known.
            if win.is_sensitive()
                && let Some(ui) = ui.upgrade()
            {
                ui.close_dialog(win);
            }
            glib::Propagation::Stop
        });
        self.dialogs.borrow_mut().push(win.clone());
        win.present();
        win
    }

    /// Cancel and the main button of a dialog, at its top, where they stay in sight. Returns
    /// the main button, which Enter presses too.
    pub(super) fn decide(self: &Rc<Self>, win: &gtk::Window, title: &str) -> gtk::Button {
        let cancel = gtk::Button::with_label("Cancel");
        let ok = gtk::Button::with_label(title);
        ok.add_css_class("suggested-action");
        if let Some(bar) = win.titlebar().and_downcast::<gtk::HeaderBar>() {
            bar.set_show_title_buttons(false);
            bar.pack_start(&cancel);
            bar.pack_end(&ok);
        }
        win.set_default_widget(Some(&ok));
        let (ui, weak) = (Rc::downgrade(self), win.downgrade());
        cancel.connect_clicked(move |_| {
            if let (Some(ui), Some(win)) = (ui.upgrade(), weak.upgrade()) {
                ui.close_dialog(&win);
            }
        });
        ok
    }

    pub(super) fn close_dialog(&self, win: &gtk::Window) {
        self.dialogs.borrow_mut().retain(|w| w != win);
        close(win);
    }

    /// Part of locking: dialogs, questions and file choosers of the session go away.
    pub(super) fn close_dialogs(&self) {
        self.asking.replace(gio::Cancellable::new()).cancel();
        loop {
            let last = self.dialogs.borrow_mut().pop();
            let Some(win) = last else { break };
            close(&win);
        }
    }

    /// The window a question or file dialog belongs to.
    pub(super) fn front(&self) -> Option<gtk::Window> {
        let last = self.dialogs.borrow().last().cloned();
        last.or_else(|| self.window.upgrade().map(|w| w.upcast()))
    }

    /// Ask before `then` runs. Cancel is the default; locking takes the question away.
    pub(super) fn ask(
        self: &Rc<Self>,
        message: &str,
        detail: &str,
        button: &str,
        then: impl FnOnce(&Rc<Self>) + 'static,
    ) {
        let then = std::cell::Cell::new(Some(then));
        let over = self.front();
        self.put_question(
            over.as_ref(),
            message,
            detail,
            &["Cancel", button],
            move |ui, _| {
                if let Some(then) = then.take() {
                    then(ui);
                }
            },
        );
    }

    /// A question over `over` with `buttons`, of which the first cancels and is the default.
    /// `then` gets the number of another one. A window of our own, not `gtk::AlertDialog`,
    /// so that Ctrl+L and Ctrl+Q work in it too.
    pub(super) fn put_question(
        self: &Rc<Self>,
        over: Option<&gtk::Window>,
        message: &str,
        detail: &str,
        buttons: &[&str],
        then: impl Fn(&Rc<Self>, usize) + 'static,
    ) {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        pad(&page, 20);
        for (text, style) in [(message, "heading"), (&detail.replace("\r\n", "\n"), "body")] {
            let text = label(text, style);
            text.set_wrap(true);
            text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            text.set_max_width_chars(48);
            page.append(&text);
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::End);
        row.set_margin_top(8);
        page.append(&row);
        let win = self.dialog("KeePassZero", (440, -1), &page);
        if let Some(over) = over {
            win.set_transient_for(Some(over));
        }
        let then = Rc::new(then);
        for (number, name) in buttons.iter().enumerate() {
            let button = gtk::Button::with_label(name);
            row.append(&button);
            if number == 0 {
                win.set_default_widget(Some(&button));
                button.grab_focus();
            }
            let (ui, weak, then) = (Rc::downgrade(self), win.downgrade(), then.clone());
            button.connect_clicked(move |_| {
                let (Some(ui), Some(win)) = (ui.upgrade(), weak.upgrade()) else {
                    return;
                };
                ui.close_dialog(&win);
                if number > 0 {
                    then(&ui, number);
                }
            });
        }
    }

    /// Ctrl+L and Ctrl+Q, which work in every window of ours. `true`: it was one of them.
    pub(super) fn lock_or_quit(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> bool {
        if !state.contains(gdk::ModifierType::CONTROL_MASK) {
            return false;
        }
        match key.to_lower() {
            gdk::Key::l => self.lock(),
            gdk::Key::q => self.quit(),
            _ => return false,
        }
        true
    }

    /// Let the user pick a local file to read, or with `name` a new file to write. Nothing
    /// happens when the choice is cancelled or the app locks meanwhile.
    pub(super) fn pick(
        self: &Rc<Self>,
        title: &str,
        name: Option<&str>,
        suffix: Option<(&str, &str)>,
        then: impl FnOnce(&Rc<Self>, PathBuf) + 'static,
    ) {
        let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
        if let Some((kind, suffix)) = suffix {
            let filter = gtk::FileFilter::new();
            filter.add_suffix(suffix);
            filter.set_name(Some(kind));
            let all = gtk::FileFilter::new();
            all.add_pattern("*");
            all.set_name(Some("All files"));
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            filters.append(&all);
            dialog.set_filters(Some(&filters));
            dialog.set_default_filter(Some(&filter));
        }
        let weak = Rc::downgrade(self);
        let asking = self.asking.borrow().clone();
        let guard = asking.clone();
        let done = move |result: std::result::Result<gio::File, glib::Error>| {
            let (Ok(file), Some(ui)) = (result, weak.upgrade()) else {
                return;
            };
            if guard.is_cancelled() {
                return;
            }
            match file.path() {
                Some(path) => then(&ui, path),
                None => ui.say("Choose a local file."),
            }
        };
        let front = self.front();
        if let Some(name) = name {
            dialog.set_initial_name(Some(name));
            dialog.save(front.as_ref(), Some(&asking), done);
        } else {
            dialog.open(front.as_ref(), Some(&asking), done);
        }
    }

    /// Save one change from the menu or a dialog: encrypted, verified, backed up, merged with
    /// a file that changed. `done` runs when the new state is shown, or with the reason why
    /// nothing was saved. It does not run when the app locks. `false`: nothing was started.
    pub(super) fn commit(
        self: &Rc<Self>,
        change: Change,
        done: impl FnOnce(&Rc<Self>, Outcome) + 'static,
    ) -> bool {
        let Some(lib) = self.editable() else {
            return false;
        };
        let Ok(info) = lib.reader.vault.info() else {
            return false;
        };
        if !info.needs_upgrade {
            return self.start(&lib, change, false, done);
        }
        let mut detail = "This database uses the old KDBX 3.1 format. Saving upgrades it to KDBX 4.1. A backup of the old file is kept.".to_owned();
        if info.missing_header_hash {
            detail.push_str(" The old header could not be authenticated.");
        }
        self.ask("Upgrade this database?", &detail, "Upgrade and Save", move |ui| {
            if let Some(lib) = ui.editable() {
                ui.start(&lib, change, true, done);
            }
        });
        true
    }

    /// `commit` with the outcome in the status line, for actions without a dialog.
    pub(super) fn change(self: &Rc<Self>, change: Change) {
        self.commit(change, |ui, outcome| {
            if let Err(text) = outcome {
                ui.say(text);
            }
        });
    }

    fn start(
        self: &Rc<Self>,
        lib: &Rc<Library>,
        change: Change,
        upgrade: bool,
        done: impl FnOnce(&Rc<Self>, Outcome) + 'static,
    ) -> bool {
        if !lib.link.hold(&lib.reader.vault) {
            self.say("Wait for the browser request to finish.");
            return false;
        }
        let Ok(snapshot) = lib.reader.vault.edit_snapshot() else {
            self.lock();
            self.show_form(saving::ENCRYPT);
            return false;
        };
        let text = saving_text(&lib.reader.vault, Some(&change));
        let write = Write {
            root: self.root.clone(),
            source: lib.reader.source.clone(),
            snapshot,
            change,
            upgrade,
        };
        lib.status.set_text(text);
        self.run_write(lib, write, done);
        true
    }

    /// Run a save off the main thread and show its result.
    pub(super) fn run_write(
        self: &Rc<Self>,
        lib: &Rc<Library>,
        write: Write,
        done: impl FnOnce(&Rc<Self>, Outcome) + 'static,
    ) {
        self.busy.set(true);
        // Another window or process may have changed how many backups to keep.
        self.settings.borrow_mut().refresh();
        self.apply_backups();
        if !matches!(write.change, Change::Key(..)) {
            // Left over from a key change that was called off.
            self.next_key.take();
        }
        let front = self.dialogs.borrow().last().cloned();
        if let Some(win) = &front {
            win.set_sensitive(false);
        }
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        let browser = matches!(write.change, Change::Browser { revoke: None });
        // What the browser changed goes with this save. If the change is refused after a lock,
        // a copy in Recover is all that is left of it.
        let vault = &lib.reader.vault;
        let rescue = (!browser && lib.link.unsaved(vault))
            .then(|| vault.edit_snapshot().ok())
            .flatten()
            .map(|snapshot| Write {
                root: write.root.clone(),
                source: write.source.clone(),
                snapshot,
                change: Change::Browser { revoke: None },
                upgrade: false,
            });
        let job = gio::spawn_blocking(move || {
            let mut kept = None;
            let result = write.commit_or_keep(&mut kept);
            if let (Err(Failure::Retry(_)), None, Some(rescue)) = (&result, &kept, rescue) {
                kept = rescue.draft().ok();
            }
            (result, kept)
        });
        let weak = Rc::downgrade(self);
        let source = Rc::downgrade(lib);
        let path = lib.reader.source.requested.clone();
        glib::spawn_future_local(async move {
            let (result, kept) = job.await.unwrap_or((Err(Failure::Lock(saving::KEPT)), None));
            drop(guard);
            let Some(ui) = weak.upgrade() else { return };
            ui.busy.set(false);
            let key = ui.next_key.take().filter(|_| result.is_ok());
            if let Some(key) = key
                && ui.path.borrow().as_ref() == Some(&path)
            {
                let (key, slot) = key;
                ui.key.replace(key);
                ui.slot.replace(Some((path.clone(), slot)));
                ui.settings.borrow_mut().set_key_slot(&path, slot);
                if ui.library.borrow().is_none() && ui.pending.borrow().is_none() {
                    ui.show_form("");
                }
            }
            // Lock, close or switching files always wins over a late result.
            let now = ui.library.borrow().clone();
            let old = source
                .upgrade()
                .filter(|old| now.as_ref().is_some_and(|l| Rc::ptr_eq(l, old)));
            let Some(old) = old else {
                match &result {
                    Ok(saved) if now.is_none() => ui.notify_locked(saved.message),
                    Ok(_) => {}
                    Err(Failure::Lock(text)) => ui.report(text),
                    Err(Failure::Retry(_)) if kept.is_some() => ui.report(saving::DRAFT),
                    Err(Failure::Retry(_)) => ui.report(saving::LOST),
                }
                return;
            };
            let Some(win) = ui.window.upgrade() else { return };
            if let Some(copy) = kept {
                // The change is still here to be tried again.
                let _ = std::fs::remove_file(copy);
            }
            if let Some(win) = &front {
                win.set_sensitive(true);
            }
            match result {
                Ok(saved) => {
                    ui.mark_stale(&old, &saved.reader);
                    let copied = old.retire();
                    let new = Library::show(&ui, &win, saved.reader, false);
                    new.restore_selection(&old);
                    new.keep_copied(copied);
                    if let Some(id) = saved.selected {
                        new.reveal_entry(&id);
                    }
                    new.status.set_text(saved.message);
                    ui.library.replace(Some(new));
                    done(&ui, Ok(()));
                }
                Err(Failure::Lock(message)) => {
                    ui.lock();
                    ui.show_form(message);
                }
                Err(Failure::Retry(message)) => {
                    old.link.release(browser);
                    if [SAVING, hwkey::TOUCH].contains(&old.status.text().as_str()) {
                        old.status.set_text("");
                    }
                    done(&ui, Err(message));
                }
            }
        });
    }

    /// Editors whose entry or group is not the one they were opened on any more.
    fn mark_stale(&self, old: &Library, saved: &Reader) {
        for other in self.editors.borrow().iter().filter(|e| !e.saving.get()) {
            let same = match &other.target {
                Target::Entry(id) => {
                    same_fields(&old.reader.vault, &saved.vault, id) && saved.vault.entry(id.clone()).is_ok()
                }
                Target::Group(id) => {
                    old.reader.groups.iter().find(|g| &g.id == id).map(|g| &g.name)
                        == saved.groups.iter().find(|g| &g.id == id).map(|g| &g.name)
                }
                Target::New(id) | Target::NewGroup(id) => saved.groups.iter().any(|g| &g.id == id),
            };
            if !same && !other.stale.replace(true) {
                // Even a remote deletion must leave a base for this draft.
                other.prior.replace(old.reader.vault.edit_snapshot().ok());
                other
                    .status
                    .set_text("Changed elsewhere. Cancel, then keep a draft.");
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::saving::tests::{Scratch, read};
    use newdb::tests::shows;
    use passgen::tests::{session, unlock, until};

    /// Put this database in the window, as an unlock that ends now does.
    fn put(ui: &Rc<Desktop>, path: &Path) -> std::result::Result<(), &'static str> {
        let win = ui.window.upgrade().ok_or("no window")?;
        ui.library
            .replace(Some(Library::show(ui, &win, read(path)?, false)));
        Ok(())
    }

    fn status(ui: &Desktop) -> String {
        let lib = ui.library.borrow();
        lib.as_ref()
            .map(|l| l.status.text().to_string())
            .unwrap_or_default()
    }

    /// A save that fails after the lock is told wherever the user is by then.
    fn late_failures(app: &gtk::Application) -> std::result::Result<(), &'static str> {
        let (s, ui) = session(app)?;
        let win = ui.window.upgrade().ok_or("no window")?;
        let id = || {
            let lib = ui.library.borrow().clone().ok_or("no library")?;
            lib.row().map(|r| r.id).ok_or("no entry")
        };
        let folder = std::fs::read_dir(&s.root)
            .ok()
            .and_then(|mut d| d.next()?.ok())
            .ok_or("no state")?;
        let hold = std::fs::File::open(folder.path()).map_err(|_| "no folder")?;
        hold.try_lock().map_err(|_| "busy")?;
        ui.change(Change::Duplicate(id()?));
        ui.lock();
        put(&ui, &s.db)?;
        until(|| !ui.busy.get());
        assert!(status(&ui) == saving::KEPT);
        drop(hold);
        // A save that worked is no news there.
        ui.change(Change::Duplicate(id()?));
        ui.lock();
        put(&ui, &s.db)?;
        until(|| !ui.busy.get());
        assert!(!status(&ui).starts_with("Saved"));
        ui.lock();
        // During an unlock it waits for the page that follows, whichever that is.
        let start = |password: &[u8]| {
            ui.unlock(s.db.clone(), SecretBytes::new(password.to_vec()));
            ui.report(saving::LOST);
            until(|| ui.pending.borrow().is_none());
        };
        start(b"wrong");
        assert!(ui.library.borrow().is_none() && shows(&win, saving::LOST));
        start(b"demopass");
        assert!(status(&ui) == saving::LOST && ui.late.take().is_none());
        // The Recover page has no line for it.
        ui.recover();
        ui.report(saving::LOST);
        ui.lock();
        assert!(shows(&win, saving::LOST));
        win.close();
        Ok(())
    }

    fn one_window_per_database(app: &gtk::Application) -> std::result::Result<(), &'static str> {
        const OTHER: &str = "already open in another window";
        let s = Scratch::new()?;
        let link = s.db.with_file_name("link.kdbx");
        std::os::unix::fs::symlink(&s.db, &link).map_err(|_| "no link")?;
        let window = || Desktop::with_root(app, Some(s.db.clone()), s.root.clone(), None);
        let (first, second) = (window(), window());
        let win = second.window.upgrade().ok_or("no window")?;
        let refused = |path: &Path| {
            second.unlock(path.into(), SecretBytes::new(b"demopass".to_vec()));
            let refused = second.pending.borrow().is_none() && shows(&win, OTHER);
            second.lock();
            refused
        };
        // Both unlock at the same time.
        first.unlock(link.clone(), SecretBytes::new(b"demopass".to_vec()));
        assert!(refused(&s.db) && refused(&link));
        until(|| first.pending.borrow().is_none());
        assert!(first.library.borrow().is_some() && refused(&s.db) && refused(&link));
        // A save puts a new file in the place of the old one.
        let id = first
            .library
            .borrow()
            .as_ref()
            .and_then(|l| l.row())
            .ok_or("no entry")?
            .id;
        first.change(Change::Duplicate(id));
        until(|| !first.busy.get());
        assert!(status(&first).starts_with("Saved") && refused(&s.db) && refused(&link));
        first.lock();
        // The other window got there while this one was unlocking.
        second.unlock(s.db.clone(), SecretBytes::new(b"demopass".to_vec()));
        put(&first, &s.db)?;
        until(|| second.pending.borrow().is_none());
        assert!(second.library.borrow().is_none() && shows(&win, OTHER));
        first.lock();
        unlock(&second)?;
        win.close();
        first.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }

    fn a_copy_outlives_a_save(app: &gtk::Application) -> std::result::Result<(), &'static str> {
        let (s, ui) = session(app)?;
        let win = ui.window.upgrade().ok_or("no window")?;
        let clipboard = win.clipboard();
        let lib = || ui.library.borrow().clone().ok_or("no library");
        assert!(lib()?.copy_field("Password") && clipboard.is_local());
        let copied = clipboard.content();
        let old = lib()?;
        ui.change(Change::Duplicate(old.row().ok_or("no entry")?.id));
        until(|| !ui.busy.get());
        assert!(!Rc::ptr_eq(&old, &lib()?) && old.reader.vault.is_locked());
        assert!(copied.is_some() && clipboard.content() == copied);
        // The same with a change from outside.
        let baseline = read(&crate::reader::tests::fixture(crate::reader::tests::FAST))?;
        let old = lib()?;
        std::fs::write(&s.db, s.branch(&baseline, "from outside")?).map_err(|_| "write")?;
        until(|| lib().is_ok_and(|l| !Rc::ptr_eq(&old, &l)));
        assert!(clipboard.content() == copied);
        // The time runs from the copy, and its end does not wipe what is said meanwhile.
        ui.say("something else");
        lib()?.age_copy(Duration::from_secs(30));
        lib()?.tick();
        assert!(clipboard.content().is_none() && status(&ui) == "something else");
        // The X server tells of the cleared clipboard a moment later.
        let start = Instant::now();
        until(|| start.elapsed() > Duration::from_millis(300));
        // A lock still clears at once.
        assert!(lib()?.copy_field("Password"));
        ui.change(Change::Duplicate(lib()?.row().ok_or("no entry")?.id));
        until(|| !ui.busy.get());
        assert!(clipboard.content().is_some());
        ui.lock();
        assert!(clipboard.content().is_none());
        win.close();
        Ok(())
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> std::result::Result<(), &'static str> {
        late_failures(app)?;
        one_window_per_database(app)?;
        a_copy_outlives_a_save(app)
    }
}
