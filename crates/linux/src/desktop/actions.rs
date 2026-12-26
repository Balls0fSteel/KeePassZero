//! Every command of the window: its name, its shortcut and what it does. Menus, buttons and
//! shortcuts all go through these. `Library::actions` says which can do something now.
use super::*;
use crate::saving::Change;
use kpz_ffi::desktop::{dbsettings, fields, groups};

/// Name, shortcut and the words of the shortcuts window.
const ACTIONS: &[(&str, &str, &str)] = &[
    ("open", "<Control>o", "Open a database"),
    ("new-database", "<Control><Shift>d", "New database"),
    ("new-window", "", ""),
    ("recover", "<Control>r", "Recover a database"),
    ("lock", "<Control>l", "Lock"),
    ("find", "<Control>f", "Search"),
    ("new", "<Control>n", "New entry"),
    ("edit", "<Control>e", "Edit the entry"),
    ("duplicate", "<Control>d", "Duplicate the entry"),
    ("move", "<Control>m", "Move the entry, or restore it"),
    ("delete", "<Control>Delete", "Delete the entry"),
    ("favorite", "<Control><Shift>f", "Favorite on or off"),
    ("copy-user", "<Control>b", "Copy the username"),
    ("copy-password", "<Control><Shift>c", "Copy the password"),
    ("copy-code", "<Control>t", "Copy the one-time code"),
    ("copy-url", "", ""),
    ("open-url", "<Control>u", "Open the website"),
    ("otp", "", ""),
    ("attachments", "", ""),
    ("history", "<Control>h", "History of the entry"),
    ("group", "<Control><Shift>n", "New group"),
    ("rename", "F2", "Rename the group"),
    ("move-group", "", ""),
    ("delete-group", "", ""),
    ("empty-bin", "", ""),
    ("undo", "<Control>z", "Undo the last saved change"),
    ("redo", "<Control><Shift>z", "Redo"),
    ("generator", "<Control>g", "Password generator"),
    ("health", "", ""),
    ("import", "", ""),
    ("export-csv", "", ""),
    ("merge", "", ""),
    ("database", "", ""),
    ("master-key", "", ""),
    (
        "export",
        "<Control><Shift>s",
        "Save a copy of a recovered database",
    ),
    ("browser", "", ""),
    ("preferences", "<Control>comma", "Preferences"),
    ("shortcuts", "<Control>question", "Keyboard shortcuts"),
];
/// The parts of the shortcuts window and the action each begins with.
const PARTS: [(&str, &str); 4] = [
    ("open", "Databases"),
    ("new", "Entries"),
    ("group", "Groups"),
    ("undo", "Changes and tools"),
];
/// Shortcuts that also edit text. In a text field they are for the text.
const TEXT: [&str; 3] = ["delete", "undo", "redo"];
/// What works without an open database.
const ALWAYS: [&str; 9] = [
    "new-window",
    "open",
    "new-database",
    "recover",
    "lock",
    "generator",
    "browser",
    "preferences",
    "shortcuts",
];

pub(super) fn set_enabled(win: &gtk::ApplicationWindow, name: &str, on: bool) {
    if let Some(action) = win.lookup_action(name).and_downcast::<gio::SimpleAction>() {
        action.set_enabled(on);
    }
}

pub(super) fn lock_actions(win: &gtk::ApplicationWindow) {
    for (name, ..) in ACTIONS {
        set_enabled(win, name, ALWAYS.contains(name));
    }
    set_enabled(win, "sort", false);
}

pub(super) fn is_text(widget: &gtk::Widget) -> bool {
    widget.is::<gtk::Editable>() || widget.is::<gtk::TextView>()
}

/// What a `color-scheme` value says: 1 is dark, 2 is light, 0 leaves it open. `Read` wraps it
/// in one variant more than the signal does.
fn prefers_dark(value: &glib::Variant) -> Option<bool> {
    if value.is_type(glib::VariantTy::VARIANT) {
        return prefers_dark(&value.child_value(0));
    }
    match value.get::<u32>()? {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// The `accent-color` of the portal, wrapped like the other value.
fn accent_colour(value: &glib::Variant) -> Option<(f64, f64, f64)> {
    if value.is_type(glib::VariantTy::VARIANT) {
        return accent_colour(&value.child_value(0));
    }
    value.get()
}

impl Desktop {
    pub(super) fn install_actions(self: &Rc<Self>, app: &gtk::Application, win: &gtk::ApplicationWindow) {
        for &(name, shortcut, _) in ACTIONS {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(ui) = weak.upgrade() {
                    ui.act(name);
                }
            });
            win.add_action(&action);
            if !shortcut.is_empty() {
                app.set_accels_for_action(&format!("win.{name}"), &[shortcut]);
            }
        }
        let sort = self.settings.borrow().sort;
        let action =
            gio::SimpleAction::new_stateful("sort", Some(glib::VariantTy::STRING), &sort.to_variant());
        let weak = Rc::downgrade(self);
        action.connect_activate(move |action, value| {
            let (Some(ui), Some(value)) = (weak.upgrade(), value) else {
                return;
            };
            let chosen = value.str().unwrap_or_default();
            let Some((id, _)) = settings::SORTS.iter().find(|s| s.0 == chosen) else {
                return;
            };
            action.set_state(value);
            {
                let mut settings = ui.settings.borrow_mut();
                settings.change(|s| s.sort = id);
            }
            let lib = ui.library.borrow().clone();
            if let Some(lib) = lib {
                let entry = lib.row();
                lib.filter();
                if let Some(entry) = entry {
                    lib.select(&entry.id);
                }
            }
        });
        win.add_action(&action);
        let action = gio::SimpleAction::new("open-recent", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(self);
        action.connect_activate(move |_, path| {
            if let (Some(ui), Some(path)) = (weak.upgrade(), path.and_then(glib::Variant::str)) {
                ui.open(path.into());
            }
        });
        win.add_action(&action);
        self.apply_theme();
        self.follow_system_theme();
    }

    /// GTK runs a shortcut before the focused widget sees the key. So hand the keys that edit
    /// text to a focused text field first, and do not let them reach the database at all.
    pub(super) fn keep_text_keys(win: &gtk::ApplicationWindow) {
        let shortcuts: Vec<_> = ACTIONS
            .iter()
            .filter(|a| TEXT.contains(&a.0))
            .filter_map(|a| gtk::accelerator_parse(a.1))
            .collect();
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = win.downgrade();
        keys.connect_key_pressed(move |keys, _, _, _| {
            let field = weak.upgrade().and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
            let event = keys
                .current_event()
                .and_then(|e| e.downcast::<gdk::KeyEvent>().ok());
            let (Some(field), Some(event)) = (field.filter(is_text), event) else {
                return glib::Propagation::Proceed;
            };
            let ours = |(key, state): &(gdk::Key, gdk::ModifierType)| {
                event.matches(*key, *state) != gdk::KeyMatch::None
            };
            if !shortcuts.iter().any(ours) {
                return glib::Propagation::Proceed;
            }
            keys.forward(&field);
            glib::Propagation::Stop
        });
        win.add_controller(keys);
    }

    pub(super) fn act(self: &Rc<Self>, name: &str) {
        let lib = self.library.borrow().clone();
        let id = lib.as_ref().and_then(|l| l.row()).map(|r| r.id);
        match (name, lib, id) {
            ("lock", ..) => self.lock(),
            ("open", ..) => self.choose(None),
            ("recover", ..) => self.recover(),
            ("new-database", ..) => self.new_database(),
            ("new-window", ..) => {
                if let Some(app) = self.window.upgrade().and_then(|w| w.application()) {
                    Self::launch(&app, None);
                }
            }
            ("preferences", ..) => self.preferences(),
            ("shortcuts", ..) => self.shortcuts(),
            ("browser", ..) => self.browser(),
            ("generator", ..) => self.generator(),
            ("export", ..) => self.export(),
            ("health", Some(_), _) => self.health(),
            ("export-csv", Some(_), _) => self.export_passwords(),
            ("new" | "edit" | "group" | "rename", Some(_), _) => self.edit(name),
            ("find", Some(lib), _) => {
                lib.search.grab_focus();
            }
            ("open-url", Some(lib), Some(_)) => lib.open_url(),
            ("copy-user" | "copy-password" | "copy-code" | "copy-url", Some(lib), Some(_)) => {
                let done = match name {
                    "copy-user" => lib.copy_field("UserName"),
                    "copy-password" => lib.copy_field("Password"),
                    "copy-url" => lib.copy_field("URL"),
                    _ => lib.copy_code(),
                };
                if !done {
                    lib.status.set_text("Could not copy");
                }
            }
            ("history", Some(_), Some(id)) => self.history(&id),
            // The rest changes the database or shows windows that can.
            (_, Some(_), id) => {
                let Some(lib) = self.editable() else { return };
                match (name, id) {
                    ("undo", _) => self.change(Change::Undo),
                    ("redo", _) => self.change(Change::Redo),
                    ("import", _) => self.import(),
                    ("merge", _) => self.merge_file(),
                    ("database", _) => self.database_settings(),
                    ("master-key", _) => self.change_key(),
                    ("move-group", _) => self.move_group(&lib),
                    ("delete-group", _) => self.delete_group(&lib),
                    ("empty-bin", _) => self.empty_bin(&lib),
                    ("duplicate", Some(id)) => self.change(Change::Duplicate(id)),
                    ("favorite", Some(id)) => {
                        let on = !lib.row().is_some_and(|r| fields::is_favorite(&r.tags));
                        self.change(Change::Favorite { id, on });
                    }
                    ("move", Some(id)) => self.move_entry(&lib, id),
                    ("delete", Some(id)) => self.delete_entry(&lib, id),
                    ("otp", Some(id)) => self.one_time_code(&id),
                    ("attachments", Some(id)) => self.attachments(&id),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn delete_entry(self: &Rc<Self>, lib: &Library, id: String) {
        let (Some(row), Ok(info)) = (lib.row(), lib.reader.vault.info()) else {
            return;
        };
        let removal = groups::entry_removal(row.in_recycle_bin, info.recycle_bin_enabled);
        let text = groups::confirm_text("entry", removal);
        self.delete(text, "Delete this entry?", Change::Delete(id));
    }

    /// Into the recycle bin at once (Undo and Restore bring it back), for good after a question.
    fn delete(self: &Rc<Self>, text: Option<String>, question: &str, change: Change) {
        match text {
            None => self.change(change),
            Some(text) => self.ask(question, &text, "Delete", |ui| ui.change(change)),
        }
    }

    fn delete_group(self: &Rc<Self>, lib: &Library) {
        let (Some(group), Ok(info)) = (lib.group(), lib.reader.vault.info()) else {
            return;
        };
        match groups::group_removal(&lib.reader.all, &group.id, info.recycle_bin_enabled) {
            Err(text) => self.say(text),
            Ok(removal) => {
                let what = "group and everything in it";
                let text = groups::confirm_text(what, removal);
                self.delete(text, "Delete this group?", Change::DeleteGroup(group.id.clone()));
            }
        }
    }

    fn empty_bin(self: &Rc<Self>, lib: &Library) {
        let Ok(info) = lib.reader.vault.info() else { return };
        match dbsettings::bin_items(&info, &lib.reader.all) {
            Err(text) => self.say(text),
            Ok(items) => self.ask(
                "Empty the recycle bin?",
                &dbsettings::empty_bin_text(items),
                "Delete",
                |ui| ui.change(Change::EmptyRecycleBin),
            ),
        }
    }

    fn move_entry(self: &Rc<Self>, lib: &Library, id: String) {
        let Some(row) = lib.row() else { return };
        let title = if row.in_recycle_bin {
            "Restore to"
        } else {
            "Move to"
        };
        let targets = groups::move_targets(&lib.reader.all, &row.group_id);
        self.pick_group(title, targets, move |ui, to| {
            ui.change(Change::MoveEntry { id: id.clone(), to });
        });
    }

    fn move_group(self: &Rc<Self>, lib: &Library) {
        match dbsettings::can_move_group(lib.group()) {
            Err(text) => self.say(text),
            Ok(group) => {
                let id = group.id.clone();
                let targets = dbsettings::move_group_targets(&lib.reader.all, &id);
                self.pick_group("Move Group to", targets, move |ui, to| {
                    ui.change(Change::MoveGroup { id: id.clone(), to });
                });
            }
        }
    }

    fn pick_group(
        self: &Rc<Self>,
        title: &str,
        targets: Vec<(String, String)>,
        then: impl Fn(&Rc<Self>, String) + 'static,
    ) {
        if targets.is_empty() {
            self.say("There is no other group.");
            return;
        }
        let list = gtk::ListBox::new();
        list.add_css_class("sidebar");
        for (_, name) in &targets {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.append(&gtk::Image::from_icon_name("folder-symbolic"));
            // The names come indented with spaces, one level each two.
            let text = name.trim_start();
            let depth = (name.len() - text.len()) / 2;
            row.set_margin_start(14 * depth.min(5) as i32);
            let text = label(text, "body");
            text.set_ellipsize(gtk::pango::EllipsizeMode::Start);
            text.set_tooltip_text(Some(name));
            row.append(&text);
            list.append(&row);
        }
        list.select_row(list.row_at_index(0).as_ref());
        let win = self.dialog(title, (400, 460), &scroll(&list));
        let ok = self.decide(
            &win,
            if title.starts_with("Restore") {
                "Restore"
            } else {
                "Move"
            },
        );
        list.grab_focus();
        let button = ok.downgrade();
        list.connect_row_activated(move |_, _| {
            if let Some(b) = button.upgrade() {
                b.emit_clicked();
            }
        });
        let (ui, weak) = (Rc::downgrade(self), win.downgrade());
        ok.connect_clicked(move |_| {
            let (Some(ui), Some(win)) = (ui.upgrade(), weak.upgrade()) else {
                return;
            };
            let target = list
                .selected_row()
                .and_then(|r| targets.get(usize::try_from(r.index()).ok()?));
            if let Some((id, _)) = target {
                ui.close_dialog(&win);
                then(&ui, id.clone());
            }
        });
    }

    pub(super) fn apply_theme(&self) {
        let Some(settings) = gtk::Settings::default() else {
            return;
        };
        match self.settings.borrow().theme {
            "dark" => settings.set_gtk_application_prefer_dark_theme(true),
            "light" => settings.set_gtk_application_prefer_dark_theme(false),
            _ => match self.system_dark.get() {
                Some(dark) => settings.set_gtk_application_prefer_dark_theme(dark),
                None => settings.reset_property("gtk-application-prefer-dark-theme"),
            },
        }
    }

    /// Follow the dark setting of the desktop. GTK alone does not see it; the desktop portal
    /// tells it, now and when it changes. Without a portal the theme stays as GTK has it.
    pub(super) fn follow_system_theme(self: &Rc<Self>) {
        const SPACE: &str = "org.freedesktop.appearance";
        const KEY: &str = "color-scheme";
        const ACCENT: &str = "accent-color";
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let portal = gio::DBusProxy::for_bus_future(
                gio::BusType::Session,
                gio::DBusProxyFlags::DO_NOT_AUTO_START_AT_CONSTRUCTION,
                None,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
            )
            .await;
            let Ok(portal) = portal else { return };
            let read = |key: &str| {
                let what = (SPACE, key).to_variant();
                portal.call_future("Read", Some(&what), gio::DBusCallFlags::NONE, 2_000)
            };
            let (now, accent) = (read(KEY).await, read(ACCENT).await);
            let Some(ui) = weak.upgrade() else { return };
            if let Ok(value) = now {
                ui.system_theme(&value.child_value(0));
            }
            if let Ok(value) = accent {
                look::set_accent(accent_colour(&value.child_value(0)));
            }
            let changed = Rc::downgrade(&ui);
            portal.connect_local("g-signal", false, move |values| {
                let name = values.get(2)?.get::<String>().ok()?;
                let args = values.get(3)?.get::<glib::Variant>().ok()?;
                if name != "SettingChanged"
                    || args.n_children() != 3
                    || args.child_value(0).str() != Some(SPACE)
                {
                    return None;
                }
                match args.child_value(1).str()? {
                    KEY => changed.upgrade()?.system_theme(&args.child_value(2)),
                    ACCENT => look::set_accent(accent_colour(&args.child_value(2))),
                    _ => {}
                }
                None
            });
            ui.portal.replace(Some(portal));
        });
    }

    fn system_theme(&self, value: &glib::Variant) {
        self.system_dark.set(prefers_dark(value));
        self.apply_theme();
    }

    pub(super) fn preferences(self: &Rc<Self>) {
        let form = gtk::Box::new(gtk::Orientation::Vertical, 20);
        pad(&form, 20);
        let saved = label("", "error");
        saved.set_wrap(true);
        saved.set_visible(false);
        let security = look::section(&form, "Security");
        let general = look::section(&form, "General");
        form.append(&saved);
        let drop_down = |card: &gtk::Box, title: &str, detail: &str, names: Vec<String>, at: usize| {
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            let list = gtk::DropDown::from_strings(&names);
            list.set_selected(at as u32);
            look::setting(card, title, detail, Some(list.upcast_ref()));
            list
        };
        let (idle, clip, theme, remember) = {
            let s = self.settings.borrow();
            let idle = s.idle;
            let mut minutes = settings::IDLE.to_vec();
            minutes.extend(idle.filter(|n| !settings::IDLE.contains(n)));
            minutes.sort_unstable();
            let mut seconds = settings::CLIPBOARD.to_vec();
            if !seconds.contains(&s.clipboard) {
                seconds.push(s.clipboard);
                seconds.sort_unstable();
            }
            let mut names: Vec<_> = minutes
                .iter()
                .map(|n| format!("{n} minute{}", if *n == 1 { "" } else { "s" }))
                .collect();
            names.push("Never".into());
            let at = idle.map_or(minutes.len(), |n| {
                minutes.iter().position(|m| *m == n).unwrap_or(0)
            });
            let a = drop_down(
                &security,
                "Lock when not used for",
                "The app also locks with the screen, on sleep and when you switch users.",
                names,
                at,
            );
            let b = drop_down(
                &security,
                "Clear the clipboard after",
                "Only what was copied from here.",
                seconds.iter().map(|n| format!("{n} seconds")).collect(),
                seconds.iter().position(|n| *n == s.clipboard).unwrap_or(0),
            );
            let c = drop_down(
                &general,
                "Appearance",
                "",
                settings::THEMES.iter().map(|t| t.1.to_owned()).collect(),
                settings::THEMES.iter().position(|t| t.0 == s.theme).unwrap_or(0),
            );
            let d = gtk::Switch::builder().active(s.remember).build();
            look::setting(
                &general,
                "Remember recent files",
                "Where they are, never a password or key file.",
                Some(d.upcast_ref()),
            );
            ((a, minutes), (b, seconds), c, d)
        };
        let update = {
            let ui = Rc::downgrade(self);
            let (idle, clip, theme, remember) = (idle.clone(), clip.clone(), theme.clone(), remember.clone());
            Rc::new(move || {
                let Some(ui) = ui.upgrade() else { return };
                let kept = {
                    ui.settings.borrow_mut().change(|s| {
                        s.idle = idle.1.get(idle.0.selected() as usize).copied();
                        if let Some(n) = clip.1.get(clip.0.selected() as usize) {
                            s.clipboard = *n;
                        }
                        if let Some(t) = settings::THEMES.get(theme.selected() as usize) {
                            s.theme = t.0;
                        }
                        s.remember = remember.is_active();
                    })
                };
                for other in browser::windows() {
                    if !Rc::ptr_eq(&other, &ui) {
                        other.settings.borrow_mut().refresh();
                        other.apply_theme();
                    }
                }
                newdb::say(
                    &saved,
                    if kept {
                        ""
                    } else {
                        "Could not save the preferences. They count until you quit."
                    },
                );
                ui.apply_theme();
                if ui.library.borrow().is_none() && ui.pending.borrow().is_none() {
                    ui.show_form("");
                }
            })
        };
        for list in [&idle.0, &clip.0, &theme] {
            let update = update.clone();
            list.connect_selected_notify(move |_| update());
        }
        remember.connect_active_notify(move |_| update());
        self.dialog("Preferences", (520, 440), &scroll(&form));
    }

    fn shortcuts(self: &Rc<Self>) {
        let form = gtk::Box::new(gtk::Orientation::Vertical, 20);
        pad(&form, 20);
        let mut card = None;
        for (name, keys, text) in ACTIONS {
            if let Some((_, title)) = PARTS.iter().find(|p| p.0 == *name) {
                card = Some(look::section(&form, title));
            }
            let keys = (!keys.is_empty())
                .then(|| gtk::accelerator_parse(*keys))
                .flatten();
            let (Some(card), Some((key, mods))) = (&card, keys) else {
                continue;
            };
            let caps = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            for (held, name) in [
                (gdk::ModifierType::CONTROL_MASK, "Ctrl"),
                (gdk::ModifierType::SHIFT_MASK, "Shift"),
            ] {
                if mods.contains(held) {
                    caps.append(&label(name, "keycap"));
                }
            }
            let key = gtk::accelerator_get_label(key, gdk::ModifierType::empty());
            caps.append(&label(&key, "keycap"));
            look::setting(card, text, "", Some(caps.upcast_ref()));
        }
        self.dialog("Keyboard Shortcuts", (520, 620), &scroll(&form));
    }

    /// The databases opened last, without the one that is open or about to be.
    fn recent(&self) -> Vec<PathBuf> {
        let current = self.path.borrow().clone();
        self.settings
            .borrow()
            .recent
            .iter()
            .filter(|p| Some(*p) != current.as_ref())
            .take(5)
            .cloned()
            .collect()
    }

    /// Open, with the files that were open lately.
    pub(super) fn open_menu(&self) -> gtk::MenuButton {
        let menu = gio::Menu::new();
        let files = gio::Menu::new();
        for path in self.recent() {
            // The action takes text. A name that is none stays in the file dialog.
            let Some(full) = path.to_str() else { continue };
            // An underscore would mark the letter after it.
            let name = format!("{} · {}", stem(&path), look::folder(&path)).replace('_', "__");
            let item = gio::MenuItem::new(Some(&name), None);
            item.set_action_and_target_value(Some("win.open-recent"), Some(&full.to_variant()));
            files.append_item(&item);
        }
        if files.n_items() > 0 {
            menu.append_section(Some("Recent"), &files);
        }
        let more = gio::Menu::new();
        more.append(Some("Open File…"), Some("win.open"));
        more.append(Some("New Database…"), Some("win.new-database"));
        menu.append_section(None, &more);
        gtk::MenuButton::builder()
            .label("Open")
            .always_show_arrow(true)
            .menu_model(&menu)
            .valign(gtk::Align::Center)
            .build()
    }

    /// The same files on the start page.
    pub(super) fn recent_files(self: &Rc<Self>, page: &gtk::Box) {
        let recent = self.recent();
        if recent.is_empty() {
            return;
        }
        let card = look::section(page, "Recent");
        for path in recent {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.append(&look::icon(&[
                "channel-secure-symbolic",
                "changes-prevent-symbolic",
            ]));
            let text = gtk::Box::new(gtk::Orientation::Vertical, 1);
            for (line, style) in [(stem(&path), "heading"), (look::folder(&path), "caption")] {
                let line = label(&line, style);
                line.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                line.set_max_width_chars(34);
                text.append(&line);
            }
            row.append(&text);
            let button = gtk::Button::builder().child(&row).build();
            button.add_css_class("row");
            button.set_tooltip_text(path.to_str());
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.open(path.clone());
                }
            });
            card.append(&button);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use passgen::tests::{find, session, until};

    #[test]
    fn the_color_scheme_is_read_through_its_wrappers() {
        for (value, dark) in [(0u32, None), (1, Some(true)), (2, Some(false)), (9, None)] {
            let plain = value.to_variant();
            let once = glib::Variant::from_variant(&plain);
            assert_eq!(prefers_dark(&plain), dark);
            assert_eq!(prefers_dark(&glib::Variant::from_variant(&once)), dark);
        }
        assert_eq!(prefers_dark(&"dark".to_variant()), None);
    }

    /// Press keys on the X server of the test, with python3-xlib. `false` without it.
    fn tap(keys: &str) -> bool {
        const PRESS: &str = "\
import sys
from Xlib import X, XK, display
from Xlib.ext import xtest
d = display.Display()
codes = [d.keysym_to_keycode(XK.string_to_keysym(k)) for k in sys.argv[1].split('+')]
for c in codes: xtest.fake_input(d, X.KeyPress, c)
for c in reversed(codes): xtest.fake_input(d, X.KeyRelease, c)
d.sync()
";
        let done = std::process::Command::new("python3")
            .args(["-c", PRESS, keys])
            .stderr(std::process::Stdio::null())
            .status();
        let start = Instant::now();
        until(|| start.elapsed() > Duration::from_millis(100));
        done.is_ok_and(|s| s.success())
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let (_s, ui) = session(app)?;
        let win = ui.window.upgrade().ok_or("no window")?;
        let lib = || ui.library.borrow().clone().ok_or("no library");
        if !tap("Escape") {
            // No python3-xlib here to press keys with.
            win.close();
            return Ok(());
        }
        until(|| win.is_active());
        // The entries outside the recycle bin, and whether Undo and Redo have something to do.
        let state = || {
            let lib = ui.library.borrow().clone()?;
            let live = lib.reader.entries.iter().filter(|e| !e.in_recycle_bin);
            let steps = lib.reader.vault.undo_state().ok()?;
            Some((live.count(), steps.can_undo, steps.can_redo))
        };
        // In the search field the keys edit the text. The letter after them shows that the
        // window is done with them.
        let typed = |keys: &str, text: &str| -> Result<(), &'static str> {
            let before = state();
            tap(keys);
            tap("q");
            until(|| lib().is_ok_and(|l| l.search.text() == text));
            until(|| !ui.busy.get());
            assert!(before.is_some() && state() == before);
            Ok(())
        };
        lib()?.search.set_text("test entry");
        lib()?.search.set_position(0);
        typed("Control_L+Delete", "q entry")?;
        lib()?.search.set_text("");
        lib()?.filter();
        assert!(lib()?.row().is_some());
        typed("Control_L+Delete", "q")?;
        lib()?.search.set_text("");
        lib()?.filter();

        // In the list they are for the entry, and the keyboard stays there for the next one.
        let focus = || gtk::prelude::GtkWindowExt::focus(&win);
        let ready =
            || !ui.busy.get() && focus().is_some_and(|f| f.ancestor(gtk::ListView::static_type()).is_some());
        let list = || find::<gtk::ListView>(win.upcast_ref(), &|_| true).ok_or("no list");
        let press = |keys: &str, expected: (usize, bool, bool)| {
            until(ready);
            tap(keys);
            until(|| state() == Some(expected));
        };
        library::focus_selected(list()?.upcast_ref());
        press("Control_L+d", (2, true, false));
        until(ready);
        assert!(focus().is_some_and(|f| f.state_flags().contains(gtk::StateFlags::SELECTED)));
        press("Control_L+Delete", (1, true, false));
        press("Control_L+z", (2, true, true));
        // Undo and Redo are for the text, too, even when it has nothing to undo.
        until(ready);
        lib()?.search.grab_focus();
        typed("Control_L+z", "q")?;
        lib()?.search.set_text("");
        typed("Control_L+Shift_L+z", "q")?;
        lib()?.search.set_text("");
        lib()?.filter();
        library::focus_selected(list()?.upcast_ref());
        press("Control_L+Shift_L+z", (1, true, false));
        win.close();
        Ok(())
    }
}
