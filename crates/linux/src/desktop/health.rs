//! Password health: weak, reused and old passwords.
use super::newdb::note;
use super::*;
use crate::saving::Change;
use kpz_ffi::EntryEdit;
use kpz_ffi::desktop::health::{self, Row};

const CHECK: &str = "Check Again";

/// Take an entry (by id) into the checks, or out of them.
type Check = Rc<dyn Fn(&str, bool)>;

/// `check` is `None` when the database cannot be changed.
fn list(rows: Vec<Row>, open: impl Fn(&str) + 'static, check: Option<Check>) -> gtk::ListView {
    let line = |s: &str| s.replace('\n', " ");
    let texts: Vec<_> = rows
        .iter()
        .map(|r| format!("{}\n{}\n{}", line(&r.title), line(&r.user), line(&r.problem)))
        .collect();
    let texts: Vec<_> = texts.iter().map(String::as_str).collect();
    let model = gtk::NoSelection::new(Some(gtk::StringList::new(&texts)));
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, object| {
        if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
            let row = gtk::Box::new(gtk::Orientation::Vertical, 1);
            for class in ["heading", "caption", "body"] {
                let text = label("", class);
                text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                row.append(&text);
            }
            row.set_valign(gtk::Align::Center);
            row.set_margin_top(8);
            row.set_margin_bottom(8);
            item.set_child(Some(&row));
        }
    });
    factory.connect_bind(|_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(value), Some(mut row)) = (item.item().and_downcast::<gtk::StringObject>(), item.child())
        else {
            return;
        };
        // With a button beside them, the texts are one box further in.
        if let Some(texts) = row.first_child().filter(|c| c.is::<gtk::Box>()) {
            row = texts;
        }
        let value = value.string();
        let mut next = row.first_child();
        for line in value.split('\n') {
            let Some(text) = next else { break };
            next = text.next_sibling();
            if let Some(text) = text.downcast_ref::<gtk::Label>() {
                text.set_text(line);
                text.set_visible(!line.is_empty());
            }
        }
    });
    let rows = Rc::new(rows);
    let shown = rows.clone();
    let can_check = check.is_some();
    factory.connect_setup(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(text), Some(check)) = (item.child(), check.clone()) else {
            return;
        };
        text.set_hexpand(true);
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.set_valign(gtk::Align::Center);
        let (weak, shown) = (item.downgrade(), shown.clone());
        button.connect_clicked(move |_| {
            let at = weak.upgrade().map(|i| i.position() as usize);
            if let Some(row) = at.and_then(|at| shown.get(at)) {
                check(&row.id, row.excluded);
            }
        });
        item.set_child(gtk::Widget::NONE);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&text);
        line.append(&button);
        item.set_child(Some(&line));
    });
    let shown = rows.clone();
    factory.connect_bind(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>().filter(|_| can_check) else {
            return;
        };
        let button = item
            .child()
            .and_then(|c| c.last_child())
            .and_downcast::<gtk::Button>();
        if let (Some(button), Some(row)) = (button, shown.get(item.position() as usize)) {
            button.set_label(if row.excluded { CHECK } else { "Leave Out" });
            button.set_tooltip_text(Some(if row.excluded {
                "Include this password in the checks"
            } else {
                "Do not check this password, for example a PIN"
            }));
        }
    });
    let view = gtk::ListView::new(Some(model), Some(factory));
    view.add_css_class("entries");
    view.set_single_click_activate(true);
    view.connect_activate(move |_, at| {
        if let Some(row) = rows.get(at as usize) {
            open(&row.id);
        }
    });
    view
}

impl Desktop {
    pub(super) fn health(self: &Rc<Self>) {
        let Some(lib) = self.library.borrow().clone() else {
            return;
        };
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        pad(&top, 20);
        let spinner = gtk::Spinner::new();
        spinner.start();
        top.append(&spinner);
        let text = note("Checking…");
        top.append(&text);
        page.append(&top);
        let win = self.dialog("Password Health", (560, 560), &page);
        let vault = lib.reader.vault.clone();
        let job = gio::spawn_blocking(move || {
            let report = vault.health(saving::now().ok()?, health::SOON_DAYS).ok()?;
            Some((health::note(&report), health::rows(&report)))
        });
        let (ui, win, source) = (Rc::downgrade(self), win.downgrade(), Rc::downgrade(&lib));
        glib::spawn_future_local(async move {
            let result = job.await.ok().flatten();
            let (Some(ui), Some(win), Some(source)) = (ui.upgrade(), win.upgrade(), source.upgrade()) else {
                return;
            };
            // Closed or locked meanwhile: show nothing.
            let live = ui
                .library
                .borrow()
                .as_ref()
                .is_some_and(|l| Rc::ptr_eq(l, &source));
            if !live || !ui.dialogs.borrow().contains(&win) {
                return;
            }
            spinner.set_visible(false);
            let Some((summary, rows)) = result else {
                text.set_text("Cannot check the passwords. Try again.");
                return;
            };
            text.set_text(&summary.replace("\r\n", "\n"));
            if rows.is_empty() {
                return;
            }
            let (weak_ui, weak) = (Rc::downgrade(&ui), win.downgrade());
            let editable = ui.editable().is_some();
            let (weak_ui2, weak2) = (weak_ui.clone(), weak.clone());
            let check: Check = Rc::new(move |id, checked| {
                let Some(ui) = weak_ui2.upgrade() else { return };
                let edit = EntryEdit::SetPasswordChecked { checked };
                let weak = weak2.clone();
                ui.commit(Change::Edit(id.to_owned(), vec![edit]), move |ui, outcome| {
                    if let Some(win) = weak.upgrade() {
                        ui.close_dialog(&win);
                    }
                    match outcome {
                        Ok(()) => ui.health(),
                        Err(text) => ui.say(text),
                    }
                });
            });
            let view = list(
                rows,
                move |id| {
                    let (Some(ui), Some(win)) = (weak_ui.upgrade(), weak.upgrade()) else {
                        return;
                    };
                    // The list goes away with the window it is in.
                    let id = id.to_owned();
                    ui.close_dialog(&win);
                    let lib = ui.library.borrow().clone();
                    if let Some(lib) = lib {
                        lib.reveal_entry(&id);
                    }
                },
                editable.then_some(check),
            );
            let pane = scroll(&view);
            pane.add_css_class("list");
            page.append(&pane);
            view.grab_focus();
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::newdb::tests::{all, front, shows, unlocked, until};
    use super::*;
    use crate::saving::tests::Scratch;

    pub(in crate::desktop) fn exercise(app: &gtk::Application) -> Result<(), &'static str> {
        let s = Scratch::new()?;
        let ui = unlocked(app, &s)?;
        ui.health();
        let win = front(&ui)?;
        until(|| shows(&win, "Weak password"));
        assert!(shows(&win, "1 password checked."));
        // Leave the password out of the checks, and take it back in.
        for (button, count) in [
            ("Leave Out", "0 passwords checked"),
            (CHECK, "1 password checked"),
        ] {
            let win = front(&ui)?;
            until(|| shows(&win, "password"));
            let press = || {
                all::<gtk::Button>(&win)
                    .into_iter()
                    .find(|b| b.label().as_deref() == Some(button))
            };
            until(|| press().is_some());
            press().ok_or("no button")?.emit_clicked();
            until(|| !ui.busy.get());
            let win = front(&ui)?;
            until(|| shows(&win, count));
        }
        let win = front(&ui)?;
        until(|| !all::<gtk::ListView>(&win).is_empty());
        let view = all::<gtk::ListView>(&win).pop().ok_or("no list")?;
        let lib = ui.library.borrow().clone().ok_or("no library")?;
        lib.search.set_text("nothing like this");
        lib.filter();
        assert!(lib.row().is_none());
        view.emit_by_name::<()>("activate", &[&0u32]);
        assert!(ui.dialogs.borrow().is_empty() && lib.row().is_some());
        // A report that comes after locking shows nothing.
        ui.health();
        let win = front(&ui)?;
        ui.lock();
        assert!(ui.dialogs.borrow().is_empty() && all::<gtk::ListView>(&win).is_empty());
        ui.window.upgrade().ok_or("no window")?.close();
        Ok(())
    }
}
