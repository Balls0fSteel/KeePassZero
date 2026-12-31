//! Tests of a program that stays without a window (`away.rs`), with the windows and helpers of
//! the tests in `ui.rs`. No icon is shown: `tray::PRETEND` says that there is one.
use super::*;
use crate::autostart;
use crate::single::{Answer, Ask, tests::send_to};
use crate::tray;

/// Keep running beside the clock, for the rest of this test.
fn stay() {
    let _ = settings::update(|s| {
        s.keep_running = true;
        s.keep_running_told = true;
    });
    tray::PRETEND.set(true);
}

fn close(windows: &mut Vec<Window>, at: usize) -> bool {
    if let Some(w) = windows.get(at) {
        send(w.root, Action::Close);
    }
    step(windows)
}

/// Ticks until `done`.
fn until(windows: &mut Vec<Window>, done: impl Fn(&[Window]) -> bool) -> Result<(), Failed> {
    let start = Instant::now();
    while !done(windows) {
        if start.elapsed() > Duration::from_secs(30) {
            return Err("timeout".into());
        }
        for w in windows.iter() {
            send(w.root, Action::Tick);
        }
        if !step(windows) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

fn show(w: &Window) {
    // SAFETY: a window of this thread, shown without taking the focus.
    unsafe { ShowWindow(w.root, SW_SHOWNA) };
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_the_last_window_hides_unlocked_locks_when_idle_and_comes_back() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut windows = vec![
        window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "a.kdbx")?,
        Window::create().ok_or("no Windows desktop")?,
    ];
    windows.iter().for_each(show);
    wait(&mut windows[0])?;
    let root = windows[0].root;
    stay();
    // One of several closes as ever.
    assert!(close(&mut windows, 1));
    assert_eq!(windows.len(), 1);
    assert!(away::visible(root));
    // The last one hides, and its database stays open for the browser.
    windows[0].pass.set("half typed");
    assert!(close(&mut windows, 0));
    assert!(!away::visible(root) && windows[0].vault.is_some());
    assert!(windows[0].pass.input().is_some_and(|t| t.is_empty()));
    // The second click of a double click on the X does not end the program.
    assert!(close(&mut windows, 0));
    assert_eq!(windows.len(), 1);
    // The normal rules go on: the idle time locks.
    windows[0].last = Instant::now() - session::IDLE;
    send(root, Action::Tick);
    assert!(step(&mut windows));
    assert_locked(&windows[0]);
    assert!(!away::visible(root));
    // It comes back in front, ready for the password.
    raise(root);
    assert!(step(&mut windows) && away::visible(root));
    // Without the setting the last window ends the program.
    let _ = settings::update(|s| s.keep_running = false);
    assert!(!close(&mut windows, 0));
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_a_typed_form_becomes_a_draft_and_an_untouched_one_goes_before_the_window_hides()
-> Result<(), Failed> {
    let dir = scratch()?;
    let mut windows = vec![window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "form.kdbx")?];
    windows[0].backups = Some(dir.0.join("backups"));
    show(&windows[0]);
    wait(&mut windows[0])?;
    let root = windows[0].root;
    stay();
    // Untouched: nothing to keep, nothing to lock.
    send(root, Action::Command(NEW));
    assert!(step(&mut windows) && windows[0].editing.is_some());
    assert!(close(&mut windows, 0));
    assert!(!away::visible(root) && windows[0].editing.is_none() && windows[0].vault.is_some());
    assert!(pending_copies(&dir).is_empty());
    // Typed: a draft and a lock, as closing does, and the window hides once that is on disk.
    raise(root);
    send(root, Action::Command(NEW));
    assert!(step(&mut windows));
    type_field(&windows[0], 0, "unsaved")?;
    assert!(close(&mut windows, 0));
    until(&mut windows, |w| !away::visible(w[0].root))?;
    assert_locked(&windows[0]);
    assert_eq!(pending_copies(&dir).len(), 1);
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_a_close_during_a_save_waits_and_a_refused_save_stays_in_sight() -> Result<(), Failed> {
    let dir = scratch()?;
    let mut windows = vec![window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "save.kdbx")?];
    windows[0].backups = Some(dir.0.join("backups"));
    show(&windows[0]);
    wait(&mut windows[0])?;
    let root = windows[0].root;
    stay();
    for (title, hides) in [("saved", true), ("refused", false)] {
        raise(root);
        windows[0].command(NEW);
        type_field(&windows[0], 0, title)?;
        // A result of its own, so that the save ends when this test says so.
        let (tx, rx) = mpsc::channel();
        if hides {
            windows[0].command(SAVE);
            assert!(windows[0].writing.is_some());
        } else {
            windows[0].writing = Some(rx);
        }
        assert!(close(&mut windows, 0));
        assert!(away::visible(root) && windows[0].leaving, "it waits for the save");
        if hides {
            until(&mut windows, |w| !w[0].leaving)?;
            assert!(!away::visible(root) && windows[0].vault.is_some());
        } else {
            tx.send(Err(Failure::Unstaged("No."))).map_err(|_| "send")?;
            until(&mut windows, |w| !w[0].leaving)?;
            assert!(away::visible(root) && windows[0].editing.is_some());
            assert!(status_has(&windows[0], "Your edit is still open"));
        }
    }
    assert!(pending_copies(&dir).is_empty());
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_quit_closes_every_window_keeps_the_reopen_list_and_a_refusal_keeps_the_program()
-> Result<(), Failed> {
    let dir = scratch()?;
    let mut windows = vec![
        window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "a.kdbx")?,
        window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "b.kdbx")?,
    ];
    wait_all(&mut windows)?;
    let _ = settings::update(|s| s.set_at_start(settings::AtStart::Reopen));
    record_open_databases();
    stay();
    // A draft that is only in memory: No to the question keeps its window, and the program.
    windows[1].emergency = Some(vec![1]);
    let no = drive("Unsaved draft", |dialog| {
        // SAFETY: a posted message to a dialog of this process.
        unsafe { PostMessageW(dialog, WM_COMMAND, IDNO as usize, 0) };
    });
    away::quit();
    assert!(step(&mut windows));
    assert!(no.join().unwrap_or(false));
    assert_eq!(windows.len(), 1);
    assert!(!SHUTTING_DOWN.get(), "the program goes on");
    windows[0].emergency = None;
    windows.push(window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "c.kdbx")?);
    assert_eq!(settings::current().reopen.len(), 2);
    away::quit();
    assert!(!step(&mut windows), "hidden or not, all windows are gone");
    assert_eq!(
        settings::current().reopen.len(),
        2,
        "both come back at the next start"
    );
    SHUTTING_DOWN.set(false);
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_a_second_start_uses_the_window_that_has_the_file_an_empty_one_or_a_new_one() -> Result<(), Failed> {
    let dir = scratch()?;
    let (a, b) = (dir.0.join("a.kdbx"), dir.0.join("b.kdbx"));
    for path in [&a, &b] {
        std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), path)?;
    }
    let mut windows = vec![Window::create().ok_or("no Windows desktop")?];
    let given = |windows: &mut Vec<Window>, path: &std::path::Path| {
        REQUESTS.with_borrow_mut(|r| r.push_back(Request::Given(path.to_path_buf())));
        step(windows)
    };
    assert!(given(&mut windows, &a));
    assert_eq!(windows.len(), 1, "the empty window took it");
    assert_eq!(windows[0].path.as_deref(), Some(a.as_path()));
    assert!(away::visible(windows[0].root));
    assert!(given(&mut windows, &b));
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[1].path.as_deref(), Some(b.as_path()));
    // Again: its window comes back, also from being hidden.
    // SAFETY: a window of this test.
    unsafe { ShowWindow(windows[0].root, SW_HIDE) };
    assert!(given(&mut windows, &a));
    assert!(windows.len() == 2 && away::visible(windows[0].root));
    // Checked like the argument of the program itself.
    for bad in [
        dir.0.join("gone.kdbx"),
        dir.0.clone(),
        r"\\pc\share\a.kdbx".into(),
    ] {
        assert!(given(&mut windows, &bad));
        assert_eq!(windows.len(), 2);
    }
    assert!(windows.iter().any(|w| status_has(w, "Use Open to select")));
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_a_window_that_is_about_to_go_stays_when_it_is_asked_for_again() -> Result<(), Failed> {
    let dir = scratch()?;
    let path = dir.0.join("a.kdbx");
    let mut windows = vec![window_on(&dir, "k40_aeskdf10_aes_pw.kdbx", "a.kdbx")?];
    show(&windows[0]);
    wait(&mut windows[0])?;
    let root = windows[0].root;
    stay();
    let refused = || Err(Failure::Stored("No."));
    // Closed during a save, which would hide it, or without the setting end the program.
    for keep in [true, false] {
        for by_file in [true, false] {
            let _ = settings::update(|s| s.keep_running = keep);
            let (tx, rx) = mpsc::channel();
            windows[0].writing = Some(rx);
            assert!(close(&mut windows, 0));
            assert!(windows[0].leaving == keep && windows[0].closing != keep);
            if by_file {
                REQUESTS.with_borrow_mut(|r| r.push_back(Request::Given(path.clone())));
            } else {
                raise(root);
            }
            assert!(step(&mut windows));
            assert!(!windows[0].leaving && !windows[0].closing);
            tx.send(refused()).map_err(|_| "send")?;
            until(&mut windows, |w| w[0].writing.is_none())?;
            assert!(windows.len() == 1 && away::visible(root));
            if windows[0].vault.is_none() {
                windows[0].pass.set("demopass");
                windows[0].start();
                wait(&mut windows[0])?;
            }
        }
    }
    // One that comes back from being hidden is ready for what is offered: Windows Hello, if that is on.
    windows[0].lock();
    windows[0].hello_offer = true;
    windows[0].layout();
    // SAFETY: a window of this test.
    unsafe { ShowWindow(root, SW_HIDE) };
    raise(root);
    assert!(step(&mut windows));
    // SAFETY: a plain query.
    assert_eq!(unsafe { GetFocus() }, windows[0].hello.0);
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_a_hidden_window_leaves_the_update_to_one_in_sight() -> Result<(), Failed> {
    let windows = [
        Window::create().ok_or("no Windows desktop")?,
        Window::create().ok_or("no Windows desktop")?,
    ];
    let _host = away::Host::create(None).ok_or("no host")?;
    show(&windows[1]);
    update::with(|s| s.by_hand = true);
    assert!(!away::may_tell(windows[0].root) && away::may_tell(windows[1].root));
    assert!(update::with(|s| s.by_hand));
    // SAFETY: a window of this test.
    unsafe { ShowWindow(windows[1].root, SW_HIDE) };
    // Nobody is there to read the answer.
    assert!(away::may_tell(windows[0].root) && !update::with(|s| s.by_hand));
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn native_a_quit_chosen_in_the_middle_of_a_step_is_not_forgotten() -> Result<(), Failed> {
    let mut windows = vec![Window::create().ok_or("no Windows desktop")?];
    show(&windows[0]);
    stay();
    away::quit();
    // The end of the step that was running: nobody was asked yet.
    away::quit_refused(&windows);
    assert!(!step(&mut windows), "the program ends and does not hide");
    SHUTTING_DOWN.set(false);
    Ok(())
}

#[test]
fn native_a_lock_does_not_wait_for_the_menu_of_the_icon() -> Result<(), Failed> {
    let w = Window::create().ok_or("no Windows desktop")?;
    let host = away::Host::create(None).ok_or("no host")?;
    // Closes the menu in the end, so that a failure does not hang.
    // SAFETY: a plain query.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let (tx, rx) = mpsc::channel::<()>();
    let end = std::thread::spawn(move || {
        if rx.recv_timeout(Duration::from_secs(5)).is_err() {
            // SAFETY: a plain message to a window of this process, or to none.
            unsafe {
                let mut info = GUITHREADINFO {
                    cbSize: size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                GetGUIThreadInfo(thread, &mut info);
                SendMessageW(info.hwndMenuOwner, WM_CANCELMODE, 0, 0);
            }
        }
    });
    crate::modal::request_lock();
    let start = Instant::now();
    away::menu(host.window(), 50, 50);
    let took = start.elapsed();
    let _ = tx.send(());
    let _ = end.join();
    crate::modal::clear();
    drop(w);
    assert!(took < Duration::from_secs(4), "it was open for {took:?}");
    Ok(())
}

/// The message goes through Windows to another thread, as it does to another process.
#[test]
#[allow(clippy::indexing_slicing)]
fn native_a_second_start_reaches_the_program_and_nothing_else_is_taken() -> Result<(), Failed> {
    let dir = scratch()?;
    let path = dir.0.join("a.kdbx");
    std::fs::copy(fixture("k40_aeskdf10_aes_pw.kdbx"), &path)?;
    let mut windows = vec![Window::create().ok_or("no Windows desktop")?];
    let root = windows[0].root;
    let name = format!("VaultBadger-host-{}", std::process::id());
    let host = away::Host::create(Some(&name)).ok_or("no host")?;
    let answers = |windows: &mut Vec<Window>, ask: Ask| -> Result<_, Failed> {
        let name = name.clone();
        let start = std::thread::spawn(move || send_to(&name, &ask));
        while !start.is_finished() {
            pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(step(windows));
        start.join().map_err(|_| "sender".into())
    };
    assert_eq!(answers(&mut windows, Ask::Stay)?, Some(Answer::Taken));
    assert!(!away::visible(root), "a start with only the icon shows nothing");
    assert_eq!(answers(&mut windows, Ask::Show)?, Some(Answer::Taken));
    assert!(away::visible(root));
    let file = Ask::from_argument(Some(path.as_os_str()));
    assert_eq!(answers(&mut windows, file.clone())?, Some(Answer::Taken));
    assert_eq!(windows[0].path.as_deref(), Some(path.as_path()));
    // Not a request: no answer, and nothing happens.
    assert_eq!(answers(&mut windows, Ask::File(Vec::new()))?, None);
    // While it closes for an update nothing may start or open a window.
    update::with(|s| s.closing = true);
    assert_eq!(answers_only(&name, file.clone())?, Some(Answer::Updating));
    update::with(|s| s.closing = false);
    away::quit();
    assert_eq!(answers_only(&name, file)?, Some(Answer::Ending));
    assert!(REQUESTS.with_borrow(VecDeque::is_empty));
    assert!(!step(&mut windows));
    SHUTTING_DOWN.set(false);
    drop(host);
    Ok(())
}

/// As a second start, without a step of the loop after it.
fn answers_only(name: &str, ask: Ask) -> Result<Option<Answer>, Failed> {
    let name = name.to_owned();
    let start = std::thread::spawn(move || send_to(&name, &ask));
    while !start.is_finished() {
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    start.join().map_err(|_| "sender".into())
}

/// Let messages that other threads sent arrive.
fn pump() {
    let mut msg = MSG::default();
    // SAFETY: looks at the queue of this thread and takes nothing out.
    unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE) };
}

/// Settings opens, `clicks` are pressed by their place in the form, and Save.
fn save_settings(w: &mut Window, clicks: Vec<usize>) -> Result<(), Failed> {
    let driver = drive("Settings", move |dialog| {
        // SAFETY: messages to a dialog of this process.
        unsafe {
            for item in clicks {
                SendMessageW(GetDlgItem(dialog, 2000 + item as i32), BM_CLICK, 0, 0);
            }
            PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
        }
    });
    w.command(SETTINGS);
    if driver.join().unwrap_or(false) {
        Ok(())
    } else {
        Err("no Settings".into())
    }
}

#[test]
fn native_the_two_switches_in_settings_move_together() -> Result<(), Failed> {
    use autostart::{State, tests as registry};
    let [.., keep, start] = settings::PLACES;
    let mut w = Window::create().ok_or("no Windows desktop")?;
    assert!(!settings::current().keep_running);
    save_settings(&mut w, vec![start])?;
    assert!(settings::current().keep_running, "the start turned the icon on");
    assert_eq!(registry::ASKED.take(), Some(true));
    registry::FOUND.set(State::On);
    save_settings(&mut w, vec![])?;
    assert_eq!(registry::ASKED.take(), None, "nothing changed");
    save_settings(&mut w, vec![keep])?;
    assert!(!settings::current().keep_running);
    assert_eq!(
        registry::ASKED.take(),
        Some(false),
        "without the icon no hidden start"
    );
    // Greyed out: what Windows turned off, and the Store edition.
    for state in [State::Disabled, State::Store] {
        assert!(matches!(
            settings::start_item(state),
            crate::form::Item::Unavailable(why) if why.starts_with("Start with Windows: ")
        ));
    }
    Ok(())
}
