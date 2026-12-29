//! The entries as a table with sortable headings, as an other way to see the list.
use super::library::{Library, context_menu, menu_key};
use super::*;

const COLUMNS: [(&str, &str); 4] = [
    ("title", "Title"),
    ("username", "Username"),
    ("website", "Website"),
    ("changed", "Changed"),
];

/// Whether the arrow of a heading points up for this order. The last change is listed
/// newest first until it is turned around.
pub(super) fn order(sort: &str, reversed: bool) -> gtk::SortType {
    if reversed == (sort == "changed") {
        gtk::SortType::Ascending
    } else {
        gtk::SortType::Descending
    }
}

/// The reverse of [`order`].
pub(super) fn reversed(sort: &str, order: gtk::SortType) -> bool {
    (order == gtk::SortType::Ascending) == (sort == "changed")
}

fn cell(id: &str) -> gtk::Box {
    let cell = gtk::Box::new(gtk::Orientation::Horizontal, 9);
    if id == "title" {
        cell.append(&look::Tile::new(24).root);
    }
    let text = label("", if id == "title" { "title" } else { "sub" });
    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.set_hexpand(true);
    if id == "username" || id == "website" {
        look::ltr(&text);
    }
    if id == "changed" {
        text.add_css_class("numeric");
    }
    cell.append(&text);
    if id == "title" {
        cell.append(&Library::marks());
    }
    cell
}

pub(super) fn build(lib: &Rc<Library>) -> gtk::ColumnView {
    let view = gtk::ColumnView::new(Some(lib.selection.clone()));
    view.add_css_class("table");
    view.set_show_column_separators(false);
    view.set_reorderable(false);
    for (id, title) in COLUMNS {
        let factory = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(lib);
        let drags = weak.clone();
        factory.connect_setup(move |_, object| {
            let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let cell = cell(id);
            let (item_weak, weak) = (item.downgrade(), weak.clone());
            context_menu(&cell, move || {
                let (item, lib) = (item_weak.upgrade()?, weak.upgrade()?);
                lib.selection.set_selected(item.position());
                lib.row_menu()
            });
            tree::drag_entry(&cell, item.downgrade(), drags.clone());
            item.set_child(Some(&cell));
        });
        let weak = Rc::downgrade(lib);
        factory.connect_bind(move |_, object| {
            if let Some(item) = object.downcast_ref::<gtk::ListItem>()
                && let Some(cell) = item.child().and_downcast::<gtk::Box>()
                && let Some(lib) = weak.upgrade()
            {
                lib.bind_cell(item.position() as usize, id, &cell);
            }
        });
        let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
        column.set_id(Some(id));
        // The list sorts itself; this makes the heading one to press.
        column.set_sorter(Some(&gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal)));
        column.set_resizable(true);
        column.set_expand(id != "changed");
        if id == "changed" {
            column.set_fixed_width(120);
        }
        view.append_column(&column);
    }
    let weak = Rc::downgrade(lib);
    menu_key(&view, move || weak.upgrade()?.row_menu());
    view
}
