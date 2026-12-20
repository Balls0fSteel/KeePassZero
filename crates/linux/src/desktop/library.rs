use super::*;
use crate::reader::matches;
use zeroize::Zeroizing;

pub(super) struct Library {
    pub(super) reader: Reader,
    pub(super) recovery: bool,
    pub(super) search: gtk::SearchEntry,
    groups: gtk::ListBox,
    visible: RefCell<Vec<usize>>,
    titles: gtk::StringList,
    selection: gtk::SingleSelection,
    detail: gtk::Box,
    pub(super) status: gtk::Label,
    count: gtk::Label,
    otp: gtk::Label,
    remaining: gtk::Label,
    copied: RefCell<Option<(glib::WeakRef<gdk::ContentProvider>, Instant)>>,
}

fn group_row(name: &str, icon: &str, depth: u32) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    pad(&row, 9);
    row.set_margin_start(9 + 12 * depth.min(5) as i32);
    row.append(&gtk::Image::from_icon_name(icon));
    let text = label(name, "body");
    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
    row.append(&text);
    row
}

fn fields_label(value: &str, style: &str) -> gtk::Label {
    let text = label(value, style);
    text.set_wrap(true);
    text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    text.set_max_width_chars(36);
    text.set_hexpand(true);
    text
}

fn entries(selection: &gtk::SingleSelection) -> gtk::ListView {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, object| {
        if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
            let stack = gtk::Box::new(gtk::Orientation::Vertical, 3);
            for class in ["heading", "dim-label"] {
                let text = label("", class);
                text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                stack.append(&text);
            }
            pad(&stack, 10);
            item.set_child(Some(&stack));
        }
    });
    factory.connect_bind(|_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let (Some(row), Some(stack)) = (
            item.item().and_downcast::<gtk::StringObject>(),
            item.child().and_downcast::<gtk::Box>(),
        ) && let Some(title) = stack.first_child().and_downcast::<gtk::Label>()
            && let Some(sub) = stack.last_child().and_downcast::<gtk::Label>()
        {
            let value = row.string();
            let (name, subtitle) = value.split_once('\n').unwrap_or((&value, ""));
            title.set_text(name);
            sub.set_text(subtitle);
            sub.set_visible(!subtitle.is_empty());
        }
    });
    gtk::ListView::new(Some(selection.clone()), Some(factory))
}

impl Library {
    pub(super) fn show(win: &gtk::ApplicationWindow, reader: Reader, recovery: bool) -> Rc<Self> {
        let titles = gtk::StringList::new(&[]);
        let lib = Rc::new(Self {
            reader,
            recovery,
            search: gtk::SearchEntry::new(),
            groups: gtk::ListBox::new(),
            visible: RefCell::default(),
            selection: gtk::SingleSelection::new(Some(titles.clone())),
            titles,
            detail: gtk::Box::new(gtk::Orientation::Vertical, 18),
            status: label("", "dim-label"),
            count: label("", "dim-label"),
            otp: label("", "otp"),
            remaining: label("", "dim-label"),
            copied: RefCell::default(),
        });
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        toolbar.add_css_class("toolbar");
        let open = gtk::Button::with_label("Open…");
        open.set_action_name(Some("win.open"));
        toolbar.append(&open);
        toolbar.append(&action_button("Recover…", "win.recover"));
        if recovery {
            toolbar.append(&label("READ ONLY", "eyebrow"));
            let export = action_button("Save a Copy…", "win.export");
            export.add_css_class("suggested-action");
            toolbar.append(&export);
        } else {
            let new = action_button("New Entry", "win.new");
            new.add_css_class("suggested-action");
            toolbar.append(&new);
        }
        lib.search.set_hexpand(true);
        lib.search
            .set_placeholder_text(Some("Search titles, usernames, URLs and tags"));
        toolbar.append(&lib.search);
        let lock = gtk::Button::with_label("Lock");
        lock.set_action_name(Some("win.lock"));
        toolbar.append(&lock);
        page.append(&toolbar);
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        lib.groups.add_css_class("sidebar");
        lib.groups
            .append(&group_row("All entries", "view-list-symbolic", 0));
        lib.groups
            .append(&group_row("One-time codes", "alarm-symbolic", 0));
        for g in &lib.reader.groups {
            lib.groups.append(&group_row(&g.name, "folder-symbolic", g.depth));
        }
        lib.groups.select_row(lib.groups.row_at_index(0).as_ref());
        let sidebar = scroll(&lib.groups);
        sidebar.set_width_request(195);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        column.append(&sidebar);
        if !recovery {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            pad(&buttons, 6);
            buttons.append(&action_button("+ Group", "win.group"));
            buttons.append(&action_button("Rename", "win.rename"));
            column.append(&buttons);
        }
        body.append(&column);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        let rows = entries(&lib.selection);
        if !recovery {
            let weak = lib.selection.downgrade();
            rows.connect_activate(move |view, i| {
                if let Some(selection) = weak.upgrade() {
                    selection.set_selected(i);
                    let _ = view.activate_action("win.edit", None);
                }
            });
        }
        let list = scroll(&rows);
        list.set_width_request(225);
        list.set_hexpand(true);
        body.append(&list);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        pad(&lib.detail, 22);
        let detail = scroll(&lib.detail);
        detail.set_width_request(320);
        detail.set_hexpand(true);
        body.append(&detail);
        page.append(&body);
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        pad(&footer, 9);
        lib.count.set_hexpand(true);
        footer.append(&lib.count);
        if let Some(text) = lib.reader.notice {
            lib.status.set_text(text);
        }
        lib.status.set_wrap(true);
        lib.status.set_max_width_chars(64);
        footer.append(&lib.status);
        page.append(&footer);
        let weak = Rc::downgrade(&lib);
        lib.groups.connect_row_selected(move |_, _| {
            if let Some(lib) = weak.upgrade() {
                lib.filter();
            }
        });
        let weak = Rc::downgrade(&lib);
        lib.search.connect_search_changed(move |_| {
            if let Some(lib) = weak.upgrade() {
                lib.filter();
            }
        });
        let weak = Rc::downgrade(&lib);
        lib.selection.connect_selected_notify(move |_| {
            if let Some(lib) = weak.upgrade() {
                lib.details();
            }
        });
        win.set_child(Some(&page));
        lib.filter();
        lib.search.grab_focus();
        lib
    }

    // The per-file state directory is private and keyed by the canonical path digest.
    // Store only opaque IDs, never the path, label, query, or any entry fields.
    fn position_file(&self, root: &std::path::Path) -> Option<PathBuf> {
        if self.recovery {
            return None;
        }
        Some(
            saving::prepare_folder(root, &self.reader.source.digest)
                .ok()?
                .join("view"),
        )
    }

    pub(super) fn save_position(&self, root: &std::path::Path) {
        let Some(file) = self.position_file(root) else {
            return;
        };
        let group = match self.groups.selected_row().map(|g| g.index()) {
            Some(1) => "codes",
            Some(i) if i >= 2 => {
                let Some(g) = self.reader.groups.get((i - 2) as usize) else {
                    return;
                };
                &g.id
            }
            _ => "all",
        };
        let entry = self.row().map_or("", |row| row.id.as_str());
        let value = format!("{group}:{entry}");
        let _ = gio::File::for_path(file).replace_contents(
            value.as_bytes(),
            None,
            false,
            gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
            gio::Cancellable::NONE,
        );
    }

    pub(super) fn restore_position(&self, root: &std::path::Path) {
        let Some(file) = self.position_file(root) else {
            return;
        };
        if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return;
        }
        let Ok(data) = kpz_store::load_bounded(&file, 128) else {
            return;
        };
        let Some((group, entry)) = std::str::from_utf8(&data.bytes)
            .ok()
            .and_then(|s| s.split_once(':'))
        else {
            return;
        };
        // Do not silently substitute the first account for a missing selection.
        self.selection.set_can_unselect(true);
        self.selection.unselect_all();
        let index = match group {
            "all" => 0,
            "codes" => 1,
            id => {
                let Some(i) = self.reader.groups.iter().position(|g| g.id == id) else {
                    return;
                };
                i as i32 + 2
            }
        };
        self.groups.select_row(self.groups.row_at_index(index).as_ref());
        self.selection.unselect_all();
        self.select(entry);
    }

    pub(super) fn restore_selection(self: &Rc<Self>, old: &Library) {
        let index = old.groups.selected_row().map_or(0, |g| g.index());
        let row = if index < 2 {
            index
        } else {
            old.reader
                .groups
                .get((index - 2) as usize)
                .and_then(|before| self.reader.groups.iter().position(|g| g.id == before.id))
                .map_or(0, |i| i as i32 + 2)
        };
        self.groups.select_row(self.groups.row_at_index(row).as_ref());
        self.search.set_text(&old.search.text());
        self.filter();
        if let Some(entry) = old.row() {
            self.select(&entry.id);
        }
    }

    fn filter(self: &Rc<Self>) {
        let index = self.groups.selected_row().map_or(0, |row| row.index());
        let group = usize::try_from(index - 2)
            .ok()
            .and_then(|i| self.reader.groups.get(i));
        let query = self.search.text().trim().to_lowercase();
        let mut visible = Vec::new();
        let mut titles = Vec::new();
        for (i, row) in self.reader.entries.iter().enumerate() {
            if matches(row, &query, group.map(|g| g.id.as_str()), index == 1) {
                visible.push(i);
                let title = row
                    .title
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Untitled");
                let sub = row
                    .user_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .or(row.url.as_deref())
                    .unwrap_or("");
                titles.push(format!(
                    "{}\n{}",
                    title.replace(['\n', '\r'], " "),
                    sub.replace(['\n', '\r'], " ")
                ));
            }
        }
        if visible.len() == 1 {
            self.count.set_text("1 entry");
        } else {
            self.count.set_text(&format!("{} entries", visible.len()));
        }
        self.visible.replace(visible);
        let strings = titles.iter().map(String::as_str).collect::<Vec<_>>();
        self.titles.splice(0, self.titles.n_items(), &strings);
        self.selection.set_selected(0);
        self.details();
    }

    pub(super) fn select(&self, id: &str) {
        if let Some(i) = self
            .visible
            .borrow()
            .iter()
            .position(|i| self.reader.entries.get(*i).is_some_and(|row| row.id == id))
        {
            self.selection.set_selected(i as u32);
        }
    }

    pub(super) fn target(&self, action: &str) -> Option<Target> {
        if self.recovery {
            return None;
        }
        let selected = self.groups.selected_row()?.index();
        let group = usize::try_from(selected - 2)
            .ok()
            .and_then(|i| self.reader.groups.get(i));
        let parent = group.or_else(|| self.reader.groups.first())?.id.clone();
        match action {
            "new" => Some(Target::New(parent)),
            "edit" => Some(Target::Entry(self.row()?.id.clone())),
            "group" => Some(Target::NewGroup(parent)),
            "rename" => Some(Target::Group(group?.id.clone())),
            _ => None,
        }
    }

    fn row(&self) -> Option<&kpz_ffi::EntrySummary> {
        let index = *self.visible.borrow().get(self.selection.selected() as usize)?;
        self.reader.entries.get(index)
    }

    fn details(self: &Rc<Self>) {
        self.otp.set_text("");
        self.remaining.set_text("");
        if let Some(parent) = self.otp.parent().and_downcast::<gtk::Box>() {
            parent.remove(&self.otp);
            parent.remove(&self.remaining);
        }
        while let Some(child) = self.detail.first_child() {
            self.detail.remove(&child);
        }
        let Some(row) = self.row() else {
            self.detail.append(&label("No matching entries", "heading"));
            return;
        };
        let Ok(entry) = self.reader.vault.entry(row.id.clone()) else {
            self.detail.append(&label("Entry unavailable", "error"));
            return;
        };
        let section = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        section.append(&fields_label(&entry.group_path.join("  /  "), "dim-label"));
        if !self.recovery {
            section.append(&action_button("Edit", "win.edit"));
        }
        self.detail.append(&section);
        self.detail.append(&fields_label(
            entry
                .title
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Untitled"),
            "title-1",
        ));
        if row
            .expires_at
            .is_some_and(|end| end <= glib::real_time() / 1_000_000)
        {
            self.detail.append(&label("Expired", "warning"));
        }
        for name in ["UserName", "Password", "URL"] {
            if let Some(field) = entry.fields.iter().find(|f| f.name == name && f.has_value) {
                self.field(field);
            }
        }
        if row.has_otp {
            let code = gtk::Box::new(gtk::Orientation::Vertical, 4);
            code.set_hexpand(true);
            code.append(&label("One-time code", "dim-label"));
            if self.update_code(false) {
                code.append(&self.otp);
                code.append(&self.remaining);
                self.copy_row(&code, None);
            } else {
                code.append(&fields_label("Only time-based codes are available.", "dim-label"));
                self.detail.append(&code);
            }
        }
        for f in &entry.fields {
            if !matches!(f.name.as_str(), "Title" | "UserName" | "Password" | "URL")
                && !f.sensitive
                && f.has_value
            {
                self.field(f);
            }
        }
        if !entry.tags.is_empty() {
            self.detail
                .append(&fields_label(&entry.tags.join(" · "), "dim-label"));
        }
    }

    fn field(self: &Rc<Self>, f: &kpz_ffi::FieldInfo) {
        let stack = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let name = if f.name == "UserName" { "Username" } else { &f.name };
        stack.append(&fields_label(name, "dim-label"));
        stack.append(&fields_label(f.value.as_deref().unwrap_or("••••••••"), "body"));
        self.copy_row(&stack, Some(f.name.clone()));
    }

    fn copy_row(self: &Rc<Self>, stack: &gtk::Box, name: Option<String>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(stack);
        let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy.set_valign(gtk::Align::Center);
        copy.set_tooltip_text(Some(&format!(
            "Copy {}",
            name.as_deref().unwrap_or("one-time code")
        )));
        let weak = Rc::downgrade(self);
        copy.connect_clicked(move |_| {
            let Some(lib) = weak.upgrade() else { return };
            let Some(row) = lib.row() else { return };
            if let Some(name) = &name {
                if let Ok(bytes) = lib.reader.vault.resolve(row.id.clone(), name.clone()) {
                    let bytes = Zeroizing::new(bytes);
                    if let Ok(text) = std::str::from_utf8(&bytes) {
                        lib.copy(text);
                        return;
                    }
                }
            } else if lib.update_code(true) {
                return;
            }
            lib.status.set_text("Could not copy");
        });
        row.append(&copy);
        self.detail.append(&row);
    }

    fn update_code(&self, copy: bool) -> bool {
        let Some(row) = self.row() else { return false };
        let now = glib::real_time() / 1_000_000;
        if let Ok(Some(value)) = self.reader.vault.totp(row.id.clone(), now) {
            let code = Zeroizing::new(value.code);
            if value.period != 0 {
                self.otp.set_text(&code);
                self.remaining
                    .set_text(&format!("Refreshes in {} s", value.remaining));
                if copy {
                    self.copy(&code);
                }
                return true;
            }
        }
        self.otp.set_text("");
        self.remaining.set_text("Code unavailable");
        false
    }

    fn copy(&self, text: &str) {
        let provider = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_value(&text.to_value()),
            gdk::ContentProvider::for_bytes(
                "application/x-kde-passwordManagerHint",
                &glib::Bytes::from_static(b"secret"),
            ),
        ]);
        if self.search.clipboard().set_content(Some(&provider)).is_ok() {
            self.copied.replace(Some((provider.downgrade(), Instant::now())));
            self.status.set_text("Copied · clears in 30 seconds");
        } else {
            self.status.set_text("Clipboard unavailable");
        }
    }

    fn expire(&self, force: bool) {
        let Some((weak, time)) = self.copied.borrow().clone() else {
            return;
        };
        let cb = self.search.clipboard();
        if cb.is_local() && weak.upgrade().is_some_and(|p| cb.content().as_ref() == Some(&p)) {
            if !force && time.elapsed() < COPY_TIME {
                return;
            }
            if cb.set_content(None::<&gdk::ContentProvider>).is_err() {
                self.status.set_text("Clear the clipboard manually");
                return;
            }
        }
        self.copied.take();
        self.status.set_text("");
    }

    pub(super) fn tick(&self) {
        self.expire(false);
        if self.otp.parent().is_some() {
            self.update_code(false);
        }
    }

    pub(super) fn clear(&self) {
        self.expire(true);
        self.otp.set_text("");
        self.reader.vault.lock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::tests::{FAST, OTP, fixture};

    fn until(condition: impl Fn() -> bool) {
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

    fn find<T: IsA<gtk::Widget>>(widget: &gtk::Widget, predicate: &impl Fn(&T) -> bool) -> Option<T> {
        if let Ok(value) = widget.clone().downcast::<T>()
            && predicate(&value)
        {
            return Some(value);
        }
        let mut next = widget.first_child();
        while let Some(w) = next {
            if let Some(result) = find(&w, predicate) {
                return Some(result);
            }
            next = w.next_sibling();
        }
        None
    }

    fn exercise_editors(app: &gtk::Application) -> Result<(), &'static str> {
        use crate::saving::tests::{Scratch, read};
        let s = Scratch::new()?;
        let state = s.root.clone();
        let recovery = state.join("keepasszero/recovery");
        let ui = Desktop::with_root(app, Some(s.db.clone()), recovery.clone());
        let win = ui.window.upgrade().ok_or("no window")?;
        let unlock = || -> Result<(), &'static str> {
            let entry = find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true).ok_or("no password field")?;
            entry.set_text("demopass");
            entry.emit_by_name::<()>("activate", &[]);
            until(|| ui.pending.borrow().is_none());
            assert!(ui.library.borrow().is_some());
            Ok(())
        };
        let open = |action: &str| -> Result<gtk::Window, &'static str> {
            win.lookup_action(action).ok_or("missing action")?.activate(None);
            ui.editors
                .borrow()
                .last()
                .map(|e| e.win.clone())
                .ok_or("no editor")
        };
        let input = |w: &gtk::Window| find::<gtk::Entry>(w.upcast_ref(), &|_| true).ok_or("no title entry");
        let save = |w: &gtk::Window| -> Result<(), &'static str> {
            find::<gtk::Button>(w.upcast_ref(), &|b| b.label().as_deref() == Some("Save"))
                .ok_or("no Save")?
                .emit_clicked();
            assert!(ui.busy.get());
            Ok(())
        };
        unlock()?;
        let first = open("edit")?;
        input(&first)?.set_text("first draft");
        // When testing a packaged terminal binary, edit from that independent
        // process while the GTK editor is still based on the old revision.
        let terminal = std::env::var_os("KPZ_TEST_TERMINAL");
        if let Some(binary) = &terminal {
            use std::io::Write;
            use std::process::{Command, Stdio};
            let mut child = Command::new(binary)
                .arg("edit")
                .arg(&s.db)
                .arg("--password-stdin")
                .env("XDG_STATE_HOME", &state)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "could not start terminal client")?;
            child
                .stdin
                .take()
                .ok_or("no input")?
                .write_all(b"demopass\nadd-entry\t/\tterminal record\n")
                .map_err(|_| "script failed")?;
            assert!(child.wait().is_ok_and(|status| status.success()));
            let backups = saving::copies(&recovery)?;
            assert!(backups.iter().filter(|b| !b.checkpoint && !b.pending).count() == 1);
            assert!(backups.iter().any(|b| b.checkpoint));
        }
        let second = open("new")?;
        assert!(ui.editors.borrow().len() == 2);
        input(&second)?.set_text("second record");
        save(&second)?;
        until(|| !ui.busy.get());
        assert!(ui.editors.borrow().len() == 1 && input(&first)?.text() == "first draft");
        save(&first)?;
        until(|| !ui.busy.get());
        assert!(ui.editors.borrow().is_empty());
        let disk = read(&s.db)?;
        if terminal.is_some() {
            assert!(
                disk.entries
                    .iter()
                    .any(|e| e.title.as_deref() == Some("terminal record"))
            );
            assert!(saving::copies(&recovery)?.len() >= 3);
        }
        for name in ["first draft", "second record"] {
            assert!(disk.entries.iter().any(|e| e.title.as_deref() == Some(name)));
        }
        // An independent writer replaces the primary while browsing, then
        // a conflict copy arrives. The real timer must re-arm both times.
        let baseline = read(&fixture(FAST))?;
        let incoming = s.branch(&baseline, "remote item")?;
        let sibling = s.branch(&baseline, "another device")?;
        let has = |title: &str| {
            ui.library
                .borrow()
                .as_ref()
                .is_some_and(|l| l.reader.entries.iter().any(|e| e.title.as_deref() == Some(title)))
        };
        std::fs::write(&s.db, incoming).map_err(|_| "write")?;
        until(|| has("remote item"));
        assert!(has("first draft") && has("second record"));
        let peer = s.db.with_file_name("copy-PC8.kdbx");
        std::fs::write(&peer, &sibling).map_err(|_| "write")?;
        until(|| has("another device"));
        assert!(has("remote item") && std::fs::read(&peer).is_ok_and(|b| b == sibling));
        ui.lock();
        std::fs::write(&s.db, s.branch(&baseline, "locked delivery")?).map_err(|_| "write")?;
        unlock()?;
        assert!(has("locked delivery") && has("first draft") && has("another device"));
        let disk = read(&s.db)?;
        let editor = open("edit")?;
        let secret =
            find::<gtk::PasswordEntry>(editor.upcast_ref(), &|_| true).ok_or("no password editor")?;
        assert!(secret.text().is_empty());
        secret.set_text("new password");
        ui.lock();
        assert!(ui.library.borrow().is_none() && ui.editors.borrow().is_empty());
        assert!(secret.text().is_empty() && !editor.is_visible());
        until(|| ui.notice.upgrade().is_some_and(|n| n.text() == saving::DRAFT));
        assert!(read(&s.db)?.source.identity == disk.source.identity);
        ui.recover();
        let pending = || {
            find::<gtk::Button>(win.upcast_ref(), &|b| {
                b.label().is_some_and(|l| l.contains("Pending edit"))
            })
        };
        until(|| pending().is_some());
        pending().ok_or("no pending copy")?.emit_clicked();
        unlock()?;
        ui.edit("edit");
        assert!(ui.editors.borrow().is_empty());
        assert!(ui.library.borrow().as_ref().is_some_and(|l| l.recovery));
        ui.path.replace(Some(s.db.clone()));
        ui.lock();
        unlock()?;
        let third = open("edit")?;
        input(&third)?.set_text("saved before lock");
        save(&third)?;
        ui.lock();
        until(|| !ui.busy.get());
        assert!(ui.library.borrow().is_none() && !third.is_visible());
        assert!(
            read(&s.db)?
                .entries
                .iter()
                .any(|e| e.title.as_deref() == Some("saved before lock"))
        );
        unlock()?;
        let blocked = open("edit")?;
        input(&blocked)?.set_text("cannot encrypt");
        ui.library
            .borrow()
            .as_ref()
            .ok_or("missing session")?
            .reader
            .vault
            .lock();
        find::<gtk::Button>(blocked.upcast_ref(), &|b| b.label().as_deref() == Some("Save"))
            .ok_or("no Save")?
            .emit_clicked();
        assert!(!blocked.is_visible() && ui.library.borrow().is_none() && ui.editors.borrow().is_empty());
        unlock()?;
        let last = open("edit")?;
        input(&last)?.set_text("unsaved");
        std::fs::rename(&s.root, s.root.with_extension("moved")).map_err(|_| "move")?;
        std::fs::write(&s.root, b"blocked").map_err(|_| "block")?;
        ui.lock();
        until(|| ui.notice.upgrade().is_some_and(|n| n.text() == saving::LOST));
        assert!(!last.is_visible() && ui.editors.borrow().is_empty() && ui.library.borrow().is_none());
        win.close();
        Ok(())
    }

    #[test]
    fn gtk_reader_lifecycle() -> Result<(), &'static str> {
        gtk::init().map_err(|_| "Run under xvfb-run")?;
        let app = gtk::Application::builder()
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE)
            .map_err(|_| "registration failed")?;
        exercise_editors(&app)?;
        let scratch = crate::saving::tests::Scratch::new()?;
        let ui = Desktop::with_root(&app, Some(fixture(FAST)), scratch.root.clone());
        let win = ui.window.upgrade().ok_or("window missing")?;
        let submit = |password: &str| -> Result<(), &'static str> {
            let entry =
                find::<gtk::PasswordEntry>(win.upcast_ref(), &|_| true).ok_or("missing password entry")?;
            entry.set_text(password);
            entry.emit_by_name::<()>("activate", &[]);
            assert!(entry.text().is_empty());
            Ok(())
        };
        submit("wrong")?;
        until(|| ui.pending.borrow().is_none());
        assert!(ui.library.borrow().is_none());
        submit("demopass")?;
        ui.lock();
        submit("demopass")?;
        until(|| ui.pending.borrow().is_none());
        let lib = ui.library.borrow().clone().ok_or("unlock failed")?;
        lib.search.set_text("absent");
        until(|| lib.row().is_none());
        lib.search.set_text("JDOE");
        until(|| lib.row().is_some());
        let click = |hint: &str| -> Result<(), &'static str> {
            let button =
                find::<gtk::Button>(win.upcast_ref(), &|b| b.tooltip_text().as_deref() == Some(hint))
                    .ok_or("missing copy control")?;
            button.emit_clicked();
            Ok(())
        };
        click("Copy Password")?;
        let cb = lib.search.clipboard();
        assert!(cb.is_local());
        let read = || {
            let result = Rc::new(RefCell::new(None));
            let output = result.clone();
            cb.read_text_async(gio::Cancellable::NONE, move |value| {
                output.replace(Some(value.ok().flatten()));
            });
            until(|| result.borrow().is_some());
            result.take().flatten()
        };
        assert!(read().as_deref() == Some("hunter2"));
        if let Some((_, time)) = lib.copied.borrow_mut().as_mut() {
            *time -= COPY_TIME;
        }
        lib.tick();
        assert!(cb.content().is_none());
        click("Copy Password")?;
        cb.set_text("other");
        win.lookup_action("lock").ok_or("missing lock")?.activate(None);
        assert!(lib.reader.vault.is_locked());
        assert!(read().as_deref() == Some("other"));
        drop(lib);
        ui.path.replace(Some(fixture(OTP)));
        ui.lock();
        submit("test")?;
        until(|| ui.pending.borrow().is_none());
        let lib = ui.library.borrow().clone().ok_or("OTP unlock failed")?;
        lib.groups.select_row(lib.groups.row_at_index(1).as_ref());
        lib.tick();
        assert!(lib.otp.parent().is_some() && !lib.otp.text().is_empty());
        click("Copy one-time code")?;
        assert!(read().is_some_and(|s| s == lib.otp.text()));
        ui.last_event.set(Instant::now() - IDLE);
        until(|| ui.library.borrow().is_none());
        assert!(lib.reader.vault.is_locked() && lib.otp.text().is_empty());
        assert!(cb.content().is_none());
        submit("test")?;
        until(|| ui.pending.borrow().is_none());
        let resumed = ui.library.borrow().clone().ok_or("resume failed")?;
        assert!(resumed.groups.selected_row().is_some_and(|g| g.index() == 1));
        assert!(resumed.search.text().is_empty());
        assert!(resumed.row().map(|r| &r.id) == lib.row().map(|r| &r.id));
        resumed.groups.select_row(resumed.groups.row_at_index(2).as_ref());
        ui.lock();
        submit("test")?;
        until(|| ui.pending.borrow().is_none());
        let returned = ui.library.borrow().clone().ok_or("group resume failed")?;
        assert!(returned.groups.selected_row().is_some_and(|g| g.index() == 2));
        ui.path
            .replace(Some(fixture("k3_aeskdf100_keyfile_arbitrary.kdbx")));
        ui.key.replace(Some(fixture("keyfile_arbitrary128.key")));
        ui.lock();
        submit("")?;
        until(|| ui.pending.borrow().is_none());
        let key_lib = ui.library.borrow().clone().ok_or("key-only unlock failed")?;
        key_lib.copy("temporary");
        assert!(cb.is_local());
        win.close();
        assert!(key_lib.reader.vault.is_locked() && cb.content().is_none());
        Ok(())
    }
}
