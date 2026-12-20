use crate::reader::Reader;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use kpz_ffi::{CancelToken, SecretBytes};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod library;
use library::Library;

const IDLE: Duration = Duration::from_secs(300);
const COPY_TIME: Duration = Duration::from_secs(30);

pub fn run() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.keepasszero.KeePassZero")
        .flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(|app| {
        Desktop::launch(app, None);
    });
    app.connect_open(|app, files, _| {
        Desktop::launch(app, files.first().and_then(gio::File::path));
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
    pending: RefCell<Option<Arc<CancelToken>>>,
    library: RefCell<Option<Rc<Library>>>,
    last_event: Cell<Instant>,
    subscriptions: RefCell<Vec<gio::SignalSubscription>>,
}

impl Desktop {
    fn launch(app: &gtk::Application, path: Option<PathBuf>) -> Rc<Self> {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("KeePassZero")
            .default_width(1060)
            .default_height(640)
            .build();
        window.set_size_request(790, 420);
        let ui = Rc::new(Self {
            window: window.downgrade(),
            path: RefCell::new(path),
            key: RefCell::default(),
            pending: RefCell::default(),
            library: RefCell::default(),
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

    fn install_controls(self: &Rc<Self>, app: &gtk::Application, win: &gtk::ApplicationWindow) {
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
        for (name, shortcut) in [
            ("lock", "<Control>l"),
            ("open", "<Control>o"),
            ("find", "<Control>f"),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                let Some(ui) = weak.upgrade() else { return };
                match name {
                    "lock" => ui.lock(),
                    "open" => ui.choose(None),
                    _ => {
                        if let Some(lib) = ui.library.borrow().as_ref() {
                            lib.search.grab_focus();
                        }
                    }
                }
            });
            win.add_action(&action);
            app.set_accels_for_action(&format!("win.{name}"), &[shortcut]);
        }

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
            if ui.last_event.get().elapsed() >= IDLE {
                ui.lock();
            } else if let Some(lib) = ui.library.borrow().as_ref() {
                lib.tick();
            }
            glib::ControlFlow::Continue
        });
    }

    fn clear(&self) {
        if let Some(token) = self.pending.take() {
            token.cancel();
        }
        if let Some(lib) = self.library.take() {
            lib.clear();
        }
    }

    fn lock(self: &Rc<Self>) {
        self.clear();
        self.last_event.set(Instant::now());
        self.show_form("");
    }

    fn choose(self: &Rc<Self>, row: Option<&gtk::Box>) {
        let key = row.is_some();
        let row = row.map(|r| r.downgrade());
        let Some(win) = self.window.upgrade() else { return };
        if !key {
            self.lock();
        }
        let dialog = gtk::FileDialog::builder()
            .title(if key {
                "Choose Key File"
            } else {
                "Open KeePass Database"
            })
            .modal(true)
            .build();
        if !key {
            let filter = gtk::FileFilter::new();
            filter.add_suffix("kdbx");
            filter.set_name(Some("KeePass databases"));
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            dialog.set_filters(Some(&filters));
            dialog.set_default_filter(Some(&filter));
        }
        let weak = Rc::downgrade(self);
        let parent = win.child().map(|w| w.downgrade());
        dialog.open(Some(&win), gio::Cancellable::NONE, move |result| {
            let (Ok(file), Some(ui)) = (result, weak.upgrade()) else {
                return;
            };
            if parent
                .and_then(|w| w.upgrade())
                .is_none_or(|p| ui.window.upgrade().and_then(|w| w.child()).as_ref() != Some(&p))
            {
                return;
            }
            let Some(path) = file.path() else {
                ui.show_form("Choose a local file or a locally synced copy.");
                return;
            };
            if let Some(row) = row {
                if let Some(row) = row.upgrade() {
                    ui.key.replace(Some(path));
                    ui.key_controls(&row);
                }
            } else {
                ui.path.replace(Some(path));
                ui.key.take();
                ui.show_form("");
            }
        });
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
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("toolbar");
        let open = gtk::Button::with_label("Open…");
        open.set_action_name(Some("win.open"));
        header.append(&open);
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
        let subtitle = label("READ-ONLY PREVIEW", "eyebrow");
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
                let cancel = gtk::Button::with_label("Cancel Unlock");
                cancel.set_action_name(Some("win.lock"));
                card.append(&cancel);
            } else {
                let key_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                self.key_controls(&key_row);
                card.append(&key_row);
                card.append(&password);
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
            let button = gtk::Button::with_label("Open Database…");
            button.add_css_class("suggested-action");
            button.set_action_name(Some("win.open"));
            card.append(&button);
            card.append(&label("Open a local KDBX file or a synced copy.", "dim-label"));
        }
        if !message.is_empty() {
            let error = label(message, "error");
            error.set_wrap(true);
            error.set_max_width_chars(38);
            card.append(&error);
        }
        page.append(&scroll(&card));
        win.set_child(Some(&page));
        if password.parent().is_some() {
            password.grab_focus();
        }
    }

    fn unlock(self: &Rc<Self>, path: PathBuf, password: SecretBytes) {
        if self.pending.borrow().is_some() || self.library.borrow().is_some() {
            return;
        }
        let token = Arc::new(CancelToken::new());
        self.pending.replace(Some(token.clone()));
        self.show_form("");
        let key = self.key.borrow().clone();
        let weak = Rc::downgrade(self);
        let cancel = token.clone();
        let job = gio::spawn_blocking(move || Reader::open(&path, key.as_deref(), password, cancel));
        glib::spawn_future_local(async move {
            let result = job.await.unwrap_or(Err("Unlock interrupted."));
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
            match result {
                Ok(reader) => {
                    if let Some(win) = ui.window.upgrade() {
                        ui.last_event.set(Instant::now());
                        ui.library.replace(Some(Library::show(&win, reader)));
                    }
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
