use super::actions::set_enabled;
use super::*;
use crate::saving::Change;
use kpz_ffi::{
    EntryDetail, EntrySummary, GroupInfo, SearchOptions,
    desktop::{FIELDS, attachments, dbsettings, fields, groups, health, history},
};
use std::collections::HashMap;
use zeroize::Zeroizing;

/// How long a revealed value stays readable.
const REVEAL_TIME: Duration = Duration::from_secs(30);
const HIDDEN: &str = "••••••••";
/// How long a message about something that worked stays.
const TOLD: Duration = Duration::from_secs(5);
/// A code about to change is marked, and by then it is too late to type it.
const ENDING: u32 = 5;

/// What was copied and when.
pub(super) type Copied = Option<(glib::WeakRef<gdk::ContentProvider>, Instant)>;

/// What the sidebar row shows. Groups include their subgroups.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    All,
    Favorites,
    Codes,
    Passkeys,
    Expiring,
    Group(String),
    Tag(String),
    /// The recycle bin or a group in it.
    Bin(String),
}

pub(super) struct Library {
    /// Tells this library from every other, so that a drag stays where it began.
    pub(super) serial: u64,
    /// The running drag, and its picture, which shows a name.
    pub(super) dragging: RefCell<Option<(gtk::DragSource, gtk::Box)>>,
    pub(super) reader: Reader,
    pub(super) recovery: bool,
    pub(super) link: browser::Link,
    pub(super) search: gtk::SearchEntry,
    pub(super) ui: std::rc::Weak<Desktop>,
    pub(super) window: glib::WeakRef<gtk::ApplicationWindow>,
    pub(super) sidebar: gtk::ListBox,
    pub(super) places: Vec<Place>,
    /// The words of the sidebar rows.
    names: Vec<String>,
    pub(super) rows: RefCell<Vec<EntrySummary>>,
    titles: gtk::StringList,
    pub(super) selection: gtk::SingleSelection,
    /// The list and the details: side by side, or one above the other with the table.
    inner: gtk::Paned,
    table: std::cell::OnceCell<gtk::ColumnView>,
    /// The headings are being set, which is no choice.
    syncing: Cell<bool>,
    /// The search the list shows.
    filtered: RefCell<Zeroizing<String>>,
    /// The pictures of entries, by the number of their icon. `None`: not one we can show.
    pictures: RefCell<HashMap<String, Option<gdk::Texture>>>,
    /// The entries, or why there are none.
    pages: gtk::Stack,
    heading: gtk::Label,
    actions: gtk::Box,
    detail: gtk::Box,
    pub(super) status: gtk::Label,
    count: gtk::Label,
    otp: gtk::Label,
    remaining: gtk::Label,
    left: gtk::ProgressBar,
    copied: RefCell<Copied>,
    /// Shown secrets and when they were shown; hidden again by `tick`.
    revealed: RefCell<Vec<(glib::WeakRef<gtk::ToggleButton>, Instant)>>,
}

fn place_row(name: &str, icon: &str, depth: u32, count: usize) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.set_margin_start(14 * depth.min(5) as i32);
    row.append(&look::icon(&[icon]));
    let text = label(name, "body");
    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.set_hexpand(true);
    if name.chars().count() > 16 {
        text.set_tooltip_text(Some(name));
    }
    row.append(&text);
    if count > 0 {
        let count = label(&count.to_string(), "count");
        count.add_css_class("numeric");
        row.append(&count);
    }
    row
}

fn fields_label(value: &str, style: &str) -> gtk::Label {
    let text = label(value, style);
    text.set_wrap(true);
    text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    text.set_max_width_chars(36);
    text.set_hexpand(true);
    look::no_hyphens(&text);
    text
}

/// Show the signs at the end of a row for this entry.
fn set_marks(row: &gtk::Box, entry: &EntrySummary) {
    let on = [fields::is_favorite(&entry.tags), entry.has_otp, entry.has_passkey];
    let mut mark = row.last_child().and_then(|m| m.first_child());
    for on in on {
        let Some(shown) = mark else { break };
        shown.set_visible(on);
        mark = shown.next_sibling();
    }
}

/// Show a menu on a row, at the pointer or below its start.
fn pop_up(row: &gtk::Widget, menu: &gio::Menu, at: Option<(f64, f64)>) {
    let popover = gtk::PopoverMenu::from_model(Some(menu));
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    let (x, y) = at.unwrap_or((24., f64::from(row.height())));
    popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    popover.set_parent(row);
    popover.connect_closed(|p| {
        // The chosen action still needs its place in the window.
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    popover.popup();
}

/// Show a menu where a row was clicked with the second button.
pub(super) fn context_menu(row: &gtk::Box, build: impl Fn() -> Option<gio::Menu> + 'static) {
    let click = gtk::GestureClick::builder().button(3).build();
    click.connect_pressed(move |click, _, x, y| {
        if let (Some(row), Some(menu)) = (click.widget(), build()) {
            pop_up(&row, &menu, Some((x, y)));
        }
    });
    row.add_controller(click);
}

/// The selected row of a list or a table.
fn selected_row(list: &gtk::Widget) -> Option<gtk::Widget> {
    let mut next = list.first_child();
    while let Some(child) = next {
        if child.state_flags().contains(gtk::StateFlags::SELECTED) {
            return Some(child);
        }
        if let Some(found) = selected_row(&child) {
            return Some(found);
        }
        next = child.next_sibling();
    }
    None
}

/// The same menu for the keyboard, on the row that has the focus.
pub(super) fn menu_key(list: &impl IsA<gtk::Widget>, build: impl Fn() -> Option<gio::Menu> + 'static) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |keys, key, _, state| {
        let wanted =
            key == gdk::Key::Menu || (key == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK));
        let list = keys.widget().filter(|_| wanted);
        // In a table the focus is on a row or a cell deeper down.
        let row = list.and_then(|list| {
            if list.is::<gtk::ColumnView>() {
                selected_row(&list)
            } else {
                list.focus_child()?.first_child()
            }
        });
        let (Some(row), Some(menu)) = (row, build()) else {
            return glib::Propagation::Proceed;
        };
        pop_up(&row, &menu, None);
        glib::Propagation::Stop
    });
    list.add_controller(keys);
}

/// The small signs at the end of an entry row: what the entry is or has.
const MARKS: [(&[&str], &str); 3] = [
    (&["starred-symbolic"], "Favorite"),
    (CODE_ICON, "Has a one-time code"),
    (PASSKEY_ICON, "Has a passkey"),
];
const CODE_ICON: &[&str] = &["alarm-symbolic"];
const PASSKEY_ICON: &[&str] = &["auth-fingerprint-symbolic", "dialog-password-symbolic"];

fn entries(lib: &Rc<Library>) -> gtk::ListView {
    let factory = gtk::SignalListItemFactory::new();
    let weak = Rc::downgrade(lib);
    let drags = weak.clone();
    factory.connect_setup(move |_, object| {
        if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 11);
            row.append(&look::Tile::new(36).root);
            let stack = gtk::Box::new(gtk::Orientation::Vertical, 1);
            stack.set_hexpand(true);
            stack.set_valign(gtk::Align::Center);
            for class in ["title", "sub"] {
                let text = label("", class);
                text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                stack.append(&text);
            }
            row.append(&stack);
            row.append(&Library::marks());
            let (item_weak, weak) = (item.downgrade(), weak.clone());
            context_menu(&row, move || {
                let (item, lib) = (item_weak.upgrade()?, weak.upgrade()?);
                lib.selection.set_selected(item.position());
                lib.row_menu()
            });
            tree::drag_entry(&row, item.downgrade(), drags.clone());
            item.set_child(Some(&row));
        }
    });
    let weak = Rc::downgrade(lib);
    factory.connect_bind(move |_, object| {
        if let Some(item) = object.downcast_ref::<gtk::ListItem>()
            && let Some(row) = item.child().and_downcast::<gtk::Box>()
            && let Some(lib) = weak.upgrade()
        {
            lib.bind(item.position() as usize, &row);
        }
    });
    let view = gtk::ListView::new(Some(lib.selection.clone()), Some(factory));
    view.add_css_class("entries");
    let weak = Rc::downgrade(lib);
    menu_key(&view, move || weak.upgrade()?.row_menu());
    view
}

/// The bar of messages over the lower edge of the window. It shows what `status` says. What
/// only tells that something worked goes by itself, the rest stays until it is closed.
fn toast(status: &gtk::Label) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.add_css_class("toast");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    bar.set_margin_bottom(20);
    bar.set_margin_start(20);
    bar.set_margin_end(20);
    bar.set_visible(false);
    status.set_wrap(true);
    status.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    status.set_max_width_chars(60);
    // A long message takes the whole width it asked for, and the button stays at its end.
    status.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
    status.set_hexpand(true);
    bar.append(status);
    let close = look::icon_button("window-close-symbolic", "Close the message");
    bar.append(&close);
    let weak = bar.downgrade();
    close.connect_clicked(move |_| {
        if let Some(bar) = weak.upgrade() {
            bar.set_visible(false);
        }
    });
    let (weak, turn) = (bar.downgrade(), Rc::new(Cell::new(0u32)));
    status.connect_label_notify(move |status| {
        let Some(bar) = weak.upgrade() else { return };
        let text = status.text();
        bar.set_visible(!text.is_empty());
        let now = turn.get().wrapping_add(1);
        turn.set(now);
        if passing(&text) {
            let (weak, turn) = (bar.downgrade(), turn.clone());
            glib::timeout_add_local_once(TOLD, move || {
                if let Some(bar) = weak.upgrade().filter(|_| turn.get() == now) {
                    bar.set_visible(false);
                }
            });
        }
    });
    bar
}

/// News that nobody has to act on.
fn passing(text: &str) -> bool {
    text == "Saved and verified" || is_copy(text) || text == "Attachment added."
}

fn is_copy(text: &str) -> bool {
    text.contains(" copied. Clears in ")
}

fn menu(items: &[(&str, &str)]) -> gio::Menu {
    let menu = gio::Menu::new();
    for (title, action) in items {
        menu.append(Some(title), Some(&format!("win.{action}")));
    }
    menu
}

fn sections(parts: &[gio::Menu]) -> gio::Menu {
    let all = gio::Menu::new();
    for part in parts {
        all.append_section(None, part);
    }
    all
}

fn copy_menu() -> gio::Menu {
    menu(&[
        ("Copy Username", "copy-user"),
        ("Copy Password", "copy-password"),
        ("Copy One-Time Code", "copy-code"),
        ("Copy Website", "copy-url"),
        ("Open Website", "open-url"),
    ])
}

fn entry_menu(in_bin: bool, all: bool) -> gio::Menu {
    let copy = copy_menu();
    let edit = if in_bin {
        menu(&[("Restore to…", "move"), ("Delete for Good…", "delete")])
    } else {
        menu(&[
            ("Duplicate", "duplicate"),
            ("Move to…", "move"),
            ("Delete…", "delete"),
        ])
    };
    let more = menu(&[
        ("One-Time Code…", "otp"),
        ("Attachments…", "attachments"),
        ("History…", "history"),
    ]);
    if in_bin {
        sections(&[copy, menu(&[("History…", "history")]), edit])
    } else if all {
        sections(&[
            copy,
            menu(&[("Edit…", "edit"), ("Favorite", "favorite")]),
            more,
            edit,
        ])
    } else {
        sections(&[more, edit])
    }
}

fn group_menu(in_bin: bool) -> gio::Menu {
    if in_bin {
        return menu(&[
            ("Empty Recycle Bin…", "empty-bin"),
            ("Delete Group for Good…", "delete-group"),
        ]);
    }
    sections(&[
        menu(&[
            ("New Entry…", "new"),
            ("QR Code or Setup Link…", "new-code"),
            ("New Group…", "group"),
        ]),
        menu(&[
            ("Rename Group…", "rename"),
            ("Move Group to…", "move-group"),
            ("Delete Group…", "delete-group"),
        ]),
    ])
}

/// What there is to do without an open database.
pub(super) fn start_menu(recover: &str) -> gtk::MenuButton {
    let all = sections(&[
        menu(&[
            ("New Window", "new-window"),
            ("New Database…", "new-database"),
            ("Open…", "open"),
            (recover, "recover"),
        ]),
        menu(&[("Password Generator…", "generator")]),
        app_menu(),
    ]);
    let button = menu_button("open-menu-symbolic", "Main menu", &all);
    button.set_primary(true);
    button
}

fn app_menu() -> gio::Menu {
    menu(&[
        ("Browser Integration and Passkeys…", "browser"),
        ("Preferences…", "preferences"),
        ("Keyboard Shortcuts", "shortcuts"),
        ("Quit", "quit"),
    ])
}

fn main_menu(recovery: bool) -> gio::Menu {
    let tools = menu(&[
        ("Password Health…", "health"),
        ("Password Generator…", "generator"),
    ]);
    let file = menu(&[("New Window", "new-window"), ("Recover a Backup…", "recover")]);
    if recovery {
        return sections(&[
            file,
            tools,
            menu(&[("Export Passwords…", "export-csv")]),
            app_menu(),
        ]);
    }
    let database = gio::Menu::new();
    database.append_submenu(Some("Group"), &group_menu(false));
    database.append_submenu(
        Some("Database"),
        &sections(&[
            menu(&[
                ("Database Settings…", "database"),
                ("Change Master Key…", "master-key"),
            ]),
            menu(&[
                ("Import Passwords…", "import"),
                ("Export Passwords…", "export-csv"),
                ("Merge Another File…", "merge"),
            ]),
            menu(&[("Empty Recycle Bin…", "empty-bin")]),
        ]),
    );
    sections(&[
        file,
        menu(&[("QR Code or Setup Link…", "new-code")]),
        menu(&[("Undo", "undo"), ("Redo", "redo")]),
        tools,
        database,
        app_menu(),
    ])
}

fn sort_menu() -> gio::Menu {
    let sort = gio::Menu::new();
    for (id, title) in settings::SORTS {
        sort.append(Some(title), Some(&format!("win.sort::{id}")));
    }
    sort.append(Some("Reverse Order"), Some("win.sort-reverse"));
    let layout = gio::Menu::new();
    for (id, title) in settings::VIEWS {
        layout.append(Some(title), Some(&format!("win.view::{id}")));
    }
    let all = gio::Menu::new();
    all.append_section(Some("Sort by"), &sort);
    all.append_section(Some("Layout"), &layout);
    all
}

fn menu_button(icon: &str, hint: &str, model: &gio::Menu) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder()
        .icon_name(icon)
        .menu_model(model)
        .valign(gtk::Align::Center)
        .build();
    b.add_css_class("flat");
    b.set_tooltip_text(Some(hint));
    b.update_property(&[gtk::accessible::Property::Label(hint)]);
    b
}

/// The address to open in the browser, or `None` for anything but the web.
fn web_address(url: &str) -> Option<String> {
    let url = url.trim();
    let full = if url.contains("://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    };
    let clean = !full
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "\"<>\\^`{|}".contains(c));
    let uri = glib::Uri::parse(&full, glib::UriFlags::NONE).ok()?;
    let host = uri.host().is_some_and(|h| !h.is_empty());
    (clean && host && matches!(uri.scheme().as_str(), "http" | "https")).then_some(full)
}

/// The local day, short enough for a column.
fn day(unix: i64) -> String {
    let at = glib::DateTime::from_unix_local(unix).and_then(|d| d.format("%Y-%m-%d"));
    at.map_or_else(|_| history::time_text(Some(unix)), Into::into)
}

/// In local time, as the recovery list shows it.
pub(super) fn date(unix: i64) -> String {
    glib::DateTime::from_unix_local(unix)
        .and_then(|d| d.format("%Y-%m-%d %H:%M"))
        .map_or_else(|_| history::time_text(Some(unix)), Into::into)
}

impl Library {
    pub(super) fn show(
        ui: &Rc<Desktop>,
        win: &gtk::ApplicationWindow,
        reader: Reader,
        recovery: bool,
    ) -> Rc<Self> {
        // A save or a change on disk replaces everything here. Who worked in a list stays in it,
        // because in the search field the keys for Delete and Undo are for its text.
        let focus = gtk::prelude::GtkWindowExt::focus(win).filter(|_| ui.library.borrow().is_some());
        let at_work = focus.as_ref().is_some_and(|f| !actions::is_text(f));
        let in_sidebar = focus.is_some_and(|f| f.ancestor(gtk::ListBox::static_type()).is_some());
        let titles = gtk::StringList::new(&[]);
        let sidebar = gtk::ListBox::new();
        sidebar.add_css_class("sidebar");
        let (places, names) = fill(&sidebar, &reader, recovery);
        {
            let mut tree = ui.tree.borrow_mut();
            if tree.0 != reader.source.requested {
                *tree = (reader.source.requested.clone(), Default::default());
            }
            tree.1.start(&reader.all);
        }
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let lib = Rc::new(Self {
            serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            dragging: RefCell::default(),
            link: browser::Link::new(&reader.vault),
            reader,
            recovery,
            search: gtk::SearchEntry::new(),
            ui: Rc::downgrade(ui),
            window: win.downgrade(),
            sidebar,
            places,
            names,
            rows: RefCell::default(),
            selection: gtk::SingleSelection::new(Some(titles.clone())),
            filtered: RefCell::default(),
            titles,
            inner: gtk::Paned::new(gtk::Orientation::Horizontal),
            table: std::cell::OnceCell::new(),
            syncing: Cell::default(),
            pictures: RefCell::default(),
            pages: gtk::Stack::new(),
            heading: label("", "heading"),
            actions: gtk::Box::new(gtk::Orientation::Horizontal, 4),
            detail: gtk::Box::new(gtk::Orientation::Vertical, 18),
            status: gtk::Label::builder()
                .xalign(0.)
                .accessible_role(gtk::AccessibleRole::Status)
                .build(),
            count: label("", "caption"),
            otp: {
                let code = label("", "otp");
                look::ltr(&code);
                code
            },
            remaining: label("", "caption"),
            left: gtk::ProgressBar::new(),
            copied: RefCell::default(),
            revealed: RefCell::default(),
        });
        lib.toolbar(ui, win);
        let side = scroll(&lib.sidebar);
        side.add_css_class("side");
        side.set_width_request(170);
        let rows = entries(&lib);
        if !recovery {
            let weak = lib.selection.downgrade();
            rows.connect_activate(move |view, i| {
                if let Some(selection) = weak.upgrade() {
                    selection.set_selected(i);
                    let _ = view.activate_action("win.edit", None);
                }
            });
        }
        let table = table::build(&lib);
        if !recovery {
            let weak = lib.selection.downgrade();
            table.connect_activate(move |view, i| {
                if let Some(selection) = weak.upgrade() {
                    selection.set_selected(i);
                    let _ = view.activate_action("win.edit", None);
                }
            });
        }
        let _ = lib.table.set(table);
        let list = lib.list_pane(&rows);
        let detail = lib.detail_pane();
        // The list and the details share what a wider window gives. The sidebar stays.
        let inner = lib.inner.clone();
        fill_columns(&inner, &list, &detail);
        inner.set_resize_start_child(true);
        let outer = gtk::Paned::new(gtk::Orientation::Horizontal);
        fill_columns(&outer, &side, &inner);
        outer.set_resize_start_child(false);
        let first = ui.columns.get().0;
        outer.set_position(first);
        let weak = Rc::downgrade(ui);
        outer.connect_position_notify(move |p| {
            if let Some(ui) = weak.upgrade() {
                ui.columns.set((p.position(), ui.columns.get().1));
            }
        });
        let weak = Rc::downgrade(ui);
        inner.connect_position_notify(move |p| {
            let Some(ui) = weak.upgrade() else { return };
            if p.orientation() == gtk::Orientation::Vertical {
                ui.table_height.set(p.position());
            } else {
                ui.columns.set((ui.columns.get().0, p.position()));
            }
        });
        inner.set_position(ui.columns.get().1);
        let page = gtk::Overlay::new();
        page.set_child(Some(&outer));
        page.add_overlay(&toast(&lib.status));
        let warning = lib
            .reader
            .vault
            .info()
            .ok()
            // Its advice is Database settings, which a recovery copy does not offer.
            .filter(|_| !lib.recovery)
            .and_then(|i| dbsettings::unlock_warning(&i));
        if let Some(text) = lib.reader.notice.map(str::to_owned).or(warning) {
            lib.status.set_text(&text);
        }
        lib.plant_tree();
        lib.connect();
        // A drag sends the window no motion of its own.
        let moving = gtk::DropControllerMotion::new();
        let weak = Rc::downgrade(&lib);
        moving.connect_motion(move |_, _, _| {
            if let Some(lib) = weak.upgrade() {
                lib.active();
            }
        });
        page.add_controller(moving);
        win.set_child(Some(&page));
        lib.filter();
        lib.search.grab_focus();
        if at_work {
            focus_selected(&if in_sidebar {
                lib.sidebar.clone().upcast()
            } else {
                rows.upcast()
            });
        }
        lib
    }

    /// Put the name of the database in the title and our controls in the bar at the top.
    fn toolbar(&self, ui: &Rc<Desktop>, win: &gtk::ApplicationWindow) {
        let path = &self.reader.source.requested;
        let info = self.reader.vault.info().ok();
        let name = info.and_then(|i| i.name).filter(|n| !n.trim().is_empty());
        win.set_title(Some(&if self.recovery {
            "Recovery copy (read only)".to_owned()
        } else {
            name.unwrap_or_else(|| stem(path)).replace(['\n', '\r'], " ")
        }));
        self.search.set_placeholder_text(Some("Search"));
        self.search
            .set_tooltip_text(Some("Titles, usernames, websites, notes, tags and custom fields"));
        self.search.set_valign(gtk::Align::Center);
        self.search.set_max_width_chars(44);
        let lock = look::icon_button("changes-prevent-symbolic", "Lock");
        lock.set_action_name(Some("win.lock"));
        let menu = menu_button("open-menu-symbolic", "Main menu", &main_menu(self.recovery));
        menu.set_primary(true);
        let open = ui.open_menu();
        if self.recovery {
            let export = action_button("Save a Copy…", "win.export");
            export.add_css_class("suggested-action");
            export.set_valign(gtk::Align::Center);
            ui.fill_header(
                Some(self.search.upcast_ref()),
                &[open.upcast_ref(), export.upcast_ref()],
                &[lock.upcast_ref(), menu.upcast_ref()],
            );
            return;
        }
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        inside.append(&gtk::Image::from_icon_name("list-add-symbolic"));
        inside.append(&gtk::Label::new(Some("New Entry")));
        let new = gtk::Button::builder()
            .child(&inside)
            .action_name("win.new")
            .valign(gtk::Align::Center)
            .build();
        let undo = look::icon_button("edit-undo-symbolic", "Undo the last saved change");
        undo.set_action_name(Some("win.undo"));
        let redo = look::icon_button("edit-redo-symbolic", "Redo");
        redo.set_action_name(Some("win.redo"));
        ui.fill_header(
            Some(self.search.upcast_ref()),
            &[open.upcast_ref(), new.upcast_ref()],
            &[
                undo.upcast_ref(),
                redo.upcast_ref(),
                lock.upcast_ref(),
                menu.upcast_ref(),
            ],
        );
    }

    fn list_pane(&self, rows: &gtk::ListView) -> gtk::Box {
        let pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
        pane.add_css_class("list");
        pane.set_width_request(230);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.add_css_class("pane-bar");
        self.heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        bar.append(&self.heading);
        self.count.set_hexpand(true);
        self.count.add_css_class("numeric");
        bar.append(&self.count);
        bar.append(&menu_button(
            "view-sort-descending-symbolic",
            "Sort and layout",
            &sort_menu(),
        ));
        pane.append(&bar);
        self.pages.add_named(&scroll(rows), Some("rows"));
        if let Some(table) = self.table.get() {
            let across = scroll(table);
            across.set_hscrollbar_policy(gtk::PolicyType::Automatic);
            self.pages.add_named(&across, Some("table"));
        }
        pane.append(&self.pages);
        pane
    }

    fn detail_pane(&self) -> gtk::Box {
        let pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
        pane.add_css_class("detail");
        pane.set_width_request(310);
        self.actions.add_css_class("pane-bar");
        self.actions.set_halign(gtk::Align::End);
        pane.append(&self.actions);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.set_margin_start(22);
        page.set_margin_end(22);
        page.set_margin_top(4);
        page.set_margin_bottom(64);
        self.detail.set_vexpand(true);
        page.append(&self.detail);
        look::clamp(&page, 600);
        pane.append(&scroll(&page));
        pane
    }

    /// The menu of the selected entry.
    pub(super) fn row_menu(&self) -> Option<gio::Menu> {
        let row = self.row()?;
        Some(if self.recovery {
            sections(&[copy_menu(), menu(&[("History…", "history")])])
        } else {
            entry_menu(row.in_recycle_bin, true)
        })
    }

    /// Fill a row of the list with the entry at this place.
    fn bind(&self, at: usize, row: &gtk::Box) {
        let rows = self.rows.borrow();
        let Some(entry) = rows.get(at) else { return };
        let line = |s: &str| s.replace(['\n', '\r'], " ");
        let title = entry.title.as_deref().unwrap_or_default();
        if let Some(tile) = look::Tile::of(row) {
            let picture = self.picture(entry.custom_icon_id.as_deref());
            tile.set(title, entry.icon_id, picture.as_ref());
        }
        let stack = row.first_child().and_then(|t| t.next_sibling());
        if let Some(name) = stack.as_ref().and_then(|s| s.first_child())
            && let Some(sub) = stack.as_ref().and_then(|s| s.last_child())
            && let (Some(name), Some(sub)) = (
                name.downcast_ref::<gtk::Label>(),
                sub.downcast_ref::<gtk::Label>(),
            )
        {
            name.set_text(&line(if title.is_empty() { "Untitled" } else { title }));
            let second = [&entry.user_name, &entry.url]
                .into_iter()
                .flatten()
                .find(|s| !s.is_empty());
            sub.set_text(&line(second.map_or("", |s| s)));
            sub.set_visible(second.is_some());
            look::ltr(sub);
        }
        set_marks(row, entry);
    }

    /// The picture that the database holds for an entry.
    pub(super) fn picture(&self, id: Option<&str>) -> Option<gdk::Texture> {
        let id = id?;
        if let Some(known) = self.pictures.borrow().get(id) {
            return known.clone();
        }
        let data = self.reader.vault.custom_icon(id.to_owned()).ok();
        let picture = data.and_then(|data| look::icon_picture(&data));
        self.pictures.borrow_mut().insert(id.to_owned(), picture.clone());
        picture
    }

    /// The signs for what an entry is or has, all hidden until a row is bound.
    pub(super) fn marks() -> gtk::Box {
        let marks = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        for (names, hint) in MARKS {
            let mark = look::icon(names);
            mark.add_css_class("mark");
            mark.set_tooltip_text(Some(hint));
            mark.set_visible(false);
            marks.append(&mark);
        }
        marks
    }

    /// Fill one cell of the table.
    pub(super) fn bind_cell(&self, at: usize, column: &str, cell: &gtk::Box) {
        let rows = self.rows.borrow();
        let Some(entry) = rows.get(at) else { return };
        let line = |s: &str| s.replace(['\n', '\r'], " ");
        let title = entry.title.as_deref().unwrap_or_default();
        let text = match column {
            "title" => {
                if let Some(tile) = look::Tile::of(cell) {
                    let picture = self.picture(entry.custom_icon_id.as_deref());
                    tile.set(title, entry.icon_id, picture.as_ref());
                }
                set_marks(cell, entry);
                line(if title.is_empty() { "Untitled" } else { title })
            }
            "username" => line(entry.user_name.as_deref().unwrap_or_default()),
            "website" => line(entry.url.as_deref().unwrap_or_default()),
            _ => entry.modified.map(day).unwrap_or_default(),
        };
        let mut next = cell.first_child();
        while let Some(part) = next {
            next = part.next_sibling();
            if let Some(label) = part.downcast_ref::<gtk::Label>() {
                label.set_text(&text);
            }
        }
    }

    /// Put list and details as the layout wants them.
    fn lay_out(&self, view: &str) {
        let Some(ui) = self.ui.upgrade() else { return };
        let (turn, position) = if view == "table" {
            (gtk::Orientation::Vertical, ui.table_height.get())
        } else {
            (gtk::Orientation::Horizontal, ui.columns.get().1)
        };
        if self.inner.orientation() != turn {
            self.inner.set_orientation(turn);
            self.inner.set_position(position);
        }
    }

    /// The arrow in the heading of the order in use.
    fn mark_sort(&self, sort: &str, reversed: bool) {
        let Some(table) = self.table.get() else { return };
        let columns = table.columns();
        let column = (0..columns.n_items())
            .filter_map(|i| columns.item(i).and_downcast::<gtk::ColumnViewColumn>())
            .find(|c| c.id().as_deref() == Some(sort));
        self.syncing.set(true);
        table.sort_by_column(column.as_ref(), table::order(sort, reversed));
        self.syncing.set(false);
    }

    fn connect_headings(self: &Rc<Self>) {
        let sorter = self.table.get().and_then(gtk::ColumnView::sorter);
        let Some(sorter) = sorter.and_downcast::<gtk::ColumnViewSorter>() else {
            return;
        };
        let weak = Rc::downgrade(self);
        sorter.connect_changed(move |sorter, _| {
            let Some(lib) = weak.upgrade().filter(|lib| !lib.syncing.get()) else {
                return;
            };
            let id = sorter.primary_sort_column().and_then(|c| c.id());
            let Some(id) = settings::SORTS.iter().find(|s| Some(s.0) == id.as_deref()) else {
                return;
            };
            let (sort, order) = (id.0, sorter.primary_sort_order());
            let ui = lib.ui.clone();
            // The list is filled again, which must wait until the table is done with this.
            glib::idle_add_local_once(move || {
                if let Some(ui) = ui.upgrade() {
                    ui.settings.borrow_mut().change(|s| {
                        s.sort = sort;
                        s.reversed = table::reversed(sort, order);
                    });
                    ui.refresh_list();
                }
            });
        });
    }

    fn connect(self: &Rc<Self>) {
        self.connect_headings();
        let weak = Rc::downgrade(self);
        self.sidebar.connect_row_selected(move |_, _| {
            if let Some(lib) = weak.upgrade() {
                lib.filter();
            }
        });
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |search| {
            // GTK sends this a moment after the text was set. The list may show it already, and
            // filtering again would move the selection to the first entry.
            if let Some(lib) = weak.upgrade()
                && lib.filtered.borrow().as_str() != search.text().trim()
            {
                lib.filter();
            }
        });
        self.search.connect_stop_search(|search| search.set_text(""));
        // From the search into its results.
        let weak = Rc::downgrade(self);
        let into_list = move || {
            let list = weak.upgrade().and_then(|lib| lib.pages.visible_child());
            if let Some(list) = list.and_then(|pane| pane.first_child()) {
                focus_selected(&list);
            }
        };
        let enter = into_list.clone();
        self.search.connect_activate(move |_| enter());
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Down {
                return glib::Propagation::Proceed;
            }
            into_list();
            glib::Propagation::Stop
        });
        self.search.add_controller(keys);
        let weak = Rc::downgrade(self);
        self.selection.connect_selected_notify(move |_| {
            if let Some(lib) = weak.upgrade() {
                lib.details();
            }
        });
        if self.recovery {
            return;
        }
        let weak = Rc::downgrade(self);
        menu_key(&self.sidebar, move || match weak.upgrade()?.place() {
            Place::Group(_) => Some(group_menu(false)),
            Place::Bin(_) => Some(group_menu(true)),
            _ => None,
        });
        for (i, place) in self.places.iter().enumerate() {
            let in_bin = match place {
                Place::Group(_) => false,
                Place::Bin(_) => true,
                _ => continue,
            };
            let Some(row) = self.sidebar.row_at_index(i as i32) else {
                continue;
            };
            if let Some(child) = row.child().and_downcast::<gtk::Box>() {
                let (weak, row) = (Rc::downgrade(self), row.downgrade());
                context_menu(&child, move || {
                    weak.upgrade()?.sidebar.select_row(row.upgrade().as_ref());
                    Some(group_menu(in_bin))
                });
            }
        }
    }

    pub(super) fn place(&self) -> Place {
        self.sidebar
            .selected_row()
            .and_then(|r| self.places.get(usize::try_from(r.index()).ok()?))
            .cloned()
            .unwrap_or(Place::All)
    }

    /// `false` when this database has no such place (any more).
    pub(super) fn go(&self, place: &Place) -> bool {
        let Some(i) = self.places.iter().position(|p| p == place) else {
            return false;
        };
        self.uncover(place);
        self.sidebar
            .select_row(self.sidebar.row_at_index(i as i32).as_ref());
        true
    }

    /// The selected group, in the bin or not.
    pub(super) fn group(&self) -> Option<&GroupInfo> {
        match self.place() {
            Place::Group(id) | Place::Bin(id) => self.reader.all.iter().find(|g| g.id == id),
            _ => None,
        }
    }

    // The per-file state directory is private and keyed by the canonical path digest.
    // Store only opaque IDs, never the path, label, tag, query, or any entry fields.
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
        let place = self.place();
        let name = match &place {
            Place::All | Place::Tag(_) => "all",
            Place::Favorites => "favorites",
            Place::Codes => "codes",
            Place::Passkeys => "passkeys",
            Place::Expiring => "expiring",
            Place::Group(id) | Place::Bin(id) => id,
        };
        let entry = self.row().map(|row| row.id).unwrap_or_default();
        let value = format!("{name}:{entry}");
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
        let Some((place, entry)) = std::str::from_utf8(&data.bytes)
            .ok()
            .and_then(|s| s.split_once(':'))
        else {
            return;
        };
        // Do not silently substitute the first account for a missing selection.
        self.select_none();
        let found = match place {
            "all" => self.go(&Place::All),
            "favorites" => self.go(&Place::Favorites),
            "codes" => self.go(&Place::Codes),
            "passkeys" => self.go(&Place::Passkeys),
            "expiring" => self.go(&Place::Expiring),
            id => self.go(&Place::Group(id.into())) || self.go(&Place::Bin(id.into())),
        };
        if !found {
            return;
        }
        self.select_none();
        self.select(entry);
    }

    pub(super) fn restore_selection(self: &Rc<Self>, old: &Library) {
        let entry = old.row();
        if !self.go(&old.place()) {
            self.go(&Place::All);
        }
        self.search.set_text(&old.search.text());
        self.filter();
        // The first entry is not a stand-in for one that is gone: the next Delete would hit it.
        if !entry.is_some_and(|entry| self.select(&entry.id)) {
            self.select_none();
        }
    }

    /// What to list. A search looks everywhere, or in the recycle bin while that is shown;
    /// without one a group shows its own entries.
    fn options(&self, searching: bool) -> SearchOptions {
        let all = SearchOptions {
            include_protected: self.search_hidden(),
            ..SearchOptions::default()
        };
        match self.place() {
            Place::Bin(id) => SearchOptions {
                group_id: Some(match self.reader.all.iter().find(|g| g.is_recycle_bin) {
                    Some(bin) if searching => bin.id.clone(),
                    _ => id,
                }),
                include_subgroups: searching,
                ..all
            },
            _ if searching => all,
            // Favorites are picked from the result: the tag has several spellings.
            Place::All | Place::Favorites => all,
            Place::Codes => SearchOptions { has_otp: true, ..all },
            Place::Passkeys => SearchOptions {
                has_passkey: true,
                ..all
            },
            Place::Expiring => SearchOptions {
                expires_before_unix: Some(soon()),
                ..all
            },
            Place::Tag(tag) => SearchOptions {
                tag: Some(tag),
                ..all
            },
            Place::Group(id) => SearchOptions {
                group_id: Some(id),
                include_subgroups: false,
                ..all
            },
        }
    }

    fn search_hidden(&self) -> bool {
        (self.ui.upgrade()).is_some_and(|ui| ui.settings.borrow().search_hidden)
    }

    pub(super) fn filter(self: &Rc<Self>) {
        let query = self.search.text().trim().to_owned();
        let searching = !query.is_empty();
        *self.filtered.borrow_mut() = Zeroizing::new(query.clone());
        let mut rows = self
            .reader
            .vault
            .entries(query, self.options(searching))
            .unwrap_or_default();
        if !searching && self.place() == Place::Favorites {
            rows.retain(|e| fields::is_favorite(&e.tags));
        }
        let title = |e: &EntrySummary| e.title.as_deref().unwrap_or_default().to_lowercase();
        // Another window or the terminal app may have changed them: the list and the menu
        // show the stored ones.
        let (sort, reversed, view) = self.ui.upgrade().map_or(("title", false, "list"), |ui| {
            if let Ok(mut settings) = ui.settings.try_borrow_mut() {
                settings.refresh();
            }
            let s = ui.settings.borrow();
            (s.sort, s.reversed, s.view)
        });
        if let Some(win) = self.ui.upgrade().and_then(|ui| ui.window.upgrade()) {
            for (name, state) in [
                ("sort", sort.to_variant()),
                ("sort-reverse", reversed.to_variant()),
                ("view", view.to_variant()),
            ] {
                if let Some(action) = win.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                    action.set_state(&state);
                }
            }
        }
        rows.sort_by_cached_key(title);
        let text = |s: &Option<String>| {
            let s = s.as_deref().unwrap_or_default().to_lowercase();
            // Entries without a value come last.
            (s.is_empty(), s)
        };
        match sort {
            "username" => rows.sort_by_cached_key(|e| text(&e.user_name)),
            "website" => rows.sort_by_cached_key(|e| {
                let (none, url) = text(&e.url);
                let host = url.split_once("://").map_or(url.as_str(), |u| u.1);
                (none, host.trim_start_matches("www.").to_owned())
            }),
            "changed" => rows.sort_by_key(|e| std::cmp::Reverse(e.modified)),
            _ => {}
        }
        if reversed {
            // Entries without a value stay at the end.
            let empty = |e: &EntrySummary| match sort {
                "username" => e.user_name.as_deref().unwrap_or_default().is_empty(),
                "website" => e.url.as_deref().unwrap_or_default().is_empty(),
                _ => false,
            };
            let with = rows.iter().position(empty).unwrap_or(rows.len());
            if let Some(part) = rows.get_mut(..with) {
                part.reverse();
            }
        }
        self.lay_out(view);
        self.mark_sort(sort, reversed);
        let titles: Vec<_> = rows.iter().map(|e| e.title.clone().unwrap_or_default()).collect();
        self.count.set_text(&match rows.len() {
            1 => "1 entry".to_owned(),
            n => format!("{n} entries"),
        });
        self.heading.set_text(&self.place_name(searching));
        if rows.is_empty() {
            self.explain(searching);
        } else {
            let shown = if view == "table" { "table" } else { "rows" };
            self.pages.set_visible_child_name(shown);
        }
        self.rows.replace(rows);
        let strings = titles.iter().map(String::as_str).collect::<Vec<_>>();
        self.titles.splice(0, self.titles.n_items(), &strings);
        self.selection.set_selected(0);
        self.details();
    }

    /// What the list shows, in words.
    fn place_name(&self, searching: bool) -> String {
        match (searching, self.place()) {
            (true, Place::Bin(_)) => "In the recycle bin".to_owned(),
            (true, _) => "Search results".to_owned(),
            (_, place) => {
                let at = self.places.iter().position(|p| *p == place);
                at.and_then(|at| self.names.get(at)).cloned().unwrap_or_default()
            }
        }
    }

    /// In place of an empty list: why it is empty, and what to do about it.
    fn explain(&self, searching: bool) {
        let (icon, title, text) = if searching {
            let text = if self.search_hidden() {
                "Try fewer or other words."
            } else {
                "Try fewer or other words. Passwords are not searched."
            };
            ("edit-find-symbolic", "Nothing found", text)
        } else {
            match self.place() {
                Place::Favorites => (
                    "starred-symbolic",
                    "No favorites",
                    "The star of an entry puts it here.",
                ),
                Place::Codes => (
                    "alarm-symbolic",
                    "No one-time codes",
                    "Set one up in the menu of an entry.",
                ),
                Place::Passkeys => (
                    "dialog-password-symbolic",
                    "No passkeys",
                    "Entries with a passkey are listed here.",
                ),
                Place::Expiring => (
                    "x-office-calendar-symbolic",
                    "Nothing expires soon",
                    "Entries are listed here when their expiry date comes near.",
                ),
                Place::Bin(_) => (
                    "user-trash-symbolic",
                    "Empty",
                    "Deleted entries wait here until you empty the recycle bin.",
                ),
                _ => ("view-list-symbolic", "No entries yet", ""),
            }
        };
        let page = look::empty(icon, title, text);
        let fill = !searching && matches!(self.place(), Place::All | Place::Group(_));
        if fill && !self.recovery {
            let new = action_button("New Entry", "win.new");
            new.set_halign(gtk::Align::Center);
            new.set_margin_top(8);
            page.append(&new);
        }
        if !searching && matches!(self.place(), Place::Codes | Place::Passkeys) && !self.recovery {
            let new = action_button("QR Code or Setup Link…", "win.new-code");
            new.set_halign(gtk::Align::Center);
            new.set_margin_top(8);
            page.append(&new);
        }
        if let Some(old) = self.pages.child_by_name("empty") {
            self.pages.remove(&old);
        }
        self.pages.add_named(&page, Some("empty"));
        self.pages.set_visible_child_name("empty");
    }

    pub(super) fn select_none(&self) {
        // GTK ignores a request for no selection while it selects by itself.
        self.selection.set_autoselect(false);
        self.selection.set_can_unselect(true);
        self.selection.set_selected(gtk::INVALID_LIST_POSITION);
    }

    pub(super) fn select(&self, id: &str) -> bool {
        let found = self.rows.borrow().iter().position(|row| row.id == id);
        if let Some(i) = found {
            self.selection.set_selected(i as u32);
        }
        found.is_some()
    }

    /// Select an entry, leaving the search and the current place when they do not show it.
    pub(super) fn reveal_entry(self: &Rc<Self>, id: &str) {
        if self.select(id) {
            return;
        }
        let Ok(entry) = self.reader.vault.entry(id.into()) else {
            return;
        };
        self.search.set_text("");
        self.go(&if entry.in_recycle_bin {
            Place::Bin(entry.group_id)
        } else {
            Place::All
        });
        self.filter();
        self.select(id);
    }

    pub(super) fn target(&self, action: &str) -> Option<Target> {
        if self.recovery {
            return None;
        }
        let group = self.group();
        let parent = group
            .filter(|g| groups::can_add_group_in(Some(g)))
            .or_else(|| self.reader.groups.first())?
            .id
            .clone();
        match action {
            "new" => Some(Target::New(parent)),
            "edit" => Some(Target::Entry(self.row()?.id)),
            "group" => Some(Target::NewGroup(parent)),
            "rename" => Some(Target::Group(group?.id.clone())),
            _ => None,
        }
    }

    pub(super) fn row(&self) -> Option<EntrySummary> {
        self.rows
            .borrow()
            .get(self.selection.selected() as usize)
            .cloned()
    }

    /// Which menu items and shortcuts can do something now.
    pub(super) fn actions(&self) {
        let Some(win) = self.window.upgrade() else { return };
        let row = self.row();
        let row = row.as_ref();
        let group = self.group();
        let write = !self.recovery;
        let live = write && row.is_some_and(|r| !r.in_recycle_bin);
        let bin = self.reader.all.iter().any(|g| g.is_recycle_bin);
        let undo = self.reader.vault.undo_state().ok();
        for (name, on) in [
            ("edit", write && row.is_some()),
            ("delete", write && row.is_some()),
            ("move", write && row.is_some()),
            ("duplicate", live),
            ("favorite", live),
            ("otp", live),
            ("attachments", live),
            ("history", row.is_some()),
            ("copy-user", row.is_some_and(|r| r.user_name.is_some())),
            ("copy-password", row.is_some_and(|r| r.has_password)),
            ("copy-code", row.is_some_and(|r| r.has_otp)),
            ("copy-url", row.is_some_and(|r| r.url.is_some())),
            (
                "open-url",
                // A reference to another entry is followed when it opens.
                row.and_then(|r| r.url.as_deref())
                    .is_some_and(|url| url.contains('{') || web_address(url).is_some()),
            ),
            ("new", write),
            ("group", write),
            ("rename", write && groups::can_rename(group)),
            ("move-group", write && dbsettings::can_move_group(group).is_ok()),
            (
                "delete-group",
                write && group.is_some_and(|g| g.parent_id.is_some() && !g.is_recycle_bin),
            ),
            ("empty-bin", write && bin),
            ("undo", write && undo.as_ref().is_some_and(|u| u.can_undo)),
            ("redo", write && undo.as_ref().is_some_and(|u| u.can_redo)),
            ("import", write),
            ("merge", write),
            ("database", write),
            ("master-key", write),
            ("export", self.recovery),
            ("find", true),
            ("health", true),
            ("export-csv", true),
            ("sort", true),
            ("sort-reverse", true),
            ("view", true),
            ("new-code", write),
        ] {
            set_enabled(&win, name, on);
        }
    }

    fn details(self: &Rc<Self>) {
        self.actions();
        self.otp.set_text("");
        self.remaining.set_text("");
        self.revealed.take();
        for part in [
            self.otp.upcast_ref::<gtk::Widget>(),
            self.remaining.upcast_ref(),
            self.left.upcast_ref(),
        ] {
            if let Some(parent) = part.parent().and_downcast::<gtk::Box>() {
                parent.remove(part);
            }
        }
        for pane in [&self.detail, &self.actions] {
            while let Some(child) = pane.first_child() {
                shell::wipe(&child);
                pane.remove(&child);
            }
        }
        // It keeps its height when there is nothing to do.
        self.actions
            .append(&gtk::Box::builder().height_request(34).build());
        let Some(row) = self.row() else {
            if !self.rows.borrow().is_empty() {
                self.detail
                    .append(&look::empty("view-list-symbolic", "No entry selected", ""));
            }
            return;
        };
        let Ok(entry) = self.reader.vault.entry(row.id.clone()) else {
            self.detail.append(&label("Entry unavailable", "error"));
            return;
        };
        self.commands(&entry);
        self.title(&entry);
        let stored = |name: &str| entry.fields.iter().find(|f| f.name == name && f.has_value);
        let login = look::card();
        for name in ["UserName", "Password"] {
            if let Some(field) = stored(name) {
                self.field(&login, &row.id, field);
            }
        }
        if row.has_otp {
            self.code(&login);
        }
        if let Some(field) = stored("URL") {
            self.field(&login, &row.id, field);
        }
        if row.has_passkey {
            self.passkey(&login, &entry);
        }
        let own = look::card();
        for f in &entry.fields {
            if !FIELDS.contains(&f.name.as_str()) && !fields::is_managed(&f.name) && f.has_value {
                self.field(&own, &row.id, f);
            }
        }
        let notes = look::card();
        if let Some(field) = stored("Notes") {
            self.field(&notes, &row.id, field);
        }
        let files = look::card();
        for a in &entry.attachments {
            self.attachment(&files, &row.id, a);
        }
        for card in [login, own, notes, files] {
            if card.first_child().is_some() {
                self.detail.append(&card);
            }
        }
        self.tags(&entry);
        self.dates(&entry);
    }

    /// What can be done with the entry, above it.
    fn commands(&self, entry: &EntryDetail) {
        let add = |part: &gtk::Widget| {
            part.set_valign(gtk::Align::Center);
            self.actions.append(part);
        };
        if self.recovery {
            let mark = label("Recovery copy, read only", "pill");
            mark.add_css_class("notice");
            add(mark.upcast_ref());
            return;
        }
        if entry.in_recycle_bin {
            add(action_button("Restore to…", "win.move").upcast_ref());
            let delete = action_button("Delete for Good…", "win.delete");
            delete.add_css_class("destructive-action");
            add(delete.upcast_ref());
            return;
        }
        let on = fields::is_favorite(&entry.tags);
        let star = look::icon_button(
            if on {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            },
            if on {
                "Remove from favorites"
            } else {
                "Add to favorites"
            },
        );
        star.set_action_name(Some("win.favorite"));
        add(star.upcast_ref());
        add(menu_button("view-more-symbolic", "More actions", &entry_menu(false, false)).upcast_ref());
        let edit = action_button("Edit", "win.edit");
        edit.set_margin_start(4);
        add(edit.upcast_ref());
    }

    fn title(&self, entry: &EntryDetail) {
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        let title = entry.title.as_deref().unwrap_or_default();
        let tile = look::Tile::new(56);
        let picture = self.picture(entry.custom_icon_id.as_deref());
        tile.set(title, entry.icon_id, picture.as_ref());
        tile.root.set_valign(gtk::Align::Start);
        head.append(&tile.root);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 3);
        text.set_valign(gtk::Align::Center);
        let name = fields_label(if title.is_empty() { "Untitled" } else { title }, "title-1");
        // A very long one must not push the fields out of the window.
        name.set_lines(3);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_max_width_chars(24);
        text.append(&name);
        text.append(&fields_label(&entry.group_path.join(" / "), "dim-label"));
        if let Some(end) = entry.expires_at {
            let expired = end <= glib::real_time() / 1_000_000;
            if expired || end <= soon() {
                let what = if expired { "Expired" } else { "Expires" };
                let mark = label(&format!("{what} {}", date(end)), "pill");
                mark.add_css_class("notice");
                mark.set_halign(gtk::Align::Start);
                mark.set_margin_top(4);
                text.append(&mark);
            }
        }
        head.append(&text);
        self.detail.append(&head);
    }

    /// The code in groups, how long it stays, and the button that copies it.
    fn code(self: &Rc<Self>, card: &gtk::Box) {
        let stack = gtk::Box::new(gtk::Orientation::Vertical, 3);
        stack.set_hexpand(true);
        stack.append(&label("One-time code", "field-name"));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.add_css_class("row");
        row.append(&stack);
        if self.update_code(false) {
            stack.append(&self.otp);
            let time = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            self.left.add_css_class("thin");
            self.left.set_valign(gtk::Align::Center);
            self.left.set_size_request(110, -1);
            self.left.update_state(&[gtk::accessible::State::Hidden(true)]);
            self.remaining.add_css_class("numeric");
            time.append(&self.left);
            time.append(&self.remaining);
            stack.append(&time);
            row.append(&self.copy_button("one-time code", Self::copy_code));
        } else {
            stack.append(&fields_label("Only time-based codes are available.", "dim-label"));
        }
        card.append(&row);
    }

    /// The tags as buttons that list the entries that have them.
    fn tags(self: &Rc<Self>, entry: &EntryDetail) {
        /// About what fits side by side. GTK has no box that wraps by width.
        const LINE: usize = 38;
        let part = gtk::Box::new(gtk::Orientation::Vertical, 6);
        part.append(&label("Tags", "section"));
        let mut used = LINE;
        let mut line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        for tag in entry
            .tags
            .iter()
            .filter(|t| !fields::is_favorite(std::slice::from_ref(t)))
        {
            let size = tag.chars().count().min(LINE) + 4;
            if used + size > LINE {
                line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                part.append(&line);
                used = 0;
            }
            used += size;
            let text = label(tag, "body");
            text.set_ellipsize(gtk::pango::EllipsizeMode::End);
            text.set_max_width_chars(LINE as i32);
            let pill = gtk::Button::builder().child(&text).build();
            pill.add_css_class("pill");
            pill.set_tooltip_text(Some("Show the entries with this tag"));
            let (weak, tag) = (Rc::downgrade(self), tag.clone());
            pill.connect_clicked(move |_| {
                // The button goes away with the entry it is on.
                let (weak, tag) = (weak.clone(), tag.clone());
                glib::idle_add_local_once(move || {
                    if let Some(lib) = weak.upgrade() {
                        lib.search.set_text("");
                        lib.go_to_tag(&tag);
                    }
                });
            });
            line.append(&pill);
        }
        if line.parent().is_some() {
            self.detail.append(&part);
        }
    }

    /// The sidebar has one spelling of a tag, an entry may have another.
    fn go_to_tag(&self, tag: &str) {
        let tag = tag.to_lowercase();
        let place = self
            .places
            .iter()
            .find(|p| matches!(p, Place::Tag(t) if t.to_lowercase() == tag));
        if let Some(place) = place.cloned() {
            self.go(&place);
        }
    }

    fn dates(&self, entry: &EntryDetail) {
        let mut dates = Vec::new();
        for (what, at) in [
            ("Expires", entry.expires_at),
            ("Changed", entry.modified),
            ("Created", entry.created),
        ] {
            if let Some(at) = at {
                dates.push(format!("{what} {}", date(at)));
            }
        }
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let text = fields_label(&dates.join("\n"), "caption");
        text.add_css_class("numeric");
        text.set_valign(gtk::Align::Center);
        line.append(&text);
        if entry.history_count > 0 {
            let count = entry.history_count;
            let text = format!("{count} earlier version{}", if count == 1 { "" } else { "s" });
            let history = action_button(&text, "win.history");
            history.add_css_class("flat");
            history.set_valign(gtk::Align::Center);
            line.append(&history);
        }
        self.detail.append(&line);
    }

    fn field(self: &Rc<Self>, card: &gtk::Box, id: &str, f: &kpz_ffi::FieldInfo) {
        let stack = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let name = match f.name.as_str() {
            "UserName" => "Username",
            "URL" => "Website",
            name => name,
        };
        stack.append(&fields_label(name, "field-name"));
        let secret = f.value.is_none();
        let value = fields_label(f.value.as_deref().unwrap_or(HIDDEN), "body");
        value.set_selectable(!secret);
        // Selectable labels take the focus and would select all their text with it.
        value.set_focusable(false);
        if f.name != "Notes" {
            look::ltr(&value);
        }
        stack.append(&value);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.add_css_class("row");
        row.append(&stack);
        if secret {
            row.append(&self.reveal_button(id, name, &f.name, &value));
        }
        if f.name == "URL" {
            let open = action_button("Open", "win.open-url");
            open.add_css_class("flat");
            open.set_valign(gtk::Align::Center);
            open.set_tooltip_text(Some("Open the website in the browser"));
            row.append(&open);
        }
        let field = f.name.clone();
        row.append(&self.copy_button(name, move |lib| lib.copy_field(&field)));
        card.append(&row);
    }

    fn reveal_button(
        self: &Rc<Self>,
        id: &str,
        name: &str,
        field: &str,
        value: &gtk::Label,
    ) -> gtk::ToggleButton {
        let button = gtk::ToggleButton::builder()
            .icon_name("view-reveal-symbolic")
            .valign(gtk::Align::Center)
            .build();
        button.add_css_class("flat");
        button.set_tooltip_text(Some(&format!("Show {name}")));
        let (weak, value) = (Rc::downgrade(self), value.downgrade());
        let (id, field) = (id.to_owned(), field.to_owned());
        button.connect_toggled(move |b| {
            let (Some(lib), Some(value)) = (weak.upgrade(), value.upgrade()) else {
                return;
            };
            if b.is_active()
                && let Some(text) = lib.read(&id, &field)
            {
                value.set_text(&text);
                value.set_attributes(Some(&look::password_attributes(&text)));
                value.add_css_class("monospace");
                lib.revealed.borrow_mut().push((b.downgrade(), Instant::now()));
            } else {
                value.set_text(HIDDEN);
                value.remove_css_class("monospace");
                look::no_hyphens(&value);
            }
        });
        button
    }

    fn copy_button(self: &Rc<Self>, name: &str, copy: impl Fn(&Self) -> bool + 'static) -> gtk::Button {
        let button = look::icon_button("edit-copy-symbolic", &format!("Copy {name}"));
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(lib) = weak.upgrade()
                && !copy(&lib)
            {
                lib.status.set_text("Could not copy");
            }
        });
        button
    }

    fn passkey(self: &Rc<Self>, card: &gtk::Box, entry: &EntryDetail) {
        let id = entry.id.as_str();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        line.add_css_class("row");
        let stack = gtk::Box::new(gtk::Orientation::Vertical, 2);
        stack.append(&fields_label("Passkey", "field-name"));
        let known: Vec<_> = ["KPEX_PASSKEY_RELYING_PARTY", "KPEX_PASSKEY_USERNAME"]
            .iter()
            .filter_map(|name| {
                let field = entry.fields.iter().find(|f| f.name == *name)?;
                field.value.clone().filter(|v| !v.is_empty())
            })
            .collect();
        stack.append(&fields_label(
            &if known.is_empty() {
                "Stored in this entry".to_owned()
            } else {
                known.join(" · ")
            },
            "body",
        ));
        line.append(&stack);
        if !self.recovery {
            let setup = gtk::Button::with_label("Browser Integration…");
            setup.set_halign(gtk::Align::Start);
            setup.add_css_class("flat");
            setup.set_tooltip_text(Some("Set up passkey sign-in without a phone"));
            let ui = self.ui.clone();
            setup.connect_clicked(move |_| {
                if let Some(ui) = ui.upgrade() {
                    ui.browser();
                }
            });
            stack.append(&setup);
            let remove = look::icon_button("user-trash-symbolic", "Remove passkey");
            let (ui, id) = (self.ui.clone(), id.to_owned());
            remove.connect_clicked(move |_| {
                let Some(ui) = ui.upgrade() else { return };
                let id = id.clone();
                ui.ask(
                    "Remove this passkey?",
                    "You will not be able to sign in with it any more. A removed passkey cannot be made again: the website has to accept a new one.",
                    "Remove",
                    |ui| ui.change(Change::Edit(id, vec![kpz_ffi::EntryEdit::RemovePasskey])),
                );
            });
            line.append(&remove);
        }
        card.append(&line);
    }

    fn attachment(self: &Rc<Self>, card: &gtk::Box, id: &str, a: &kpz_ffi::AttachmentInfo) {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.add_css_class("row");
        line.append(&gtk::Image::from_icon_name("mail-attachment-symbolic"));
        line.append(&fields_label(&attachments::describe(a), "body"));
        let save = look::icon_button("document-save-symbolic", "Save attachment…");
        save.set_sensitive(!a.damaged);
        let (ui, id, name) = (self.ui.clone(), id.to_owned(), a.name.clone());
        save.connect_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.save_attachment(&id, &name);
            }
        });
        line.append(&save);
        card.append(&line);
    }

    /// A field's text with its references to other entries followed.
    fn read(&self, id: &str, field: &str) -> Option<Zeroizing<String>> {
        let bytes = Zeroizing::new(self.reader.vault.resolve(id.into(), field.into()).ok()?);
        std::str::from_utf8(&bytes)
            .ok()
            .map(|s| Zeroizing::new(s.to_owned()))
    }

    pub(super) fn copy_field(&self, field: &str) -> bool {
        let text = self.row().and_then(|row| self.read(&row.id, field));
        text.is_some_and(|text| {
            let what = match field {
                "UserName" => "Username",
                "URL" => "Website",
                name => name,
            };
            self.copy(what, &text)
        })
    }

    pub(super) fn copy_code(&self) -> bool {
        self.update_code(true)
    }

    pub(super) fn open_url(&self) {
        let Some(url) = self.row().and_then(|row| self.read(&row.id, "URL")) else {
            return;
        };
        let Some(full) = web_address(&url) else {
            self.status
                .set_text("Only http and https addresses can be opened.");
            return;
        };
        let status = self.status.downgrade();
        gtk::UriLauncher::new(&full).launch(
            self.window.upgrade().as_ref(),
            gio::Cancellable::NONE,
            move |result| {
                if let (Err(_), Some(status)) = (result, status.upgrade()) {
                    status.set_text("Could not open the website.");
                }
            },
        );
    }

    fn update_code(&self, copy: bool) -> bool {
        let Some(row) = self.row() else { return false };
        let now = glib::real_time() / 1_000_000;
        if let Ok(Some(value)) = self.reader.vault.totp(row.id, now) {
            let code = Zeroizing::new(value.code);
            if value.period != 0 {
                self.otp.set_text(&Zeroizing::new(look::grouped(&code)));
                self.remaining.set_text(&format!("{} s", value.remaining));
                let part = f64::from(value.remaining) / f64::from(value.period);
                self.left.set_fraction(part.clamp(0., 1.));
                if value.remaining <= ENDING {
                    self.left.add_css_class("fair");
                } else {
                    self.left.remove_css_class("fair");
                }
                return !copy || self.copy("One-time code", &code);
            }
        }
        self.otp.set_text("");
        self.remaining.set_text("Code unavailable");
        false
    }

    fn clear_after(&self) -> Duration {
        let seconds = self.ui.upgrade().map_or(30, |ui| ui.settings.borrow().clipboard);
        Duration::from_secs(seconds.into())
    }

    /// Copy a secret; it leaves the clipboard after the chosen time and on lock.
    /// `what` it is goes into the message, the secret does not.
    pub(super) fn copy(&self, what: &str, text: &str) -> bool {
        let provider = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_value(&text.to_value()),
            gdk::ContentProvider::for_bytes(
                "application/x-kde-passwordManagerHint",
                &glib::Bytes::from_static(b"secret"),
            ),
        ]);
        if self.search.clipboard().set_content(Some(&provider)).is_ok() {
            self.copied.replace(Some((provider.downgrade(), Instant::now())));
            // Said again when the same thing is copied twice.
            self.status.set_text("");
            let seconds = self.clear_after().as_secs() as u32;
            self.status.set_text(&look::copied(what, seconds));
            return true;
        }
        false
    }

    /// The new state of the same database takes over, and with it the clipboard's timer.
    pub(super) fn retire(&self) -> Copied {
        let copied = self.copied.take();
        self.clear();
        copied
    }

    pub(super) fn keep_copied(&self, copied: Copied) {
        self.copied.replace(copied);
    }

    #[cfg(test)]
    pub(super) fn age_copy(&self, by: Duration) {
        if let Some((_, time)) = self.copied.borrow_mut().as_mut() {
            *time -= by;
        }
    }

    fn expire(&self, force: bool) {
        let Some((weak, time)) = self.copied.borrow().clone() else {
            return;
        };
        let cb = self.search.clipboard();
        if cb.is_local() && weak.upgrade().is_some_and(|p| cb.content().as_ref() == Some(&p)) {
            if !force && time.elapsed() < self.clear_after() {
                return;
            }
            if cb.set_content(None::<&gdk::ContentProvider>).is_err() {
                self.status.set_text("Clear the clipboard manually");
                return;
            }
        }
        self.copied.take();
        // Something else may be said there by now.
        if is_copy(&self.status.text()) {
            self.status.set_text("");
        }
    }

    pub(super) fn tick(&self) {
        self.expire(false);
        if self.otp.parent().is_some() {
            self.update_code(false);
        }
        let mut old = Vec::new();
        self.revealed.borrow_mut().retain(|(button, at)| {
            let keep = at.elapsed() < REVEAL_TIME;
            if !keep {
                old.extend(button.upgrade());
            }
            keep
        });
        for button in old {
            button.set_active(false);
        }
    }

    pub(super) fn clear(&self) {
        if let Some((source, picture)) = self.dragging.take() {
            shell::wipe(picture.upcast_ref());
            source.drag_cancel();
        }
        self.link.retire();
        self.expire(true);
        self.otp.set_text("");
        self.revealed.take();
        shell::wipe(self.detail.upcast_ref());
        self.pictures.take();
        self.reader.vault.lock();
    }
}

/// Put the keyboard on the selected row once the selection is as it was.
pub(super) fn focus_selected(list: &gtk::Widget) {
    let weak = list.downgrade();
    glib::idle_add_local_once(move || {
        let Some(list) = weak.upgrade() else { return };
        match selected_row(&list) {
            Some(row) => row.grab_focus(),
            None => list.grab_focus(),
        };
    });
}

const GROUPS: &str = "Groups";

fn soon() -> i64 {
    glib::real_time() / 1_000_000 + i64::from(health::SOON_DAYS) * 86400
}

/// Two parts with a divider that can be moved.
fn fill_columns(paned: &gtk::Paned, start: &impl IsA<gtk::Widget>, end: &impl IsA<gtk::Widget>) {
    paned.set_start_child(Some(start));
    paned.set_end_child(Some(end));
    paned.set_shrink_start_child(false);
    paned.set_shrink_end_child(false);
}

/// Fill the sidebar: the lists, the recycle bin, the groups and the tags. Returns what the
/// rows are and what they are called.
fn fill(sidebar: &gtk::ListBox, reader: &Reader, recovery: bool) -> (Vec<Place>, Vec<String>) {
    let live = |test: &dyn Fn(&EntrySummary) -> bool| {
        let entries = reader.entries.iter();
        entries.filter(|e| !e.in_recycle_bin && test(e)).count()
    };
    let soon = soon();
    let (mut places, mut names) = (Vec::new(), Vec::new());
    let mut titles: Vec<(usize, &str)> = Vec::new();
    let mut add = |place: Place, name: &str, icon: &str, depth: u32, count: usize| {
        sidebar.append(&place_row(name, icon, depth, count));
        places.push(place);
        names.push(name.to_owned());
        places.len()
    };
    add(
        Place::All,
        "All entries",
        "view-list-symbolic",
        0,
        live(&|_| true),
    );
    let count = live(&|e| fields::is_favorite(&e.tags));
    add(Place::Favorites, "Favorites", "starred-symbolic", 0, count);
    let count = live(&|e| e.has_otp);
    add(Place::Codes, "One-time codes", "alarm-symbolic", 0, count);
    let count = live(&|e| e.has_passkey);
    add(Place::Passkeys, "Passkeys", "dialog-password-symbolic", 0, count);
    let count = live(&|e| e.expires_at.is_some_and(|at| at <= soon));
    let mut n = add(
        Place::Expiring,
        "Expiring",
        "x-office-calendar-symbolic",
        0,
        count,
    );
    if let Some(bin) = reader.all.iter().find(|g| g.is_recycle_bin) {
        let own = |g: &GroupInfo| g.entry_count as usize;
        n = add(
            Place::Bin(bin.id.clone()),
            "Recycle bin",
            "user-trash-symbolic",
            0,
            own(bin),
        );
        for g in reader
            .all
            .iter()
            .filter(|g| g.in_recycle_bin && !g.is_recycle_bin)
        {
            let depth = g.depth.saturating_sub(bin.depth);
            let place = Place::Bin(g.id.clone());
            n = add(place, &g.name, "folder-symbolic", depth, own(g));
        }
    }
    titles.push((n, GROUPS));
    for g in &reader.groups {
        let place = Place::Group(g.id.clone());
        n = add(place, &g.name, "folder-symbolic", g.depth, g.entry_count as usize);
    }
    let tags: Vec<_> = reader
        .vault
        .tags(false)
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !fields::is_favorite(std::slice::from_ref(&t.name)))
        .collect();
    if !tags.is_empty() {
        titles.push((n, "Tags"));
    }
    for t in tags {
        let place = Place::Tag(t.name.clone());
        add(
            place,
            &t.name,
            "user-bookmarks-symbolic",
            0,
            t.entry_count as usize,
        );
    }
    sidebar.set_header_func(move |row, _| {
        let title = titles.iter().find(|t| t.0 as i32 == row.index()).map(|t| t.1);
        if let (Some(title), None) = (title, row.header()) {
            let part = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            part.add_css_class("part");
            let name = label(title, "section");
            name.set_hexpand(true);
            part.append(&name);
            if title == GROUPS && !recovery {
                let new = look::icon_button("list-add-symbolic", "New group");
                new.set_action_name(Some("win.group"));
                part.append(&new);
            }
            row.set_header(Some(&part));
        }
    });
    sidebar.select_row(sidebar.row_at_index(0).as_ref());
    (places, names)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_good_news_goes_away_by_itself() {
        let copied = super::look::copied("Password", 30);
        assert!(super::passing(&copied) && super::is_copy(&copied));
        assert!(super::passing("Saved and verified"));
        for text in [super::saving::LOST, super::saving::DRAFT, super::saving::ENCRYPT] {
            assert!(!super::passing(text) && !super::is_copy(text));
        }
    }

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

    /// The table and its headings, searching in hidden fields, the list to reopen, the
    /// backups to keep and locking when minimized.
    fn exercise_views(app: &gtk::Application) -> Result<(), &'static str> {
        let scratch = crate::saving::tests::Scratch::new()?;
        let ui = Desktop::with_root(app, Some(fixture(FAST)), scratch.root.clone(), None);
        let win = ui.window.upgrade().ok_or("window missing")?;
        let act = |name: &str, value: Option<glib::Variant>| {
            gtk::prelude::WidgetExt::activate_action(&win, &format!("win.{name}"), value.as_ref())
                .map_err(|_| "action missing")
        };
        super::super::passgen::tests::unlock(&ui)?;
        let lib = ui.library.borrow().clone().ok_or("unlock failed")?;
        let table = lib.table.get().ok_or("no table")?;
        assert!(lib.pages.visible_child_name().as_deref() == Some("rows"));
        let selected = lib.row().map(|r| r.id);
        act("view", Some("table".to_variant()))?;
        assert!(lib.pages.visible_child_name().as_deref() == Some("table"));
        assert!(lib.inner.orientation() == gtk::Orientation::Vertical);
        assert!(lib.row().map(|r| r.id) == selected);
        assert!(table.columns().n_items() == 4);
        let titles = || -> Vec<String> {
            let rows = lib.rows.borrow();
            rows.iter()
                .map(|r| r.title.clone().unwrap_or_default().to_lowercase())
                .collect()
        };
        let forward = titles();
        act("sort-reverse", None)?;
        assert!(ui.settings.borrow().reversed);
        assert!(titles().iter().eq(forward.iter().rev()));
        // A heading chooses the order, and pressing it again turns it around.
        let column = |at: u32| table.columns().item(at).and_downcast::<gtk::ColumnViewColumn>();
        table.sort_by_column(column(1).as_ref(), gtk::SortType::Ascending);
        until(|| ui.settings.borrow().sort == "username");
        assert!(!ui.settings.borrow().reversed);
        table.sort_by_column(column(3).as_ref(), gtk::SortType::Ascending);
        until(|| ui.settings.borrow().sort == "changed");
        assert!(ui.settings.borrow().reversed);
        act("view", Some("list".to_variant()))?;
        assert!(lib.inner.orientation() == gtk::Orientation::Horizontal);

        // Passwords are searched only when that is chosen.
        lib.search.set_text("hunter2");
        lib.filter();
        assert!(lib.rows.borrow().is_empty());
        ui.settings.borrow_mut().change(|s| s.search_hidden = true);
        lib.filter();
        assert!(!lib.rows.borrow().is_empty());
        lib.search.set_text("");

        ui.preferences();
        let dialog = ui.dialogs.borrow().last().cloned().ok_or("no preferences")?;
        let spins = std::cell::RefCell::new(Vec::new());
        find::<gtk::SpinButton>(dialog.upcast_ref(), &|s| {
            spins.borrow_mut().push(s.clone());
            false
        });
        let [idle, clipboard, backups] =
            <[gtk::SpinButton; 3]>::try_from(spins.into_inner()).map_err(|_| "three numbers")?;
        // The keyboard starts in the minutes, with nothing selected.
        let focus = gtk::prelude::GtkWindowExt::focus(&dialog).and_downcast::<gtk::Text>();
        let focus = focus.ok_or("no focus")?;
        assert!(focus.is_ancestor(&idle) && focus.selection_bounds().is_none());
        idle.set_value(7.);
        clipboard.set_value(45.);
        backups.set_value(0.);
        {
            let s = ui.settings.borrow();
            assert!(s.idle == Some(7) && s.clipboard == 45 && s.backups == 1);
        }
        backups.set_value(10.);
        ui.close_dialog(&dialog);

        // A long message leaves no room behind the button that closes it.
        lib.status
            .set_text(&"a long message about the database ".repeat(5));
        let close = find::<gtk::Button>(win.upcast_ref(), &|b| {
            b.tooltip_text().as_deref() == Some("Close the message")
        })
        .ok_or("no close button")?;
        let bar = close.parent().ok_or("no bar")?;
        until(|| bar.is_mapped() && close.width() > 0);
        let start = Instant::now();
        until(|| start.elapsed() > Duration::from_millis(200));
        let end = close.compute_bounds(&bar).ok_or("no bounds")?;
        assert!(bar.width() as f32 - end.x() - end.width() < 20.);
        lib.status.set_text("");

        ui.settings.borrow_mut().change(|s| s.at_start = "reopen");
        ui.record_open(None);
        assert!(ui.settings.borrow().reopen.contains(&fixture(FAST)));
        // The last window keeps its database for the next start.
        ui.record_open(Some(&ui));
        assert!(!ui.settings.borrow().reopen.is_empty());

        ui.settings.borrow_mut().change(|s| s.lock_on_minimize = false);
        ui.minimized();
        assert!(ui.library.borrow().is_some());
        ui.settings.borrow_mut().change(|s| s.lock_on_minimize = true);
        ui.minimized();
        assert!(ui.library.borrow().is_none() && lib.reader.vault.is_locked());
        win.close();
        Ok(())
    }

    /// The order, the layout and the selection when something else changed the preferences,
    /// and the list of databases to reopen as windows close.
    fn exercise_lists(app: &gtk::Application) -> Result<(), &'static str> {
        use super::super::instance;
        use super::super::passgen::tests::unlock;
        use crate::saving::tests::Scratch;
        instance::reset();
        let s = Scratch::new()?;
        let config = s.root.join("config/settings.json");
        let other = s.db.with_file_name("second.kdbx");
        std::fs::copy(&s.db, &other).map_err(|_| "copy")?;
        let open = |path: &std::path::Path| {
            let root = s.root.join("r");
            let ui = Desktop::with_root(app, Some(path.into()), root, Some(config.clone()));
            let win = ui.window.upgrade().ok_or("no window");
            win.map(|win| (ui, win))
        };
        let stored = || Settings::load(Some(config.clone()));
        let (ui, win) = open(&s.db)?;
        unlock(&ui)?;
        let lib = ui.library.borrow().clone().ok_or("no library")?;
        let act = |name: &str, value: Option<glib::Variant>| {
            gtk::prelude::WidgetExt::activate_action(&win, &format!("win.{name}"), value.as_ref())
                .map_err(|_| "action missing")
        };
        lib.select_none();
        act("sort", Some("changed".to_variant()))?;
        assert!(lib.row().is_none());
        let entry = lib.rows.borrow().first().ok_or("no entry")?.id.clone();
        assert!(lib.select(&entry));
        act("sort", Some("title".to_variant()))?;
        assert!(lib.row().is_some_and(|r| r.id == entry));
        let state = |name: &str| win.lookup_action(name).and_then(|a| a.state());
        assert!(stored().change(|s| {
            s.reversed = true;
            s.view = "table";
            s.sort = "website";
        }));
        lib.filter();
        assert!(state("sort-reverse") == Some(true.to_variant()));
        assert!(state("view") == Some("table".to_variant()));
        assert!(state("sort") == Some("website".to_variant()));
        // The menu has not caught up yet: what is stored is turned around.
        assert!(stored().change(|s| s.reversed = false));
        act("sort-reverse", None)?;
        assert!(stored().reversed && state("sort-reverse") == Some(true.to_variant()));

        // Closed one after another, both come back.
        assert!(stored().change(|s| s.at_start = "reopen"));
        let (second, second_win) = open(&other)?;
        second.record_open(None);
        assert!(stored().reopen == [s.db.clone(), other.clone()]);
        second_win.close();
        assert!(stored().reopen == [s.db.clone()]);
        win.close();
        assert!(stored().reopen == [other.clone(), s.db.clone()]);

        // Quit closes every window and keeps them all.
        instance::reset();
        assert!(stored().change(|s| s.reopen.clear()));
        let (_first, first_win) = open(&s.db)?;
        let (_second, second_win) = open(&other)?;
        gtk::prelude::WidgetExt::activate_action(&first_win, "win.quit", None).map_err(|_| "no quit")?;
        assert!(!first_win.is_visible() && !second_win.is_visible());
        assert!(stored().reopen == [s.db.clone(), other.clone()]);

        // A second process neither opens them nor writes the list.
        instance::reset();
        let lock = s.root.join("lock");
        let _first = instance::claim(&lock).ok_or("no lock")?;
        assert!(Desktop::to_reopen(&stored(), None) == [s.db.clone(), other.clone()]);
        assert!(instance::claim(&lock).is_none());
        assert!(Desktop::to_reopen(&stored(), None).is_empty());
        let (second, second_win) = open(&other)?;
        second.record_open(None);
        second_win.close();
        assert!(stored().reopen == [s.db.clone(), other.clone()]);
        instance::reset();
        Ok(())
    }

    fn exercise_editors(app: &gtk::Application) -> Result<(), &'static str> {
        use crate::saving::tests::{Scratch, read};
        let s = Scratch::new()?;
        let state = s.root.clone();
        let recovery = state.join("keepasszero/recovery");
        let ui = Desktop::with_root(app, Some(s.db.clone()), recovery.clone(), None);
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
                find::<gtk::Label>(b.upcast_ref(), &|l| l.text().contains("Pending edit")).is_some()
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
    fn only_web_addresses_open() {
        for (url, opens) in [
            (" https://example.com/a?b=c ", true),
            ("example.com", true),
            ("example.com:8443/a", true),
            ("https://[::1]:8443/", true),
            ("", false),
            ("https://", false),
            ("ssh://example.com", false),
            ("file:///etc/passwd", false),
            ("javascript:alert(1)", false),
            ("https://a b", false),
            ("https://{S:host}", false),
        ] {
            assert_eq!(web_address(url).is_some(), opens, "{url}");
        }
    }

    fn exercise_actions(app: &gtk::Application) -> Result<(), &'static str> {
        use crate::saving::tests::{Scratch, read};
        let s = Scratch::new()?;
        let config = s.root.join("config/settings.json");
        let ui = Desktop::with_root(app, Some(s.db.clone()), s.root.join("r"), Some(config.clone()));
        let win = ui.window.upgrade().ok_or("no window")?;
        let enabled = |name: &str| win.lookup_action(name).is_some_and(|a| a.is_enabled());
        assert!(!enabled("edit") && !enabled("undo") && enabled("open"));
        ui.unlock(s.db.clone(), SecretBytes::new(b"demopass".to_vec()));
        until(|| ui.library.borrow().is_some());
        let lib = || ui.library.borrow().clone().ok_or("no library");
        let act = |name: &str| -> Result<(), &'static str> {
            let action = win.lookup_action(name).ok_or("no action")?;
            assert!(action.is_enabled());
            action.activate(None);
            until(|| !ui.busy.get());
            Ok(())
        };
        let button = |w: &gtk::Widget, text: &str| {
            find::<gtk::Button>(w, &|b| b.label().as_deref() == Some(text)).ok_or("no button")
        };
        let count = |place: &Place| -> Result<usize, &'static str> {
            let lib = lib()?;
            assert!(lib.go(place));
            Ok(lib.rows.borrow().len())
        };
        let original = lib()?.row().ok_or("no entry")?.id;
        assert!(!enabled("undo") && count(&Place::Favorites)? == 0);
        assert!(count(&Place::All)? == 1);
        act("favorite")?;
        assert!(count(&Place::Favorites)? == 1 && enabled("undo"));
        act("undo")?;
        assert!(count(&Place::Favorites)? == 0 && enabled("redo") && !enabled("undo"));
        assert!(count(&Place::All)? == 1);
        act("duplicate")?;
        // The copy is selected, goes to the bin at once, and comes back through Restore.
        let copy = lib()?.row().ok_or("no copy")?.id;
        assert!(copy != original && count(&Place::All)? == 2);
        assert!(lib()?.select(&copy));
        act("delete")?;
        assert!(count(&Place::All)? == 1);
        let bin = lib()?
            .reader
            .all
            .iter()
            .find(|g| g.is_recycle_bin)
            .map(|g| Place::Bin(g.id.clone()))
            .ok_or("no recycle bin")?;
        assert!(count(&bin)? == 1 && !enabled("duplicate") && !enabled("rename"));
        act("move")?;
        let dialog = ui.dialogs.borrow().last().cloned().ok_or("no dialog")?;
        button(dialog.upcast_ref(), "Restore")?.emit_clicked();
        assert!(ui.dialogs.borrow().is_empty());
        until(|| !ui.busy.get());
        assert!(count(&Place::All)? == 2 && read(&s.db)?.entries.len() == 2);
        // Deleting for good asks, and locking takes the question away with its answer.
        assert!(lib()?.select(&copy));
        act("delete")?;
        count(&bin)?;
        act("delete")?;
        assert!(count(&bin)? == 1);
        assert!(count(&Place::All)? == 1);
        let library = lib()?;
        let show = find::<gtk::ToggleButton>(win.upcast_ref(), &|b| {
            b.tooltip_text().as_deref() == Some("Show Password")
        })
        .ok_or("no reveal button")?;
        let shown = || find::<gtk::Label>(win.upcast_ref(), &|l| l.text() == "hunter2").is_some();
        assert!(!shown());
        show.set_active(true);
        assert!(shown());
        if let Some((_, at)) = library.revealed.borrow_mut().last_mut() {
            *at -= REVEAL_TIME;
        }
        library.tick();
        assert!(!shown() && !show.is_active());
        show.set_active(true);
        act("shortcuts")?;
        // The shortcuts, over the question about deleting that nobody answered.
        assert!(ui.dialogs.borrow().len() == 2);
        let asking = ui.asking.borrow().clone();
        ui.lock();
        assert!(!shown() && ui.dialogs.borrow().is_empty() && asking.is_cancelled());
        assert!(!enabled("edit") && !enabled("undo"));
        // Preferences and recent files are there for the next window.
        let sort = win.lookup_action("sort").ok_or("no sort")?;
        assert!(!sort.is_enabled());
        ui.unlock(s.db.clone(), SecretBytes::new(b"demopass".to_vec()));
        until(|| ui.library.borrow().is_some());
        sort.activate(Some(&"changed".to_variant()));
        assert!(!enabled("undo"));
        let kept = Settings::load(Some(config));
        assert!(kept.sort == "changed" && kept.recent == [s.db.clone()]);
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
        super::super::newdb::tests::exercise(&app)?;
        super::super::dbsettings::tests::exercise(&app)?;
        super::super::health::tests::exercise(&app)?;
        super::super::transfer::tests::exercise(&app)?;
        super::super::passgen::tests::exercise(&app)?;
        super::super::editor::tests::exercise(&app)?;
        super::super::history::tests::exercise(&app)?;
        super::super::attachments::tests::exercise(&app)?;
        super::super::otp::tests::exercise(&app)?;
        super::super::browser::tests::exercise(&app)?;
        super::super::hardware::tests::exercise(&app)?;
        super::super::shell::tests::exercise(&app)?;
        super::super::actions::tests::exercise(&app)?;
        super::super::tree::tests::exercise(&app)?;
        exercise_editors(&app)?;
        exercise_actions(&app)?;
        exercise_views(&app)?;
        exercise_lists(&app)?;
        let scratch = crate::saving::tests::Scratch::new()?;
        let ui = Desktop::with_root(&app, Some(fixture(FAST)), scratch.root.clone(), None);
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
        lib.age_copy(Duration::from_secs(30));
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
        assert!(lib.go(&Place::Codes));
        lib.tick();
        assert!(lib.otp.parent().is_some() && !lib.otp.text().is_empty());
        click("Copy one-time code")?;
        // Shown in groups, copied without them.
        assert!(lib.otp.text().contains(' '));
        assert!(read().is_some_and(|s| s == lib.otp.text().replace(' ', "")));
        ui.last_event.set(Instant::now() - Duration::from_secs(300));
        until(|| ui.library.borrow().is_none());
        assert!(lib.reader.vault.is_locked() && lib.otp.text().is_empty());
        assert!(cb.content().is_none());
        submit("test")?;
        until(|| ui.pending.borrow().is_none());
        let resumed = ui.library.borrow().clone().ok_or("resume failed")?;
        assert!(resumed.place() == Place::Codes);
        assert!(resumed.search.text().is_empty());
        assert!(resumed.row().map(|r| r.id) == lib.row().map(|r| r.id));
        let group = Place::Group(resumed.reader.groups.first().ok_or("no group")?.id.clone());
        assert!(resumed.go(&group));
        ui.lock();
        submit("test")?;
        until(|| ui.pending.borrow().is_none());
        let returned = ui.library.borrow().clone().ok_or("group resume failed")?;
        assert!(returned.place() == group);
        // A group shows its own entries, a search looks everywhere, and leaving the search
        // shows the group again.
        ui.path.replace(Some(fixture("k3_aeskdf6000_salsa20_pw.kdbx")));
        ui.lock();
        submit("demopass")?;
        until(|| ui.pending.borrow().is_none());
        let many = ui.library.borrow().clone().ok_or("unlock failed")?;
        let (entries, rows) = (&many.reader.entries, || many.rows.borrow().clone());
        let within = |id: &str| entries.iter().filter(|e| e.group_id == id).count();
        let home = entries.first().ok_or("no entry")?.group_id.clone();
        assert!(many.go(&Place::Group(home.clone())));
        many.filter();
        assert!(rows().len() == within(&home) && rows().len() < entries.len());
        let away = entries
            .iter()
            .filter(|e| e.group_id != home)
            .find_map(|e| e.title.clone().filter(|t| !t.is_empty()))
            .ok_or("no other entry")?;
        many.search.set_text(&away);
        many.filter();
        assert!(rows().iter().any(|e| e.group_id != home));
        // GTK reports the text a moment later: that must not select the first hit again.
        many.select_none();
        let start = Instant::now();
        until(|| start.elapsed() > Duration::from_millis(600));
        assert!(many.row().is_none());
        many.search.set_text("");
        many.filter();
        assert!(rows().len() == within(&home));
        // Without its entry the next window selects nothing, not the first one.
        many.select_none();
        assert!(many.row().is_none());
        many.restore_selection(&many.clone());
        assert!(many.row().is_none());
        ui.path
            .replace(Some(fixture("k3_aeskdf100_keyfile_arbitrary.kdbx")));
        ui.key.replace(Some(fixture("keyfile_arbitrary128.key")));
        ui.lock();
        submit("")?;
        until(|| ui.pending.borrow().is_none());
        let key_lib = ui.library.borrow().clone().ok_or("key-only unlock failed")?;
        key_lib.copy("Something", "temporary");
        assert!(cb.is_local());
        win.close();
        assert!(key_lib.reader.vault.is_locked() && cb.content().is_none());
        Ok(())
    }
}
