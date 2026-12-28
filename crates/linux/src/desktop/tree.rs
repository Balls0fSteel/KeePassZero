//! The groups of the sidebar: closing and opening them, and dragging entries and groups onto
//! them. The rules are shared with the other apps (`kpz_ffi::desktop::groups`). Which groups
//! are closed stays with the window and is never written to disk.
use super::library::{Library, Place};
use super::*;
use crate::saving::Change;
use kpz_ffi::GroupInfo;
use kpz_ffi::desktop::groups::{self, Dragged};
use std::collections::HashSet;

/// How long a drag rests on a closed group before it opens.
const SPRING: Duration = Duration::from_millis(700);

/// What is dragged. It has a type of its own that GDK cannot write as text or as a file, so no
/// other program can receive it, and `from` keeps the other windows out.
#[derive(Clone, Debug, PartialEq, glib::Boxed)]
#[boxed_type(name = "KpzDrag")]
pub(super) struct Drag {
    /// The library it comes from, see `Library::serial`.
    pub(super) from: u64,
    pub(super) item: Item,
}

/// An entry or a group, by its identifier.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    Entry(String),
    Group(String),
}

/// What this program drags, if the drop is such a thing. One from another program has no drag.
fn held(drop: &gdk::Drop) -> Option<Drag> {
    let value = drop.drag()?.content().value(Drag::static_type()).ok()?;
    value.get().ok()
}

/// The arrow of a group row, if it has one.
pub(super) fn arrow(row: &gtk::ListBoxRow) -> Option<gtk::Button> {
    row.child()?.first_child()?.downcast().ok()
}

/// Make `widget` something to drag: an entry, by its place in the list.
pub(super) fn drag_entry(widget: &gtk::Box, item: glib::WeakRef<gtk::ListItem>, lib: std::rc::Weak<Library>) {
    drag_source(widget, lib, move |lib| {
        let position = item.upgrade()?.position();
        lib.entry_at(position).map(Item::Entry)
    });
}

fn drag_source(
    widget: &impl IsA<gtk::Widget>,
    lib: std::rc::Weak<Library>,
    what: impl Fn(&Library) -> Option<Item> + 'static,
) {
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::MOVE);
    let picked = Rc::new(RefCell::new(None));
    let (weak, chosen) = (lib.clone(), picked.clone());
    source.connect_prepare(move |_, _, _| {
        let lib = weak.upgrade().filter(|lib| lib.may_move())?;
        let item = what(&lib)?;
        chosen.replace(Some(item.clone()));
        Some(lib.payload(item))
    });
    let weak = lib.clone();
    source.connect_drag_begin(move |source, drag| {
        let (Some(lib), Some(item)) = (weak.upgrade(), picked.borrow().clone()) else {
            return;
        };
        let picture = lib.drag_picture(&item);
        if let Ok(icon) = gtk::DragIcon::for_drag(drag).downcast::<gtk::DragIcon>() {
            icon.set_child(Some(&picture));
        }
        // Beside the pointer, so that the name under it can be read.
        drag.set_hotspot(-12, -8);
        lib.dragging.replace(Some((source.clone(), picture)));
        lib.active();
    });
    source.connect_drag_end(move |_, _, _| {
        if let Some(lib) = lib.upgrade() {
            lib.dragging.take();
            lib.active();
        }
    });
    widget.add_controller(source);
}

impl Library {
    /// The groups a row of the sidebar is among: those of the database, or the recycle bin.
    fn folders(&self, place: &Place) -> Vec<GroupInfo> {
        if !matches!(place, Place::Bin(_)) {
            return self.reader.groups.clone();
        }
        let mut bin: Vec<_> = (self.reader.all.iter())
            .filter(|g| g.is_recycle_bin || g.in_recycle_bin)
            .cloned()
            .collect();
        if let Some(top) = bin.first_mut() {
            top.parent_id = None;
        }
        bin
    }

    fn row_of(&self, place: &Place) -> Option<gtk::ListBoxRow> {
        let at = self.places.iter().position(|p| p == place)?;
        self.sidebar.row_at_index(at as i32)
    }

    /// Give the group rows their arrows, the groups that are dragged and those that take a
    /// drop. Before `connect`, which puts the menu on the whole of each row.
    pub(super) fn plant_tree(self: &Rc<Self>) {
        let bin = self.folders(&Place::Bin(String::new()));
        for (at, place) in self.places.iter().enumerate() {
            let (id, folders) = match place {
                Place::Group(id) => (id, &self.reader.groups),
                Place::Bin(id) => (id, &bin),
                _ => continue,
            };
            let Some(index) = folders.iter().position(|g| &g.id == id) else {
                continue;
            };
            let Some(row) = self.sidebar.row_at_index(at as i32) else {
                continue;
            };
            let parts = groups::has_below(folders, index);
            // The recycle bin stands with the lists above, and moves aside only for an arrow.
            let top_of_bin = bin.first().is_some_and(|g| &g.id == id);
            if parts || !top_of_bin {
                self.indent(&row, place, parts);
            }
            if let Place::Group(id) = place
                && !self.recovery
            {
                if folders.get(index).is_some_and(|g| g.parent_id.is_some()) {
                    let id = id.clone();
                    drag_source(&row, Rc::downgrade(self), move |_| Some(Item::Group(id.clone())));
                }
                self.accept_drops(&row, id);
            }
            // Entries are deleted by it.
            if matches!(place, Place::Bin(_)) && top_of_bin && !self.recovery {
                self.accept_drops(&row, id);
            }
        }
        self.show_tree();
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let held =
                gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SHIFT_MASK;
            let open = match key {
                gdk::Key::Left | gdk::Key::KP_Left => false,
                gdk::Key::Right | gdk::Key::KP_Right => true,
                _ => return glib::Propagation::Proceed,
            };
            let Some(lib) = weak.upgrade().filter(|_| !state.intersects(held)) else {
                return glib::Propagation::Proceed;
            };
            // Not from the button in the heading.
            let on_row = (lib.window.upgrade())
                .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w))
                .is_some_and(|f| f.is::<gtk::ListBoxRow>());
            if on_row && lib.sideways(open) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.sidebar.add_controller(keys);
    }

    /// Put the arrow, or as much room, before a group row.
    fn indent(self: &Rc<Self>, row: &gtk::ListBoxRow, place: &Place, parts: bool) {
        let Some(inner) = row.child() else { return };
        let outer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        outer.set_margin_start(inner.margin_start());
        inner.set_margin_start(0);
        inner.set_hexpand(true);
        row.set_child(None::<&gtk::Widget>);
        if let (true, Place::Group(id) | Place::Bin(id)) = (parts, place) {
            let arrow = gtk::Button::from_icon_name("pan-down-symbolic");
            arrow.add_css_class("flat");
            arrow.add_css_class("fold");
            arrow.set_valign(gtk::Align::Center);
            // The keyboard has Left and Right.
            arrow.set_focusable(false);
            arrow.set_focus_on_click(false);
            let (weak, id) = (Rc::downgrade(self), id.clone());
            arrow.connect_clicked(move |_| {
                if let Some(lib) = weak.upgrade() {
                    let closed = lib.closed(&id);
                    lib.fold(&id, !closed);
                }
            });
            outer.append(&arrow);
        } else {
            let room = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            room.add_css_class("fold");
            outer.append(&room);
        }
        outer.append(&inner);
        row.set_child(Some(&outer));
        row.add_css_class("group");
    }

    pub(super) fn closed(&self, id: &str) -> bool {
        (self.ui.upgrade()).is_some_and(|ui| ui.tree.borrow().1.is_closed(id))
    }

    /// Hide the rows below closed groups and turn the arrows.
    fn show_tree(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let bin = self.folders(&Place::Bin(String::new()));
        let tree = ui.tree.borrow().1.clone();
        let shown: HashSet<&str> = [&self.reader.groups, &bin]
            .into_iter()
            .flat_map(|folders| {
                let at = tree.shown(folders);
                at.into_iter()
                    .filter_map(|i| folders.get(i).map(|g| g.id.as_str()))
            })
            .collect();
        for place in &self.places {
            let (Place::Group(id) | Place::Bin(id)) = place else {
                continue;
            };
            let Some(row) = self.row_of(place) else { continue };
            row.set_visible(shown.contains(id.as_str()));
            let Some(arrow) = arrow(&row) else { continue };
            let closed = tree.is_closed(id);
            arrow.set_icon_name(if closed {
                "pan-end-symbolic"
            } else {
                "pan-down-symbolic"
            });
            let name = self.reader.all.iter().find(|g| &g.id == id);
            let name = name.map_or(String::new(), |g| g.name.replace(['\n', '\r'], " "));
            let text = format!("{} {name}", if closed { "Open" } else { "Close" });
            arrow.set_tooltip_text(Some(&text));
            arrow.update_property(&[gtk::accessible::Property::Label(&text)]);
            row.update_state(&[gtk::accessible::State::Expanded(Some(!closed))]);
        }
    }

    /// Close or open a group. A selection that goes out of sight moves to the group.
    pub(super) fn fold(&self, id: &str, closed: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !ui.tree.borrow_mut().1.set(id, closed) {
            return;
        }
        let selected = self.sidebar.selected_row();
        let had_keyboard = selected.as_ref().is_some_and(|row| row.has_focus());
        self.show_tree();
        if selected.is_some_and(|row| !row.get_visible()) {
            let row = [Place::Group(id.to_owned()), Place::Bin(id.to_owned())]
                .iter()
                .find_map(|place| self.row_of(place));
            self.sidebar.select_row(row.as_ref());
            if let Some(row) = row.filter(|_| had_keyboard) {
                row.grab_focus();
            }
        }
    }

    /// Open the groups above a place, so that its row shows.
    pub(super) fn uncover(&self, place: &Place) {
        let (Place::Group(id) | Place::Bin(id)) = place else {
            return;
        };
        let Some(ui) = self.ui.upgrade() else { return };
        let folders = self.folders(place);
        let changed = ui.tree.borrow_mut().1.reveal(&folders, id);
        if changed {
            self.show_tree();
        }
    }

    /// Left and Right on a group: close it or go to the group above, open it or go to the
    /// first group in it. `false` when no group is selected.
    pub(super) fn sideways(&self, open: bool) -> bool {
        let place = self.place();
        let (Place::Group(id) | Place::Bin(id)) = &place else {
            return false;
        };
        let folders = self.folders(&place);
        let Some(index) = folders.iter().position(|g| &g.id == id) else {
            return false;
        };
        let parts = groups::has_below(&folders, index);
        let closed = self.closed(id);
        let other = if open {
            if parts && closed {
                self.fold(id, false);
                return true;
            }
            folders.get(index + 1).filter(|_| parts).map(|g| g.id.clone())
        } else {
            if parts && !closed {
                self.fold(id, true);
                return true;
            }
            folders.get(index).and_then(|g| g.parent_id.clone())
        };
        if let Some(other) = other {
            let other = match place {
                Place::Bin(_) => Place::Bin(other),
                _ => Place::Group(other),
            };
            if self.go(&other)
                && let Some(row) = self.row_of(&other)
            {
                row.grab_focus();
            }
        }
        true
    }

    pub(super) fn entry_at(&self, position: u32) -> Option<String> {
        self.rows.borrow().get(position as usize).map(|e| e.id.clone())
    }

    /// Somebody is at work: a drag sends no events to the window.
    pub(super) fn active(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.last_event.set(Instant::now());
        }
    }

    /// Whether things may be moved by dragging now: not in a recovery copy, not while a save
    /// runs, and not while something is being edited.
    pub(super) fn may_move(&self) -> bool {
        !self.recovery
            && self.ui.upgrade().is_some_and(|ui| {
                !ui.busy.get()
                    && ui.editors.borrow().is_empty()
                    && (ui.library.borrow().as_ref()).is_some_and(|l| l.serial == self.serial)
            })
    }

    pub(super) fn payload(&self, item: Item) -> gdk::ContentProvider {
        let drag = Drag {
            from: self.serial,
            item,
        };
        gdk::ContentProvider::for_value(&drag.to_value())
    }

    /// Whether this group takes what is dragged: where "Move to" would offer it, and entries
    /// also on the recycle bin.
    pub(super) fn may_drop(&self, drag: &Drag, onto: &str) -> bool {
        if drag.from != self.serial || !self.may_move() {
            return false;
        }
        let rows = self.rows.borrow();
        let dragged = match &drag.item {
            // What is dragged is in the list.
            Item::Entry(id) => match rows.iter().find(|e| &e.id == id) {
                Some(entry) => Dragged::EntriesIn(std::slice::from_ref(&entry.group_id)),
                None => return false,
            },
            Item::Group(id) => Dragged::Group(id),
        };
        groups::takes(&self.reader.all, dragged, onto)
    }

    /// Do what "Move to" does, or "Delete" on the recycle bin.
    fn drop_onto(&self, drag: &Drag, onto: &str) -> bool {
        let Some(ui) = self.ui.upgrade().filter(|_| self.may_drop(drag, onto)) else {
            return false;
        };
        let to = onto.to_owned();
        if let Item::Entry(id) = &drag.item
            && self.reader.all.iter().any(|g| g.is_recycle_bin && g.id == to)
        {
            let Ok(info) = self.reader.vault.info() else {
                return false;
            };
            let removal = groups::entry_removal(false, info.recycle_bin_enabled);
            let text = groups::confirm_text("entry", removal);
            ui.delete(text, "Delete this entry?", Change::Delete(id.clone()));
            return true;
        }
        ui.change(match drag.item.clone() {
            Item::Entry(id) => Change::MoveEntry { id, to },
            Item::Group(id) => Change::MoveGroup { id, to },
        });
        true
    }

    fn accept_drops(self: &Rc<Self>, row: &gtk::ListBoxRow, id: &str) {
        let target = gtk::DropTarget::new(Drag::static_type(), gdk::DragAction::MOVE);
        let (weak, onto) = (Rc::downgrade(self), id.to_owned());
        target.connect_accept(move |_, drop| {
            (weak.upgrade()).is_some_and(|lib| held(drop).is_some_and(|d| lib.may_drop(&d, &onto)))
        });
        let (weak, onto) = (Rc::downgrade(self), id.to_owned());
        target.connect_drop(move |_, value, _, _| {
            let (Some(lib), Ok(drag)) = (weak.upgrade(), value.get::<Drag>()) else {
                return false;
            };
            lib.drop_onto(&drag, &onto)
        });
        row.add_controller(target);

        // A closed group opens under a drag that rests on it, whether it takes it or not: what
        // is in it may.
        let rest = gtk::DropControllerMotion::new();
        let timer: Rc<Cell<Option<glib::SourceId>>> = Rc::default();
        let stop = |timer: &Cell<Option<glib::SourceId>>| {
            if let Some(source) = timer.take() {
                source.remove();
            }
        };
        let (weak, id, waiting) = (Rc::downgrade(self), id.to_owned(), timer.clone());
        rest.connect_enter(move |rest, _, _| {
            stop(&waiting);
            let ours = |lib: &Rc<Library>| {
                let drag = rest.drop().as_ref().and_then(held);
                drag.is_some_and(|d| d.from == lib.serial)
            };
            if !weak.upgrade().is_some_and(|lib| ours(&lib) && lib.closed(&id)) {
                return;
            }
            let (weak, id, fired) = (weak.clone(), id.clone(), waiting.clone());
            waiting.set(Some(glib::timeout_add_local_once(SPRING, move || {
                fired.take();
                if let Some(lib) = weak.upgrade() {
                    lib.fold(&id, false);
                }
            })));
        });
        let weak = Rc::downgrade(self);
        rest.connect_motion(move |_, _, _| {
            if let Some(lib) = weak.upgrade() {
                lib.active();
            }
        });
        rest.connect_leave(move |_| stop(&timer));
        row.add_controller(rest);
    }

    /// What follows the pointer: the picture of the entry or a folder, and the name.
    fn drag_picture(&self, item: &Item) -> gtk::Box {
        let picture = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        picture.add_css_class("dragged");
        let name = match item {
            Item::Entry(id) => {
                let rows = self.rows.borrow();
                let entry = rows.iter().find(|e| &e.id == id);
                let title = entry.and_then(|e| e.title.clone()).unwrap_or_default();
                let tile = look::Tile::new(24);
                if let Some(entry) = entry {
                    let custom = self.picture(entry.custom_icon_id.as_deref());
                    tile.set(&title, entry.icon_id, custom.as_ref());
                }
                picture.append(&tile.root);
                title
            }
            Item::Group(id) => {
                picture.append(&gtk::Image::from_icon_name("folder-symbolic"));
                let group = self.reader.all.iter().find(|g| &g.id == id);
                group.map(|g| g.name.clone()).unwrap_or_default()
            }
        };
        let name = name.replace(['\n', '\r'], " ");
        let text = label(if name.is_empty() { "Untitled" } else { &name }, "body");
        text.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text.set_max_width_chars(28);
        picture.append(&text);
        picture
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::saving::Target;
    use crate::saving::tests::read;
    use passgen::tests::{session, unlock, until};

    fn controllers<T: IsA<gtk::EventController> + IsA<glib::Object>>(
        widget: &impl IsA<gtk::Widget>,
    ) -> Vec<T> {
        let all = widget.observe_controllers();
        (0..all.n_items())
            .filter_map(|i| all.item(i).and_then(|c| c.downcast::<T>().ok()))
            .collect()
    }

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let (s, ui) = session(app)?;
        let win = ui.window.upgrade().ok_or("no window")?;
        let lib = || ui.library.borrow().clone().ok_or("no library");
        let save = |change: Change| {
            ui.change(change);
            until(|| !ui.busy.get());
        };
        let group = |name: &str| -> Result<String, &'static str> {
            let lib = lib()?;
            let found = lib.reader.all.iter().find(|g| g.name == name);
            found.map(|g| g.id.clone()).ok_or("no group")
        };
        let root = lib()?.reader.groups.first().ok_or("no root")?.id.clone();
        let add = |parent: &str, name: &str| {
            save(Change::Group(
                Target::NewGroup(parent.to_owned()),
                name.to_owned(),
            ));
        };
        add(&root, "Work");
        let work = group("Work")?;
        add(&work, "Deep");
        add(&root, "Home");
        let (deep, home) = (group("Deep")?, group("Home")?);
        let entry = lib()?.reader.entries.first().ok_or("no entry")?.id.clone();

        let shows = |id: &str| -> Result<bool, &'static str> {
            let row = lib()?.row_of(&Place::Group(id.to_owned())).ok_or("no row")?;
            Ok(row.get_visible())
        };
        let at = || lib().map(|l| l.place());
        let here = |id: &str| Place::Group(id.to_owned());
        let button = |id: &str| -> Result<gtk::Button, &'static str> {
            let row = lib()?.row_of(&here(id)).ok_or("no row")?;
            arrow(&row).ok_or("no arrow")
        };
        assert!(shows(&deep)? && button(&deep).is_err() && button(&home).is_err());

        // Closing hides what is below, and the selection moves up to the closed group.
        assert!(lib()?.go(&here(&deep)));
        button(&work)?.emit_clicked();
        assert!(!shows(&deep)? && shows(&work)? && shows(&home)?);
        assert!(at()? == here(&work));
        assert!(button(&work)?.tooltip_text().as_deref() == Some("Open Work"));
        // Closing another group leaves the selection.
        assert!(lib()?.go(&here(&home)));
        button(&work)?.emit_clicked();
        button(&work)?.emit_clicked();
        assert!(at()? == here(&home) && !shows(&deep)?);
        // Going to a hidden group opens what is above it.
        assert!(lib()?.go(&here(&deep)));
        assert!(shows(&deep)? && at()? == here(&deep) && !lib()?.closed(&work));

        // Left and Right.
        assert!(lib()?.sideways(false) && at()? == here(&work));
        assert!(lib()?.sideways(false) && lib()?.closed(&work) && at()? == here(&work));
        assert!(lib()?.sideways(false) && at()? == here(&root));
        assert!(lib()?.sideways(true) && !lib()?.closed(&root));
        assert!(lib()?.go(&here(&work)));
        assert!(lib()?.sideways(true) && !lib()?.closed(&work) && at()? == here(&work));
        assert!(lib()?.sideways(true) && at()? == here(&deep));
        assert!(lib()?.sideways(true) && at()? == here(&deep));
        assert!(lib()?.go(&Place::All) && !lib()?.sideways(false));

        // It stays closed over a save and over lock and unlock.
        lib()?.fold(&work, true);
        let serial = lib()?.serial;
        add(&root, "Zoo");
        assert!(lib()?.serial != serial && lib()?.closed(&work) && !shows(&deep)?);
        ui.lock();
        unlock(&ui)?;
        assert!(lib()?.closed(&work) && !shows(&deep)? && shows(&work)?);

        // What is dragged and what takes it. The root takes drops but stays.
        let sources = |place: &Place| -> Result<usize, &'static str> {
            let row = lib()?.row_of(place).ok_or("no row")?;
            Ok(controllers::<gtk::DragSource>(&row).len())
        };
        let targets = |place: &Place| -> Result<usize, &'static str> {
            let row = lib()?.row_of(place).ok_or("no row")?;
            Ok(controllers::<gtk::DropTarget>(&row).len())
        };
        assert!(sources(&here(&work))? == 1 && sources(&here(&root))? == 0);
        assert!(targets(&here(&work))? == 1 && targets(&here(&root))? == 1);
        assert!(sources(&Place::All)? == 0 && targets(&Place::All)? == 0);
        // Entry rows, in the list and in the table.
        let dragged_rows = |list: &str| until(|| find_source(win.upcast_ref(), list));
        assert!(lib()?.go(&Place::All));
        dragged_rows("GtkListView");
        gtk::prelude::WidgetExt::activate_action(&win, "win.view", Some(&"table".to_variant()))
            .map_err(|_| "no view")?;
        dragged_rows("GtkColumnView");
        gtk::prelude::WidgetExt::activate_action(&win, "win.view", Some(&"list".to_variant()))
            .map_err(|_| "no view")?;

        // Nothing another program could take.
        let content = lib()?.payload(Item::Entry(entry.clone()));
        let formats = content.formats().union_serialize_mime_types();
        assert!(formats.mime_types().is_empty());

        let drag = |item: Item| -> Result<Drag, &'static str> {
            Ok(Drag {
                from: lib()?.serial,
                item,
            })
        };
        let moved = drag(Item::Entry(entry.clone()))?;
        assert!(lib()?.may_drop(&moved, &home) && !lib()?.may_drop(&moved, &root));
        let folder = drag(Item::Group(work.clone()))?;
        assert!(lib()?.may_drop(&folder, &home));
        assert!(!lib()?.may_drop(&folder, &work) && !lib()?.may_drop(&folder, &deep));
        assert!(!lib()?.may_drop(&drag(Item::Group(root.clone()))?, &home));
        let foreign = Drag {
            from: moved.from + 1000,
            item: moved.item.clone(),
        };
        assert!(!lib()?.may_drop(&foreign, &home));
        ui.busy.set(true);
        assert!(!lib()?.may_drop(&moved, &home) && !lib()?.may_move());
        ui.busy.set(false);
        ui.edit("edit");
        assert!(!ui.editors.borrow().is_empty());
        assert!(!lib()?.may_drop(&moved, &home));
        ui.lock();
        unlock(&ui)?;

        // The drop itself, through the handler of the row.
        let dropped = |drag: Drag, onto: &str| -> Result<bool, &'static str> {
            let row = lib()?.row_of(&here(onto)).ok_or("no row")?;
            let target = controllers::<gtk::DropTarget>(&row).pop().ok_or("no target")?;
            let value = glib::BoxedValue(drag.to_value());
            let done = target.emit_by_name::<bool>("drop", &[&value, &0f64, &0f64]);
            until(|| !ui.busy.get());
            Ok(done)
        };
        let stale = moved.clone();
        assert!(!dropped(stale, &home)?, "from before the lock");
        assert!(dropped(drag(Item::Entry(entry.clone()))?, &home)?);
        let in_group = |id: &str| -> Result<String, &'static str> {
            let reader = read(&s.db)?;
            let entry = reader.entries.iter().find(|e| e.id == id);
            entry.map(|e| e.group_id.clone()).ok_or("entry gone")
        };
        assert!(in_group(&entry)? == home);
        assert!(dropped(drag(Item::Group(work.clone()))?, &home)?);
        let parent = |id: &str| -> Result<Option<String>, &'static str> {
            let reader = read(&s.db)?;
            let group = reader.all.iter().find(|g| g.id == id);
            Ok(group.and_then(|g| g.parent_id.clone()))
        };
        assert!(parent(&work)? == Some(home.clone()) && parent(&deep)? == Some(work.clone()));
        assert!(lib()?.closed(&work));

        // Out of the recycle bin, as Restore does.
        save(Change::Delete(entry.clone()));
        let bin = lib()?
            .reader
            .all
            .iter()
            .find(|g| g.is_recycle_bin)
            .map(|g| g.id.clone());
        let bin = bin.ok_or("no bin")?;
        assert!(lib()?.go(&Place::Bin(bin.clone())));
        assert!(
            !lib()?.may_drop(&drag(Item::Entry(entry.clone()))?, &bin),
            "it is in it"
        );
        assert!(dropped(drag(Item::Entry(entry.clone()))?, &root)?);
        assert!(in_group(&entry)? == root);
        // And into it again, as Delete does.
        assert!(lib()?.go(&Place::All));
        assert!(targets(&Place::Bin(bin.clone()))? == 1);
        assert!(lib()?.drop_onto(&drag(Item::Entry(entry.clone()))?, &bin));
        until(|| !ui.busy.get());
        let binned = read(&s.db)?.vault.entries(
            String::new(),
            kpz_ffi::SearchOptions {
                include_recycle_bin: true,
                ..Default::default()
            },
        );
        let binned = binned.map_err(|_| "entries")?;
        assert!(binned.iter().any(|e| e.id == entry && e.group_id == bin));

        // A recovery copy stays as it is.
        let copy = Library::show(&ui, &win, read(&s.db)?, true);
        ui.library.replace(Some(copy.clone()));
        let row = copy.row_of(&here(&home)).ok_or("no row")?;
        assert!(controllers::<gtk::DragSource>(&row).is_empty());
        assert!(controllers::<gtk::DropTarget>(&row).is_empty());
        assert!(!copy.may_move());
        win.close();
        Ok(())
    }

    /// Whether a row inside the list of this kind can be dragged.
    fn find_source(widget: &gtk::Widget, list: &str) -> bool {
        let inside = |w: &gtk::Widget| {
            let mut up = w.parent();
            while let Some(parent) = up {
                if parent.type_().name() == list {
                    return true;
                }
                up = parent.parent();
            }
            false
        };
        if widget.is::<gtk::Box>() && !controllers::<gtk::DragSource>(widget).is_empty() && inside(widget) {
            return true;
        }
        let mut next = widget.first_child();
        while let Some(child) = next {
            if find_source(&child, list) {
                return true;
            }
            next = child.next_sibling();
        }
        false
    }
}
