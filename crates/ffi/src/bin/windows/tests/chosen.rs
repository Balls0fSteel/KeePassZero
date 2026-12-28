//! Choosing several entries, and what is done with all of them.
use super::*;
use crate::listpick;

/// A window on a database with `n` more entries ("Pick 000" and on) in the root, and a group
/// "Work" beside them. It shows the root.
fn window_with(dir: &Scratch, n: usize) -> Result<Window, Failed> {
    let path = dir.0.join("several.kdbx");
    std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), &path)?;
    let vault = reopen(&path)?;
    let root = vault.info()?.root_group_id;
    let name = "Work".to_owned();
    let parent_id = root.clone();
    vault.apply(Command::AddGroup { parent_id, name }, 1_700_000_000)?;
    for i in 0..n {
        let group_id = root.clone();
        let made = vault.apply(Command::AddEntry { group_id }, 1_700_000_000)?;
        let set = |name: &str, value: String| EntryEdit::SetField {
            name: name.into(),
            value: SecretString::new(value),
            protect: None,
        };
        let changes = vec![
            set("Title", format!("Pick {i:03}")),
            set("UserName", format!("user{i}")),
            set("Password", format!("test-secret-{i}")),
            set("URL", "https://example.com/".into()),
        ];
        let entry_id = made.created_id.ok_or("entry")?;
        vault.apply(Command::EditEntry { entry_id, changes }, 1_700_000_000)?;
    }
    std::fs::write(&path, vault.save(kpz_ffi::SaveOptions::default(), None)?)?;
    let mut w = Window::create().ok_or("no Windows desktop")?;
    w.backups = Some(dir.0.join("backups"));
    w.set_path(Some(path));
    w.pass.set("demopass");
    w.command(UNLOCK);
    wait(&mut w)?;
    show_group(&mut w, 0);
    run(&mut w)?;
    Ok(w)
}

fn show_group(w: &mut Window, group: usize) {
    w.groups.message(LB_SETCURSEL, FIRST_GROUP + group, 0);
    w.command(GROUP);
}

fn group_line(w: &Window, name: &str) -> Result<usize, Failed> {
    let at = w.folders.iter().position(|g| g.name == name).ok_or("group")?;
    Ok(at + FIRST_GROUP)
}

/// Let the window do what its procedure queued.
fn run(w: &mut Window) -> Result<(), &'static str> {
    step_in_place(std::slice::from_mut(w))?;
    // A drop comes by a posted message, and no loop reads them here.
    for wish in w.panes.wishes.take() {
        w.grant(wish);
    }
    Ok(())
}

/// The titles of the chosen entries, from top to bottom.
fn chosen(w: &Window) -> Vec<String> {
    let lines = listpick::lines(w.entries);
    let title = |i: usize| w.rows.get(i).and_then(|r| r.title.clone());
    lines.into_iter().filter_map(title).collect()
}

fn line_of(w: &Window, title: &str) -> Result<usize, Failed> {
    let at = w.rows.iter().position(|r| r.title.as_deref() == Some(title));
    Ok(at.ok_or("no such entry")?)
}

fn choose(w: &mut Window, titles: &[&str]) -> Result<(), Failed> {
    let lines = titles
        .iter()
        .map(|t| line_of(w, t))
        .collect::<Result<Vec<_>, _>>()?;
    listpick::choose(w.entries, &lines, None);
    w.command(ENTRY);
    Ok(())
}

/// Hold keys of this thread down while something runs.
fn holding<T>(keys: &[u16], act: impl FnOnce() -> T) -> T {
    let mut state = [0u8; 256];
    for held in keys {
        if let Some(slot) = state.get_mut(usize::from(*held)) {
            *slot = 0x80;
        }
    }
    // SAFETY: the key state of this thread only, a buffer of the size it needs.
    unsafe { SetKeyboardState(state.as_ptr()) };
    let done = act();
    // SAFETY: as above.
    unsafe { SetKeyboardState([0u8; 256].as_ptr()) };
    done
}

/// A key as the main loop hands it on: to the window first, then to the list.
fn press(w: &mut Window, held: &[u16], key: u16) -> Result<(), Failed> {
    let list = w.entries;
    holding(held, || {
        let msg = MSG {
            hwnd: list.0,
            message: WM_KEYDOWN,
            wParam: usize::from(key),
            ..Default::default()
        };
        if !w.keyboard(&msg) {
            list.message(WM_KEYDOWN, usize::from(key), 0);
        }
    });
    Ok(run(w)?)
}

/// The middle of a line, as the mouse messages of its list have it.
fn middle(list: Control, line: usize) -> isize {
    let mut r = RECT::default();
    list.message(LB_GETITEMRECT, line, (&raw mut r) as isize);
    // The place itself, below the heading some lines have.
    place_in(r.left + px(40), r.bottom - px(10))
}

fn place_in(x: i32, y: i32) -> isize {
    (x & 0xFFFF | y << 16) as isize
}

const LEFT: usize = 1;

fn flags(held: &[u16]) -> usize {
    let bit = |key, bit| if held.contains(&key) { bit } else { 0 };
    bit(VK_SHIFT, 4) | bit(VK_CONTROL, 8)
}

fn down(w: &Window, held: &[u16], line: usize) {
    let at = middle(w.entries, line);
    holding(held, || w.entries.message(WM_LBUTTONDOWN, LEFT | flags(held), at));
}

fn up(w: &Window, held: &[u16], at: isize) {
    holding(held, || w.entries.message(WM_LBUTTONUP, flags(held), at));
}

fn click(w: &mut Window, held: &[u16], line: usize) -> Result<(), Failed> {
    down(w, held, line);
    up(w, held, middle(w.entries, line));
    Ok(run(w)?)
}

/// Take what is chosen by `from` to line `to` of the left list, without letting go.
fn drag(w: &mut Window, from: usize, to: usize) -> Result<isize, Failed> {
    drag_to(w, from, middle(w.groups, to))
}

/// The same to a place in the left list.
fn drag_to(w: &mut Window, from: usize, there: isize) -> Result<isize, Failed> {
    down(w, &[], from);
    run(w)?;
    let mut at = POINT {
        x: there as i16 as i32,
        y: (there >> 16) as i16 as i32,
    };
    // SAFETY: a plain query of two controls of this thread.
    unsafe { MapWindowPoints(w.groups.0, w.entries.0, &mut at, 1) };
    let at = place_in(at.x, at.y);
    w.entries.message(WM_MOUSEMOVE, LEFT, at);
    Ok(at)
}

/// The entries of the file by title, with their group, tags and whether they are recycled.
fn on_disk(w: &Window) -> Result<std::collections::HashMap<String, (String, String, bool)>, Failed> {
    let vault = reopen(w.path.as_deref().ok_or("path")?)?;
    let all = kpz_ffi::SearchOptions {
        include_recycle_bin: true,
        ..Default::default()
    };
    let groups = vault.groups()?;
    let name = |id: &str| groups.iter().find(|g| g.id == id).map(|g| g.name.clone());
    Ok(vault
        .entries(String::new(), all)?
        .into_iter()
        .map(|r| {
            let place = name(&r.group_id).unwrap_or_default();
            (
                r.title.unwrap_or_default(),
                (place, r.tags.join(";"), r.in_recycle_bin),
            )
        })
        .collect())
}

#[test]
fn native_several_entries_are_chosen_with_the_mouse_and_the_keys() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 8)?;
    let first = line_of(&w, "Pick 000")?;
    let titles = |list: &[usize]| list.iter().map(|i| format!("Pick {i:03}")).collect::<Vec<_>>();
    click(&mut w, &[], first)?;
    assert_eq!(chosen(&w), titles(&[0]));
    assert!(w.head.get() == Head::Entry);
    // Ctrl adds one and takes one away, Shift goes from the last one clicked.
    click(&mut w, &[VK_CONTROL], first + 2)?;
    assert_eq!(chosen(&w), titles(&[0, 2]));
    assert!(w.head.get() == Head::Many);
    click(&mut w, &[VK_CONTROL], first)?;
    assert_eq!(chosen(&w), titles(&[2]));
    assert!(w.head.get() == Head::Entry, "one is one again");
    click(&mut w, &[], first + 1)?;
    click(&mut w, &[VK_SHIFT], first + 4)?;
    assert_eq!(chosen(&w), titles(&[1, 2, 3, 4]));
    // A plain click, also on one of them, goes back to one.
    click(&mut w, &[], first + 3)?;
    assert_eq!(chosen(&w), titles(&[3]));
    // The keys: Shift widens, an arrow goes back to one.
    press(&mut w, &[VK_SHIFT], VK_DOWN)?;
    press(&mut w, &[VK_SHIFT], VK_DOWN)?;
    assert_eq!(chosen(&w), titles(&[3, 4, 5]));
    press(&mut w, &[], VK_UP)?;
    assert_eq!(chosen(&w).len(), 1);
    // Ctrl with an arrow only goes there, Ctrl+Space chooses there.
    click(&mut w, &[], first + 1)?;
    press(&mut w, &[VK_CONTROL], VK_DOWN)?;
    press(&mut w, &[VK_CONTROL], VK_DOWN)?;
    assert_eq!(chosen(&w), titles(&[1]));
    press(&mut w, &[VK_CONTROL], VK_SPACE)?;
    assert_eq!(chosen(&w), titles(&[1, 3]));
    press(&mut w, &[VK_CONTROL], VK_SPACE)?;
    assert_eq!(chosen(&w), titles(&[1]));
    press(&mut w, &[VK_CONTROL], VK_A)?;
    assert_eq!(chosen(&w).len(), w.rows.len());
    let says = w.detail_label.input().map(|t| t.to_string());
    assert_eq!(says, Some(format!("{} entries chosen", w.rows.len())));
    // The right button keeps them when it is on one of them, and else chooses the one.
    choose(&mut w, &["Pick 001", "Pick 002"])?;
    w.entries.message(WM_RBUTTONDOWN, 2, middle(w.entries, first + 2));
    run(&mut w)?;
    assert_eq!(chosen(&w), titles(&[1, 2]));
    w.entries.message(WM_RBUTTONDOWN, 2, middle(w.entries, first + 5));
    run(&mut w)?;
    assert_eq!(chosen(&w), titles(&[5]));
    assert!(w.head.get() == Head::Entry);
    Ok(())
}

#[test]
fn native_the_choice_follows_the_entries_and_goes_with_the_list() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 6)?;
    choose(&mut w, &["Pick 001", "Pick 004"])?;
    let before = listpick::lines(w.entries);
    // Another order: the same entries on other lines.
    let sorted = settings::current().sort_reversed;
    w.command(SORT_REVERSED);
    assert_ne!(listpick::lines(w.entries), before);
    assert_eq!(chosen(&w), ["Pick 004", "Pick 001"]);
    w.command(SORT_REVERSED);
    assert!(settings::current().sort_reversed == sorted);
    assert_eq!(chosen(&w), ["Pick 001", "Pick 004"]);
    // Another program deletes one of them: the other stays chosen, and nothing in its place.
    let path = w.path.clone().ok_or("path")?;
    let other = reopen(&path)?;
    let id = w.rows.get(line_of(&w, "Pick 001")?).ok_or("row")?.id.clone();
    let entry_id = id.clone();
    other.apply(Command::DeleteEntry { entry_id }, unix_now())?;
    std::fs::write(&path, other.save(kpz_ffi::SaveOptions::default(), None)?)?;
    choose(&mut w, &["Pick 001", "Pick 004", "Pick 005"])?;
    w.command(FAVORITE);
    wait(&mut w)?;
    assert!(
        status(&w).starts_with("Added to favorites. Merged"),
        "{}",
        status(&w)
    );
    assert!(w.rows.iter().all(|r| r.id != id));
    assert_eq!(chosen(&w), ["Pick 004", "Pick 005"]);
    // Another group, a search and a lock: the choice is gone.
    let work = group_line(&w, "Work")? - FIRST_GROUP;
    show_group(&mut w, work);
    assert!(w.rows.is_empty() && chosen(&w).is_empty() && w.head.get() == Head::None);
    show_group(&mut w, 0);
    assert_eq!(listpick::count(w.entries), 1);
    choose(&mut w, &["Pick 002", "Pick 003"])?;
    w.find.set("Pick");
    w.command(FIND);
    assert_eq!(listpick::count(w.entries), 1);
    choose(&mut w, &["Pick 002", "Pick 003"])?;
    w.lock();
    assert_locked(&w);
    assert_eq!(listpick::count(w.entries), 0);
    w.command(DELETE_ENTRY);
    assert!(w.writing.is_none());
    Ok(())
}

#[test]
fn native_nothing_of_several_entries_is_shown_or_copied() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 3)?;
    choose(&mut w, &["Pick 000"])?;
    w.command(SHOW);
    assert!(detail_text(&w).contains("test-secret-0"));
    choose(&mut w, &["Pick 000", "Pick 001"])?;
    let text = detail_text(&w);
    assert!(!text.contains("secret") && !text.contains("user") && !text.contains("example"));
    assert!(w.panes.view.shown.borrow().is_none() && w.website().is_none());
    assert!(!shown(w.details) && !shown(w.edit) && !shown(w.star) && !shown(w.more));
    // SAFETY: the counter of the clipboard of this session.
    let clip = || unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    let before = clip();
    for (id, says) in [
        (USER, "to copy"),
        (PASSWORD, "to copy"),
        (CODE, "to copy"),
        (COPY_SITE, "to copy"),
        (COPY_VALUE, "to copy"),
        (SHOW, "for this"),
        (OPEN_SITE, "for this"),
        (EDIT, "for this"),
        (HISTORY, "for this"),
        (DUPLICATE, "for this"),
        (CODE_SETUP, "for this"),
        (ADD_ATTACH, "for this"),
        (SAVE_ATTACH, "for this"),
        (REMOVE_ATTACH, "for this"),
    ] {
        w.status.set("");
        w.command(id);
        let said = status(&w);
        assert!(
            said.starts_with("Several entries are chosen.") && said.contains(says),
            "{id}: {said}"
        );
        assert!(w.editing.is_none() && w.writing.is_none());
    }
    assert_eq!(clip(), before);
    assert!(OPENED.take().is_empty());
    // The shortcut, too.
    w.status.set("");
    press(&mut w, &[VK_CONTROL], VK_C)?;
    assert!(status(&w).starts_with("Several entries are chosen."));
    assert_eq!(clip(), before);
    Ok(())
}

#[test]
fn native_what_is_done_with_several_entries_is_one_save_and_one_undo_step() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 4)?;
    let names = ["Pick 000", "Pick 001", "Pick 002"];
    let place = |w: &Window, at: usize| -> Result<Vec<String>, Failed> {
        let disk = on_disk(w)?;
        let one = |n: &&str| disk.get(*n).map(|(g, t, _)| if at == 0 { g } else { t }.clone());
        Ok(names.iter().filter_map(one).collect())
    };
    let root = place(&w, 0)?;
    // Move, and take it back at once.
    choose(&mut w, &names)?;
    let targets = batch::targets(&w.folders, &w.rows.iter().take(1).collect::<Vec<_>>());
    let at = targets
        .iter()
        .position(|(_, l)| l.contains("Work"))
        .ok_or("Work")?;
    let pick = move |dialog: HWND, at: usize| {
        // SAFETY: messages to a dialog of this process.
        unsafe {
            SendMessageW(GetDlgItem(dialog, 1002), LB_SETCURSEL, at, 0);
            PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
        }
    };
    let driver = drive("Move entries", move |d| pick(d, at));
    w.command(MOVE_ENTRY);
    assert!(driver.join().unwrap_or(false));
    wait(&mut w)?;
    assert!(status(&w).starts_with("Entries moved."), "{}", status(&w));
    assert_eq!(place(&w, 0)?, ["Work"; 3]);
    w.command(UNDO);
    wait(&mut w)?;
    assert_eq!(place(&w, 0)?, root);
    assert!(!item(&w, UNDO).0, "it was one step");
    // Tags.
    choose(&mut w, &names)?;
    assert!(!item(&w, REMOVE_TAG).0 && !enabled(w.many.remove_tag));
    let driver = drive("Add tag", |dialog| {
        // SAFETY: messages to a dialog of this process, with a string that outlives the call.
        unsafe {
            SetDlgItemTextW(dialog, 1001, w!("bank; travel"));
            PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
        }
    });
    w.command(ADD_TAG);
    assert!(driver.join().unwrap_or(false));
    wait(&mut w)?;
    assert_eq!(place(&w, 1)?, ["bank;travel"; 3]);
    assert_eq!(chosen(&w), names, "they stay chosen");
    let driver = drive("Remove tag", move |d| pick(d, 0));
    w.command(REMOVE_TAG);
    assert!(driver.join().unwrap_or(false));
    wait(&mut w)?;
    assert_eq!(place(&w, 1)?, ["travel"; 3]);
    // The star is on for all when some have none, and off when all have it.
    choose(&mut w, &names[..1])?;
    w.command(FAVORITE);
    wait(&mut w)?;
    choose(&mut w, &names)?;
    assert_eq!(item_text(&w, FAVORITE), "Add to favorites");
    w.command(FAVORITE);
    wait(&mut w)?;
    assert!(w.rows.iter().filter(|r| fields::is_favorite(&r.tags)).count() == 3);
    assert_eq!(item_text(&w, FAVORITE), "Remove from favorites");
    w.command(FAVORITE);
    wait(&mut w)?;
    assert_eq!(place(&w, 1)?, ["travel"; 3]);
    Ok(())
}

#[test]
fn native_several_entries_go_to_the_bin_and_come_back_and_go_for_good_after_one_question()
-> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 5)?;
    let names = ["Pick 000", "Pick 001", "Pick 002"];
    let binned = |w: &Window| -> Result<usize, Failed> {
        Ok(on_disk(w)?
            .iter()
            .filter(|(t, e)| t.starts_with("Pick") && e.2)
            .count())
    };
    choose(&mut w, &names)?;
    press(&mut w, &[], VK_DELETE)?;
    wait(&mut w)?;
    assert!(
        status(&w).starts_with("Entries moved to the recycle bin."),
        "{}",
        status(&w)
    );
    assert_eq!(binned(&w)?, 3);
    assert!(chosen(&w).is_empty(), "nothing is chosen in their place");
    // Both kinds at once: nothing is done.
    w.find.set("Pick");
    let bin = w.folders.iter().position(|g| g.is_recycle_bin).ok_or("bin")?;
    w.find.set("");
    run(&mut w)?;
    show_group(&mut w, bin);
    assert_eq!(w.rows.len(), 3);
    for (row, id) in w.rows.iter_mut().zip(0..) {
        row.in_recycle_bin = id != 0;
    }
    press(&mut w, &[VK_CONTROL], VK_A)?;
    for id in [DELETE_ENTRY, MOVE_ENTRY, FAVORITE, ADD_TAG, REMOVE_TAG] {
        w.status.set("");
        w.command(id);
        assert!(status(&w) == batch::MIXED && w.writing.is_none());
        assert!(!item(&w, id).0);
    }
    // Restore two.
    show_group(&mut w, bin);
    choose(&mut w, &names[..2])?;
    assert_eq!(item_text(&w, MOVE_ENTRY), "Restore…");
    assert!(!item(&w, FAVORITE).0 && !item(&w, ADD_TAG).0);
    let driver = drive("Restore entries", |dialog| {
        // SAFETY: a message to a dialog of this process.
        unsafe { PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0) };
    });
    w.command(MOVE_ENTRY);
    assert!(driver.join().unwrap_or(false));
    wait(&mut w)?;
    assert!(status(&w).starts_with("Entries restored."), "{}", status(&w));
    assert_eq!(binned(&w)?, 1);
    // And back in; then for good, where Enter at once is Cancel.
    w.command(UNDO);
    wait(&mut w)?;
    show_group(&mut w, bin);
    assert_eq!(w.rows.len(), 3);
    press(&mut w, &[VK_CONTROL], VK_A)?;
    let default = Arc::new(Mutex::new((0i32, String::new())));
    let seen = default.clone();
    let driver = drive("Delete entries permanently", move |dialog| {
        // SAFETY: queries of a dialog of this process, and the end of it.
        unsafe {
            let answer = SendMessageW(dialog, WM_USER, 0, 0) as i32 & 0xffff;
            let mut text = String::new();
            let mut child = GetWindow(dialog, GW_CHILD);
            while !child.is_null() {
                text += &Control(child).input().map(|t| t.to_string()).unwrap_or_default();
                child = GetWindow(child, GW_HWNDNEXT);
            }
            if let Ok(mut seen) = seen.lock() {
                *seen = (answer, text);
            }
            PostMessageW(dialog, WM_COMMAND, answer as usize, 0);
        }
    });
    w.command(DELETE_ENTRY);
    assert!(driver.join().unwrap_or(false));
    let (answer, text) = default.lock().map_err(|_| "lock")?.clone();
    assert!(
        answer == IDCANCEL && text.contains("these 3 entries permanently"),
        "{answer} {text}"
    );
    assert!(w.writing.is_none() && binned(&w)? == 3);
    let driver = drive("Delete entries permanently", |dialog| {
        // SAFETY: a message to a dialog of this process.
        unsafe { PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0) };
    });
    w.command(DELETE_ENTRY);
    assert!(driver.join().unwrap_or(false));
    wait(&mut w)?;
    assert!(status(&w).starts_with("Entries deleted."), "{}", status(&w));
    assert_eq!(on_disk(&w)?.keys().filter(|t| t.starts_with("Pick")).count(), 2);
    Ok(())
}

#[test]
fn native_chosen_entries_are_dragged_onto_a_group() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 7)?;
    // SAFETY: the shape of this thread's window: it needs a size for the places of its lines.
    unsafe { ShowWindow(w.root, SW_SHOWNOACTIVATE) };
    let names = ["Pick 001", "Pick 002", "Pick 003"];
    choose(&mut w, &names)?;
    let from = line_of(&w, "Pick 002")?;
    let work = group_line(&w, "Work")?;
    // Over a list or a tag there is nothing to light, and letting go there does nothing.
    let at = drag(&mut w, from, 0)?;
    assert!(w.panes.dragging() && w.panes.drop_line().is_none());
    up(&w, &[], at);
    run(&mut w)?;
    assert!(w.writing.is_none());
    assert_eq!(chosen(&w), names, "a drag is no click");
    // Escape takes it back; the button that comes up later is no click either.
    let at = drag(&mut w, from, work)?;
    assert_eq!(w.panes.drop_line(), Some(work));
    press(&mut w, &[], VK_ESCAPE)?;
    assert!(!w.panes.dragging());
    up(&w, &[], at);
    run(&mut w)?;
    assert!(w.writing.is_none());
    assert_eq!(chosen(&w), names);
    // A refresh meanwhile lets go, too.
    let at = drag(&mut w, from, work)?;
    w.command(SORT_REVERSED);
    up(&w, &[], at);
    run(&mut w)?;
    assert!(w.writing.is_none());
    w.command(SORT_REVERSED);
    // Dropped.
    let at = drag(&mut w, from, work)?;
    up(&w, &[], at);
    run(&mut w)?;
    wait(&mut w)?;
    assert!(status(&w).starts_with("Entries moved."), "{}", status(&w));
    let disk = on_disk(&w)?;
    assert!(names.iter().all(|n| disk.get(*n).is_some_and(|e| e.0 == "Work")));
    // One that was not chosen goes alone.
    let one = line_of(&w, "Pick 004")?;
    let work = group_line(&w, "Work")?;
    let at = drag(&mut w, one, work)?;
    up(&w, &[], at);
    run(&mut w)?;
    wait(&mut w)?;
    assert!(status(&w).starts_with("Entry moved."), "{}", status(&w));
    let disk = on_disk(&w)?;
    assert!(disk.get("Pick 004").is_some_and(|e| e.0 == "Work"));
    assert!(disk.get("Pick 000").is_some_and(|e| e.0 != "Work"));
    // Onto the recycle bin, once there is one.
    choose(&mut w, &["Pick 000"])?;
    w.command(DELETE_ENTRY);
    wait(&mut w)?;
    choose(&mut w, &["Pick 005", "Pick 006"])?;
    let bin = w.folders.iter().position(|g| g.is_recycle_bin).ok_or("no bin")? + FIRST_GROUP;
    let from = line_of(&w, "Pick 005")?;
    let at = drag(&mut w, from, bin)?;
    assert_eq!(w.panes.drop_line(), Some(bin));
    up(&w, &[], at);
    run(&mut w)?;
    wait(&mut w)?;
    assert!(
        status(&w).starts_with("Entries moved to the recycle bin."),
        "{}",
        status(&w)
    );
    let disk = on_disk(&w)?;
    assert!(
        ["Pick 005", "Pick 006"]
            .iter()
            .all(|n| disk.get(*n).is_some_and(|e| e.2))
    );
    Ok(())
}

/// What ends a drag moves nothing, and a heading is no place to drop on.
#[test]
fn native_a_drag_that_ended_moves_nothing() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 4)?;
    // SAFETY: as above.
    unsafe { ShowWindow(w.root, SW_SHOWNOACTIVATE) };
    let names = ["Pick 001", "Pick 002"];
    choose(&mut w, &names)?;
    let from = line_of(&w, "Pick 001")?;
    let work = group_line(&w, "Work")?;
    // The right button: no drop, and no menu when it comes up over another list.
    let at = drag(&mut w, from, work)?;
    assert_eq!(w.panes.drop_line(), Some(work));
    w.entries.message(WM_RBUTTONDOWN, 3, at);
    assert!(!w.panes.dragging());
    w.entries.message(WM_RBUTTONUP, LEFT, at);
    up(&w, &[], at);
    let menus = QUEUE.with_borrow(|q| q.iter().any(|e| matches!(e.action, Action::Context(..))));
    assert!(!menus);
    run(&mut w)?;
    assert!(w.writing.is_none());
    assert_eq!(chosen(&w), names);
    // The next right click has its menu again.
    w.entries.message(WM_RBUTTONDOWN, 2, middle(w.entries, from));
    w.entries.message(WM_RBUTTONUP, 0, middle(w.entries, from));
    let menus = QUEUE.with_borrow_mut(|q| {
        let before = q.len();
        q.retain(|e| !matches!(e.action, Action::Context(..)));
        before - q.len()
    });
    assert_eq!(menus, 1);
    run(&mut w)?;
    // The heading "Groups" is above the root group, and is not the group.
    let at = drag(&mut w, from, work)?;
    up(&w, &[], at);
    run(&mut w)?;
    wait(&mut w)?;
    let there = group_line(&w, "Work")? - FIRST_GROUP;
    show_group(&mut w, there);
    choose(&mut w, &names)?;
    let from = line_of(&w, "Pick 001")?;
    let mut r = RECT::default();
    w.groups
        .message(LB_GETITEMRECT, FIRST_GROUP, (&raw mut r) as isize);
    let heading = place_in(r.left + px(40), r.top + px(4));
    assert_eq!(theme::line_at(w.groups.0, heading), Some(FIRST_GROUP));
    drag(&mut w, from, FIRST_GROUP)?;
    assert_eq!(w.panes.drop_line(), Some(FIRST_GROUP));
    w.panes.end_drag();
    let at = drag_to(&mut w, from, heading)?;
    assert!(w.panes.dragging() && w.panes.drop_line().is_none());
    up(&w, &[], at);
    run(&mut w)?;
    assert!(w.writing.is_none());
    // A lock lets go of the mouse.
    drag(&mut w, from, FIRST_GROUP)?;
    // SAFETY: a plain query of this thread.
    let held = || unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture() };
    assert!(held() == w.entries.0);
    w.lock();
    assert!(held().is_null() && !w.panes.dragging());
    assert_locked(&w);
    Ok(())
}

/// The last one taken out of the choice leaves none, and a new entry's form is not in the way
/// of the choice, nor the choice of the form.
#[test]
fn native_no_entry_and_the_form_beside_a_choice() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 4)?;
    let first = line_of(&w, "Pick 000")?;
    click(&mut w, &[], first)?;
    click(&mut w, &[VK_CONTROL], first)?;
    assert!(chosen(&w).is_empty() && w.head.get() == Head::None);
    let text = detail_text(&w);
    assert!(!text.contains("user"), "{text}");
    let names = ["Pick 001", "Pick 002"];
    choose(&mut w, &names)?;
    w.command(NEW);
    assert!(w.editing.is_some() && !shown(w.many.delete));
    w.command(DELETE_ENTRY);
    assert!(w.writing.is_none());
    w.command(DISCARD);
    assert!(w.editing.is_none() && w.head.get() == Head::Many);
    assert_eq!(chosen(&w), names);
    Ok(())
}

/// Choosing a thousand, and each action on them, from the command to the list on screen again.
#[test]
fn native_a_thousand_chosen_entries_are_quick() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 1_000)?;
    let mut took = Vec::new();
    let mut time = |what: &'static str, start: Instant| took.push((what, start.elapsed()));
    let start = Instant::now();
    press(&mut w, &[VK_CONTROL], VK_A)?;
    time("choose", start);
    assert!(listpick::count(w.entries) >= 1_000);
    let start = Instant::now();
    w.command(FAVORITE);
    wait(&mut w)?;
    time("favorite", start);
    assert!(listpick::count(w.entries) >= 1_000, "{}", status(&w));
    let start = Instant::now();
    w.command(DELETE_ENTRY);
    wait(&mut w)?;
    time("delete", start);
    assert_eq!(listpick::count(w.entries), 0, "{}", status(&w));
    for (what, took) in &took {
        assert!(*took < Duration::from_secs(20), "{what}: {took:?}");
    }
    Ok(())
}

/// Also in the dark, with the keyboard on a line that is not chosen, and with a group lit.
#[test]
fn native_several_entries_are_drawn() -> Result<(), Failed> {
    for dark in [false, true] {
        let dir = scratch()?;
        if dark {
            theme::pretend_dark();
        }
        let mut w = window_with(&dir, 12)?;
        // SAFETY: shows and draws a window of this thread.
        unsafe { ShowWindow(w.root, SW_SHOW) };
        w.entries.focus();
        choose(&mut w, &["Pick 001", "Pick 002", "Pick 005"])?;
        press(&mut w, &[VK_CONTROL], VK_DOWN)?;
        let from = line_of(&w, "Pick 002")?;
        let work = group_line(&w, "Work")?;
        for held in [false, true] {
            if held {
                drag(&mut w, from, work)?;
                assert_eq!(w.panes.drop_line(), Some(work));
            }
            let how = RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE | RDW_UPDATENOW;
            // SAFETY: as above.
            unsafe { assert_ne!(RedrawWindow(w.root, std::ptr::null(), null_mut(), how), 0) };
        }
        assert!(listpick::count(w.entries) == 3 && w.head.get() == Head::Many);
        w.panes.end_drag();
    }
    Ok(())
}

/// The controls are off while a save runs, and Windows takes the keyboard from them.
#[test]
fn native_the_keyboard_is_back_on_the_entries_after_a_save() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 5)?;
    // SAFETY: shows a window of this thread, which then has the focus of this thread.
    unsafe { ShowWindow(w.root, SW_SHOW) };
    w.entries.focus();
    let focus = || unsafe { GetFocus() };
    assert!(focus() == w.entries.0);
    choose(&mut w, &["Pick 001", "Pick 002"])?;
    press(&mut w, &[], VK_DELETE)?;
    assert!(focus() != w.entries.0, "off while it saves");
    wait(&mut w)?;
    assert!(
        status(&w).starts_with("Entries moved to the recycle bin."),
        "{}",
        status(&w)
    );
    assert!(focus() == w.entries.0);
    Ok(())
}

/// The list does not see the press on one of several chosen entries. With the keyboard still on the
/// groups, Del would delete the group and not the entry that is shown.
#[test]
fn native_a_press_on_a_chosen_entry_takes_the_keyboard() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_with(&dir, 5)?;
    // SAFETY: shows a window of this thread, which then has the focus of this thread.
    unsafe { ShowWindow(w.root, SW_SHOW) };
    choose(&mut w, &["Pick 001", "Pick 002", "Pick 003"])?;
    w.groups.focus();
    let focus = || unsafe { GetFocus() };
    assert!(focus() == w.groups.0 && chosen(&w).len() == 3);
    let line = line_of(&w, "Pick 002")?;
    click(&mut w, &[], line)?;
    assert!(focus() == w.entries.0);
    assert_eq!(chosen(&w), ["Pick 002"]);
    Ok(())
}

#[test]
fn native_an_older_file_is_asked_about_once_for_all_entries() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut w = window_on(&dir, "k3_aeskdf6000_salsa20_pw.kdbx", "older.kdbx")?;
    wait(&mut w)?;
    run(&mut w)?;
    let path = w.path.clone().ok_or("path")?;
    let before = std::fs::read(&path)?;
    let id = |w: &Window, i: usize| w.rows.get(i).map(|r| r.id.clone());
    let ids = [id(&w, 0).ok_or("row")?, id(&w, 1).ok_or("row")?];
    listpick::choose(w.entries, &[0, 1], None);
    w.command(ENTRY);
    for answer in [IDNO, IDYES] {
        let driver = drive("Upgrade on save", move |dialog| {
            // SAFETY: a message to a dialog of this process.
            unsafe { PostMessageW(dialog, WM_COMMAND, answer as usize, 0) };
        });
        w.command(FAVORITE);
        assert!(driver.join().unwrap_or(false));
        if answer == IDNO {
            assert!(w.writing.is_none() && status(&w) == "Upgrade cancelled.");
            assert!(std::fs::read(&path)? == before);
        }
    }
    wait(&mut w)?;
    assert!(status(&w).starts_with("Added to favorites."), "{}", status(&w));
    let saved = reopen(&path)?;
    assert!(!saved.info()?.needs_upgrade);
    for id in ids {
        assert!(fields::is_favorite(&saved.entry(id)?.tags));
    }
    Ok(())
}
