use super::actions::set_enabled;
use super::*;
use crate::saving::Change;
use kpz_ffi::{
    EntryDetail, EntrySummary, GroupInfo, SearchOptions,
    desktop::{attachments, dbsettings, fields, groups, health, history},
};
use zeroize::Zeroizing;

/// How long a revealed value stays readable.
const REVEAL_TIME: Duration = Duration::from_secs(30);
const HIDDEN: &str = "••••••••";
const COPIED: &str = "Copied";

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
    pub(super) reader: Reader,
    pub(super) recovery: bool,
    pub(super) link: browser::Link,
    pub(super) search: gtk::SearchEntry,
    ui: std::rc::Weak<Desktop>,
    window: glib::WeakRef<gtk::ApplicationWindow>,
    sidebar: gtk::ListBox,
    places: Vec<Place>,
    rows: RefCell<Vec<EntrySummary>>,
    titles: gtk::StringList,
    selection: gtk::SingleSelection,
    /// The search the list shows.
    filtered: RefCell<Zeroizing<String>>,
    detail: gtk::Box,
    pub(super) status: gtk::Label,
    count: gtk::Label,
    otp: gtk::Label,
    remaining: gtk::Label,
    copied: RefCell<Copied>,
    /// Shown secrets and when they were shown; hidden again by `tick`.
    revealed: RefCell<Vec<(glib::WeakRef<gtk::ToggleButton>, Instant)>>,
}

fn place_row(name: &str, icon: &str, depth: u32) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    pad(&row, 7);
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

/// Show a menu where a row was clicked with the second button.
fn context_menu(row: &gtk::Box, build: impl Fn() -> Option<gio::Menu> + 'static) {
    let click = gtk::GestureClick::builder().button(3).build();
    click.connect_pressed(move |click, _, x, y| {
        let (Some(row), Some(menu)) = (click.widget(), build()) else {
            return;
        };
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.set_parent(&row);
        popover.connect_closed(|p| {
            // The chosen action still needs its place in the window.
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        popover.popup();
    });
    row.add_controller(click);
}

fn entries(lib: &Rc<Library>) -> gtk::ListView {
    let factory = gtk::SignalListItemFactory::new();
    let weak = Rc::downgrade(lib);
    factory.connect_setup(move |_, object| {
        if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let stack = gtk::Box::new(gtk::Orientation::Vertical, 3);
            stack.set_hexpand(true);
            for class in ["heading", "dim-label"] {
                let text = label("", class);
                text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                stack.append(&text);
            }
            row.append(&stack);
            let star = gtk::Image::from_icon_name("starred-symbolic");
            star.set_tooltip_text(Some("Favorite"));
            row.append(&star);
            pad(&row, 10);
            let (item_weak, weak) = (item.downgrade(), weak.clone());
            context_menu(&row, move || {
                let (item, lib) = (item_weak.upgrade()?, weak.upgrade()?);
                lib.selection.set_selected(item.position());
                let row = lib.row()?;
                Some(if lib.recovery {
                    sections(&[copy_menu(), menu(&[("History…", "history")])])
                } else {
                    entry_menu(row.in_recycle_bin, true)
                })
            });
            item.set_child(Some(&row));
        }
    });
    factory.connect_bind(|_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let (Some(value), Some(row)) = (
            item.item().and_downcast::<gtk::StringObject>(),
            item.child().and_downcast::<gtk::Box>(),
        ) && let Some(stack) = row.first_child().and_downcast::<gtk::Box>()
            && let Some(star) = row.last_child()
            && let Some(title) = stack.first_child().and_downcast::<gtk::Label>()
            && let Some(sub) = stack.last_child().and_downcast::<gtk::Label>()
        {
            let value = value.string();
            let mut lines = value.split('\n');
            title.set_text(lines.next().unwrap_or_default());
            let subtitle = lines.next().unwrap_or_default();
            sub.set_text(subtitle);
            sub.set_visible(!subtitle.is_empty());
            star.set_visible(lines.next().is_some());
        }
    });
    gtk::ListView::new(Some(lib.selection.clone()), Some(factory))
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
        menu(&[("New Entry…", "new"), ("New Group…", "group")]),
        menu(&[
            ("Rename Group…", "rename"),
            ("Move Group to…", "move-group"),
            ("Delete Group…", "delete-group"),
        ]),
    ])
}

fn main_menu(recovery: bool) -> gio::Menu {
    let sort = gio::Menu::new();
    for (id, title) in settings::SORTS {
        sort.append(Some(title), Some(&format!("win.sort::{id}")));
    }
    let view = menu(&[
        ("Password Health…", "health"),
        ("Password Generator…", "generator"),
    ]);
    view.append_submenu(Some("Sort By"), &sort);
    let file = menu(&[
        ("New Window", "new-window"),
        ("New Database…", "new-database"),
        ("Open…", "open"),
        ("Recover…", "recover"),
    ]);
    let app = menu(&[
        ("Browser Integration…", "browser"),
        ("Preferences…", "preferences"),
        ("Keyboard Shortcuts", "shortcuts"),
    ]);
    if recovery {
        return sections(&[file, view, menu(&[("Export Passwords…", "export-csv")]), app]);
    }
    sections(&[
        file,
        menu(&[("Undo", "undo"), ("Redo", "redo")]),
        view,
        menu(&[
            ("Import Passwords…", "import"),
            ("Export Passwords…", "export-csv"),
            ("Merge Another File…", "merge"),
        ]),
        menu(&[
            ("Database Settings…", "database"),
            ("Change Master Key…", "master-key"),
        ]),
        app,
    ])
}

fn menu_button(icon: &str, hint: &str, model: &gio::Menu) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder()
        .icon_name(icon)
        .menu_model(model)
        .valign(gtk::Align::Center)
        .build();
    b.set_tooltip_text(Some(hint));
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
        let places = fill(&sidebar, &reader);
        let lib = Rc::new(Self {
            link: browser::Link::new(&reader.vault),
            reader,
            recovery,
            search: gtk::SearchEntry::new(),
            ui: Rc::downgrade(ui),
            window: win.downgrade(),
            sidebar,
            places,
            rows: RefCell::default(),
            selection: gtk::SingleSelection::new(Some(titles.clone())),
            filtered: RefCell::default(),
            titles,
            detail: gtk::Box::new(gtk::Orientation::Vertical, 18),
            status: label("", "dim-label"),
            count: label("", "dim-label"),
            otp: label("", "otp"),
            remaining: label("", "dim-label"),
            copied: RefCell::default(),
            revealed: RefCell::default(),
        });
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&lib.toolbar());
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let pane = scroll(&lib.sidebar);
        pane.set_width_request(195);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        column.append(&pane);
        if !recovery {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            pad(&buttons, 6);
            buttons.append(&action_button("+ Group", "win.group"));
            buttons.append(&menu_button(
                "view-more-symbolic",
                "Group actions",
                &group_menu(false),
            ));
            column.append(&buttons);
        }
        body.append(&column);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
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
        let list = scroll(&rows);
        list.set_width_request(225);
        list.set_hexpand(true);
        body.append(&list);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        pad(&lib.detail, 22);
        let detail = scroll(&lib.detail);
        detail.set_width_request(340);
        detail.set_hexpand(true);
        body.append(&detail);
        page.append(&body);
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        pad(&footer, 9);
        lib.count.set_hexpand(true);
        footer.append(&lib.count);
        let warning = lib
            .reader
            .vault
            .info()
            .ok()
            .and_then(|i| dbsettings::unlock_warning(&i));
        if let Some(text) = lib.reader.notice.map(str::to_owned).or(warning) {
            lib.status.set_text(&text);
        }
        lib.status.set_wrap(true);
        lib.status.set_max_width_chars(64);
        footer.append(&lib.status);
        page.append(&footer);
        lib.connect();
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

    fn toolbar(&self) -> gtk::Box {
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        toolbar.add_css_class("toolbar");
        toolbar.append(&action_button("Open…", "win.open"));
        if self.recovery {
            toolbar.append(&label("READ ONLY", "eyebrow"));
            let export = action_button("Save a Copy…", "win.export");
            export.add_css_class("suggested-action");
            toolbar.append(&export);
        } else {
            let new = action_button("New Entry", "win.new");
            new.add_css_class("suggested-action");
            toolbar.append(&new);
        }
        self.search.set_hexpand(true);
        self.search
            .set_placeholder_text(Some("Search titles, usernames, websites, notes and tags"));
        toolbar.append(&self.search);
        if !self.recovery {
            for (icon, hint, action) in [
                ("edit-undo-symbolic", "Undo", "win.undo"),
                ("edit-redo-symbolic", "Redo", "win.redo"),
            ] {
                let b = gtk::Button::from_icon_name(icon);
                b.set_tooltip_text(Some(hint));
                b.set_action_name(Some(action));
                toolbar.append(&b);
            }
        }
        toolbar.append(&action_button("Lock", "win.lock"));
        let menu = menu_button("open-menu-symbolic", "Main menu", &main_menu(self.recovery));
        menu.set_primary(true);
        toolbar.append(&menu);
        toolbar
    }

    fn connect(self: &Rc<Self>) {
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
        let weak = Rc::downgrade(self);
        self.selection.connect_selected_notify(move |_| {
            if let Some(lib) = weak.upgrade() {
                lib.details();
            }
        });
        if self.recovery {
            return;
        }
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
        let all = SearchOptions::default();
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
        let sort = self.ui.upgrade().map_or("title", |ui| ui.settings.borrow().sort);
        // Another window may have changed the order: the menu shows the one in use.
        let win = self.ui.upgrade().and_then(|ui| ui.window.upgrade());
        if let Some(action) = win
            .and_then(|w| w.lookup_action("sort"))
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_state(&sort.to_variant());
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
        let line = |s: &str| s.replace(['\n', '\r'], " ");
        let titles: Vec<_> = rows
            .iter()
            .map(|e| {
                let title = e.title.as_deref().filter(|s| !s.is_empty()).unwrap_or("Untitled");
                let sub = [&e.user_name, &e.url]
                    .into_iter()
                    .flatten()
                    .find(|s| !s.is_empty());
                let star = if fields::is_favorite(&e.tags) { "\n*" } else { "" };
                format!("{}\n{}{star}", line(title), line(sub.map_or("", |s| s)))
            })
            .collect();
        self.count.set_text(&match rows.len() {
            1 => "1 entry".to_owned(),
            n => format!("{n} entries"),
        });
        self.rows.replace(rows);
        let strings = titles.iter().map(String::as_str).collect::<Vec<_>>();
        self.titles.splice(0, self.titles.n_items(), &strings);
        self.selection.set_selected(0);
        self.details();
    }

    fn select_none(&self) {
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
        ] {
            set_enabled(&win, name, on);
        }
    }

    fn details(self: &Rc<Self>) {
        self.actions();
        self.otp.set_text("");
        self.remaining.set_text("");
        self.revealed.take();
        if let Some(parent) = self.otp.parent().and_downcast::<gtk::Box>() {
            parent.remove(&self.otp);
            parent.remove(&self.remaining);
        }
        while let Some(child) = self.detail.first_child() {
            shell::wipe(&child);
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
        self.heading(&entry);
        if let Some(end) = entry.expires_at {
            let expired = end <= glib::real_time() / 1_000_000;
            self.detail.append(&if expired {
                label(&format!("Expired {}", date(end)), "warning")
            } else {
                label(&format!("Expires {}", date(end)), "dim-label")
            });
        }
        for name in ["UserName", "Password", "URL"] {
            if let Some(field) = entry.fields.iter().find(|f| f.name == name && f.has_value) {
                self.field(&row.id, field);
            }
        }
        if row.has_otp {
            let code = gtk::Box::new(gtk::Orientation::Vertical, 4);
            code.set_hexpand(true);
            code.append(&label("One-time code", "dim-label"));
            if self.update_code(false) {
                code.append(&self.otp);
                code.append(&self.remaining);
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                line.append(&code);
                line.append(&self.copy_button("one-time code", Self::copy_code));
                self.detail.append(&line);
            } else {
                code.append(&fields_label("Only time-based codes are available.", "dim-label"));
                self.detail.append(&code);
            }
        }
        for f in &entry.fields {
            if !matches!(f.name.as_str(), "Title" | "UserName" | "Password" | "URL")
                && !fields::is_managed(&f.name)
                && f.has_value
            {
                self.field(&row.id, f);
            }
        }
        if row.has_passkey {
            self.passkey(&row.id);
        }
        for a in &entry.attachments {
            self.attachment(&row.id, a);
        }
        let tags: Vec<_> = entry
            .tags
            .iter()
            .filter(|t| !fields::is_favorite(std::slice::from_ref(t)))
            .cloned()
            .collect();
        if !tags.is_empty() {
            self.detail.append(&fields_label(&tags.join(" · "), "dim-label"));
        }
        let mut dates = Vec::new();
        for (what, at) in [("Changed", entry.modified), ("Created", entry.created)] {
            if let Some(at) = at {
                dates.push(format!("{what} {}", date(at)));
            }
        }
        self.detail.append(&fields_label(&dates.join("\n"), "dim-label"));
    }

    fn heading(self: &Rc<Self>, entry: &EntryDetail) {
        self.detail
            .append(&fields_label(&entry.group_path.join("  /  "), "dim-label"));
        self.detail.append(&fields_label(
            entry
                .title
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Untitled"),
            "title-1",
        ));
        if self.recovery {
            return;
        }
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if entry.in_recycle_bin {
            bar.append(&action_button("Restore to…", "win.move"));
            bar.append(&action_button("Delete for Good…", "win.delete"));
        } else {
            bar.append(&action_button("Edit", "win.edit"));
            let on = fields::is_favorite(&entry.tags);
            let star = gtk::Button::from_icon_name(if on {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            });
            star.set_tooltip_text(Some(if on {
                "Remove from favorites"
            } else {
                "Add to favorites"
            }));
            star.set_action_name(Some("win.favorite"));
            bar.append(&star);
            bar.append(&menu_button(
                "view-more-symbolic",
                "More actions",
                &entry_menu(false, false),
            ));
        }
        self.detail.append(&bar);
    }

    fn field(self: &Rc<Self>, id: &str, f: &kpz_ffi::FieldInfo) {
        let stack = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let name = match f.name.as_str() {
            "UserName" => "Username",
            "URL" => "Website",
            name => name,
        };
        stack.append(&fields_label(name, "dim-label"));
        let secret = f.value.is_none();
        let value = fields_label(f.value.as_deref().unwrap_or(HIDDEN), "body");
        value.set_selectable(!secret);
        // Selectable labels take the focus and would select all their text with it.
        value.set_focusable(false);
        stack.append(&value);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&stack);
        if secret {
            row.append(&self.reveal_button(id, name, &f.name, &value));
        }
        if f.name == "URL" {
            let open = gtk::Button::from_icon_name("send-to-symbolic");
            open.set_valign(gtk::Align::Center);
            open.set_tooltip_text(Some("Open website"));
            open.set_action_name(Some("win.open-url"));
            row.append(&open);
        }
        let field = f.name.clone();
        row.append(&self.copy_button(&f.name, move |lib| lib.copy_field(&field)));
        self.detail.append(&row);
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
                value.add_css_class("monospace");
                lib.revealed.borrow_mut().push((b.downgrade(), Instant::now()));
            } else {
                value.set_text(HIDDEN);
                value.remove_css_class("monospace");
            }
        });
        button
    }

    fn copy_button(self: &Rc<Self>, name: &str, copy: impl Fn(&Self) -> bool + 'static) -> gtk::Button {
        let button = gtk::Button::from_icon_name("edit-copy-symbolic");
        button.set_valign(gtk::Align::Center);
        button.set_tooltip_text(Some(&format!("Copy {name}")));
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

    fn passkey(self: &Rc<Self>, id: &str) {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let stack = gtk::Box::new(gtk::Orientation::Vertical, 4);
        stack.append(&fields_label("Passkey", "dim-label"));
        let entry = self.reader.vault.entry(id.into()).ok();
        let known: Vec<_> = ["KPEX_PASSKEY_RELYING_PARTY", "KPEX_PASSKEY_USERNAME"]
            .iter()
            .filter_map(|name| {
                let field = entry.as_ref()?.fields.iter().find(|f| f.name == *name)?;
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
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.set_valign(gtk::Align::Center);
            remove.set_tooltip_text(Some("Remove passkey"));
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
        self.detail.append(&line);
    }

    fn attachment(self: &Rc<Self>, id: &str, a: &kpz_ffi::AttachmentInfo) {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&gtk::Image::from_icon_name("mail-attachment-symbolic"));
        line.append(&fields_label(&attachments::describe(a), "body"));
        let save = gtk::Button::from_icon_name("document-save-symbolic");
        save.set_valign(gtk::Align::Center);
        save.set_tooltip_text(Some("Save attachment…"));
        save.set_sensitive(!a.damaged);
        let (ui, id, name) = (self.ui.clone(), id.to_owned(), a.name.clone());
        save.connect_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.save_attachment(&id, &name);
            }
        });
        line.append(&save);
        self.detail.append(&line);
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
        text.is_some_and(|text| self.copy(&text))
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
                self.otp.set_text(&code);
                self.remaining
                    .set_text(&format!("Refreshes in {} s", value.remaining));
                return !copy || self.copy(&code);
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
    pub(super) fn copy(&self, text: &str) -> bool {
        let provider = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_value(&text.to_value()),
            gdk::ContentProvider::for_bytes(
                "application/x-kde-passwordManagerHint",
                &glib::Bytes::from_static(b"secret"),
            ),
        ]);
        if self.search.clipboard().set_content(Some(&provider)).is_ok() {
            self.copied.replace(Some((provider.downgrade(), Instant::now())));
            self.status.set_text(&format!(
                "{COPIED} · clears in {} seconds",
                self.clear_after().as_secs()
            ));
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
        if self.status.text().starts_with(COPIED) {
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
        self.link.retire();
        self.expire(true);
        self.otp.set_text("");
        self.revealed.take();
        shell::wipe(self.detail.upcast_ref());
        self.reader.vault.lock();
    }
}

/// Put the keyboard on the selected row once the selection is as it was.
pub(super) fn focus_selected(list: &gtk::Widget) {
    let weak = list.downgrade();
    glib::idle_add_local_once(move || {
        let Some(list) = weak.upgrade() else { return };
        let mut next = list.first_child();
        while let Some(row) = next {
            if row.state_flags().contains(gtk::StateFlags::SELECTED) {
                row.grab_focus();
                return;
            }
            next = row.next_sibling();
        }
        list.grab_focus();
    });
}

fn soon() -> i64 {
    glib::real_time() / 1_000_000 + i64::from(health::SOON_DAYS) * 86400
}

/// Fill the sidebar: the lists, the groups, the tags and the recycle bin.
fn fill(sidebar: &gtk::ListBox, reader: &Reader) -> Vec<Place> {
    let any = |o: SearchOptions| {
        reader
            .vault
            .entries(String::new(), o)
            .is_ok_and(|e| !e.is_empty())
    };
    let mut places = Vec::new();
    let mut titles: Vec<(usize, &str)> = Vec::new();
    let mut add = |place: Place, name: &str, icon: &str, depth: u32| {
        sidebar.append(&place_row(name, icon, depth));
        places.push(place);
        places.len()
    };
    add(Place::All, "All entries", "view-list-symbolic", 0);
    add(Place::Favorites, "Favorites", "starred-symbolic", 0);
    let mut n = add(Place::Codes, "One-time codes", "alarm-symbolic", 0);
    if any(SearchOptions {
        has_passkey: true,
        ..Default::default()
    }) {
        n = add(Place::Passkeys, "Passkeys", "dialog-password-symbolic", 0);
    }
    if any(SearchOptions {
        expires_before_unix: Some(soon()),
        ..Default::default()
    }) {
        n = add(Place::Expiring, "Expiring", "x-office-calendar-symbolic", 0);
    }
    titles.push((n, "GROUPS"));
    for g in &reader.groups {
        n = add(Place::Group(g.id.clone()), &g.name, "folder-symbolic", g.depth);
    }
    let tags: Vec<_> = reader
        .vault
        .tags(false)
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !fields::is_favorite(std::slice::from_ref(&t.name)))
        .collect();
    if !tags.is_empty() {
        titles.push((n, "TAGS"));
    }
    for t in tags {
        n = add(Place::Tag(t.name.clone()), &t.name, "user-bookmarks-symbolic", 0);
    }
    let bin = reader.all.iter().find(|g| g.is_recycle_bin);
    if let Some(bin) = bin {
        titles.push((n, ""));
        add(
            Place::Bin(bin.id.clone()),
            "Recycle Bin",
            "user-trash-symbolic",
            0,
        );
        for g in reader
            .all
            .iter()
            .filter(|g| g.in_recycle_bin && !g.is_recycle_bin)
        {
            let depth = g.depth.saturating_sub(bin.depth);
            add(Place::Bin(g.id.clone()), &g.name, "folder-symbolic", depth);
        }
    }
    sidebar.set_header_func(move |row, _| {
        let title = titles.iter().find(|t| t.0 as i32 == row.index()).map(|t| t.1);
        if let (Some(title), None) = (title, row.header()) {
            let head = label(title, "eyebrow");
            pad(&head, 8);
            head.set_margin_start(14);
            row.set_header(Some(&head));
        }
    });
    sidebar.select_row(sidebar.row_at_index(0).as_ref());
    places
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
        assert!(ui.dialogs.borrow().len() == 1);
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
        exercise_editors(&app)?;
        exercise_actions(&app)?;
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
        assert!(read().is_some_and(|s| s == lib.otp.text()));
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
        key_lib.copy("temporary");
        assert!(cb.is_local());
        win.close();
        assert!(key_lib.reader.vault.is_locked() && cb.content().is_none());
        Ok(())
    }
}
