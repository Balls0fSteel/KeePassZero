use super::screen::Hit;
use super::theme::{Colors, Theme};
use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use std::path::Path;

const MONO: Theme = Theme {
    colors: Colors::None,
    ascii: false,
    dark: true,
};
/// The line of the recycle bin in the sidebar.
const BIN: usize = 5;
const COLORS: Theme = Theme {
    colors: Colors::Basic,
    ..MONO
};

fn sample() -> App {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/k40_aeskdf10_aes_pw.kdbx");
    App::new(file.join("unavailable"), file.to_str().unwrap_or_default(), "")
}

fn send(app: &mut App, key: char) {
    app.key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::empty()));
}

#[test]
fn cancelled_unlock_does_not_reopen() {
    let mut a = sample();
    a.input(None, Some("demopass"));
    a.unlock();
    while a.job.as_ref().is_some_and(|job| !job.is_finished()) {
        std::thread::yield_now();
    }
    a.lock();
    a.finish();
    assert!(a.page == Page::Login && a.reader.is_none());
}

#[test]
fn encryption_failure_drops_the_editor_and_locks_the_vault() -> Result<(), &'static str> {
    let mut a = sample();
    a.input(None, Some("demopass"));
    a.unlock();
    a.finish();
    let vault = a.reader.as_ref().ok_or("missing reader")?.vault.clone();
    send(&mut a, 'e');
    send(&mut a, 'x');
    assert!(a.form.as_ref().is_some_and(Form::dirty));
    a.page = Page::Waiting;
    a.job = Some(std::thread::spawn(|| {
        Outcome::Save(Err(Failure::Lock(saving::ENCRYPT)), None)
    }));
    a.finish();
    assert!(a.page == Page::Login && a.reader.is_none() && a.form.is_none() && vault.is_locked());
    assert!(a.failed && a.message == saving::ENCRYPT);
    Ok(())
}

#[test]
fn a_terminal_without_colours_still_shows_the_choice() {
    let mut a = App::new(PathBuf::new(), "demo.kdbx", "");
    for page in [Page::Login, Page::Help, Page::Recovery] {
        a.page = page;
        for (w, h) in [(28, 9), (80, 24), (120, 40)] {
            let frame = view::draw_with(&a, w, h, MONO).0;
            for style in frame.split("\x1b[0;").skip(1) {
                let style = style.split('m').next().unwrap_or_default();
                // Bold, faint, underlined and reversed, and nothing with a colour.
                assert!(style.split(';').all(|s| ["0", "1", "2", "4", "7"].contains(&s)));
            }
        }
    }
    // Every line of the help page can be reached.
    // At any width: the last lines of the page show at the end of the scrolling.
    a.page = Page::Help;
    for width in 28..160 {
        a.scroll = usize::MAX;
        let end = view::draw_with(&a, width, 24, MONO).0;
        a.scroll = view::help_length(&a, width) - 1;
        assert!(*view::draw_with(&a, width, 24, MONO).0 == *end, "{width}");
    }
    assert!(
        view::help_length(&a, 28) > view::help_length(&a, 80)
            && view::help_length(&a, 80) > view::help_length(&a, 120)
    );
}

#[test]
fn rendering_masks_input_and_replaces_terminal_controls() {
    let mut a = App::new(PathBuf::new(), "x\x1b]52;bad\x07\u{202e}", "key");
    a.input(None, Some("not-for-display"));
    for (w, h) in [(0, 0), (28, 9), (80, 24), (120, 60)] {
        let frame = view::draw_with(&a, w, h, COLORS).0;
        assert!(
            !frame.contains("not-for-display")
                && !frame.contains("\x1b]")
                && !frame.contains(['\x07', '\u{202e}'])
        );
        if w >= 28 {
            assert!(frame.contains("********"));
        }
    }
}

#[test]
fn input_moves_on_unicode_boundaries_and_rejects_bad_paste() {
    let mut input = Input::from("é界");
    let press = |key| KeyEvent::new(key, KeyModifiers::empty());
    input.key(press(KeyCode::Left), false);
    input.key(press(KeyCode::Backspace), false);
    assert!(input.before() == "e" && input.after() == "界");
    assert!(!input.insert("unsafe\x1b[2J", true));
    assert!(!input.insert("a\nb", false));
    assert!(!input.insert(&"a".repeat(1024 * 1024), false));
    assert!(input.insert("\n", true));
    assert!(input.value.as_str() == "e\n界");
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("kpz-tui-test-{:016x}", u64::from_be_bytes(b)));
        let _ = std::fs::create_dir(&dir);
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Test = Result<(), Box<dyn std::error::Error>>;

/// An unlocked copy of a fixture.
fn open(dir: &TempDir, fixture: &str, password: &str) -> Result<App, Box<dyn std::error::Error>> {
    let db = dir.0.join("db.kdbx");
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    std::fs::copy(from.join(fixture), &db)?;
    let mut a = App::new(dir.0.join("state"), db.to_str().ok_or("path")?, "");
    a.input(None, Some(password));
    a.unlock();
    a.finish();
    assert!(a.page == Page::Entries, "not unlocked");
    Ok(a)
}

fn press(a: &mut App, code: KeyCode) {
    a.key(KeyEvent::new(code, KeyModifiers::empty()));
}
fn control(a: &mut App, ch: char) {
    a.key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL));
}
/// Save what is asked or under way.
fn done(a: &mut App) {
    a.finish();
    assert!(a.message.starts_with("Saved") || a.page == Page::Waiting);
}
fn frame(a: &App) -> String {
    view::draw_with(a, 120, 40, COLORS).0.to_string()
}
const FAST: &str = "k40_aeskdf10_aes_pw.kdbx";

#[test]
fn deletes_ask_and_undo_brings_the_entry_back() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    let file = std::fs::read(dir.0.join("db.kdbx"))?;
    send(&mut a, 'd');
    assert!(a.page == Page::Confirm && a.job.is_none());
    send(&mut a, 'n');
    assert!(a.page == Page::Entries && std::fs::read(dir.0.join("db.kdbx"))? == file);
    send(&mut a, 'd');
    send(&mut a, 'y');
    done(&mut a);
    assert!(a.hits.is_empty());
    send(&mut a, 'u');
    assert!(a.page == Page::Confirm && frame(&a).contains("Delete entry"));
    send(&mut a, 'y');
    done(&mut a);
    assert!(a.hits.len() == 1);
    send(&mut a, 'U');
    send(&mut a, 'y');
    done(&mut a);
    // In the bin it cannot be edited, but moved out.
    a.group = BIN;
    a.filter();
    assert!(a.hits.len() == 1);
    send(&mut a, 'e');
    assert!(a.page == Page::Entries && a.message.contains("recycle bin"));
    send(&mut a, 'm');
    assert!(a.page == Page::List);
    press(&mut a, KeyCode::Enter);
    done(&mut a);
    a.group = 0;
    a.filter();
    assert!(a.hits.len() == 1);
    // From the bin it goes for good, and emptying says how much.
    send(&mut a, 'd');
    send(&mut a, 'y');
    done(&mut a);
    send(&mut a, 'E');
    assert!(a.page == Page::Confirm && frame(&a).contains("for good"));
    send(&mut a, 'y');
    done(&mut a);
    a.group = BIN;
    a.filter();
    assert!(a.hits.is_empty());
    Ok(())
}

#[test]
fn a_form_edits_tags_expiry_and_custom_fields() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, 'e');
    let go = |a: &mut App, name: &str| {
        if let Some(f) = &mut a.form {
            f.focus = f.fields.iter().position(|x| x.name == name).unwrap_or(usize::MAX);
        }
    };
    go(&mut a, "Tags");
    a.input(None, Some("work; Work;home"));
    go(&mut a, "Expires");
    a.input(None, Some("soon"));
    control(&mut a, 's');
    assert!(a.page == Page::Edit && a.message.contains("YYYY-MM-DD"));
    control(&mut a, 'u');
    a.input(None, Some("2031-02-03"));
    control(&mut a, 'n');
    assert!(a.page == Page::Sheet);
    a.input(None, Some("Password"));
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Sheet, "a standard name is refused");
    control(&mut a, 'u');
    a.input(None, Some("Door"));
    press(&mut a, KeyCode::Tab);
    send(&mut a, ' ');
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Edit);
    control(&mut a, 'g');
    assert!(a.page == Page::Sheet);
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Edit);
    let made = a
        .form
        .as_mut()
        .and_then(|f| f.focused())
        .ok_or("field")?
        .input
        .value
        .clone();
    assert!(made.len() == 20 && !frame(&a).contains(made.as_str()));
    control(&mut a, 's');
    done(&mut a);
    let id = a.row().ok_or("row")?.id.clone();
    let vault = a.reader.as_ref().ok_or("reader")?.vault.clone();
    let e = vault.entry(id.clone())?;
    assert!(e.tags == ["work", "home"] && e.expires_at == Some(1_927_843_200));
    assert!(e.fields.iter().any(|f| f.name == "Door" && f.protected));
    assert!(vault.reveal(id.clone(), "Door".into())? == made.as_bytes());
    // Unprotect it, then remove it.
    send(&mut a, 'e');
    go(&mut a, "Door");
    control(&mut a, 't');
    control(&mut a, 's');
    done(&mut a);
    let door = |a: &App| -> Option<kpz_ffi::FieldInfo> {
        let e = a.reader.as_ref()?.vault.entry(a.row()?.id.clone()).ok()?;
        e.fields.into_iter().find(|f| f.name == "Door")
    };
    assert!(door(&a).is_some_and(|f| !f.protected && f.value.as_deref() == Some(made.as_str())));
    send(&mut a, 'e');
    go(&mut a, "Door");
    control(&mut a, 'd');
    control(&mut a, 's');
    done(&mut a);
    assert!(door(&a).is_none());
    Ok(())
}

#[test]
fn editing_a_web_address_keeps_the_password_in_it() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    let go = |a: &mut App, name: &str| {
        if let Some(f) = &mut a.form {
            f.focus = f.fields.iter().position(|x| x.name == name).unwrap_or(usize::MAX);
        }
    };
    let full = "https://bob:s3cret@nas.example/x"; // made up; privacy-check: allow
    send(&mut a, 'e');
    go(&mut a, "URL");
    control(&mut a, 'u');
    a.input(None, Some(full));
    control(&mut a, 's');
    done(&mut a);
    send(&mut a, 'e');
    go(&mut a, "URL");
    press(&mut a, KeyCode::End);
    a.input(None, Some("1"));
    control(&mut a, 's');
    done(&mut a);
    let id = a.row().ok_or("row")?.id.clone();
    let vault = a.reader.as_ref().ok_or("reader")?.vault.clone();
    assert!(vault.reveal(id, "URL".into())? == format!("{full}1").into_bytes());
    Ok(())
}

#[test]
fn favorites_search_and_lists_of_an_entry() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, 'f');
    done(&mut a);
    a.group = 1;
    a.filter();
    assert!(a.hits.len() == 1 && frame(&a).contains("★"));
    send(&mut a, 'f');
    done(&mut a);
    assert!(a.hits.is_empty());
    a.group = 0;
    a.filter();
    send(&mut a, 'e');
    if let Some(f) = &mut a.form {
        f.focus = 4;
    }
    a.input(None, Some("only in the notes"));
    control(&mut a, 's');
    done(&mut a);
    send(&mut a, '/');
    a.input(None, Some("the notes"));
    assert!(a.hits.len() == 1);
    a.input(None, Some("x"));
    assert!(a.hits.is_empty());
    press(&mut a, KeyCode::Esc);

    // Attachments: add, save a copy that replaces nothing, remove.
    let from = dir.0.join("in.bin");
    std::fs::write(&from, b"attached bytes")?;
    send(&mut a, 'a');
    send(&mut a, 'a');
    a.input(None, from.to_str());
    press(&mut a, KeyCode::Enter);
    done(&mut a);
    assert!(a.page == Page::List && frame(&a).contains("in.bin"));
    press(&mut a, KeyCode::Enter);
    control(&mut a, 'u');
    a.input(None, from.to_str());
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Sheet && a.message.contains("exists"));
    let to = dir.0.join("out.bin");
    control(&mut a, 'u');
    a.input(None, to.to_str());
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Confirm && !to.exists());
    send(&mut a, 'y');
    assert!(a.page == Page::List && std::fs::read(&to)? == b"attached bytes");
    send(&mut a, 'd');
    send(&mut a, 'y');
    done(&mut a);
    assert!(a.list.as_ref().is_some_and(|l| l.items.is_empty()));
    press(&mut a, KeyCode::Esc);

    // Setting up a code, and taking it away again.
    send(&mut a, 'o');
    a.input(None, Some("nonsense"));
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Sheet && !a.message.contains("nonsense"));
    control(&mut a, 'u');
    a.input(None, Some("GEZDGNBVGY3TQOJQ"));
    press(&mut a, KeyCode::Enter);
    done(&mut a);
    assert!(a.row().is_some_and(|e| e.has_otp));
    send(&mut a, 'o');
    press(&mut a, KeyCode::Right);
    press(&mut a, KeyCode::Enter);
    send(&mut a, 'y');
    done(&mut a);
    assert!(a.row().is_some_and(|e| !e.has_otp));
    Ok(())
}

#[test]
fn history_restores_and_deletes_after_a_question() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, "k40_argon2d64m_aes_pw_totp.kdbx", "test")?;
    send(&mut a, 'h');
    let count = |a: &App| a.list.as_ref().map_or(0, |l| l.items.len());
    let before = count(&a);
    assert!(before == 2);
    send(&mut a, 'r');
    assert!(a.page == Page::Confirm);
    send(&mut a, 'y');
    done(&mut a);
    assert!(a.page == Page::List && count(&a) == before + 1);
    send(&mut a, 'd');
    send(&mut a, 'n');
    assert!(a.page == Page::List && count(&a) == before + 1);
    send(&mut a, 'd');
    send(&mut a, 'y');
    done(&mut a);
    assert!(count(&a) == before);
    Ok(())
}

#[test]
fn copies_are_cleared_at_lock_and_never_drawn() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, 'c');
    assert!(a.page == Page::List);
    if clip::here() {
        press(&mut a, KeyCode::Enter);
        assert!(a.copied.is_some() && a.outgoing.as_ref().is_some_and(|(_, value)| *value));
        assert!(!frame(&a).contains("\x1b]"));
        a.lock();
        assert!(a.copied.is_none());
        assert!(
            a.outgoing
                .is_some_and(|(s, value)| !value && s == clip::clearing())
        );
    }
    Ok(())
}

#[test]
fn a_new_database_key_settings_and_transfer() -> Test {
    let dir = TempDir::new();
    let db = dir.0.join("new.kdbx");
    let key = dir.0.join("new.keyx");
    let mut a = App::new(dir.0.join("state"), "", "");
    let fill = |a: &mut App, at: usize, text: Option<&str>| {
        if let Some(sheet) = &mut a.sheet {
            sheet.focus = at;
        }
        a.input(None, text);
    };
    control(&mut a, 'n');
    fill(&mut a, 0, db.to_str());
    fill(&mut a, 2, Some("first-pass"));
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Sheet && !db.exists(), "the passwords differ");
    fill(&mut a, 3, Some("first-pass"));
    assert!(!frame(&a).contains("first-pass"));
    press(&mut a, KeyCode::Enter);
    a.finish();
    assert!(a.page == Page::Entries && db.exists() && a.sheet.is_none());

    send(&mut a, 'S');
    fill(&mut a, 4, Some("0"));
    press(&mut a, KeyCode::Enter);
    done(&mut a);
    let settings = a.reader.as_ref().ok_or("reader")?.vault.database_settings()?;
    assert!(settings.history_max_items == 100);

    let csv = dir.0.join("in.csv");
    std::fs::write(
        &csv,
        "name,url,username,password\nShop,,ann,made-up-one\nBank,,bob,made-up-one\n",
    )?;
    send(&mut a, 'i');
    fill(&mut a, 0, csv.to_str());
    press(&mut a, KeyCode::Enter);
    a.finish();
    assert!(a.page == Page::Confirm && a.job.is_none());
    send(&mut a, 'y');
    done(&mut a);
    assert!(a.hits.len() == 2);

    send(&mut a, 'w');
    a.finish();
    assert!(a.page == Page::List && frame(&a).contains("Reused password"));
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Detail);

    let out = dir.0.join("out.csv");
    send(&mut a, 'X');
    fill(&mut a, 0, out.to_str());
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Confirm && !out.exists());
    send(&mut a, 'y');
    assert!(a.page == Page::Detail && std::fs::read_to_string(&out)?.contains("made-up-one"));

    send(&mut a, 'K');
    fill(&mut a, 0, Some("second-pass"));
    fill(&mut a, 1, Some("second-pass"));
    if let Some(sheet) = &mut a.sheet {
        sheet.focus = 2;
        sheet.turn(false);
    }
    fill(&mut a, 3, key.to_str());
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Confirm && !key.exists());
    send(&mut a, 'y');
    done(&mut a);
    assert!(key.exists());
    a.lock();
    a.input(None, Some("second-pass"));
    a.unlock();
    a.finish();
    assert!(a.page == Page::Entries && a.hits.len() == 2);
    Ok(())
}

#[test]
fn a_recovery_copy_can_be_read_but_not_changed() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    a.recovery = true;
    for ch in "eyfodmuUEiKSngr".chars() {
        send(&mut a, ch);
        assert!(a.page == Page::Entries && a.job.is_none() && a.message.starts_with("Read only"));
    }
    send(&mut a, 'a');
    send(&mut a, 'a');
    assert!(a.page == Page::List && a.message.starts_with("Read only"));
    Ok(())
}

#[test]
fn a_weak_key_derivation_is_warned_about_once() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, 'S');
    if let Some(sheet) = &mut a.sheet {
        sheet.focus = 9;
    }
    control(&mut a, 'u');
    a.input(None, Some("20000"));
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Sheet && a.job.is_none() && a.message.contains("again"));
    press(&mut a, KeyCode::Enter);
    done(&mut a);
    let info = a.reader.as_ref().ok_or("reader")?.vault.info()?;
    assert!(info.kdf == kpz_ffi::KdfSettings::AesKdf { rounds: 20_000 });
    Ok(())
}

#[test]
fn locking_wipes_every_page_and_keeps_a_draft_of_a_form() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    for ch in "chaowSKiXdu".chars() {
        send(&mut a, ch);
        a.lock();
        a.finish();
        assert!(a.page == Page::Login && a.reader.is_none() && a.list.is_none());
        assert!(a.sheet.is_none() && a.question.is_none() && a.hits.is_empty());
        a.input(None, Some("demopass"));
        a.unlock();
        a.finish();
    }
    send(&mut a, 'e');
    a.input(None, Some("changed"));
    control(&mut a, 'g');
    control(&mut a, 'n');
    assert!(a.page == Page::Sheet);
    a.lock();
    a.finish();
    assert!(a.message == saving::DRAFT && a.form.is_none() && !a.failed);
    Ok(())
}

/// Put `text` in line `at` of the open sheet.
fn fill(a: &mut App, at: usize, text: &str) {
    if let Some(sheet) = &mut a.sheet {
        sheet.focus = at;
    }
    control(a, 'u');
    a.input(None, Some(text));
}

/// Choose an option of line `at`, some steps to the right.
fn turn(a: &mut App, at: usize, steps: usize) {
    if let Some(sheet) = &mut a.sheet {
        sheet.focus = at;
        for _ in 0..steps {
            sheet.turn(true);
        }
    }
}

fn unlock(a: &mut App, password: &str) -> bool {
    a.lock();
    a.input(None, Some(password));
    a.unlock();
    a.finish();
    a.page == Page::Entries
}

/// Give the open database this password and a new key file.
fn add_key_file(a: &mut App, password: &str, key: &Path) -> Test {
    send(a, 'K');
    fill(a, 0, password);
    fill(a, 1, password);
    turn(a, 2, 2);
    fill(a, 3, key.to_str().ok_or("path")?);
    press(a, KeyCode::Enter);
    assert!(a.page == Page::Confirm);
    send(a, 'y');
    a.finish();
    Ok(())
}

#[test]
fn a_failed_key_change_leaves_the_key_file_field_alone() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    // Another writer holds the folder, so the save is not confirmed and the app locks.
    let folder = std::fs::read_dir(dir.0.join("state"))?.next().ok_or("folder")??;
    let guard = std::fs::File::open(folder.path())?;
    guard.try_lock()?;
    add_key_file(&mut a, "second-pass", &dir.0.join("new.keyx"))?;
    assert!(a.page == Page::Login && a.failed && a.login[1].value.is_empty());
    drop(guard);
    assert!(unlock(&mut a, "demopass"));
    send(&mut a, 'f');
    done(&mut a);
    assert!(a.login[1].value.is_empty() && unlock(&mut a, "demopass"));
    Ok(())
}

#[test]
fn a_key_change_that_ends_after_the_lock_counts_for_its_own_database() -> Test {
    for other in [false, true] {
        let dir = TempDir::new();
        let mut a = open(&dir, FAST, "demopass")?;
        let key = dir.0.join("new.keyx");
        send(&mut a, 'K');
        fill(&mut a, 0, "second-pass");
        fill(&mut a, 1, "second-pass");
        turn(&mut a, 2, 2);
        fill(&mut a, 3, key.to_str().ok_or("path")?);
        press(&mut a, KeyCode::Enter);
        send(&mut a, 'y');
        a.lock();
        if other {
            a.login[0] = Input::from("another.kdbx");
        }
        a.finish();
        assert!(a.page == Page::Login && a.login[1].value.is_empty() == other);
        assert!(other || unlock(&mut a, "second-pass"));
    }
    Ok(())
}

#[test]
fn a_new_password_keeps_the_key_file_unless_it_is_taken_away() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    add_key_file(&mut a, "second-pass", &dir.0.join("new.keyx"))?;
    done(&mut a);
    send(&mut a, 'K');
    fill(&mut a, 0, "third-pass");
    fill(&mut a, 1, "third-pass");
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Confirm && !frame(&a).contains("Stop using"));
    send(&mut a, 'y');
    done(&mut a);
    let key = a.login[1].value.to_string();
    assert!(!key.is_empty() && unlock(&mut a, "third-pass"));
    a.login[1].clear();
    assert!(!unlock(&mut a, "third-pass"));
    a.login[1] = Input::from(&key);
    assert!(unlock(&mut a, "third-pass"));

    send(&mut a, 'K');
    fill(&mut a, 0, "fourth-pass");
    fill(&mut a, 1, "fourth-pass");
    turn(&mut a, 2, 2);
    press(&mut a, KeyCode::Enter);
    let shown = frame(&a);
    assert!(shown.contains("Stop using the key file?") && shown.contains("password alone opens"));
    send(&mut a, 'n');
    assert!(a.page == Page::Sheet && a.job.is_none());
    press(&mut a, KeyCode::Enter);
    send(&mut a, 'y');
    done(&mut a);
    assert!(a.login[1].value.is_empty() && unlock(&mut a, "fourth-pass"));
    Ok(())
}

#[test]
fn no_password_is_a_question() -> Test {
    let dir = TempDir::new();
    let db = dir.0.join("new.kdbx");
    let mut a = App::new(dir.0.join("state"), "", "");
    control(&mut a, 'n');
    fill(&mut a, 0, db.to_str().ok_or("path")?);
    turn(&mut a, 4, 2);
    fill(&mut a, 5, dir.0.join("new.keyx").to_str().ok_or("path")?);
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Confirm && frame(&a).contains("Use no password?"));
    send(&mut a, 'n');
    assert!(a.page == Page::Sheet && a.job.is_none() && !db.exists());
    press(&mut a, KeyCode::Enter);
    send(&mut a, 'y');
    a.finish();
    assert!(a.page == Page::Entries && db.exists() && unlock(&mut a, ""));

    // The same for a changed key. With a password there is no such question.
    send(&mut a, 'K');
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Confirm && frame(&a).contains("Use no password?"));
    send(&mut a, 'n');
    fill(&mut a, 0, "some-pass");
    fill(&mut a, 1, "some-pass");
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Confirm && !frame(&a).contains("Use no password?"));
    a.lock();
    assert!(a.question.is_none());
    Ok(())
}

#[test]
fn a_paste_into_notes_takes_every_line_end() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, 'e');
    if let Some(f) = &mut a.form {
        f.focus = f.fields.iter().position(|x| x.name == "Notes").ok_or("notes")?;
    }
    control(&mut a, 'u');
    a.input(None, Some("one\rtwo\r\nthree\nfour\r\rfive"));
    let field = a.form.as_mut().and_then(Form::focused).ok_or("field")?;
    assert!(*field.input.value == "one\ntwo\nthree\nfour\n\nfive" && a.message.is_empty());
    // A line without line ends still refuses them.
    if let Some(f) = &mut a.form {
        f.focus = 0;
    }
    a.input(None, Some("one\rtwo"));
    assert!(a.message.starts_with("Input rejected"));
    Ok(())
}

/// Another program renames the only entry, and `a` starts to look at the file.
fn change_outside(dir: &TempDir, a: &mut App, title: &str) -> Test {
    let db = dir.0.join("db.kdbx");
    let mut b = App::new(dir.0.join("other"), db.to_str().ok_or("path")?, "");
    assert!(unlock(&mut b, "demopass"));
    send(&mut b, 'e');
    control(&mut b, 'u');
    b.input(None, Some(title));
    control(&mut b, 's');
    done(&mut b);
    let start = Instant::now();
    while !a.poll_sync() {
        assert!(start.elapsed() < Duration::from_secs(60), "no check");
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

#[test]
fn a_check_of_the_file_leaves_the_page_and_the_keys_alone() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, '/');
    change_outside(&dir, &mut a, "outside one")?;
    assert!(a.page == Page::Search && a.job.is_some());
    for ch in "outside".chars() {
        send(&mut a, ch);
    }
    assert!(*a.query.value == "outside");
    a.finish();
    assert!(a.page == Page::Search && *a.query.value == "outside" && a.hits.len() == 1);

    // Esc is Back, not Lock, and what saves or needs a worker waits.
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::Enter);
    change_outside(&dir, &mut a, "outside two")?;
    assert!(a.page == Page::Detail);
    for ch in "eyfodmuUEiKSngrw".chars() {
        send(&mut a, ch);
        assert!(a.page == Page::Detail && a.message.contains("Try again"));
        assert!(a.form.is_none() && a.sheet.is_none() && a.list.is_none());
    }
    press(&mut a, KeyCode::Esc);
    assert!(a.page == Page::Entries && a.reader.is_some());
    // A list opened meanwhile shows the new state.
    send(&mut a, 'c');
    assert!(a.page == Page::List && !frame(&a).contains("outside two"));
    a.finish();
    assert!(a.page == Page::List && frame(&a).contains("outside two"));
    press(&mut a, KeyCode::Esc);
    send(&mut a, 'e');
    assert!(a.page == Page::Edit);
    press(&mut a, KeyCode::Esc);

    // Locking wins over a check that is still running.
    change_outside(&dir, &mut a, "outside three")?;
    a.lock();
    a.finish();
    assert!(a.page == Page::Login && a.reader.is_none() && a.message == "Locked");
    Ok(())
}

#[test]
fn a_check_that_loses_the_entry_closes_its_list() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    let db = dir.0.join("db.kdbx");
    let mut b = App::new(dir.0.join("other"), db.to_str().ok_or("path")?, "");
    assert!(unlock(&mut b, "demopass"));
    press(&mut a, KeyCode::Enter);
    send(&mut b, 'd');
    send(&mut b, 'y');
    done(&mut b);
    let start = Instant::now();
    while !a.poll_sync() {
        assert!(start.elapsed() < Duration::from_secs(60), "no check");
        std::thread::sleep(Duration::from_millis(50));
    }
    send(&mut a, 'h');
    assert!(a.page == Page::List);
    a.finish();
    assert!(a.page == Page::Entries && a.list.is_none() && a.back == Page::Entries && a.hits.is_empty());
    Ok(())
}

/// The words of a frame as they read: without styles, a space where the cursor moved.
fn read(frame: &str) -> String {
    let mut text = String::new();
    let mut parts = frame.split('\x1b');
    text.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let Some(end) = part.find(|c: char| c.is_ascii_alphabetic()) else {
            continue;
        };
        if part.get(end..=end) == Some("H") {
            text.push(' ');
        }
        text.push_str(part.get(end + 1..).unwrap_or_default());
    }
    text
}

fn titles(a: &App) -> Vec<String> {
    a.hits
        .iter()
        .map(|e| e.title.clone().unwrap_or_default())
        .collect()
}

/// The demo entries of a CSV, in a new copy of the fixture.
fn with_entries(dir: &TempDir) -> Result<App, Box<dyn std::error::Error>> {
    let mut a = open(dir, FAST, "demopass")?;
    let csv = dir.0.join("in.csv");
    std::fs::write(
        &csv,
        "name,url,username,password\nAlpha,https://www.zoo.example,zed,made-up-one\nBeta,https://ant.example,,made-up-one\n",
    )?;
    send(&mut a, 'i');
    fill(&mut a, 0, csv.to_str().ok_or("path")?);
    press(&mut a, KeyCode::Enter);
    a.finish();
    send(&mut a, 'y');
    done(&mut a);
    Ok(a)
}

fn choose(a: &mut App, place: Place) {
    a.group = a.side.iter().position(|s| s.place == place).unwrap_or(usize::MAX);
    a.filter();
}

#[test]
fn entries_sort_as_chosen_and_the_choice_is_kept() -> Test {
    let dir = TempDir::new();
    let mut a = with_entries(&dir)?;
    let file = dir.0.join("settings.json");
    a.settings = Settings::load(Some(file.clone()));
    let by_title = titles(&a);
    assert!(by_title.starts_with(&["Alpha".into(), "Beta".into()]));
    a.selected = 1;
    for (steps, sort) in [(1, "username"), (2, "website")] {
        send(&mut a, 's');
        assert!(a.page == Page::List && read(&frame(&a)).contains("Last Changed"));
        press(&mut a, KeyCode::Home);
        for _ in 0..steps {
            press(&mut a, KeyCode::Down);
        }
        press(&mut a, KeyCode::Enter);
        assert!(a.page == Page::Entries && Settings::load(Some(file.clone())).sort == sort);
        // The chosen entry stays chosen.
        assert!(a.row().is_some_and(|e| e.title.as_deref() == Some("Beta")));
        assert!(read(&frame(&a)).contains("sorted by"));
    }
    // By website, without "www."; no address comes last. By name, no name comes last.
    assert!(titles(&a).starts_with(&["Beta".into(), "Alpha".into()]));
    a.settings.change(|s| s.sort = "username");
    a.filter();
    assert!(titles(&a).last().is_some_and(|t| t == "Beta"));
    Ok(())
}

#[test]
fn the_sidebar_has_the_lists_the_groups_and_the_tags() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, 'e');
    if let Some(f) = &mut a.form {
        f.focus = f.fields.iter().position(|x| x.name == "Tags").ok_or("tags")?;
    }
    a.input(None, Some("travel"));
    if let Some(f) = &mut a.form {
        f.focus += 1;
    }
    a.input(None, Some("2001-01-01"));
    control(&mut a, 's');
    done(&mut a);
    let names: Vec<_> = a.side.iter().map(|s| s.name.as_str()).collect();
    let lists = [
        "All entries",
        "Favorites",
        "One-time codes",
        "Passkeys",
        "Expiring",
        "Recycle bin",
    ];
    assert!(names.starts_with(&lists));
    assert!(names.last() == Some(&"travel"));
    choose(&mut a, Place::Expiring);
    assert!(a.hits.len() == 1 && read(&frame(&a)).contains("expired"));
    choose(&mut a, Place::Passkeys);
    assert!(a.hits.is_empty());
    choose(&mut a, Place::Tag("travel".into()));
    let shown = read(&frame(&a));
    assert!(a.hits.len() == 1 && shown.contains("Groups") && shown.contains("Tags"));
    // A tag is no group: nothing to rename or delete there.
    press(&mut a, KeyCode::Tab);
    send(&mut a, 'r');
    assert!(a.page == Page::Groups && a.message == "Select a group first");
    send(&mut a, 'd');
    assert!(a.page == Page::Groups && a.job.is_none());
    Ok(())
}

#[test]
fn recent_files_follow_the_setting() -> Test {
    let dir = TempDir::new();
    let file = dir.0.join("settings.json");
    let load = || Settings::load(Some(file.clone()));
    let db = dir.0.join("db.kdbx");
    let mut a = open(&dir, FAST, "demopass")?;
    a.settings = load();
    a.lock();
    a.input(None, Some("demopass"));
    a.unlock();
    a.finish();
    assert!(load().recent == [db.clone()]);
    let stored = std::fs::read_to_string(&file)?;
    assert!(!stored.contains("demopass"));

    // The unlock page offers it: Down past the password, Enter takes it.
    let mut b = App::new(dir.0.join("state"), "", "");
    b.settings = load();
    assert!(read(&frame(&b)).contains("Recent"));
    for _ in 0..5 {
        press(&mut b, KeyCode::Down);
    }
    assert!(b.focus == 3);
    press(&mut b, KeyCode::Enter);
    assert!(b.focus == 2 && b.login[0].value.as_str() == db.to_str().ok_or("path")?);
    b.input(None, Some("demopass"));
    b.unlock();
    b.finish();
    assert!(b.page == Page::Entries);

    // Turning it off in the preferences forgets the list.
    send(&mut a, ',');
    assert!(a.page == Page::Sheet);
    turn(&mut a, 2, 1);
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Entries && a.message == "Preferences saved");
    assert!(load().recent.is_empty() && !load().remember);
    a.lock();
    assert!(!read(&frame(&a)).contains("Recent"));
    Ok(())
}

#[test]
fn preferences_set_the_two_times() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    let file = dir.0.join("settings.json");
    a.settings = Settings::load(Some(file.clone()));
    assert!(a.idle() == Some(Duration::from_secs(300)) && a.clear_after() == Duration::from_secs(30));
    send(&mut a, ',');
    for (line, good, wrong) in [(0, "5", "721"), (0, "5", "x"), (1, "30", "4"), (1, "30", "601")] {
        fill(&mut a, line, wrong);
        press(&mut a, KeyCode::Enter);
        assert!(a.page == Page::Sheet && a.message.contains("takes"), "{wrong}");
        fill(&mut a, line, good);
    }
    fill(&mut a, 0, "0");
    fill(&mut a, 1, "60");
    press(&mut a, KeyCode::Enter);
    let kept = Settings::load(Some(file));
    assert!(kept.idle.is_none() && kept.clipboard == 60);
    assert!(a.idle().is_none() && a.clear_after() == Duration::from_secs(60));
    send(&mut a, 'c');
    assert!(read(&frame(&a)).contains("Copy for 60s"));
    Ok(())
}

#[test]
fn a_shown_password_is_coloured_and_stays_one_piece() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    send(&mut a, 'p');
    let shown = frame(&a);
    // Digits in their own style, and no cursor move inside the value: it can be selected.
    assert!(shown.contains("hunter\x1b[0;1;34m2"), "colours");
    assert!(read(&shown).contains("hunter2"));
    send(&mut a, 'p');
    assert!(!read(&frame(&a)).contains("hunter"));
    // Without colours it is all there, too.
    send(&mut a, 'p');
    assert!(read(&view::draw_with(&a, 80, 24, MONO).0).contains("hunter2"));
    Ok(())
}

#[test]
fn a_terminal_without_utf8_gets_ascii_lines() -> Test {
    let dir = TempDir::new();
    let a = open(&dir, FAST, "demopass")?;
    let ascii = Theme {
        ascii: true,
        ..COLORS
    };
    for (w, h) in [(28, 9), (80, 24), (130, 42)] {
        let shown = view::draw_with(&a, w, h, ascii).0;
        assert!(shown.is_ascii(), "{w}x{h}");
    }
    assert!(!frame(&a).is_ascii());
    Ok(())
}

#[test]
fn every_page_fits_narrow_and_wide_windows() -> Test {
    let dir = TempDir::new();
    let mut a = with_entries(&dir)?;
    send(&mut a, 'e');
    if let Some(f) = &mut a.form {
        f.focus = 0;
    }
    control(&mut a, 'u');
    a.input(
        None,
        Some("東京東京東京東京東京東京東京東京東京東京東京東京東京東京東京東京"),
    );
    control(&mut a, 's');
    done(&mut a);
    let check = |a: &App| {
        for (w, h) in [
            (28, 9),
            (29, 10),
            (45, 16),
            (70, 20),
            (80, 24),
            (96, 30),
            (130, 42),
        ] {
            let (shown, hits) = view::draw_with(a, w, h, COLORS);
            // No text starts outside the window.
            for part in shown.split("\x1b[").skip(1) {
                let Some((at, _)) = part.split_once('H') else {
                    continue;
                };
                if let Some((row, column)) = at.split_once(';') {
                    let row = row.parse::<usize>().unwrap_or(0);
                    let column = column
                        .split('m')
                        .next()
                        .unwrap_or_default()
                        .parse::<usize>()
                        .unwrap_or(0);
                    assert!(row <= h && column < w, "{w}x{h}: {at}");
                }
            }
            assert!(hits.iter().all(|r| r.y < h));
        }
    };
    for key in [' ', '?', 's', 'c', 'h', 'a', 'S', 'K', ',', 'd', 'e', 'w'] {
        send(&mut a, key);
        a.finish();
        check(&a);
        if a.page == Page::Confirm {
            send(&mut a, 'n');
        } else if a.page != Page::Entries {
            press(&mut a, KeyCode::Esc);
        }
    }
    press(&mut a, KeyCode::Tab);
    check(&a);
    a.lock();
    check(&a);
    Ok(())
}

fn click(a: &mut App, kind: MouseEventKind, x: usize, y: usize, modifiers: KeyModifiers) -> bool {
    a.mouse(MouseEvent {
        kind,
        column: x as u16,
        row: y as u16,
        modifiers,
    })
}

#[test]
fn the_mouse_chooses_and_scrolls_but_changes_nothing() -> Test {
    let dir = TempDir::new();
    let mut a = with_entries(&dir)?;
    let file = std::fs::read(dir.0.join("db.kdbx"))?;
    let drawn = |a: &mut App| a.hits_map = view::draw_with(a, 130, 40, COLORS).1;
    let find = |a: &App, hit: Hit| a.hits_map.iter().find(|r| r.hit == hit).map(|r| (r.x + 3, r.y));
    let left = MouseEventKind::Down(MouseButton::Left);
    let none = KeyModifiers::empty();
    a.selected = 0;
    drawn(&mut a);
    let (x, y) = find(&a, Hit::Entry(1)).ok_or("entry")?;
    // With Shift the terminal selects text; the app does nothing.
    assert!(!click(&mut a, left, x, y, KeyModifiers::SHIFT) && a.selected == 0);
    assert!(click(&mut a, left, x, y, none) && a.selected == 1 && a.page == Page::Entries);
    assert!(click(&mut a, left, x, y, none) && a.page == Page::Detail);
    click(&mut a, MouseEventKind::ScrollUp, x, y, none);
    assert!(a.selected == 0);
    drawn(&mut a);
    let (x, y) = find(&a, Hit::Side(1)).ok_or("favorites")?;
    click(&mut a, left, x, y, none);
    assert!(a.page == Page::Groups && a.group == 1 && a.hits.is_empty());
    click(&mut a, MouseEventKind::ScrollUp, x, y, none);
    assert!(a.group == 0 && a.hits.len() == 3);
    // A question is not answered by a click.
    press(&mut a, KeyCode::Tab);
    send(&mut a, 'd');
    assert!(a.page == Page::Confirm);
    drawn(&mut a);
    for y in 0..40 {
        click(&mut a, left, 30, y, none);
    }
    assert!(a.page == Page::Confirm && a.job.is_none() && std::fs::read(dir.0.join("db.kdbx"))? == file);
    Ok(())
}

#[test]
fn an_unusual_unlock_cost_is_a_question() -> Test {
    let dir = TempDir::new();
    let db = dir.0.join("costly.kdbx");
    // KDBX 3.1 has no header hash: its rounds can be set to more than any program uses.
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut bytes = std::fs::read(from.join("k3_aeskdf100_keyfile_arbitrary.kdbx"))?;
    let rounds = kpz_ffi::kdf_cost_slice(&bytes)?.rounds.to_le_bytes();
    let at = bytes.windows(8).position(|w| w == rounds).ok_or("rounds")?;
    bytes.splice(at..at + 8, 300_000_000u64.to_le_bytes());
    std::fs::write(&db, &bytes)?;
    let mut a = App::new(dir.0.join("state"), db.to_str().ok_or("path")?, "");
    a.input(None, Some("some-pass"));
    a.unlock();
    a.finish();
    assert!(a.page == Page::Confirm && a.reader.is_none() && a.login[2].value.is_empty());
    assert!(read(&frame(&a)).contains("300000000 rounds"));
    send(&mut a, 'n');
    assert!(a.page == Page::Login && cost::check(&bytes) == Err(cost::ASK));
    a.input(None, Some("some-pass"));
    a.unlock();
    a.finish();
    send(&mut a, 'y');
    // Allowed for this cost, and the password has to be typed again. Not unlocked here: that
    // is the slow part.
    assert!(a.page == Page::Login && a.message.contains("again") && cost::check(&bytes) == Ok(()));
    Ok(())
}

#[test]
fn preferences_set_backups_hidden_search_and_a_reversed_order() -> Test {
    let dir = TempDir::new();
    let mut a = open(&dir, FAST, "demopass")?;
    let file = dir.0.join("settings.json");
    let load = || Settings::load(Some(file.clone()));
    a.settings = load();
    assert!(a.settings.backups == 10 && !a.settings.search_hidden);
    let titles = |a: &App| a.hits.iter().map(|e| e.title.clone()).collect::<Vec<_>>();
    let mut before = titles(&a);

    // Zero backups are refused; the search looks into hidden fields only when told to.
    send(&mut a, ',');
    for wrong in ["0", "101", "x"] {
        fill(&mut a, 3, wrong);
        press(&mut a, KeyCode::Enter);
        assert!(a.page == Page::Sheet && a.message.contains("takes"), "{wrong}");
    }
    fill(&mut a, 3, "3");
    turn(&mut a, 4, 1);
    press(&mut a, KeyCode::Enter);
    assert!(a.page == Page::Entries && load().backups == 3 && load().search_hidden);
    let secret = a.hits.iter().find_map(|e| {
        let r = a.reader.as_ref()?;
        let value = Zeroizing::new(r.vault.reveal(e.id.clone(), "Password".into()).ok()?);
        let value = std::str::from_utf8(&value).ok()?.to_owned();
        (value.len() > 3 && !value.contains(' ')).then(|| (e.id.clone(), Zeroizing::new(value)))
    });
    let (id, value) = secret.ok_or("no password in the fixture")?;
    a.query = Input::from(&value);
    a.filter();
    assert!(a.hits.iter().any(|e| e.id == id));
    a.settings.change(|s| s.search_hidden = false);
    a.filter();
    assert!(!a.hits.iter().any(|e| e.id == id));
    a.query.clear();
    a.filter();

    // The order in use, chosen again, turns around, and once more turns back.
    send(&mut a, 's');
    press(&mut a, KeyCode::Enter);
    before.reverse();
    assert!(titles(&a) == before && load().reversed && a.message == "Sorted by Title, reversed");
    send(&mut a, 's');
    press(&mut a, KeyCode::Enter);
    before.reverse();
    assert!(titles(&a) == before && !load().reversed);
    Ok(())
}
