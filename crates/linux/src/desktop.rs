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
mod hardware;
mod health;
mod history;
mod library;
mod newdb;
mod otp;
mod passgen;
mod recovery;
mod settings;
mod shell;
mod transfer;
use crate::saving::{self, Target};
use editor::Editor;
use library::Library;
use settings::Settings;

pub fn run() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.keepasszero.KeePassZero")
        .flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(|app| {
        Desktop::launch(app, None);
    });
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
    app.run()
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
    fn launch(app: &gtk::Application, path: Option<PathBuf>) -> Rc<Self> {
        Self::with_root(
            app,
            path,
            saving::recovery_root()
                .unwrap_or_else(|| glib::home_dir().join(".local/state/keepasszero/recovery")),
            Some(glib::user_config_dir().join("keepasszero/settings.json")),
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
            .default_width(1060)
            .default_height(640)
            .build();
        window.set_size_request(810, 420);
        let ui = Rc::new(Self {
            window: window.downgrade(),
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
        let provider = gtk::CssProvider::new();
        provider.load_from_data(include_str!("desktop/style.css"));
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&window),
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        browser::register(&ui);
        ui.install_controls(app, &window);
        ui.lock();
        let desktop = ui.clone();
        window.connect_close_request(move |_| {
            ui.clear();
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
            self.lock();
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
    }

    // Refresh only the key controls so changing a key file preserves the typed
    // password without keeping a second copy or retaining a form across locks.
    fn key_controls(self: &Rc<Self>, row: &gtk::Box) {
        while let Some(child) = row.first_child() {
            row.remove(&child);
        }
        let choose = gtk::Button::new();
        choose.set_hexpand(true);
        let weak = Rc::downgrade(self);
        choose.connect_clicked(move |b| {
            if let (Some(ui), Some(row)) = (weak.upgrade(), b.parent().and_downcast::<gtk::Box>()) {
                ui.choose(Some(&row));
            }
        });
        row.append(&choose);
        if let Some(key) = self.key.borrow().as_ref() {
            let text = label(&format!("Key file · {}", basename(key)), "body");
            text.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            text.set_max_width_chars(27);
            choose.set_child(Some(&text));
            choose.set_tooltip_text(Some("Change key file"));
            let remove = gtk::Button::from_icon_name("edit-clear-symbolic");
            remove.set_tooltip_text(Some("Remove key file"));
            let weak = Rc::downgrade(self);
            remove.connect_clicked(move |b| {
                if let (Some(ui), Some(row)) = (weak.upgrade(), b.parent().and_downcast::<gtk::Box>()) {
                    ui.key.take();
                    ui.key_controls(&row);
                }
            });
            row.append(&remove);
        } else {
            choose.set_label("Choose Key File…");
        }
    }

    fn show_form(self: &Rc<Self>, message: &str) {
        let Some(win) = self.window.upgrade() else { return };
        actions::lock_actions(&win);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("toolbar");
        let open = gtk::Button::with_label("Open…");
        open.set_action_name(Some("win.open"));
        header.append(&open);
        header.append(&action_button("New…", "win.new-database"));
        header.append(&action_button("Recover…", "win.recover"));
        let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        space.set_hexpand(true);
        header.append(&space);
        header.append(&action_button("Preferences…", "win.preferences"));
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&header);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 14);
        card.set_valign(gtk::Align::Center);
        card.set_halign(gtk::Align::Center);
        card.set_width_request(330);
        pad(&card, 24);
        let icon = gtk::Image::from_icon_name("changes-prevent-symbolic");
        icon.set_pixel_size(44);
        card.append(&icon);
        let title = label("KeePassZero", "title-1");
        title.set_halign(gtk::Align::Center);
        card.append(&title);
        let subtitle = label(
            if self.path.borrow().as_ref().is_some_and(|p| self.recovery_path(p)) {
                "RECOVERY COPY · READ ONLY"
            } else {
                "LINUX PREVIEW"
            },
            "eyebrow",
        );
        subtitle.set_halign(gtk::Align::Center);
        card.append(&subtitle);
        let path = self.path.borrow().clone();
        let password = gtk::PasswordEntry::builder()
            .placeholder_text("Database password")
            .build();
        if let Some(path) = path {
            let name = label(&basename(&path), "heading");
            name.set_max_width_chars(36);
            name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            name.set_halign(gtk::Align::Center);
            card.append(&name);
            if self.pending.borrow().is_some() {
                let spinner = gtk::Spinner::new();
                spinner.start();
                card.append(&spinner);
                if self.device.borrow().is_some() {
                    let touch = label(hwkey::TOUCH, "body");
                    touch.set_halign(gtk::Align::Center);
                    card.append(&touch);
                }
                let cancel = gtk::Button::with_label("Cancel Unlock");
                cancel.set_action_name(Some("win.lock"));
                card.append(&cancel);
            } else {
                let key_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                self.key_controls(&key_row);
                card.append(&key_row);
                card.append(&password);
                card.append(&self.hardware_key(&path));
                let button = gtk::Button::with_label("Unlock");
                button.add_css_class("suggested-action");
                let weak = Rc::downgrade(self);
                let entry = password.clone();
                button.connect_clicked(move |_| {
                    if let Some(ui) = weak.upgrade() {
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
                card.append(&button);
            }
        } else {
            let button = action_button("Open Database…", "win.open");
            button.add_css_class("suggested-action");
            card.append(&button);
            card.append(&action_button("New Database…", "win.new-database"));
            card.append(&label("Open a local KDBX file or a synced copy.", "dim-label"));
        }
        if self.pending.borrow().is_none() {
            self.recent_files(&card);
        }
        if !message.is_empty() {
            let error = label(message, "error");
            error.set_wrap(true);
            error.set_max_width_chars(38);
            card.append(&error);
        }
        let notice = label("", "dim-label");
        notice.set_max_width_chars(40);
        notice.set_wrap(true);
        notice.set_visible(false);
        self.notice.set(Some(&notice));
        card.append(&notice);
        if let Some(text) = self.late.take() {
            self.report(text);
        }
        page.append(&scroll(&card));
        win.set_child(Some(&page));
        if password.parent().is_some() {
            password.grab_focus();
        }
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
