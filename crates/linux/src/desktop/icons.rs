//! The icon of an entry: a tile beside its title that opens the standard icons and the
//! pictures the database holds.
use super::*;
use kpz_ffi::EntryEdit;
use kpz_ffi::desktop::looks::{ICON_NAMES, icon_name};

/// How many icons stand side by side.
const ACROSS: u32 = 9;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) id: u32,
    pub(super) custom: Option<String>,
}

pub(super) struct IconButton {
    pub(super) button: gtk::MenuButton,
    tile: look::Tile,
    title: gtk::Entry,
    stored: Choice,
    chosen: RefCell<Choice>,
    /// The database's own icons: identifier, name and picture, if it can be shown.
    custom: Vec<(String, String, Option<gdk::Texture>)>,
    pub(super) standard: gtk::FlowBox,
    pub(super) own: gtk::FlowBox,
}

fn grid() -> gtk::FlowBox {
    let grid = gtk::FlowBox::new();
    grid.set_min_children_per_line(ACROSS);
    grid.set_max_children_per_line(ACROSS);
    // GTK moves with the arrows only where something can be selected.
    grid.set_selection_mode(gtk::SelectionMode::Single);
    grid.set_row_spacing(4);
    grid.set_column_spacing(4);
    grid.set_homogeneous(true);
    grid.add_css_class("icons");
    arrows(&grid);
    grid
}

/// The arrow keys, from the icon that has the keyboard. GTK's own start only from an icon that
/// was reached with them or clicked, not from one the app put the keyboard on.
fn arrows(grid: &gtk::FlowBox) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|keys, key, _, _| {
        let across = ACROSS as i32;
        let step = match key {
            gdk::Key::Left => -1,
            gdk::Key::Right => 1,
            gdk::Key::Up => -across,
            gdk::Key::Down => across,
            _ => return glib::Propagation::Proceed,
        };
        let Some(grid) = keys.widget().and_downcast::<gtk::FlowBox>() else {
            return glib::Propagation::Proceed;
        };
        step_focus(&grid, step);
        glib::Propagation::Stop
    });
    grid.add_controller(keys);
}

/// Move the keyboard by `step` places, if there is an icon there.
fn step_focus(grid: &gtk::FlowBox, step: i32) {
    let at = grid.focus_child().and_downcast::<gtk::FlowBoxChild>();
    if let Some(next) = at.and_then(|at| grid.child_at_index(at.index() + step)) {
        grid.select_child(&next);
        next.grab_focus();
    }
}

/// Add one choice, with its name for the pointer and for screen readers.
fn add(grid: &gtk::FlowBox, picture: &gtk::Widget, name: &str) {
    let child = gtk::FlowBoxChild::new();
    child.set_child(Some(picture));
    child.set_tooltip_text(Some(name));
    child.update_property(&[gtk::accessible::Property::Label(name)]);
    grid.append(&child);
}

impl IconButton {
    pub(super) fn new(lib: &Library, stored: Choice, title: &gtk::Entry) -> Rc<Self> {
        let custom = lib.reader.vault.custom_icons().unwrap_or_default();
        let custom: Vec<_> = custom
            .into_iter()
            .enumerate()
            .map(|(n, icon)| {
                let name = icon.name.filter(|name| !name.trim().is_empty());
                let name = name.unwrap_or_else(|| format!("Own icon {}", n + 1));
                let picture = lib.picture(Some(&icon.id));
                (icon.id, name, picture)
            })
            .collect();
        let tile = look::Tile::new(40);
        let button = gtk::MenuButton::builder()
            .child(&tile.root)
            .valign(gtk::Align::Center)
            .build();
        button.add_css_class("flat");
        button.add_css_class("icon-choice");
        button.set_tooltip_text(Some("Choose an icon"));
        let (standard, own) = (grid(), grid());
        for (id, name) in (0u32..).zip(ICON_NAMES) {
            let image = gtk::Image::new();
            look::show_standard(&image, id);
            image.set_pixel_size(20);
            let name = if id == 0 {
                "Key (the entry shows its first letter)"
            } else {
                name
            };
            add(&standard, image.upcast_ref(), name);
        }
        for (_, name, picture) in &custom {
            let shown: gtk::Widget = match picture {
                Some(picture) => {
                    let image = gtk::Image::from_paintable(Some(picture));
                    image.set_pixel_size(20);
                    image.upcast()
                }
                None => {
                    let image = gtk::Image::new();
                    look::show_standard(&image, 0);
                    image.set_pixel_size(20);
                    image.upcast()
                }
            };
            add(&own, &shown, name);
        }
        let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
        pad(&page, 4);
        page.append(&standard);
        if !custom.is_empty() {
            page.append(&label("From this database", "section"));
            page.append(&own);
        }
        let pane = gtk::ScrolledWindow::builder()
            .child(&page)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(320)
            .build();
        let popover = gtk::Popover::builder().child(&pane).build();
        button.set_popover(Some(&popover));
        let this = Rc::new(Self {
            button,
            tile,
            title: title.clone(),
            chosen: RefCell::new(stored.clone()),
            stored,
            custom,
            standard,
            own,
        });
        for (grid, own) in [(&this.standard, false), (&this.own, true)] {
            let (weak, popover) = (Rc::downgrade(&this), popover.downgrade());
            grid.connect_child_activated(move |_, child| {
                let Some(this) = weak.upgrade() else { return };
                let Ok(at) = usize::try_from(child.index()) else {
                    return;
                };
                this.choose(own, at);
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            });
        }
        let weak = Rc::downgrade(&this);
        popover.connect_map(move |_| {
            if let Some(this) = weak.upgrade() {
                this.mark();
            }
        });
        let weak = Rc::downgrade(&this);
        title.connect_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.show();
            }
        });
        this.show();
        this
    }

    fn choose(&self, own: bool, at: usize) {
        let mut chosen = self.chosen.borrow().clone();
        if own {
            let Some(icon) = self.custom.get(at) else { return };
            chosen.custom = Some(icon.0.clone());
        } else {
            chosen = Choice {
                id: u32::try_from(at).unwrap_or(0),
                custom: None,
            };
        }
        self.chosen.replace(chosen);
        self.show();
    }

    /// Mark the icon in use in its grid and put the keyboard on it.
    fn mark(&self) {
        let chosen = self.chosen.borrow().clone();
        let own = chosen
            .custom
            .as_ref()
            .and_then(|id| self.custom.iter().position(|c| &c.0 == id));
        let (grid, at) = match own {
            Some(at) => (&self.own, at),
            None => (&self.standard, chosen.id as usize),
        };
        let at = i32::try_from(at).ok();
        let used = at.and_then(|at| grid.child_at_index(at));
        for grid in [&self.standard, &self.own] {
            let mut next = grid.first_child();
            while let Some(child) = next {
                next = child.next_sibling();
                let on = used
                    .as_ref()
                    .is_some_and(|used| used.upcast_ref::<gtk::Widget>() == &child);
                if on {
                    child.add_css_class("chosen");
                } else {
                    child.remove_css_class("chosen");
                }
                child.update_state(&[gtk::accessible::State::Selected(Some(on))]);
            }
        }
        if let Some(used) = used {
            grid.select_child(&used);
            used.grab_focus();
        }
    }

    fn show(&self) {
        let chosen = self.chosen.borrow();
        let custom = chosen.custom.as_ref();
        let picture = custom.and_then(|id| self.custom.iter().find(|c| &c.0 == id));
        let picture = picture.and_then(|c| c.2.as_ref());
        self.tile.set(&self.title.text(), Some(chosen.id), picture);
        let name = custom.map_or_else(
            || icon_name(chosen.id).to_owned(),
            |id| {
                let found = self.custom.iter().find(|c| &c.0 == id);
                found.map_or_else(|| "Own icon".to_owned(), |c| c.1.clone())
            },
        );
        self.button
            .update_property(&[gtk::accessible::Property::Label(&format!("Icon: {name}"))]);
    }

    /// The change to save, if another icon was chosen.
    pub(super) fn edit(&self) -> Option<EntryEdit> {
        let chosen = self.chosen.borrow();
        (*chosen != self.stored).then(|| EntryEdit::SetIcon {
            icon_id: Some(chosen.id),
            custom_icon_id: chosen.custom.clone(),
        })
    }
}
