//! Password health: weak, reused and old passwords.
use super::newdb::note;
use super::*;
use crate::saving::Change;
use kpz_ffi::desktop::health::{self, Row};
use kpz_ffi::{EntryEdit, HealthReport, PasswordExpiry};

const CHECK: &str = "Check Again";

/// Take an entry (by id) into the checks, or out of them.
type Check = Rc<dyn Fn(&str, bool)>;

/// The problems of a report in the order of its lines, each with the sizes of its cards: one
/// card for each set of entries that share a password.
fn groups(report: &HealthReport) -> Vec<(&'static str, Vec<usize>)> {
    let mut sets: Vec<(u32, usize)> = Vec::new();
    for set in report.items.iter().filter_map(|i| i.reuse_group) {
        match sets.iter_mut().find(|s| s.0 == set) {
            Some(found) => found.1 += 1,
            None => sets.push((set, 1)),
        }
    }
    let expiring = |wanted| report.items.iter().filter(|i| i.expiry == Some(wanted)).count();
    [
        ("Reused passwords", sets.into_iter().map(|s| s.1).collect()),
        (
            "Weak passwords",
            vec![report.items.iter().filter(|i| i.weak.is_some()).count()],
        ),
        ("Expired", vec![expiring(PasswordExpiry::Expired)]),
        ("Expiring soon", vec![expiring(PasswordExpiry::Soon)]),
        ("Not checked", vec![report.excluded.len()]),
    ]
    .into_iter()
    .filter(|(_, cards): &(_, Vec<usize>)| cards.iter().any(|n| *n > 0))
    .collect()
}

/// One line of the window: the name of a problem, or a finding in its card.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    Part(String),
    Finding {
        row: usize,
        first: bool,
        last: bool,
        /// Its card says what is wrong already.
        shared: bool,
    },
}

fn lines(groups: &[(&str, Vec<usize>)]) -> Vec<Line> {
    let (mut lines, mut row) = (Vec::new(), 0);
    for (name, cards) in groups {
        let count: usize = cards.iter().sum();
        lines.push(Line::Part(format!("{name} ({count})")));
        let shared = matches!(*name, "Reused passwords" | "Not checked");
        for &size in cards {
            for at in 0..size {
                lines.push(Line::Finding {
                    row,
                    first: at == 0,
                    last: at + 1 == size,
                    shared,
                });
                row += 1;
            }
        }
    }
    lines
}

/// The picture of the entry a finding is about: title, standard icon and own picture.
type Face = (String, Option<u32>, Option<gdk::Texture>);

/// `check` is `None` when the database cannot be changed.
fn list(
    rows: Vec<Row>,
    lines: Vec<Line>,
    faces: Vec<Face>,
    open: impl Fn(&str) + 'static,
    check: Option<Check>,
) -> gtk::ListView {
    let places: Vec<_> = (0..lines.len()).map(|i| i.to_string()).collect();
    let places: Vec<_> = places.iter().map(String::as_str).collect();
    let model = gtk::NoSelection::new(Some(gtk::StringList::new(&places)));
    let (rows, lines) = (Rc::new(rows), Rc::new(lines));
    let factory = gtk::SignalListItemFactory::new();
    let (shown, order) = (rows.clone(), lines.clone());
    factory.connect_bind(move |_, object| {
        let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (row, first, last, shared) = match order.get(item.position() as usize) {
            Some(&Line::Finding {
                row,
                first,
                last,
                shared,
            }) => (row, first, last, shared),
            other => {
                let name = match other {
                    Some(Line::Part(name)) => name.as_str(),
                    _ => "",
                };
                let part = label(name, "section");
                part.add_css_class("findings-part");
                item.set_activatable(false);
                item.set_child(Some(&part));
                return;
            }
        };
        let (Some(found), Some(face)) = (shown.get(row), faces.get(row)) else {
            return;
        };
        item.set_activatable(true);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.add_css_class("finding");
        for (class, on) in [("first", first), ("last", last)] {
            if on {
                line.add_css_class(class);
            }
        }
        let tile = look::Tile::new(32);
        tile.set(&face.0, face.1, face.2.as_ref());
        line.append(&tile.root);
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 1);
        texts.set_hexpand(true);
        texts.set_valign(gtk::Align::Center);
        let problem = if shared { "" } else { &found.problem };
        for (class, text) in [
            ("heading", &*found.title),
            ("caption", &found.user),
            ("body", problem),
        ] {
            if !text.is_empty() {
                let text = label(&text.replace('\n', " "), class);
                text.set_ellipsize(gtk::pango::EllipsizeMode::End);
                texts.append(&text);
            }
        }
        line.append(&texts);
        if let Some(check) = check.clone() {
            let button = gtk::Button::with_label(if found.excluded { CHECK } else { "Leave Out" });
            button.add_css_class("flat");
            button.set_valign(gtk::Align::Center);
            button.set_tooltip_text(Some(if found.excluded {
                "Include this password in the checks"
            } else {
                "Do not check this password, for example a PIN"
            }));
            let (id, excluded) = (found.id.clone(), found.excluded);
            button.connect_clicked(move |_| check(&id, excluded));
            line.append(&button);
        }
        item.set_child(Some(&line));
    });
    let view = gtk::ListView::new(Some(model), Some(factory));
    view.add_css_class("findings");
    view.set_single_click_activate(true);
    view.connect_activate(move |_, at| {
        if let Some(&Line::Finding { row, .. }) = lines.get(at as usize)
            && let Some(row) = rows.get(row)
        {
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
            Some((health::note(&report), health::rows(&report), groups(&report)))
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
            let Some((summary, rows, groups)) = result else {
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
            let faces = rows
                .iter()
                .map(|row| {
                    let entry = source.reader.entries.iter().find(|e| e.id == row.id);
                    let custom = entry.and_then(|e| e.custom_icon_id.as_deref());
                    (
                        row.title.clone(),
                        entry.and_then(|e| e.icon_id),
                        source.picture(custom),
                    )
                })
                .collect();
            let view = list(
                rows,
                lines(&groups),
                faces,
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

    #[test]
    fn findings_are_grouped_by_problem_and_shared_password() {
        let lines = lines(&[("Reused passwords", vec![2, 2]), ("Weak passwords", vec![1])]);
        let finding = |row, first, last, shared| Line::Finding {
            row,
            first,
            last,
            shared,
        };
        assert!(lines.len() == 7 && lines.first() == Some(&Line::Part("Reused passwords (4)".into())));
        assert!(lines.get(2) == Some(&finding(1, false, true, true)));
        assert!(lines.get(3) == Some(&finding(2, true, false, true)));
        assert!(lines.last() == Some(&finding(4, true, true, false)));
    }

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
        // The first line names the problem, the second is the finding.
        view.emit_by_name::<()>("activate", &[&0u32]);
        assert!(!ui.dialogs.borrow().is_empty());
        view.emit_by_name::<()>("activate", &[&1u32]);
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
