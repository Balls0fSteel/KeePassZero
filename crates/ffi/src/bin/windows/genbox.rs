//! The password generator dialog. It only shows choices and a candidate; the
//! password comes from the core's generator and the choices from `passgen`.
//! Only the UI thread calls it, and the callback reads thread-local state.
use super::{
    clipboard::Clipboard,
    dialog::{Template, wide},
    passgen::{self, Settings},
    session,
};
use kpz_ffi::{estimate_strength, generate_password, profile_entropy};
use std::{
    cell::{Cell, RefCell},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::InvalidateRect,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{CheckDlgButton, EM_SETLIMITTEXT, EM_SETSEL, IsDlgButtonChecked},
        Input::KeyboardAndMouse::{EnableWindow, SetFocus},
        WindowsAndMessaging::*,
    },
};
use zeroize::Zeroizing;

const CHARS: u16 = 1101;
const PHRASE: u16 = 1102;
const NUMBER: u16 = 1103;
const NUMBER_LABEL: u16 = 1104;
const LOWER: u16 = 1105;
const UPPER: u16 = 1106;
const DIGITS: u16 = 1107;
const SYMBOLS: u16 = 1108;
const LOOKALIKES: u16 = 1109;
const CAPITALIZE: u16 = 1110;
const ADD_DIGIT: u16 = 1111;
const SEPARATOR: u16 = 1112;
const SEPARATOR_LABEL: u16 = 1113;
const CANDIDATE: u16 = 1114;
const INFO: u16 = 1115;
const AGAIN: u16 = 1116;

const CHARSET_ONLY: [u16; 5] = [LOWER, UPPER, DIGITS, SYMBOLS, LOOKALIKES];
const PHRASE_ONLY: [u16; 4] = [CAPITALIZE, ADD_DIGIT, SEPARATOR, SEPARATOR_LABEL];

struct State {
    settings: Settings,
    candidate: Option<Zeroizing<String>>,
    result: Option<Zeroizing<String>>,
    ready: bool,
    /// Opened by itself: the button copies, and the dialog stays open.
    copies: bool,
    owner: HWND,
    clipboard: Clipboard,
}
thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The window procedure of the candidate box before `candidate_box` replaced it.
    static BOX: Cell<WNDPROC> = const { Cell::new(None) };
}

/// The candidate box. Its own Copy would leave the password on the clipboard for good, so
/// Ctrl+C and its menu copy as the program does.
unsafe extern "system" fn candidate_box(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    const CTRL_C: usize = 3;
    if msg == WM_COPY || (msg == WM_CHAR && wp == CTRL_C) {
        // SAFETY: the box and its dialog belong to this thread.
        copy(unsafe { GetParent(hwnd) });
        return 0;
    }
    // SAFETY: the procedure this box was made with.
    unsafe { CallWindowProcW(BOX.get(), hwnd, msg, wp, lp) }
}

/// Copy the candidate through the window's clipboard, which clears it again.
fn copy(hwnd: HWND) {
    let text = STATE.with_borrow_mut(|state| {
        let s = state.as_mut()?;
        let done = s.clipboard.copy_generated(s.owner, s.candidate.as_ref()?);
        Some(match done {
            Some(()) => format!(
                "Copied. Clears in {} seconds or on lock.",
                session::clipboard().as_secs()
            ),
            None => "Cannot copy this password.".to_owned(),
        })
    });
    if let Some(text) = text {
        set_text(hwnd, INFO, &text);
    }
}

fn text(hwnd: HWND, id: u16) -> String {
    // SAFETY: a synchronous read of a control of this dialog.
    unsafe {
        let edit = GetDlgItem(hwnd, id as i32);
        let n = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buffer = vec![0u16; n + 1];
        let got = GetWindowTextW(edit, buffer.as_mut_ptr(), buffer.len() as i32).max(0);
        buffer.truncate(got as usize);
        String::from_utf16_lossy(&buffer)
    }
}

fn set_text(hwnd: HWND, id: u16, value: &str) {
    // SAFETY: the control belongs to this dialog.
    unsafe {
        SetWindowTextW(GetDlgItem(hwnd, id as i32), wide(value).as_ptr());
    }
}

fn checked(hwnd: HWND, id: u16) -> bool {
    // SAFETY: the control belongs to this dialog.
    unsafe { IsDlgButtonChecked(hwnd, id as i32) == 1 }
}

fn check(hwnd: HWND, id: u16, on: bool) {
    // SAFETY: the control belongs to this dialog.
    unsafe {
        CheckDlgButton(hwnd, id as i32, u32::from(on));
    }
}

/// The settings as the controls show them; a bad number keeps the old value
/// and reports `false`.
fn read(hwnd: HWND, previous: &Settings) -> (Settings, bool) {
    let mut s = previous.clone();
    s.passphrase = checked(hwnd, PHRASE);
    // The number box still belongs to the mode that was shown before this change.
    let parsed = passgen::number(&text(hwnd, NUMBER));
    if let Some(n) = parsed {
        if previous.passphrase {
            s.words = n;
        } else {
            s.length = n;
        }
    }
    s.lower = checked(hwnd, LOWER);
    s.upper = checked(hwnd, UPPER);
    s.digits = checked(hwnd, DIGITS);
    s.symbols = checked(hwnd, SYMBOLS);
    s.lookalikes = checked(hwnd, LOOKALIKES);
    s.capitalize = checked(hwnd, CAPITALIZE);
    s.add_digit = checked(hwnd, ADD_DIGIT);
    s.separator = text(hwnd, SEPARATOR);
    (s, parsed.is_some())
}

fn show_mode(hwnd: HWND, passphrase: bool) {
    // SAFETY: the controls belong to this dialog.
    unsafe {
        for id in CHARSET_ONLY {
            ShowWindow(
                GetDlgItem(hwnd, id as i32),
                if passphrase { SW_HIDE } else { SW_SHOW },
            );
        }
        for id in PHRASE_ONLY {
            ShowWindow(
                GetDlgItem(hwnd, id as i32),
                if passphrase { SW_SHOW } else { SW_HIDE },
            );
        }
    }
    set_text(
        hwnd,
        NUMBER_LABEL,
        if passphrase {
            "Words (1-64)"
        } else {
            "Length (1-1024)"
        },
    );
    // The frame of a box that went away is drawn by the dialog.
    // SAFETY: a dialog of this thread.
    unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
}

fn generate(hwnd: HWND, state: &mut State, number_ok: bool) {
    state.candidate = None;
    let message = if !number_ok {
        "Enter a whole number.".to_owned()
    } else {
        match state.settings.profile() {
            Err(reason) => reason.to_owned(),
            Ok(profile) => {
                let bits = profile_entropy(profile.clone());
                match generate_password(profile) {
                    Ok(secret) => match String::from_utf8(secret.as_bytes().to_vec()) {
                        Ok(value) => {
                            let value = Zeroizing::new(value);
                            let mut rating = estimate_strength(secret);
                            // Chance made it, so its size counts and not what a word list says.
                            rating.bits = bits;
                            rating.weaknesses.clear();
                            set_text(hwnd, CANDIDATE, &value);
                            state.candidate = Some(value);
                            passgen::strength_text(&rating)
                        }
                        Err(_) => "Cannot generate a password.".to_owned(),
                    },
                    Err(_) => "Cannot generate a password with these choices.".to_owned(),
                }
            }
        }
    };
    if state.candidate.is_none() {
        set_text(hwnd, CANDIDATE, "");
    }
    set_text(hwnd, INFO, &message);
    // SAFETY: the control belongs to this dialog.
    unsafe {
        EnableWindow(GetDlgItem(hwnd, IDOK), state.candidate.is_some().into());
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            STATE.with_borrow_mut(|state| {
                let Some(s) = state else { return };
                let phrase = s.settings.passphrase;
                check(hwnd, CHARS, !phrase);
                check(hwnd, PHRASE, phrase);
                check(hwnd, LOWER, s.settings.lower);
                check(hwnd, UPPER, s.settings.upper);
                check(hwnd, DIGITS, s.settings.digits);
                check(hwnd, SYMBOLS, s.settings.symbols);
                check(hwnd, LOOKALIKES, s.settings.lookalikes);
                check(hwnd, CAPITALIZE, s.settings.capitalize);
                check(hwnd, ADD_DIGIT, s.settings.add_digit);
                set_text(hwnd, SEPARATOR, &s.settings.separator.clone());
                set_text(
                    hwnd,
                    NUMBER,
                    &(if phrase {
                        s.settings.words
                    } else {
                        s.settings.length
                    })
                    .to_string(),
                );
                // SAFETY: the controls belong to this dialog.
                unsafe {
                    for id in [NUMBER, SEPARATOR] {
                        SendMessageW(GetDlgItem(hwnd, id as i32), EM_SETLIMITTEXT, 8, 0);
                    }
                    let candidate = GetDlgItem(hwnd, CANDIDATE as i32);
                    SendMessageW(candidate, EM_SETLIMITTEXT, 4096, 0);
                    let old = SetWindowLongPtrW(candidate, GWLP_WNDPROC, candidate_box as *const () as isize);
                    // SAFETY: the value is the window procedure that Windows gave this box.
                    BOX.set(std::mem::transmute::<isize, WNDPROC>(old));
                    SendMessageW(GetDlgItem(hwnd, NUMBER as i32), EM_SETSEL, 0, -1);
                    SetFocus(GetDlgItem(hwnd, NUMBER as i32));
                }
                show_mode(hwnd, phrase);
                s.ready = true;
                generate(hwnd, s, true);
            });
            super::modal::arm(hwnd);
            0 // focus was set above
        }
        WM_TIMER => {
            // A lock, suspend or the idle time is waiting behind this dialog: cancel, which
            // empties the candidate.
            if super::modal::on_timer(hwnd, wp) {
                // SAFETY: the same window procedure, on the same thread, for the Cancel path.
                return unsafe { procedure(hwnd, WM_COMMAND, IDCANCEL as usize, 0) };
            }
            // The window's own timer waits behind this dialog.
            STATE.with(|cell| {
                if let Ok(mut state) = cell.try_borrow_mut()
                    && let Some(s) = state.as_mut()
                {
                    s.clipboard.clear(s.owner, false);
                }
            });
            0
        }
        WM_COMMAND => {
            super::modal::touch();
            let id = (wp & 0xffff) as u16;
            let notice = (wp >> 16) as u32;
            let changes = match id {
                CHARS | PHRASE | LOWER | UPPER | DIGITS | SYMBOLS | LOOKALIKES | CAPITALIZE | ADD_DIGIT
                | AGAIN => notice == BN_CLICKED,
                NUMBER | SEPARATOR => notice == EN_CHANGE,
                _ => false,
            };
            if changes {
                STATE.with(|cell| {
                    // Setting a box's text while a change is handled re-enters here: ignore that.
                    let Ok(mut state) = cell.try_borrow_mut() else {
                        return;
                    };
                    let Some(s) = state.as_mut().filter(|s| s.ready) else {
                        return;
                    };
                    let switching = matches!(id, CHARS | PHRASE);
                    let was = s.settings.clone();
                    let (next, mut ok) = read(hwnd, &was);
                    if switching {
                        // Show the other mode's own number, not the one typed for this one.
                        s.ready = false;
                        let value = if next.passphrase { next.words } else { next.length };
                        set_text(hwnd, NUMBER, &value.to_string());
                        s.ready = true;
                        ok = true;
                        show_mode(hwnd, next.passphrase);
                    }
                    s.settings = next;
                    generate(hwnd, s, ok);
                });
                1
            } else if id as i32 == IDOK
                && notice == BN_CLICKED
                && STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.copies))
            {
                copy(hwnd);
                1
            } else if id as i32 == IDOK && notice == BN_CLICKED {
                STATE.with_borrow_mut(|state| {
                    if let Some(s) = state {
                        s.result = s.candidate.take();
                    }
                });
                // Do not leave the candidate in the edit control.
                set_text(hwnd, CANDIDATE, "");
                // SAFETY: closes this dialog.
                unsafe { EndDialog(hwnd, 1) };
                1
            } else if id as i32 == IDCANCEL {
                set_text(hwnd, CANDIDATE, "");
                // SAFETY: closes this dialog.
                unsafe { EndDialog(hwnd, 0) };
                1
            } else {
                0
            }
        }
        _ => 0,
    }
}

fn template(copies: bool) -> Template {
    let check_box = |t: &mut Template, id: u16, rect: [i16; 4], label: &str| {
        t.item(0x0080, BS_AUTOCHECKBOX as u32 | WS_TABSTOP, id, rect, label);
    };
    let (title, take, close) = if copies {
        (TITLE, "Copy", "Close")
    } else {
        ("Generate password", "Use", "Cancel")
    };
    Template::build(title, [250, 190], |t| {
        t.item(
            0x0080,
            BS_AUTORADIOBUTTON as u32 | WS_GROUP | WS_TABSTOP,
            CHARS,
            [7, 7, 80, 12],
            "Characters",
        );
        t.item(
            0x0080,
            BS_AUTORADIOBUTTON as u32,
            PHRASE,
            [95, 7, 80, 12],
            "Passphrase",
        );
        t.item(0x0082, 0, NUMBER_LABEL, [7, 27, 80, 10], "");
        t.item(
            0x0081,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32 | ES_NUMBER as u32,
            NUMBER,
            [95, 25, 40, 13],
            "",
        );
        check_box(t, LOWER, [7, 46, 110, 12], "Lowercase a-z");
        check_box(t, UPPER, [125, 46, 110, 12], "Uppercase A-Z");
        check_box(t, DIGITS, [7, 60, 110, 12], "Digits 0-9");
        check_box(t, SYMBOLS, [125, 60, 110, 12], "Symbols");
        check_box(t, LOOKALIKES, [7, 74, 228, 12], "Leave out look-alike characters");
        check_box(t, CAPITALIZE, [7, 46, 110, 12], "Capitalize words");
        check_box(t, ADD_DIGIT, [125, 46, 110, 12], "Add a digit");
        t.item(0x0082, 0, SEPARATOR_LABEL, [7, 63, 80, 10], "Separator");
        t.item(
            0x0081,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            SEPARATOR,
            [95, 61, 40, 13],
            "",
        );
        t.item(0x0082, 0, 0xFFFF, [7, 96, 236, 10], "Candidate");
        t.item(
            0x0081,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32 | ES_READONLY as u32,
            CANDIDATE,
            [7, 108, 236, 14],
            "",
        );
        t.item(0x0082, 0, INFO, [7, 126, 236, 20], "");
        t.item(
            0x0080,
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            AGAIN,
            [7, 168, 80, 14],
            "Generate again",
        );
        t.item(
            0x0080,
            BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
            IDOK as u16,
            [134, 168, 50, 14],
            take,
        );
        t.item(
            0x0080,
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            IDCANCEL as u16,
            [190, 168, 50, 14],
            close,
        );
        19
    })
}

/// The title of the generator when it is opened by itself.
pub const TITLE: &str = "Password generator";

/// Show the dialog for a password box. `settings` keeps the last choices for the session.
/// Returns the chosen password, or `None` on Cancel.
pub fn generate_password_dialog(
    owner: HWND,
    settings: &mut Settings,
    clipboard: &mut Clipboard,
) -> Option<Zeroizing<String>> {
    run(owner, settings, clipboard, false)
}

/// Show the generator by itself: its button copies the password.
pub fn generator(owner: HWND, settings: &mut Settings, clipboard: &mut Clipboard) {
    run(owner, settings, clipboard, true);
}

fn run(
    owner: HWND,
    settings: &mut Settings,
    clipboard: &mut Clipboard,
    copies: bool,
) -> Option<Zeroizing<String>> {
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            settings: settings.clone(),
            candidate: None,
            result: None,
            ready: false,
            copies,
            owner,
            clipboard: std::mem::take(clipboard),
        });
    });
    let aligned = template(copies).aligned();
    // SAFETY: the template outlives the call; the procedure only reads thread-local state.
    let answer = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            aligned.as_ptr().cast(),
            owner,
            Some(procedure),
            0,
        )
    };
    let state = STATE.with_borrow_mut(Option::take)?;
    *settings = state.settings;
    *clipboard = state.clipboard;
    if answer == 1 { state.result } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

    fn drive(title: &'static str, act: impl FnOnce(HWND) + Send + 'static) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || {
            let found = crate::dialog::wait_open(title);
            found.map(act).is_some()
        })
    }

    #[test]
    fn dialog_generates_remembers_settings_and_cancels() {
        let mut settings = Settings::default();
        // Switch to a 5 word passphrase, then Use.
        let driver = drive("Generate password", |dialog| unsafe {
            let click = |id: u16| {
                SendMessageW(
                    dialog,
                    WM_COMMAND,
                    usize::from(id) | (BN_CLICKED as usize) << 16,
                    0,
                );
            };
            CheckDlgButton(dialog, CHARS as i32, 0);
            CheckDlgButton(dialog, PHRASE as i32, 1);
            click(PHRASE);
            SendMessageW(
                GetDlgItem(dialog, NUMBER as i32),
                WM_SETTEXT,
                0,
                wide("5").as_ptr() as isize,
            );
            CheckDlgButton(dialog, CAPITALIZE as i32, 1);
            click(CAPITALIZE);
            PostMessageW(dialog, WM_COMMAND, IDOK as usize, 0);
        });
        let chosen = generate_password_dialog(null_mut(), &mut settings, &mut Clipboard::default());
        assert!(driver.join().unwrap_or(false));
        let chosen = chosen.map(|c| c.to_string()).unwrap_or_default();
        assert_eq!(chosen.split('-').count(), 5, "five words");
        assert!(
            chosen
                .split('-')
                .all(|w| w.chars().next().is_some_and(char::is_uppercase))
        );
        assert!(settings.passphrase && settings.words == 5 && settings.capitalize);
        // Cancel returns nothing, and an invalid length cannot be used.
        let driver = drive("Generate password", |dialog| unsafe {
            CheckDlgButton(dialog, PHRASE as i32, 0);
            CheckDlgButton(dialog, CHARS as i32, 1);
            SendMessageW(
                dialog,
                WM_COMMAND,
                usize::from(CHARS) | (BN_CLICKED as usize) << 16,
                0,
            );
            SendMessageW(
                GetDlgItem(dialog, NUMBER as i32),
                WM_SETTEXT,
                0,
                wide("0").as_ptr() as isize,
            );
            let ok = GetDlgItem(dialog, IDOK);
            assert!(IsWindowEnabled(ok) == 0);
            PostMessageW(dialog, WM_COMMAND, IDCANCEL as usize, 0);
        });
        assert!(generate_password_dialog(null_mut(), &mut settings, &mut Clipboard::default()).is_none());
        assert!(driver.join().unwrap_or(false));
        assert!(!settings.passphrase);
    }
}
