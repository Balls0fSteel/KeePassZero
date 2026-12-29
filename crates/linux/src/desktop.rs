use crate::hwkey;
use crate::reader::Reader;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use kpz_ffi::desktop::cost;
use kpz_ffi::{CancelToken, SecretBytes, YubiKeyOtp};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod actions;
mod attachments;
mod browser;
mod dbsettings;
mod editor;
mod glyphs;
mod hardware;
mod health;
mod history;
mod icons;
mod instance;
mod library;
mod look;
mod newdb;
mod otp;
mod passgen;
mod recovery;
mod shell;
mod table;
mod transfer;
mod tree;
use crate::saving::{self, Target};
use crate::settings;
use editor::Editor;
use library::Library;
use settings::Settings;

pub fn run() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.keepasszero.KeePassZero")
        .flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::NON_UNIQUE)
        .build();
    // Held until the process ends.
    let state = saving::recovery_root();
    let _lock = instance::lock_file(
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        state.as_deref().and_then(Path::parent),
    )
    .and_then(|file| instance::claim(&file));
    app.connect_activate(Desktop::resume);
    app.connect_open(|app, files, _| {
        let mut opened = std::collections::HashSet::new();
        for path in files.iter().filter_map(gio::File::path) {
            if opened.insert(path.clone()) {
                Desktop::launch(app, Some(path));
            }
        }
        if opened.is_empty() {
            Desktop::launch(app, None);
        }
    });
    let code = app.run();
    browser::stop();
    code
}

fn label(text: &str, style: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.);
    l.add_css_class(style);
    l
}

fn pad(widget: &impl IsA<gtk::Widget>, points: i32) {
    widget.set_margin_start(points);
    widget.set_margin_end(points);
    widget.set_margin_top(points);
    widget.set_margin_bottom(points);
}

fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build()
}

struct Desktop {
    window: glib::WeakRef<gtk::ApplicationWindow>,
    /// The bar at the top. Every page puts its own things in it.
    header: gtk::HeaderBar,
    packed: RefCell<Vec<gtk::Widget>>,
    /// Where the user left the dividers between the columns.
    columns: Cell<(i32, i32)>,
    /// And the one between the table and the details below it.
    table_height: Cell<i32>,
    path: RefCell<Option<PathBuf>>,
    key: RefCell<Option<PathBuf>>,
    /// The key file and the slot of the hardware key that open the database once the running
    /// save is done.
    next_key: RefCell<Option<(Option<PathBuf>, Option<u8>)>>,
    pending: RefCell<Option<Arc<CancelToken>>>,
    /// What `pending` opens.
    opening: RefCell<Option<PathBuf>>,
    /// The hardware key the running unlock waits for.
    device: RefCell<Option<Arc<YubiKeyOtp>>>,
    /// What the desktop wants, when it says so, and the connection that tells changes.
    system_dark: Cell<Option<bool>>,
    portal: RefCell<Option<gio::DBusProxy>>,
    /// The hardware key choice of the unlock form: the database and the slot.
    slot: RefCell<Option<(PathBuf, Option<u8>)>>,
    library: RefCell<Option<Rc<Library>>>,
    /// Which groups of the sidebar are closed, and for which database.
    tree: RefCell<(PathBuf, kpz_ffi::desktop::groups::Tree)>,
    editors: RefCell<Vec<Rc<Editor>>>,
    dialogs: RefCell<Vec<gtk::Window>>,
    /// Takes open questions and file choosers away on lock.
    asking: RefCell<gio::Cancellable>,
    settings: RefCell<Settings>,
    root: PathBuf,
    busy: Cell<bool>,
    notice: glib::WeakRef<gtk::Label>,
    /// A `report` for the page that comes next.
    late: Cell<Option<&'static str>>,
    last_event: Cell<Instant>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Desktop {
    fn config() -> PathBuf {
        glib::user_config_dir().join("keepasszero/settings.json")
    }

    /// Started without a file: one window, or with "reopen" one for each database that was
    /// open, all locked.
    fn resume(app: &gtk::Application) {
        let kept = Settings::load(Some(Self::config()));
        let again = Self::to_reopen(&kept, saving::recovery_root().as_deref());
        if again.is_empty() {
            Self::launch(app, None);
        }
        for path in again {
            Self::launch(app, Some(path));
        }
    }

    /// The databases to open again. None while another process runs: they are open there.
    fn to_reopen(kept: &Settings, root: Option<&Path>) -> Vec<PathBuf> {
        if instance::other() {
            return Vec::new();
        }
        (kept.reopen.iter())
            .filter(|p| p.is_file() && !root.is_some_and(|r| saving::recovery_path(r, p)))
            .cloned()
            .collect()
    }

    /// The database of this window, if it is one to open again.
    fn kept_path(&self) -> Option<PathBuf> {
        self.path.borrow().clone().filter(|p| !self.recovery_path(p))
    }

    /// Keep the list of databases to reopen in step with the windows, when that is wanted.
    /// The window `closing` is left out while others stay. The last one to close keeps those
    /// that were closed with it.
    fn record_open(&self, closing: Option<&Desktop>) {
        let windows = browser::windows();
        let others: Vec<_> = (windows.iter())
            .filter(|ui| {
                !closing.is_some_and(|c| std::ptr::eq(Rc::as_ptr(ui), c))
                    && ui.window.upgrade().is_some_and(|w| w.is_visible())
            })
            .collect();
        let mut paths: Vec<PathBuf> = Vec::new();
        for path in others.iter().filter_map(|ui| ui.kept_path()) {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        if let Some(closing) = closing {
            let together = instance::closing(closing.kept_path(), Instant::now());
            if others.is_empty() {
                // Nothing to add to a list of which nothing was closed just now.
                if together.is_empty() {
                    return;
                }
                paths = together;
            }
        }
        if instance::other() {
            return;
        }
        let mut settings = self.settings.borrow_mut();
        settings.refresh();
        if settings.at_start == "reopen" && settings.reopen != paths {
            settings.change(|s| s.reopen = paths);
        }
    }

    /// Close every window, each as its close button would, and keep all of their databases.
    fn quit(&self) {
        let windows = browser::windows();
        let open = |ui: &&Rc<Desktop>| ui.window.upgrade().is_some_and(|w| w.is_visible());
        instance::quitting(windows.iter().filter(open).filter_map(|ui| ui.kept_path()));
        for window in windows.iter().filter_map(|ui| ui.window.upgrade()) {
            window.close();
        }
    }

    /// How many backups the next save keeps.
    fn apply_backups(&self) {
        saving::set_backups(self.settings.borrow().backups);
    }

    /// The desktop says that the window was minimized.
    fn minimized(self: &Rc<Self>) {
        let open = self.library.borrow().is_some() || self.pending.borrow().is_some();
        if open && self.settings.borrow().lock_on_minimize {
            self.lock();
        }
    }

    fn launch(app: &gtk::Application, path: Option<PathBuf>) -> Rc<Self> {
        Self::with_root(
            app,
            path,
            saving::recovery_root()
                .unwrap_or_else(|| glib::home_dir().join(".local/state/keepasszero/recovery")),
            Some(Self::config()),
        )
    }

    /// Without `config`, preferences are the defaults and are not kept.
    fn with_root(
        app: &gtk::Application,
        path: Option<PathBuf>,
        root: PathBuf,
        config: Option<PathBuf>,
    ) -> Rc<Self> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("KeePassZero")
            .default_width(1120)
            .default_height(700)
            .build();
        window.set_size_request(760, 420);
        window.add_css_class("kpz");
        let header = gtk::HeaderBar::new();
        window.set_titlebar(Some(&header));
        let ui = Rc::new(Self {
            window: window.downgrade(),
            header,
            packed: RefCell::default(),
            columns: Cell::new((210, 340)),
            table_height: Cell::new(340),
            path: RefCell::new(path),
            key: RefCell::default(),
            next_key: RefCell::default(),
            pending: RefCell::default(),
            opening: RefCell::default(),
            device: RefCell::default(),
            system_dark: Cell::default(),
            portal: RefCell::default(),
            slot: RefCell::default(),
            library: RefCell::default(),
            tree: RefCell::default(),
            root,
            editors: RefCell::default(),
            dialogs: RefCell::default(),
            asking: RefCell::default(),
            settings: RefCell::new(Settings::load(config)),
            busy: Cell::default(),
            notice: glib::WeakRef::new(),
            late: Cell::default(),
            last_event: Cell::new(Instant::now()),
            subscriptions: RefCell::default(),
        });
        look::install(&gtk::prelude::WidgetExt::display(&window));
        browser::register(&ui);
        ui.install_controls(app, &window);
        ui.apply_backups();
        ui.lock();
        let desktop = ui.clone();
        window.connect_close_request(move |_| {
            ui.clear();
            ui.record_open(Some(&ui));
            glib::Propagation::Proceed
        });
        window.present();
        desktop
    }

    fn track_activity(self: &Rc<Self>, win: &impl IsA<gtk::Widget>) {
        let events = gtk::EventControllerLegacy::new();
        events.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        events.connect_event(move |_, e| {
            if matches!(
                e.event_type(),
                gdk::EventType::KeyPress
                    | gdk::EventType::ButtonPress
                    | gdk::EventType::MotionNotify
                    | gdk::EventType::Scroll
                    | gdk::EventType::TouchBegin
            ) && let Some(ui) = weak.upgrade()
            {
                ui.last_event.set(Instant::now());
            }
            glib::Propagation::Proceed
        });
        win.add_controller(events);
    }

    fn install_controls(self: &Rc<Self>, app: &gtk::Application, win: &gtk::ApplicationWindow) {
        self.track_activity(win);
        self.install_actions(app, win);
        let weak = Rc::downgrade(self);
        win.connect_realize(move |win| {
            let Some(surface) = win.surface().and_downcast::<gdk::Toplevel>() else {
                return;
            };
            let weak = weak.clone();
            let was = Cell::new(false);
            surface.connect_state_notify(move |surface| {
                let minimized = surface.state().contains(gdk::ToplevelState::MINIMIZED);
                if minimized
                    && !was.replace(minimized)
                    && let Some(ui) = weak.upgrade()
                {
                    ui.minimized();
                }
                was.set(minimized);
            });
        });
        Self::keep_text_keys(win);
        let weak = Rc::downgrade(self);
        app.connect_screensaver_active_notify(move |app| {
            if app.is_screensaver_active()
                && let Some(ui) = weak.upgrade()
            {
                ui.lock();
            }
        });
        let weak = Rc::downgrade(self);
        gio::bus_get(gio::BusType::System, gio::Cancellable::NONE, move |result| {
            let (Ok(bus), Some(ui)) = (result, weak.upgrade()) else {
                return;
            };
            // Conservative across sessions: a lock or any session becoming inactive locks us too.
            for (interface, member, arg) in [
                ("org.freedesktop.login1.Manager", "PrepareForSleep", None),
                ("org.freedesktop.login1.Session", "Lock", None),
                (
                    "org.freedesktop.DBus.Properties",
                    "PropertiesChanged",
                    Some("org.freedesktop.login1.Session"),
                ),
            ] {
                let weak = Rc::downgrade(&ui);
                let sub = bus.subscribe_to_signal(
                    Some("org.freedesktop.login1"),
                    Some(interface),
                    Some(member),
                    None,
                    arg,
                    gio::DBusSignalFlags::NONE,
                    move |signal| {
                        if member == "PropertiesChanged" {
                            let changes = glib::VariantDict::new(Some(&signal.parameters.child_value(1)));
                            if changes.lookup::<bool>("Active") != Ok(Some(false))
                                && changes.lookup::<bool>("LockedHint") != Ok(Some(true))
                            {
                                return;
                            }
                        }
                        if let Some(ui) = weak.upgrade() {
                            ui.lock();
                        }
                    },
                );
                ui.subscriptions.borrow_mut().push(sub);
            }
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(ui) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let idle = ui.settings.borrow().idle;
            if idle.is_some_and(|m| ui.last_event.get().elapsed() >= Duration::from_secs(u64::from(m) * 60)) {
                ui.lock();
            } else {
                if let Some(lib) = ui.library.borrow().as_ref() {
                    lib.tick();
                }
                if !ui.browser_tick() {
                    ui.poll_sync();
                }
            }
            glib::ControlFlow::Continue
        });
    }

    fn poll_sync(self: &Rc<Self>) {
        if self.busy.get() || !self.editors.borrow().is_empty() || !self.dialogs.borrow().is_empty() {
            return;
        }
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        if !lib.link.hold_clean(&lib.reader.vault) {
            return;
        }
        self.apply_backups();
        let refresh = match lib.reader.refresh(&self.root) {
            Ok(None) => {
                lib.link.resume();
                return;
            }
            Ok(Some(job)) => job,
            Err(msg) => {
                self.lock();
                self.show_form(msg);
                return;
            }
        };
        self.busy.set(true);
        lib.status.set_text(if saving::keyed(&lib.reader.vault) {
            hwkey::TOUCH
        } else {
            "Checking outside changes…"
        });
        let weak = Rc::downgrade(self);
        let source = Rc::downgrade(&lib);
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        let job = gio::spawn_blocking(move || refresh.run(None));
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err("Sync interrupted. Check Recover."));
            drop(guard);
            let Some(ui) = weak.upgrade() else { return };
            ui.busy.set(false);
            let (Some(old), Some(win)) = (source.upgrade(), ui.window.upgrade()) else {
                return;
            };
            if !ui.library.borrow().as_ref().is_some_and(|l| Rc::ptr_eq(l, &old)) {
                return;
            }
            match result {
                Ok(reader) => {
                    let copied = old.retire();
                    let new = Library::show(&ui, &win, reader, false);
                    new.restore_selection(&old);
                    new.keep_copied(copied);
                    ui.library.replace(Some(new));
                }
                Err(message) => {
                    ui.lock();
                    ui.show_form(message);
                }
            }
        });
    }

    fn clear(self: &Rc<Self>) {
        if let Some(token) = self.pending.take() {
            token.cancel();
        }
        if let Some(device) = self.device.take() {
            device.cancel();
        }
        self.close_dialogs();
        if let Some(lib) = self.library.take() {
            self.close_browser(&lib);
            self.close_editors(&lib);
            lib.clear();
            lib.save_position(&self.root);
        }
        browser::update();
    }

    fn lock(self: &Rc<Self>) {
        let saving = self.busy.get()
            && self
                .library
                .borrow()
                .as_ref()
                .is_some_and(|l| saving::keyed(&l.reader.vault));
        self.clear();
        self.last_event.set(Instant::now());
        self.show_form("");
        if saving {
            self.notify_locked("Touch your key to finish saving.");
        }
    }

    /// Pick a database to open, or with `row` the key file for the unlock form.
    fn choose(self: &Rc<Self>, row: Option<&gtk::Box>) {
        let Some(row) = row.map(|r| r.downgrade()) else {
            // The open database stays open until there is another file: Cancel changes nothing.
            let kind = Some(("KeePass databases", "kdbx"));
            self.pick("Open KeePass Database", None, kind, |ui, path| ui.open(path));
            return;
        };
        self.pick("Choose Key File", None, None, move |ui, path| {
            // The form may have been replaced meanwhile.
            if let Some(row) = row.upgrade().filter(|r| r.root().is_some()) {
                ui.key.replace(Some(path));
                ui.key_controls(&row);
            }
        });
    }

    /// Show the unlock form for this database.
    fn open(self: &Rc<Self>, path: PathBuf) {
        self.path.replace(Some(path));
        self.key.take();
        self.lock();
        self.record_open(None);
    }

    /// Fill the bar at the top. Without `title` it shows the title of the window.
    fn fill_header(&self, title: Option<&gtk::Widget>, start: &[&gtk::Widget], end: &[&gtk::Widget]) {
        for old in self.packed.take() {
            self.header.remove(&old);
        }
        self.header.set_title_widget(title);
        for part in start {
            self.header.pack_start(*part);
        }
        for part in end.iter().rev() {
            self.header.pack_end(*part);
        }
        let all = start.iter().chain(end).map(|w| (*w).clone());
        self.packed.replace(all.collect());
    }

    // Refresh only the key controls so changing a key file preserves the typed
    // password without keeping a second copy or retaining a form across locks.
    fn key_controls(self: &Rc<Self>, row: &gtk::Box) {
        while let Some(child) = row.first_child() {
            row.remove(&child);
        }
        let key = self.key.borrow().clone();
        let text = label(
            &key.as_deref().map_or("Key file".to_owned(), basename),
            if key.is_some() { "body" } else { "dim-label" },
        );
        text.set_hexpand(true);
        text.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        text.set_max_width_chars(27);
        row.append(&text);
        let choose = gtk::Button::with_label(if key.is_some() { "Change…" } else { "Choose…" });
        choose.add_css_class("flat");
        choose.set_valign(gtk::Align::Center);
        choose.set_tooltip_text(Some("Choose the key file"));
        let weak = Rc::downgrade(self);
        choose.connect_clicked(move |b| {
            if let (Some(ui), Some(row)) = (weak.upgrade(), b.parent().and_downcast::<gtk::Box>()) {
                ui.choose(Some(&row));
            }
        });
        row.append(&choose);
        if key.is_some() {
            let remove = look::icon_button("edit-clear-symbolic", "Remove key file");
            let weak = Rc::downgrade(self);
            remove.connect_clicked(move |b| {
                if let (Some(ui), Some(row)) = (weak.upgrade(), b.parent().and_downcast::<gtk::Box>()) {
                    ui.key.take();
                    ui.key_controls(&row);
                }
            });
            row.append(&remove);
        }
    }

    /// The page without an open database: the unlock form, or the start.
    fn show_form(self: &Rc<Self>, message: &str) {
        let Some(win) = self.window.upgrade() else { return };
        actions::lock_actions(&win);
        let path = self.path.borrow().clone();
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.set_valign(gtk::Align::Center);
        page.set_vexpand(true);
        page.set_margin_top(24);
        page.set_margin_bottom(24);
        page.set_margin_start(24);
        page.set_margin_end(24);
        look::clamp(&page, 340);
        let recover = self.recover_text();
        let menu = library::start_menu(&recover);
        match &path {
            Some(path) => {
                win.set_title(Some(&if self.recovery_path(path) {
                    "Recovery copy".to_owned()
                } else {
                    stem(path)
                }));
                let open = self.open_menu();
                self.fill_header(None, &[open.upcast_ref()], &[menu.upcast_ref()]);
            }
            None => {
                win.set_title(Some("KeePassZero"));
                self.fill_header(None, &[], &[menu.upcast_ref()]);
            }
        }
        let error = look::centred(message, "error");
        error.set_visible(!message.is_empty());
        let notice = look::centred("", "dim-label");
        notice.set_visible(false);
        self.notice.set(Some(&notice));
        // Room for two lines is there from the start, so that nothing moves when they come.
        let messages = gtk::Box::new(gtk::Orientation::Vertical, 4);
        messages.append(&error);
        messages.append(&notice);
        let password = path.map(|path| self.unlock_form(&page, path, &messages));
        if password.is_none() {
            self.start_page(&page, &messages, &recover);
        }
        if let Some(text) = self.late.take() {
            self.report(text);
        }
        win.set_child(Some(&scroll(&page)));
        if let Some(password) = password {
            password.grab_focus();
        }
    }

    fn start_page(self: &Rc<Self>, page: &gtk::Box, messages: &gtk::Box, recover: &str) {
        page.append(&look::app_icon(104));
        let title = look::centred("KeePassZero", "title-1");
        title.set_margin_top(10);
        page.append(&title);
        let about = look::centred("A password manager for KeePass databases", "dim-label");
        about.set_margin_top(4);
        about.set_margin_bottom(24);
        page.append(&about);
        let open = action_button("Open Database…", "win.open");
        open.add_css_class("suggested-action");
        open.add_css_class("big");
        page.append(&open);
        let new = action_button("New Database…", "win.new-database");
        new.add_css_class("big");
        new.set_margin_top(10);
        page.append(&new);
        messages.set_margin_top(12);
        page.append(messages);
        self.recent_files(page);
        let recover = action_button(recover, "win.recover");
        recover.add_css_class("flat");
        recover.set_halign(gtk::Align::Center);
        recover.set_margin_top(16);
        page.append(&recover);
    }

    fn unlock_form(
        self: &Rc<Self>,
        page: &gtk::Box,
        path: PathBuf,
        messages: &gtk::Box,
    ) -> gtk::PasswordEntry {
        let busy = self.pending.borrow().is_some();
        let recovery = self.recovery_path(&path);
        page.append(&look::app_icon(88));
        let title = if recovery {
            "Recovery copy".to_owned()
        } else {
            stem(&path)
        };
        let name = look::centred(&title, "title-2");
        name.set_wrap(false);
        name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        name.set_margin_top(10);
        page.append(&name);
        let place = look::centred(
            &if recovery {
                "Read only".to_owned()
            } else {
                look::folder(&path)
            },
            "dim-label",
        );
        place.set_wrap(false);
        place.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        place.set_tooltip_text(path.to_str());
        place.set_margin_top(3);
        place.set_margin_bottom(20);
        page.append(&place);
        let password = gtk::PasswordEntry::builder()
            .placeholder_text(if busy { "Unlocking…" } else { "Password" })
            .show_peek_icon(true)
            .sensitive(!busy)
            .build();
        password.add_css_class("big");
        password.update_property(&[gtk::accessible::Property::Label("Password")]);
        page.append(&password);
        let button = if busy {
            action_button("Cancel Unlock", "win.lock")
        } else {
            gtk::Button::with_label("Unlock")
        };
        button.add_css_class("big");
        button.set_margin_top(10);
        page.append(&button);
        messages.set_margin_top(10);
        messages.set_margin_bottom(10);
        messages.set_size_request(-1, 34);
        if busy {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.set_halign(gtk::Align::Center);
            let spinner = gtk::Spinner::new();
            spinner.start();
            line.append(&spinner);
            if self.device.borrow().is_some() {
                line.append(&label(hwkey::TOUCH, "body"));
            }
            messages.append(&line);
        }
        page.append(messages);
        let card = look::card();
        let key_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        key_row.add_css_class("row");
        self.key_controls(&key_row);
        card.append(&key_row);
        let hardware = self.hardware_key(&path);
        hardware.add_css_class("row");
        card.append(&hardware);
        card.set_sensitive(!busy);
        page.append(&card);
        if busy {
            return password;
        }
        button.add_css_class("suggested-action");
        let weak = Rc::downgrade(self);
        let entry = password.downgrade();
        button.connect_clicked(move |_| {
            if let (Some(ui), Some(entry)) = (weak.upgrade(), entry.upgrade()) {
                let bytes = SecretBytes::new(entry.text().as_bytes().to_vec());
                entry.set_text("");
                ui.unlock(path.clone(), bytes);
            }
        });
        let trigger = button.downgrade();
        password.connect_activate(move |_| {
            if let Some(b) = trigger.upgrade() {
                b.emit_clicked();
            }
        });
        password
    }

    fn notify_locked(&self, message: &str) {
        if let Some(notice) = self.notice.upgrade() {
            notice.set_text(message);
            notice.set_visible(true);
        }
    }

    /// What became of a change that ended after its database was locked: in the database that
    /// is open by now, or on the unlock form.
    fn report(&self, text: &'static str) {
        if self.library.borrow().is_some() {
            self.say(text);
            return;
        }
        // The form goes away soon, or is not there while Recover shows.
        if self.pending.borrow().is_some() || self.notice.upgrade().is_none() {
            self.late.set(Some(text));
        }
        self.notify_locked(text);
    }

    /// Another window that has this database unlocked, or with `opening` is about to. A link
    /// to a file is that file, and a save that replaces the file keeps its path.
    fn other_window(self: &Rc<Self>, path: &Path, opening: bool) -> Option<gtk::ApplicationWindow> {
        let path = path.canonicalize().ok()?;
        let same = |p: &PathBuf| p.canonicalize().is_ok_and(|p| p == path);
        browser::windows()
            .iter()
            .filter(|ui| !Rc::ptr_eq(ui, self))
            .find(|ui| {
                let lib = ui.library.borrow();
                lib.as_ref().is_some_and(|l| l.reader.source.path == path)
                    || (opening
                        && ui.pending.borrow().is_some()
                        && ui.opening.borrow().as_ref().is_some_and(same))
            })
            .and_then(|ui| ui.window.upgrade())
    }

    fn show_other(self: &Rc<Self>, win: &gtk::ApplicationWindow) {
        win.present();
        self.show_form("That database is already open in another window. Showing that window.");
    }

    fn unlock(self: &Rc<Self>, path: PathBuf, password: SecretBytes) {
        if self.pending.borrow().is_some() || self.library.borrow().is_some() {
            return;
        }
        if let Some(win) = self.other_window(&path, true) {
            return self.show_other(&win);
        }
        let token = Arc::new(CancelToken::new());
        let slot = self.slot(&path);
        let device = slot.and_then(hwkey::key);
        self.pending.replace(Some(token.clone()));
        self.opening.replace(Some(path.clone()));
        self.device.replace(device.clone());
        self.show_form("");
        let key = self.key.borrow().clone();
        let weak = Rc::downgrade(self);
        let cancel = token.clone();
        let root = self.root.clone();
        let guard = self
            .window
            .upgrade()
            .and_then(|w| w.application())
            .map(|a| a.hold());
        let again = (path.clone(), password.clone());
        let job = gio::spawn_blocking(move || {
            Reader::open_live_keyed(&path, key.as_deref(), password, device, cancel, &root)
        });
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err("Unlock interrupted."));
            drop(guard);
            let Some(ui) = weak.upgrade() else { return };
            if token.is_cancelled()
                || !ui
                    .pending
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, &token))
            {
                return;
            }
            ui.pending.take();
            ui.device.take();
            match result {
                Ok(reader) => {
                    // The path may lead to another file than when the unlock began.
                    if let Some(win) = ui.other_window(&reader.source.path, false) {
                        return ui.show_other(&win);
                    }
                    ui.slot.replace(Some((reader.source.requested.clone(), slot)));
                    if let Some(win) = ui.window.upgrade() {
                        ui.last_event.set(Instant::now());
                        let recovery = ui.recovery_path(&reader.source.path);
                        let lib = Library::show(&ui, &win, reader, recovery);
                        lib.restore_position(&ui.root);
                        if !recovery {
                            let mut settings = ui.settings.borrow_mut();
                            settings.opened(&lib.reader.source.requested);
                            settings.set_key_slot(&lib.reader.source.requested, slot);
                        }
                        ui.library.replace(Some(lib));
                        ui.record_open(None);
                        if let Some(text) = ui.late.take() {
                            ui.say(text);
                        }
                    }
                }
                Err(cost::ASK) => {
                    ui.show_form(cost::ASK);
                    let question = cost::question().unwrap_or_default();
                    ui.ask(cost::ASK, &question.clone(), "Unlock Anyway", move |ui| {
                        cost::allow(&question);
                        ui.unlock(again.0, again.1);
                    });
                }
                Err(message) => ui.show_form(message),
            }
        });
    }
}

/// The name of a database file without its ending.
fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn basename(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn action_button(title: &str, action: &str) -> gtk::Button {
    let b = gtk::Button::with_label(title);
    b.set_action_name(Some(action));
    b
}
