use super::*;
use crate::saving::{Change, Write};
use kpz_ffi::desktop::{fields, groups, passgen as strength};
use kpz_ffi::{EntryDetail, EntryEdit, FieldInfo, SecretString, Vault};
use passgen::{inner, message, show_button};
use zeroize::{Zeroize, Zeroizing};

/// The fields every entry has, in the order people fill them in.
const ORDER: [&str; 5] = ["Title", "UserName", "Password", "URL", "Notes"];
/// What still fits a single-line box, which cuts longer texts.
const LINE_LIMIT: usize = 60000;

fn needs_lines(text: &str) -> bool {
    text.len() > LINE_LIMIT || text.contains(['\n', '\r'])
}

fn all_text(buffer: &gtk::TextBuffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

/// The last second of a day that no time was given for.
const DAY_END: &str = "23:59";

/// A box for several lines.
fn lines(text: &str) -> (gtk::ScrolledWindow, gtk::TextBuffer) {
    let view = gtk::TextView::new();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_accepts_tab(false);
    view.set_left_margin(8);
    view.set_right_margin(8);
    view.set_top_margin(6);
    let buffer = view.buffer();
    buffer.set_enable_undo(false);
    buffer.set_text(text);
    let pane = scroll(&view);
    pane.set_min_content_height(100);
    pane.add_css_class("field");
    (pane, buffer)
}

enum Input {
    Plain(gtk::Entry),
    Secret(gtk::PasswordEntry, gtk::CheckButton),
    Notes(gtk::TextBuffer),
}

struct Field {
    name: &'static str,
    /// A web address can hold a password.
    original: Zeroizing<String>,
    input: Input,
    generate: Option<gtk::Button>,
}

/// One row of a card in the form.
pub(super) fn form_row(card: &gtk::Box) -> gtk::Box {
    let part = gtk::Box::new(gtk::Orientation::Vertical, 3);
    part.add_css_class("form-row");
    part.set_hexpand(true);
    card.append(&part);
    part
}

impl Field {
    fn new(card: &gtk::Box, name: &'static str, original: String, secret: bool, existing: bool) -> Self {
        let title = match name {
            "UserName" => "Username",
            "URL" => "Website",
            name => name,
        };
        let part = form_row(card);
        let caption = label(title, "field-name");
        part.append(&caption);
        let form = &part;
        let mut generate = None;
        let input = if secret {
            let entry = gtk::PasswordEntry::new();
            if let Some(text) = inner(&entry) {
                look::ltr(&text);
            }
            entry.set_placeholder_text(Some(if existing {
                "Leave blank to keep the password"
            } else {
                ""
            }));
            caption.set_mnemonic_widget(Some(&entry));
            entry.set_hexpand(true);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.append(&entry);
            line.append(&show_button(&entry, "the value"));
            if name == "Password" {
                let button = gtk::Button::with_label("Generate…");
                line.append(&button);
                generate = Some(button);
            }
            form.append(&line);
            let clear = gtk::CheckButton::with_label("Remove the password");
            clear.set_visible(existing);
            let weak = entry.downgrade();
            clear.connect_toggled(move |c| {
                if let Some(e) = weak.upgrade() {
                    e.set_sensitive(!c.is_active());
                }
            });
            if name == "Password" {
                entry.add_css_class("secret");
                form.append(&rate(&entry, &clear, existing));
            }
            form.append(&clear);
            Input::Secret(entry, clear)
        } else if name == "Notes" || needs_lines(&original) {
            let (pane, buffer) = lines(&original);
            caption.set_mnemonic_widget(pane.child().as_ref());
            form.append(&pane);
            Input::Notes(buffer)
        } else {
            let entry = gtk::Entry::new();
            entry.set_enable_undo(false);
            if name == "UserName" || name == "URL" {
                look::ltr(&entry);
            }
            entry.set_text(&original);
            caption.set_mnemonic_widget(Some(&entry));
            form.append(&entry);
            Input::Plain(entry)
        };
        Self {
            name,
            original: Zeroizing::new(original),
            input,
            generate,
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
            Input::Notes(buffer) => all_text(buffer),
        };
        (value != *self.original).then_some(value)
    }

    fn wipe(&self) {
        match &self.input {
            Input::Plain(e) => e.set_text(""),
            Input::Secret(e, _) => e.set_text(""),
            Input::Notes(b) => b.set_text(""),
        }
    }
}

/// The line under the password box: how strong what is typed is.
fn rate(entry: &gtk::PasswordEntry, clear: &gtk::CheckButton, existing: bool) -> gtk::Box {
    let line = look::Strength::new();
    let root = line.root.clone();
    let show = {
        let (entry, clear) = (entry.downgrade(), clear.downgrade());
        move || {
            let (Some(entry), Some(clear)) = (entry.upgrade(), clear.upgrade()) else {
                return;
            };
            let typed = entry.text();
            if let Some(text) = inner(&entry) {
                // Dots have no kinds to colour.
                let shown = text.property::<bool>("visibility");
                let colours = shown.then(|| look::password_attributes(&typed));
                text.set_attributes(colours.as_ref());
            }
            if clear.is_active() {
                line.say("Saving removes the password.");
            } else if typed.is_empty() {
                // The box itself says that a blank one keeps the password.
                line.say(if existing { "" } else { strength::empty_text(false) });
            } else {
                let typed = SecretBytes::new(typed.as_bytes().to_vec());
                line.rate(&kpz_ffi::estimate_strength(typed));
            }
        }
    };
    show();
    let again = show.clone();
    entry.connect_changed(move |_| again());
    if let Some(text) = inner(entry) {
        let again = show.clone();
        text.connect_notify_local(Some("visibility"), move |_, _| again());
    }
    clear.connect_toggled(move |_| show());
    root
}

/// The local calendar day of a time.
fn day(at: &glib::DateTime) -> String {
    format!("{:04}-{:02}-{:02}", at.year(), at.month(), at.day_of_month())
}

/// A typed day at a time, in local time.
fn moment(text: &str, hour: i32, minute: i32, second: f64) -> Option<glib::DateTime> {
    let mut parts = text.trim().split('-').map(number);
    let date = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || date.0 < 1000 {
        return None;
    }
    glib::DateTime::from_local(date.0, date.1, date.2, hour, minute, second).ok()
}

/// Digits only: no sign and no space.
fn number(text: &str) -> Option<i32> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// The last second of a typed day.
fn end_of(text: &str) -> Option<glib::DateTime> {
    moment(text, 23, 59, 59.)
}

/// `H:MM` or `HH:MM`.
fn clock(text: &str) -> Option<(i32, i32)> {
    let (hour, minute) = text.trim().split_once(':')?;
    let fits = (1..=2).contains(&hour.len()) && minute.len() == 2;
    let (hour, minute) = (number(hour)?, number(minute)?);
    (fits && hour < 24 && minute < 60).then_some((hour, minute))
}

/// The typed day and time. The last minute of a day runs to its end.
fn expiry_at(day: &str, time: &str) -> std::result::Result<i64, &'static str> {
    let (hour, minute) = clock(time).ok_or("Enter the expiry time as HH:MM.")?;
    let second = if (hour, minute) == (23, 59) { 59. } else { 0. };
    let at = moment(day, hour, minute, second).ok_or("Enter the expiry date as YYYY-MM-DD.")?;
    Ok(at.to_unix())
}

struct Expiry {
    on: gtk::Switch,
    date: gtk::Entry,
    time: gtk::Entry,
    /// The stored time, and the day and time shown for it. An untouched one keeps the
    /// seconds.
    stored: Option<(i64, String, String)>,
    /// A stored time that no calendar shows stays as it is.
    fixed: bool,
}

impl Expiry {
    fn new(card: &gtk::Box, stored: Option<i64>) -> Self {
        let shown = stored.and_then(|t| {
            let at = glib::DateTime::from_unix_local(t).ok()?;
            let time = format!("{:02}:{:02}", at.hour(), at.minute());
            Some((t, day(&at), time))
        });
        let fixed = stored.is_some() && shown.is_none();
        let on = gtk::Switch::builder().active(stored.is_some()).build();
        let head = look::setting(card, "Expires", "", Some(on.upcast_ref()));
        let part = form_row(card);
        part.append(&label("Date and time", "field-name"));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let date = gtk::Entry::builder()
            .placeholder_text("YYYY-MM-DD")
            .width_chars(11)
            .max_width_chars(11)
            .build();
        date.set_enable_undo(false);
        date.update_property(&[gtk::accessible::Property::Label("Expiry date")]);
        let time = gtk::Entry::builder()
            .placeholder_text("HH:MM")
            .width_chars(6)
            .max_width_chars(6)
            .build();
        time.set_enable_undo(false);
        time.update_property(&[gtk::accessible::Property::Label("Expiry time")]);
        time.set_text(DAY_END);
        if let Some((_, day, at)) = &shown {
            date.set_text(day);
            time.set_text(at);
        }
        line.set_sensitive(on.is_active());
        let (weak, inside) = (date.downgrade(), line.downgrade());
        on.connect_active_notify(move |on| {
            let (Some(date), Some(line)) = (weak.upgrade(), inside.upgrade()) else {
                return;
            };
            line.set_sensitive(on.is_active());
            if on.is_active()
                && date.text().is_empty()
                && let Ok(year) = glib::DateTime::now_local().and_then(|now| now.add_years(1))
            {
                date.set_text(&day(&year));
            }
        });
        let calendar = gtk::Calendar::new();
        let choose = {
            let (on, date) = (on.downgrade(), date.downgrade());
            move |at: &glib::DateTime| {
                if let (Some(on), Some(date)) = (on.upgrade(), date.upgrade()) {
                    date.set_text(&day(at));
                    on.set_active(true);
                }
            }
        };
        let popover = gtk::Popover::builder().child(&calendar).build();
        let (pick, text, shows) = (choose.clone(), date.downgrade(), popover.downgrade());
        calendar.connect_day_selected(move |calendar| {
            // Opening the calendar moves it to the typed day, which is no choice.
            if shows.upgrade().is_some_and(|p| p.is_visible()) {
                pick(&calendar.date());
            }
        });
        let weak = calendar.downgrade();
        let button = gtk::MenuButton::builder().popover(&popover).build();
        button.set_child(Some(&look::icon(&["x-office-calendar-symbolic"])));
        button.add_css_class("image-button");
        button.add_css_class("flat");
        button.set_tooltip_text(Some("Choose a day"));
        button.update_property(&[gtk::accessible::Property::Label("Choose a day")]);
        button.set_create_popup_func(move |_| {
            if let (Some(calendar), Some(date)) = (weak.upgrade(), text.upgrade())
                && let Some(at) = end_of(&date.text())
            {
                calendar.select_day(&at);
            }
        });
        date.set_hexpand(true);
        line.append(&date);
        line.append(&button);
        line.append(&time);
        part.append(&line);
        let quick = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        quick.set_margin_top(6);
        quick.set_homogeneous(true);
        for (title, days) in [("In 30 Days", 30), ("In 90 Days", 90), ("In 1 Year", 0)] {
            let b = gtk::Button::with_label(title);
            let choose = choose.clone();
            b.connect_clicked(move |_| {
                let at = glib::DateTime::now_local().and_then(|now| {
                    if days == 0 {
                        now.add_years(1)
                    } else {
                        now.add_days(days)
                    }
                });
                if let Ok(at) = at {
                    choose(&at);
                }
            });
            quick.append(&b);
        }
        part.append(&quick);
        if fixed {
            head.set_sensitive(false);
            part.set_sensitive(false);
            let note = message("dim-label");
            note.add_css_class("form-row");
            note.set_text("The stored date cannot be shown here. It stays as it is.");
            card.append(&note);
        }
        Self {
            on,
            date,
            time,
            stored: shown,
            fixed,
        }
    }

    fn edit(&self) -> std::result::Result<Option<EntryEdit>, &'static str> {
        let (date, time) = (self.date.text(), self.time.text());
        let expires_at = match (&self.stored, self.on.is_active()) {
            _ if self.fixed => return Ok(None),
            (None, false) => return Ok(None),
            (Some((_, day, at)), true) if day == date.trim() && at == time.trim() => return Ok(None),
            (_, false) => None,
            (_, true) => Some(expiry_at(&date, &time)?),
        };
        Ok(Some(EntryEdit::SetExpiry { expires_at }))
    }
}

/// One custom field in the form.
struct Row {
    /// The stored field this row started as.
    from: Option<String>,
    /// The stored value is a secret and shows only on request.
    hidden: bool,
    frame: gtk::Box,
    name: gtk::Entry,
    protect: gtk::CheckButton,
    remove: gtk::Button,
    line: gtk::PasswordEntry,
    show: gtk::ToggleButton,
    /// Instead of `line` for a value of several lines.
    pane: gtk::ScrolledWindow,
    buffer: gtk::TextBuffer,
    /// The secret value once it was shown.
    loaded: RefCell<Option<Zeroizing<String>>>,
}

impl Row {
    fn new(field: Option<fields::Custom>) -> Rc<Self> {
        let hidden = field.as_ref().is_some_and(|f| f.value.is_none());
        let protected = field.as_ref().is_some_and(|f| f.protected);
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 6);
        frame.add_css_class("form-row");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = gtk::Entry::builder()
            .placeholder_text("Field name")
            .hexpand(true)
            .build();
        name.set_enable_undo(false);
        let protect = gtk::CheckButton::with_label("Protected");
        protect.set_active(protected);
        protect.set_tooltip_text(Some("Hide the value like a password"));
        let remove = look::icon_button("user-trash-symbolic", "Remove field");
        top.append(&name);
        top.append(&protect);
        top.append(&remove);
        frame.append(&top);
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let line = gtk::PasswordEntry::new();
        line.set_hexpand(true);
        line.set_placeholder_text(Some(if hidden {
            "Leave blank to keep the value"
        } else {
            "Value"
        }));
        let show = show_button(&line, "the field");
        let (pane, buffer) = lines("");
        pane.set_visible(false);
        pane.set_hexpand(true);
        bottom.append(&line);
        bottom.append(&pane);
        bottom.append(&show);
        frame.append(&bottom);
        let row = Rc::new(Self {
            from: field.as_ref().and_then(|f| f.from.clone()),
            hidden,
            frame,
            name,
            protect,
            remove,
            line,
            show,
            pane,
            buffer,
            loaded: RefCell::default(),
        });
        row.set_visible_text(!hidden && !protected);
        if let Some(field) = &field {
            row.name.set_text(&field.name);
            if let Some(value) = &field.value {
                row.set(value);
            }
        }
        row
    }

    fn set_visible_text(&self, on: bool) {
        if let Some(text) = inner(&self.line) {
            text.set_visibility(on);
        }
    }

    fn set(&self, value: &str) {
        let several = needs_lines(value);
        if several {
            self.buffer.set_text(value);
            self.line.set_text("");
        } else {
            self.line.set_text(value);
        }
        self.pane.set_visible(several);
        self.line.set_visible(!several);
        self.show.set_visible(!several);
    }

    fn typed(&self) -> Zeroizing<String> {
        Zeroizing::new(if self.pane.get_visible() {
            all_text(&self.buffer)
        } else {
            self.line.text().to_string()
        })
    }

    /// `true` while the stored secret was neither shown nor replaced.
    fn kept(&self) -> bool {
        self.hidden && self.loaded.borrow().is_none() && self.typed().is_empty()
    }

    /// `None`: the stored secret stays as it is.
    fn value(&self) -> Option<Zeroizing<String>> {
        let typed = self.typed();
        let same = self.loaded.borrow().as_ref() == Some(&typed);
        (!self.kept() && !same).then_some(typed)
    }

    /// Put the stored secret in the box, to look at it or change it.
    fn load(&self, vault: &Vault, id: &str) -> bool {
        if !self.kept() {
            return true;
        }
        let Some(value) = self.from.as_ref().and_then(|name| reveal(vault, id, name)) else {
            return false;
        };
        self.set(&value);
        self.loaded.replace(Some(value));
        true
    }

    fn wipe(&self) {
        shell::wipe(self.frame.upcast_ref());
        self.loaded.take();
    }
}

fn reveal(vault: &Vault, id: &str, name: &str) -> Option<Zeroizing<String>> {
    let bytes = Zeroizing::new(vault.reveal(id.into(), name.into()).ok()?);
    std::str::from_utf8(&bytes)
        .ok()
        .map(|s| Zeroizing::new(s.to_owned()))
}

/// Snapshots leave out a password written inside a web address. The form edits the address as
/// it is stored, so that saving a change to it keeps that password.
fn in_full(vault: &Vault, mut entry: EntryDetail) -> EntryDetail {
    for field in &mut entry.fields {
        let url = field.name == "URL" || field.name.starts_with("KP2A_URL");
        if url
            && field.value.is_some()
            && let Some(value) = reveal(vault, &entry.id, &field.name)
        {
            field.value = Some(value.to_string());
        }
    }
    entry
}

/// The parts of the form that only entries have.
struct Extra {
    tags: gtk::Entry,
    stored_tags: Vec<String>,
    /// The tags as the box showed them at first.
    shown_tags: String,
    /// Everything but the tags box itself, for the wipe at the end.
    more: gtk::Box,
    expiry: Expiry,
    list: gtk::Box,
    add: gtk::Button,
    rows: RefCell<Vec<Rc<Row>>>,
    stored: Vec<FieldInfo>,
}

/// The web addresses in `stored` can hold a password.
impl Drop for Extra {
    fn drop(&mut self) {
        for field in &mut self.stored {
            field.value.zeroize();
        }
    }
}

impl Extra {
    fn new(form: &gtk::Box, entry: Option<&EntryDetail>) -> Self {
        let more = gtk::Box::new(gtk::Orientation::Vertical, 18);
        form.append(&more);
        let card = look::section(&more, "Tags and expiry");
        let part = form_row(&card);
        let caption = label("Tags", "field-name");
        part.append(&caption);
        let stored_tags = entry.map(|e| e.tags.clone()).unwrap_or_default();
        // The star is a tag in the file. Here it has its own button and is no text to edit.
        let shown = fields::shown_tags(&stored_tags);
        let tags = gtk::Entry::builder().placeholder_text("work, travel").build();
        tags.set_enable_undo(false);
        tags.set_text(&fields::tags_text(&shown));
        caption.set_mnemonic_widget(Some(&tags));
        part.append(&tags);
        part.append(&label("Separate tags with commas or semicolons.", "caption"));
        let expiry = Expiry::new(&card, entry.and_then(|e| e.expires_at));
        let card = look::section(&more, "Custom fields");
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inside.append(&gtk::Image::from_icon_name("list-add-symbolic"));
        inside.append(&gtk::Label::new(Some("Add Field")));
        let add = gtk::Button::builder().child(&inside).build();
        add.add_css_class("row");
        card.append(&add);
        let stored = entry.map(|e| e.fields.clone()).unwrap_or_default();
        let rows: Vec<_> = fields::Custom::list(&stored)
            .into_iter()
            .map(|f| Row::new(Some(f)))
            .collect();
        for row in &rows {
            row.frame.insert_before(&card, Some(&add));
        }
        Self {
            shown_tags: tags.text().to_string(),
            tags,
            stored_tags,
            more,
            expiry,
            list: card,
            add,
            rows: RefCell::new(rows),
            stored,
        }
    }

    /// The edits, and the first thing that is wrong. What is wrong is left out, but a custom
    /// field keeps its value under another name, so that a draft has everything typed.
    fn edits(&self, vault: &Vault, id: Option<&str>) -> (Vec<EntryEdit>, Option<&'static str>) {
        let mut problem = None;
        let mut edits = Vec::new();
        match self.custom(vault, id, &mut problem) {
            Ok(list) => edits.extend(list),
            Err(text) => problem = problem.or(Some(text)),
        }
        let tags = self.tags.text();
        let tags = if tags == self.shown_tags {
            Ok(None)
        } else {
            fields::tag_edit(&self.stored_tags, &tags)
        };
        for edit in [tags, self.expiry.edit()] {
            match edit {
                Ok(edit) => edits.extend(edit),
                Err(text) => problem = problem.or(Some(text)),
            }
        }
        (edits, problem)
    }

    fn custom(
        &self,
        vault: &Vault,
        id: Option<&str>,
        problem: &mut Option<&'static str>,
    ) -> std::result::Result<Vec<EntryEdit>, &'static str> {
        let rows = self.rows.borrow();
        let typed: Vec<_> = rows.iter().map(|r| r.name.text().to_string()).collect();
        let mut current: Vec<fields::Custom> = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let Some(raw) = typed.get(i) else { continue };
            let mut value = row.value();
            let empty = value.as_ref().is_some_and(|v| v.is_empty());
            if row.from.is_none() && empty && raw.trim().is_empty() {
                continue;
            }
            let others: Vec<_> = (typed.iter().enumerate())
                .filter(|(n, _)| *n != i)
                .map(|(_, name)| name.trim())
                .collect();
            let mut protected = row.protect.is_active();
            // A name from another app stays, whatever we would say about it.
            let name = if row.from.as_ref() == Some(raw) {
                Ok(raw.clone())
            } else {
                fields::clean_name(raw, &others)
            };
            let mut name = name.unwrap_or_else(|text| {
                problem.get_or_insert(text);
                let base = row.from.clone().unwrap_or_else(|| "Unnamed field".into());
                let taken = |n: &String| typed.contains(n) || current.iter().any(|c| &c.name == n);
                (1..)
                    .map(|n| {
                        if n == 1 {
                            base.clone()
                        } else {
                            format!("{base} {n}")
                        }
                    })
                    .find(|n| !taken(n))
                    .unwrap_or_default()
            });
            let stored = self.stored.iter().find(|f| Some(&f.name) == row.from.as_ref());
            if let Some(stored) = stored
                && value.is_none()
                && (name != stored.name || protected != stored.protected)
            {
                // The value moves with the new name or protection.
                value = id.and_then(|id| reveal(vault, id, &stored.name));
                if value.is_none() {
                    problem.get_or_insert("Cannot read a protected field to change it.");
                    (name, protected) = (stored.name.clone(), stored.protected);
                }
            }
            current.push(fields::Custom {
                name,
                value,
                protected,
                from: row.from.clone(),
            });
        }
        fields::custom_edits(&self.stored, &current)
    }
}

pub(super) struct Editor {
    pub(super) win: gtk::Window,
    pub(super) target: Target,
    fields: Vec<Field>,
    extra: Option<Extra>,
    icon: Option<Rc<icons::IconButton>>,
    upgrade: Option<gtk::CheckButton>,
    pub(super) status: gtk::Label,
    pub(super) saving: Cell<bool>,
    pub(super) stale: Cell<bool>,
    pub(super) prior: RefCell<Option<Arc<kpz_ffi::Vault>>>,
}

impl Editor {
    /// What to save, and what is wrong with the rest. `lib` is the open database.
    fn change(&self, lib: &Library) -> (Option<Change>, Option<&'static str>) {
        if matches!(self.target, Target::Group(_) | Target::NewGroup(_)) {
            let name = self.fields.first().and_then(Field::change);
            return (name.map(|s| Change::Group(self.target.clone(), s)), None);
        }
        let mut changes: Vec<_> = self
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
        changes.extend(self.icon.as_ref().and_then(|icon| icon.edit()));
        let mut problem = None;
        if let Some(extra) = &self.extra {
            // An entry that changed elsewhere has its draft based on the earlier state.
            let prior = self.prior.borrow();
            let vault = prior.as_ref().unwrap_or(&lib.reader.vault);
            let (edits, text) = extra.edits(vault, self.entry_id());
            changes.extend(edits);
            problem = text;
        }
        let change = (!changes.is_empty()).then(|| Change::Fields(self.target.clone(), changes));
        (change, problem)
    }

    fn entry_id(&self) -> Option<&str> {
        match &self.target {
            Target::Entry(id) => Some(id),
            _ => None,
        }
    }

    /// Show the stored secret of a custom field.
    fn load(&self, ui: &Desktop, row: &Row) {
        let lib = ui.library.borrow().clone();
        let prior = self.prior.borrow();
        let vault = prior.as_ref().or(lib.as_ref().map(|l| &l.reader.vault));
        if let (Some(vault), Some(id)) = (vault, self.entry_id())
            && !row.load(vault, id)
        {
            self.status.set_text("Cannot read this field.");
        }
    }

    /// Put a generated password in the password box.
    fn take_password(&self, password: &str) {
        let field = self.fields.iter().find(|f| f.generate.is_some());
        if let Some(Input::Secret(entry, clear)) = field.map(|f| &f.input) {
            clear.set_active(false);
            entry.set_text(password);
            entry.grab_focus();
            self.status.set_text("Password generated. Save to keep it.");
        }
    }

    /// Make the controls of a custom field work.
    fn connect_row(self: &Rc<Self>, ui: &Rc<Desktop>, row: &Rc<Row>) {
        let weak = (Rc::downgrade(ui), Rc::downgrade(self), Rc::downgrade(row));
        let get = move || Some((weak.0.upgrade()?, weak.1.upgrade()?, weak.2.upgrade()?));
        let parts = get.clone();
        row.show.connect_active_notify(move |show| {
            if show.is_active()
                && let Some((ui, editor, row)) = parts()
            {
                editor.load(&ui, &row);
            }
        });
        let parts = get.clone();
        row.protect.connect_toggled(move |protect| {
            if let Some((ui, editor, row)) = parts() {
                if !protect.is_active() {
                    editor.load(&ui, &row);
                }
                row.set_visible_text(!protect.is_active());
            }
        });
        row.remove.connect_clicked(move |_| {
            if let Some((_, editor, row)) = get()
                && let Some(extra) = &editor.extra
            {
                extra.rows.borrow_mut().retain(|r| !Rc::ptr_eq(r, &row));
                extra.add.grab_focus();
                extra.list.remove(&row.frame);
                row.wipe();
            }
        });
    }

    fn close(&self) {
        gtk::prelude::GtkWindowExt::set_focus(&self.win, None::<&gtk::Widget>);
        for f in &self.fields {
            f.wipe();
        }
        if let Some(extra) = &self.extra {
            extra.tags.set_text("");
            shell::wipe(extra.more.upcast_ref());
            for row in extra.rows.take() {
                row.wipe();
            }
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

    /// What the question before a deletion says about where the entry goes.
    fn delete_text(&self, ui: &Desktop) -> String {
        const LOSE: &str = "Unsaved field changes will be discarded.";
        let fate = ui.library.borrow().as_ref().and_then(|lib| {
            let Target::Entry(id) = &self.target else {
                return None;
            };
            let entry = lib.reader.vault.entry(id.clone()).ok()?;
            let bin = lib.reader.vault.info().ok()?.recycle_bin_enabled;
            groups::confirm_text("entry", groups::entry_removal(entry.in_recycle_bin, bin))
        });
        let fate = fate.unwrap_or_else(|| "The entry goes to the recycle bin.".into());
        format!("{LOSE} {fate}")
    }

    fn submit(self: &Rc<Self>, ui: &Rc<Desktop>, delete: bool) {
        if self.stale.get() {
            self.status
                .set_text("This entry changed elsewhere. Cancel, keep a draft, then open it again.");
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
        let Some(lib) = ui.library.borrow().clone() else {
            return;
        };
        let change = if delete {
            let Target::Entry(id) = &self.target else { return };
            Change::Delete(id.clone())
        } else {
            let (change, problem) = self.change(&lib);
            if let Some(text) = problem {
                self.status.set_text(text);
                return;
            }
            let Some(change) = change else {
                self.status.set_text("Nothing changed.");
                return;
            };
            change
        };
        if !lib.link.hold(&lib.reader.vault) {
            self.status.set_text("Wait for the browser request to finish.");
            return;
        }
        let Ok(write) = self.request(&lib, ui.root.clone(), change) else {
            ui.lock();
            ui.show_form(saving::ENCRYPT);
            return;
        };
        self.saving.set(true);
        self.status.set_text(shell::saving_text(&lib.reader.vault, None));
        gtk::prelude::GtkWindowExt::set_focus(&self.win, None::<&gtk::Widget>);
        self.win.set_sensitive(false);
        let editor = Rc::downgrade(self);
        ui.run_write(&lib, write, move |ui, outcome| {
            let Some(editor) = editor.upgrade() else { return };
            match outcome {
                Ok(()) => ui.dismiss(&editor, false),
                Err(message) => {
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
        // The new group shows once it is saved.
        if let Target::NewGroup(parent) = &target {
            lib.fold(parent, false);
        }
        let (title, group) = match &target {
            Target::Entry(_) => ("Edit Entry", false),
            Target::New(_) => ("New Entry", false),
            Target::Group(_) => ("Rename Group", true),
            Target::NewGroup(_) => ("New Group", true),
        };
        let height = look::fit(Some(&parent), if group { 200 } else { 700 });
        let win = gtk::Window::builder()
            .title(title)
            .transient_for(&parent)
            .default_width(500)
            .default_height(height)
            .build();
        win.add_css_class("kpz");
        win.set_application(parent.application().as_ref());
        self.track_activity(&win);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let form = gtk::Box::new(gtk::Orientation::Vertical, 18);
        pad(&form, 20);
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
        let mut fields = Vec::new();
        let mut extra = None;
        let mut icon = None;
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
            fields.push(Field::new(&look::section(&form, ""), "Name", name, false, false));
        } else {
            let mut entry = if let Target::Entry(id) = &target {
                let Ok(e) = lib.reader.vault.entry(id.clone()) else {
                    return;
                };
                Some(in_full(&lib.reader.vault, e))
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
            let mut card = look::section(&form, "");
            let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            head.add_css_class("form-head");
            card.append(&head);
            for name in ORDER {
                let field = entry
                    .as_ref()
                    .and_then(|e| e.fields.iter().find(|f| f.name == name));
                let secret = name == "Password" || field.is_some_and(|f| f.sensitive);
                // A new entry starts with the username of the database.
                let text = if name == "UserName" && entry.is_none() {
                    let settings = lib.reader.vault.database_settings();
                    settings.map(|s| s.default_user_name).unwrap_or_default()
                } else {
                    field.and_then(|f| f.value.clone()).unwrap_or_default()
                };
                if name == "Notes" {
                    card = look::section(&form, "");
                }
                let place = if name == "Title" { &head } else { &card };
                fields.push(Field::new(
                    place,
                    name,
                    text,
                    secret,
                    field.is_some_and(|f| f.has_value),
                ));
                if name == "Title"
                    && let Some(Input::Plain(title)) = fields.last().map(|f| &f.input)
                {
                    let stored = entry.as_ref().map(|e| icons::Choice {
                        id: e.icon_id.unwrap_or(0),
                        custom: e.custom_icon_id.clone(),
                    });
                    let button = icons::IconButton::new(&lib, stored.unwrap_or_default(), title);
                    head.prepend(&button.button);
                    icon = Some(button);
                }
            }
            extra = Some(Extra::new(&form, entry.as_ref()));
            for field in entry.iter_mut().flat_map(|e| &mut e.fields) {
                field.value.zeroize();
            }
        }
        page.append(&scroll(&form));
        let remove = matches!(target, Target::Entry(_)).then(|| {
            let button = gtk::Button::with_label("Delete Entry…");
            button.add_css_class("row");
            button.add_css_class("danger");
            look::section(&form, "").append(&button);
            button
        });
        // Shown only when there is something to say, and always in sight then.
        let status = message("body");
        status.add_css_class("foot");
        status.set_visible(false);
        status.connect_label_notify(|l| l.set_visible(!l.text().is_empty()));
        page.append(&status);
        let bar = gtk::HeaderBar::builder().show_title_buttons(false).build();
        let cancel = gtk::Button::with_label("Cancel");
        let save = gtk::Button::with_label("Save");
        save.add_css_class("suggested-action");
        bar.pack_start(&cancel);
        bar.pack_end(&save);
        win.set_titlebar(Some(&bar));
        win.set_child(Some(&page));
        let editor = Rc::new(Editor {
            win,
            target,
            fields,
            extra,
            icon,
            status,
            upgrade,
            saving: Cell::default(),
            stale: Cell::default(),
            prior: RefCell::default(),
        });
        if let Some(extra) = &editor.extra {
            for row in extra.rows.borrow().iter() {
                editor.connect_row(self, row);
            }
            let (ui, weak) = (Rc::downgrade(self), Rc::downgrade(&editor));
            extra.add.connect_clicked(move |_| {
                if let (Some(ui), Some(editor)) = (ui.upgrade(), weak.upgrade())
                    && let Some(extra) = &editor.extra
                {
                    let row = Row::new(None);
                    editor.connect_row(&ui, &row);
                    row.frame.insert_before(&extra.list, Some(&extra.add));
                    row.name.grab_focus();
                    extra.rows.borrow_mut().push(row);
                }
            });
        }
        if let Some(generate) = editor.fields.iter().find_map(|f| f.generate.as_ref()) {
            let (ui, weak) = (Rc::downgrade(self), Rc::downgrade(&editor));
            generate.connect_clicked(move |_| {
                let (Some(ui), Some(editor)) = (ui.upgrade(), weak.upgrade()) else {
                    return;
                };
                let weak = Rc::downgrade(&editor);
                ui.generate_for(&editor.win, move |password| {
                    if let Some(editor) = weak.upgrade() {
                        editor.take_password(password);
                    }
                });
            });
        }
        let pair = (Rc::downgrade(self), Rc::downgrade(&editor));
        let resolve = move || Some((pair.0.upgrade()?, pair.1.upgrade()?));
        let get = resolve.clone();
        save.connect_clicked(move |_| {
            if let Some((ui, e)) = get() {
                e.submit(&ui, false);
            }
        });
        let get = resolve.clone();
        cancel.connect_clicked(move |_| {
            if let Some((ui, e)) = get() {
                ui.discard(&e);
            }
        });
        // Last, so that Escape first closes an open list or calendar.
        let escape = gtk::EventControllerKey::new();
        let get = resolve.clone();
        escape.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape
                && let Some((ui, e)) = get()
            {
                ui.discard(&e);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        editor.win.add_controller(escape);
        let get = resolve.clone();
        if let Some(remove) = remove {
            remove.connect_clicked(move |_| {
                let Some((ui, e)) = get() else { return };
                let detail = e.delete_text(&ui);
                let get = get.clone();
                let over = Some(&e.win);
                ui.put_question(
                    over,
                    "Delete this entry?",
                    &detail,
                    &["Cancel", "Delete"],
                    move |_, _| {
                        if let Some((ui, e)) = get() {
                            e.submit(&ui, true);
                        }
                    },
                );
            });
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let get = resolve.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            if let Some((ui, e)) = get() {
                if ui.lock_or_quit(key, state) {
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::s && state.contains(gdk::ModifierType::CONTROL_MASK) {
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

    /// Close a form without saving. What was typed is lost, so that is asked first.
    fn discard(self: &Rc<Self>, editor: &Rc<Editor>) {
        if editor.saving.get() {
            return;
        }
        let lib = self.library.borrow().clone();
        let touched = lib.is_some_and(|lib| {
            let (change, problem) = editor.change(&lib);
            change.is_some() || problem.is_some()
        });
        if !touched {
            self.dismiss(editor, false);
            return;
        }
        let weak = Rc::downgrade(editor);
        self.put_question(
            Some(&editor.win),
            "Discard the changes?",
            "What you typed is not saved. A draft goes to Recover, encrypted.",
            &["Keep Editing", "Keep a Draft", "Discard"],
            move |ui, choice| {
                if let Some(editor) = weak.upgrade()
                    && !editor.saving.get()
                {
                    ui.dismiss(&editor, choice == 1);
                }
            },
        );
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
                && let Some(change) = e.change(lib).0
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
                } else {
                    ui.report(message);
                }
            }
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::saving::tests::read;
    use passgen::tests::{find, press, session, top, unlock, until};

    fn save(ui: &Rc<Desktop>, editor: &Rc<Editor>) -> std::result::Result<(), &'static str> {
        press(&editor.win, "Save")?;
        assert!(ui.busy.get());
        until(|| !ui.busy.get());
        assert!(ui.editors.borrow().is_empty());
        Ok(())
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> std::result::Result<(), &'static str> {
        let (s, ui) = session(app)?;
        let open = |action: &str| {
            ui.edit(action);
            ui.editors.borrow().last().cloned().ok_or("no editor")
        };
        let stored = |id: &str| -> std::result::Result<_, &'static str> {
            read(&s.db)?.vault.entry(id.into()).map_err(|_| "no entry")
        };
        let secret = |id: &str, name: &str| -> std::result::Result<_, &'static str> {
            reveal(&read(&s.db)?.vault, id, name).ok_or("no value")
        };
        let row = |e: &Editor, at: usize| {
            e.extra
                .as_ref()
                .and_then(|x| x.rows.borrow().get(at).cloned())
                .ok_or("no row")
        };
        let password =
            |e: &Editor| find::<gtk::PasswordEntry>(e.win.upcast_ref(), &|_| true).ok_or("no password");

        // The password: shown on request, rated, generated.
        let e = open("edit")?;
        let id = e.entry_id().ok_or("no id")?.to_owned();
        let extra = e.extra.as_ref().ok_or("no extra")?;
        let entry = password(&e)?;
        let hint =
            |text: &str| find::<gtk::Label>(e.win.upcast_ref(), &|l| l.text().contains(text)).is_some();
        assert!(
            entry
                .placeholder_text()
                .is_some_and(|t| t.contains("keep the password"))
        );
        entry.set_text("abc");
        assert!(hint("Strength: very weak"));
        let show = find::<gtk::ToggleButton>(e.win.upcast_ref(), &|b| {
            b.tooltip_text().as_deref() == Some("Show or hide the value")
        })
        .ok_or("no Show")?;
        show.set_active(true);
        assert!(inner(&entry).is_some_and(|t| t.is_visible() && t.property::<bool>("visibility")));
        press(&e.win, "Generate…")?;
        press(&top(&ui)?, "Use Password")?;
        assert!(entry.text().chars().count() == 20 && hint("Strength: very strong"));

        // Cancel asks before it drops what was typed.
        press(&e.win, "Cancel")?;
        assert!(ui.editors.borrow().len() == 1);
        passgen::tests::answer(&e.win, "Keep Editing")?;

        // Tags, custom fields and expiry.
        extra.tags.set_text("work; New, work");
        for (at, name, value, protect) in [(0, "Pin", "1234", false), (1, "Token", "made up", true)] {
            extra.add.emit_clicked();
            let row = row(&e, at)?;
            row.name.set_text(name);
            row.line.set_text(value);
            row.protect.set_active(protect);
        }
        row(&e, 1)?.name.set_text("pin ");
        row(&e, 0)?.name.set_text("pin");
        press(&e.win, "Save")?;
        assert!(!ui.busy.get() && e.status.text().contains("already has a field"));
        row(&e, 0)?.name.set_text("Pin");
        row(&e, 1)?.name.set_text("Token");
        extra.expiry.on.set_active(true);
        extra.expiry.date.set_text("2031-02-30");
        press(&e.win, "Save")?;
        assert!(!ui.busy.get() && e.status.text().contains("YYYY-MM-DD"));
        extra.expiry.date.set_text("2031-02-28");
        save(&ui, &e)?;
        drop(e);
        let entry = stored(&id)?;
        assert!(entry.tags == ["work", "New"]);
        let end = end_of("2031-02-28").ok_or("no date")?.to_unix();
        assert!(entry.expires_at == Some(end));
        let field = |e: &EntryDetail, name: &str| e.fields.iter().find(|f| f.name == name).cloned();
        assert!(field(&entry, "Pin").is_some_and(|f| !f.protected && f.value.as_deref() == Some("1234")));
        assert!(field(&entry, "Token").is_some_and(|f| f.protected));
        assert!(secret(&id, "Token")?.as_str() == "made up");

        // A hidden value stays hidden and unchanged, moves with a rename, and can be replaced.
        let e = open("edit")?;
        assert!(
            e.change(ui.library.borrow().as_ref().ok_or("locked")?)
                .0
                .is_none()
        );
        let token = row(&e, 1)?;
        assert!(token.hidden && token.line.text().is_empty());
        token.show.set_active(true);
        assert!(token.line.text() == "made up" && token.value().is_none());
        token.show.set_active(false);
        press(&e.win, "Save")?;
        assert!(e.status.text() == "Nothing changed.");
        token.name.set_text("Key code");
        let pin = row(&e, 0)?;
        pin.remove.emit_clicked();
        assert!(pin.line.text().is_empty());
        save(&ui, &e)?;
        drop(e);
        let entry = stored(&id)?;
        assert!(field(&entry, "Pin").is_none() && field(&entry, "Token").is_none());
        assert!(entry.expires_at == Some(end));
        assert!(secret(&id, "Key code")?.as_str() == "made up");
        let e = open("edit")?;
        row(&e, 0)?.protect.set_active(false);
        assert!(row(&e, 0)?.line.text() == "made up");
        e.extra.as_ref().ok_or("no extra")?.expiry.on.set_active(false);
        save(&ui, &e)?;
        drop(e);
        let entry = stored(&id)?;
        assert!(entry.expires_at.is_none());
        assert!(field(&entry, "Key code").is_some_and(|f| !f.protected && f.value.is_some()));

        // Locking keeps everything typed in a draft, also under a name that cannot be saved.
        let e = open("edit")?;
        let extra = e.extra.as_ref().ok_or("no extra")?;
        extra.tags.set_text("draft tag");
        extra.expiry.on.set_active(true);
        extra.expiry.date.set_text("2032-01-01");
        extra.add.emit_clicked();
        row(&e, 1)?.name.set_text("Title");
        row(&e, 1)?.line.set_text("kept value");
        let (typed, tags) = (row(&e, 1)?, extra.tags.clone());
        let before = read(&s.db)?;
        ui.lock();
        assert!(typed.line.text().is_empty() && tags.text().is_empty() && !e.win.is_visible());
        until(|| ui.notice.upgrade().is_some_and(|n| n.text() == saving::DRAFT));
        assert!(read(&s.db)?.source.identity == before.source.identity);
        let copy = saving::copies(&s.root)?
            .into_iter()
            .find(|c| c.pending)
            .ok_or("no draft")?;
        let draft = read(&copy.path)?;
        let entry = draft.vault.entry(id.clone()).map_err(|_| "no entry")?;
        assert!(entry.tags == ["draft tag"] && entry.expires_at.is_some());
        assert!(field(&entry, "Unnamed field").is_some_and(|f| f.value.as_deref() == Some("kept value")));

        // The rare parts are there for a new entry, too.
        unlock(&ui)?;
        // Cancel can keep a draft, too, and can drop everything.
        for (answer, more) in [("Keep a Draft", 1), ("Discard", 0)] {
            let drafts = || saving::copies(&s.root).map_or(0, |c| c.iter().filter(|c| c.pending).count());
            let (count, before) = (drafts(), read(&s.db)?);
            let e = open("new")?;
            find::<gtk::Entry>(e.win.upcast_ref(), &|_| true)
                .ok_or("no title")?
                .set_text("made up");
            press(&e.win, "Cancel")?;
            passgen::tests::answer(&e.win, answer)?;
            until(|| ui.editors.borrow().is_empty() && drafts() == count + more);
            assert!(read(&s.db)?.source.identity == before.source.identity);
        }
        assert!(ui.recover_text().contains("unsaved edit"));
        let e = open("new")?;
        assert!(
            e.change(ui.library.borrow().as_ref().ok_or("locked")?)
                .0
                .is_none()
        );
        password(&e)?.set_text("new");
        save(&ui, &e)?;
        // A favorite stays one when its other tags change, and the box does not show the tag.
        ui.act("favorite");
        until(|| !ui.busy.get());
        let e = open("edit")?;
        let id = e.entry_id().ok_or("no id")?.to_owned();
        let extra = e.extra.as_ref().ok_or("no extra")?;
        assert!(fields::is_favorite(&extra.stored_tags) && !extra.tags.text().contains("Favorite"));
        extra.tags.set_text("home");
        save(&ui, &e)?;
        let tags = stored(&id)?.tags;
        assert!(fields::is_favorite(&tags) && tags.contains(&"home".to_owned()));
        // A password written inside a web address is in the form, and stays with an edit.
        let website = |e: &Editor| match e.fields.iter().find(|f| f.name == "URL").map(|f| &f.input) {
            Some(Input::Plain(entry)) => Ok(entry.clone()),
            _ => Err("no website"),
        };
        let full = "https://bob:s3cret@nas.example/x"; // made up; privacy-check: allow
        let e = open("edit")?;
        website(&e)?.set_text(full);
        let extra = e.extra.as_ref().ok_or("no extra")?;
        extra.add.emit_clicked();
        let added = extra.rows.borrow().last().cloned().ok_or("no row")?;
        added.name.set_text("KP2A_URL");
        added.line.set_text(full);
        save(&ui, &e)?;
        let e = open("edit")?;
        let entry = website(&e)?;
        // Left to right in every language.
        assert!(entry.text() == full && entry.direction() == gtk::TextDirection::Ltr);
        let inner = entry.delegate().ok_or("no text")?;
        assert!(inner.direction() == gtk::TextDirection::Ltr);
        let extra = e.extra.as_ref().ok_or("no extra")?;
        let added = extra
            .rows
            .borrow()
            .iter()
            .find(|r| r.name.text() == "KP2A_URL")
            .cloned();
        let added = added.ok_or("no row")?;
        assert!(added.line.text() == full);
        entry.set_text(&format!("{full}1"));
        added.name.set_text("KP2A_URL_1");
        save(&ui, &e)?;
        assert!(*secret(&id, "URL")? == format!("{full}1"));
        assert!(*secret(&id, "KP2A_URL_1")? == full);
        // Another icon from the grid, and back; then a time of day.
        let pick = |e: &Editor, at: i32| {
            let icon = e.icon.as_ref().ok_or("no icon")?;
            let child = icon.standard.child_at_index(at).ok_or("no choice")?;
            icon.standard.emit_by_name::<()>("child-activated", &[&child]);
            Ok::<_, &'static str>(())
        };
        let e = open("edit")?;
        pick(&e, 37)?;
        pick(&e, 0)?;
        assert!(
            e.change(ui.library.borrow().as_ref().ok_or("locked")?)
                .0
                .is_none()
        );
        pick(&e, 37)?;
        let expiry = &e.extra.as_ref().ok_or("no extra")?.expiry;
        expiry.on.set_active(true);
        expiry.date.set_text("2031-02-28");
        expiry.time.set_text("24:00");
        press(&e.win, "Save")?;
        assert!(!ui.busy.get() && e.status.text().contains("HH:MM"));
        expiry.time.set_text("9:05");
        save(&ui, &e)?;
        drop(e);
        let entry = stored(&id)?;
        let at = moment("2031-02-28", 9, 5, 0.).ok_or("no date")?.to_unix();
        assert!(entry.icon_id == Some(37) && entry.expires_at == Some(at));
        // Undo and redo take the icon along.
        ui.act("undo");
        until(|| !ui.busy.get());
        assert!(stored(&id)?.icon_id != Some(37));
        ui.act("redo");
        until(|| !ui.busy.get());
        assert!(stored(&id)?.icon_id == Some(37));
        // An untouched form keeps the seconds and changes nothing.
        let e = open("edit")?;
        assert!(
            e.change(ui.library.borrow().as_ref().ok_or("locked")?)
                .0
                .is_none()
        );
        // A chosen icon is part of the draft that a lock keeps, and of a new entry.
        pick(&e, 9)?;
        ui.lock();
        until(|| ui.notice.upgrade().is_some_and(|n| n.text() == saving::DRAFT));
        let drafts: Vec<_> = saving::copies(&s.root)?
            .into_iter()
            .filter(|c| c.pending)
            .collect();
        assert!(drafts.iter().any(|c| {
            read(&c.path).is_ok_and(|d| d.vault.entry(id.clone()).is_ok_and(|e| e.icon_id == Some(9)))
        }));
        unlock(&ui)?;
        let e = open("new")?;
        pick(&e, 12)?;
        save(&ui, &e)?;
        assert!(read(&s.db)?.entries.iter().any(|e| e.icon_id == Some(12)));
        // Nothing typed: Cancel just closes.
        let e = open("edit")?;
        press(&e.win, "Cancel")?;
        assert!(ui.editors.borrow().is_empty());
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }

    #[test]
    fn days_are_read_strictly() {
        for bad in [
            "",
            "2031",
            "2031-13-01",
            "2031-02-30",
            "31-02-03",
            "2031-1-1-1",
            "+2031-1-1",
            "a-b-c",
        ] {
            assert!(end_of(bad).is_none());
        }
        for bad in ["", "24:00", "12:60", "1:5", "123:00", "+1:00", "12"] {
            assert!(clock(bad).is_none(), "{bad}");
        }
        assert!(clock(" 7:05 ") == Some((7, 5)) && clock("23:59") == Some((23, 59)));
        let end = end_of(" 2031-02-03 ");
        assert!(end.is_some_and(|d| day(&d) == "2031-02-03" && d.hour() == 23 && d.minute() == 59));
    }
}
