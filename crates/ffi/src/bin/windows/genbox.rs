//! The password generator dialog. It only shows choices and a candidate; the
//! password comes from the core's generator and the choices from `passgen`.
//! Only the UI thread calls it, and the callback reads thread-local state.
use super::{
    clipboard::Clipboard,
    dialog::{self, Template, wide},
    draw,
    passgen::{self, Settings},
    session,
    theme::{self, Face, Tone, px},
    widgets::{self, Kind},
};
use kpz_ffi::{estimate_strength, generate_password, profile_entropy};
use std::{
    cell::{Cell, RefCell},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow},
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
const COPY: u16 = 1117;
const STRENGTH: u16 = 1118;
const SLIDER: u16 = 1119;
const NUMBER_NAME: u16 = 1120;
/// The lengths and the numbers of words the slider spans; the box takes any that is allowed.
const LENGTHS: (u32, u32) = (4, 64);
const WORDS: (u32, u32) = (3, 12);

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
    if super::control::copies(msg, wp).is_some() {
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
    let name = if passphrase {
        "Words (1-64)"
    } else {
        "Length (1-1024)"
    };
    set_text(hwnd, NUMBER_LABEL, name);
    set_text(hwnd, NUMBER_NAME, name);
    let (low, high) = if passphrase { WORDS } else { LENGTHS };
    // SAFETY: a control of this dialog.
    widgets::set_range(unsafe { GetDlgItem(hwnd, SLIDER as i32) }, low, high);
    follow_box(hwnd);
    arrange(hwnd, passphrase);
}

/// The slider shows what the box says, as far as it reaches.
fn follow_box(hwnd: HWND) {
    if let Some(n) = passgen::number(&text(hwnd, NUMBER)) {
        // SAFETY: a control of this dialog.
        widgets::set_position(unsafe { GetDlgItem(hwnd, SLIDER as i32) }, n.min(1024));
    }
}

const WIDE: i32 = 460;

/// Put the controls of this mode in their places.
fn arrange(hwnd: HWND, passphrase: bool) {
    let margin = px(dialog::MARGIN);
    let width = px(WIDE);
    let wide = width - 2 * margin;
    let put = |id: u16, x: i32, y: i32, w: i32, h: i32| {
        // SAFETY: a control of this dialog.
        unsafe { MoveWindow(GetDlgItem(hwnd, i32::from(id)), x, y, w, h, 0) };
    };
    let line = theme::line_height(Face::Body);
    let mut y = px(20);
    put(CHARS, margin, y, px(130), px(34));
    put(PHRASE, margin + px(130), y, px(130), px(34));
    y += px(34 + 12);
    put(CANDIDATE, margin, y, wide, px(92));
    y += px(92 + 8);
    put(STRENGTH, margin, y, wide, px(22));
    y += px(22 + 14);

    let mut cards = widgets::Cards::default();
    let top = y;
    let (left, inner) = (margin + px(16), wide - px(32));
    let row = px(40);
    let number = px(64);
    put(NUMBER_LABEL, left, y + (px(52) - line) / 2, px(120), line);
    put(NUMBER_NAME, left, y, 0, 0);
    put(NUMBER, 0, 0, 0, 0);
    // SAFETY: a control of this dialog.
    let edit = unsafe { GetDlgItem(hwnd, NUMBER as i32) };
    theme::place_edit(
        edit,
        &draw::rect(left + inner - number, y + px(10), number, px(32)),
        0,
        0,
    );
    put(
        SLIDER,
        left + px(124),
        y + px(10),
        inner - px(124) - number - px(10),
        px(32),
    );
    y += px(52);
    let mut next_row = |y: &mut i32| {
        cards
            .rules
            .push(draw::rect(margin + px(1), *y, wide - px(2), px(1).max(1)));
        let at = *y + (row - px(24)) / 2;
        *y += row;
        at
    };
    if passphrase {
        for id in [CAPITALIZE, ADD_DIGIT] {
            let at = next_row(&mut y);
            put(id, left, at, inner, px(24));
        }
        let at = next_row(&mut y);
        put(SEPARATOR_LABEL, left, at + (px(24) - line) / 2, px(120), line);
        // SAFETY: a control of this dialog.
        let edit = unsafe { GetDlgItem(hwnd, SEPARATOR as i32) };
        theme::place_edit(
            edit,
            &draw::rect(left + inner - px(96), at - px(4), px(96), px(32)),
            0,
            0,
        );
    } else {
        for id in CHARSET_ONLY {
            let at = next_row(&mut y);
            put(id, left, at, inner, px(24));
        }
    }
    cards.cards.push(draw::rect(margin, top, wide, y - top));
    // Both modes have the height of the longer one, so the buttons stay where they are.
    let y = top + px(52) + CHARSET_ONLY.len() as i32 * row + px(10);
    put(INFO, margin, y, wide, line);
    let y = y + line + px(8);
    cards.rules.push(draw::rect(0, y, width, px(1).max(1)));
    let y = y + px(16);
    put(AGAIN, margin, y, px(112), px(34));
    put(IDCANCEL as u16, width - margin - px(92), y, px(92), px(34));
    put(IDOK as u16, width - margin - px(92 * 2 + 8), y, px(92), px(34));
    put(COPY, width - margin - px(92 * 3 + 16), y, px(92), px(34));
    widgets::set_cards(hwnd, cards);
    dialog::resize(hwnd, width, y + px(34 + 20));
    // SAFETY: draws the dialog and its frames again.
    unsafe {
        RedrawWindow(
            hwnd,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
        );
    }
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
                            let words = passgen::strength_text(&rating);
                            set_text(hwnd, STRENGTH, &words);
                            strength(hwnd, Some(rating.rating as u8));
                            String::new()
                        }
                        Err(_) => "Cannot generate a password.".to_owned(),
                    },
                    Err(_) if !state.settings.passphrase && state.settings.length < 4 => {
                        "Too short: every chosen kind of character needs a place.".to_owned()
                    }
                    Err(_) => "Cannot generate a password with these choices.".to_owned(),
                }
            }
        }
    };
    if state.candidate.is_none() {
        set_text(hwnd, CANDIDATE, "");
        set_text(hwnd, STRENGTH, "");
        strength(hwnd, None);
    }
    set_text(hwnd, INFO, &message);
    // SAFETY: the control belongs to this dialog.
    unsafe {
        EnableWindow(GetDlgItem(hwnd, IDOK), state.candidate.is_some().into());
        let copy = GetDlgItem(hwnd, COPY as i32);
        if !copy.is_null() {
            EnableWindow(copy, state.candidate.is_some().into());
        }
    }
}

fn strength(hwnd: HWND, level: Option<u8>) {
    // SAFETY: a control of this dialog.
    widgets::strength(unsafe { GetDlgItem(hwnd, STRENGTH as i32) }, level);
}

/// The switches, the segments, the slider and the box of the new password.
fn pictures(hwnd: HWND) {
    // SAFETY: the controls belong to this dialog.
    let child = |id: u16| unsafe { GetDlgItem(hwnd, i32::from(id)) };
    widgets::segment(child(CHARS), Kind::FirstSegment);
    widgets::segment(child(PHRASE), Kind::LastSegment);
    for id in [LOWER, UPPER, DIGITS, SYMBOLS, LOOKALIKES, CAPITALIZE, ADD_DIGIT] {
        widgets::switch(child(id));
    }
    widgets::slider(child(SLIDER));
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            // The box draws its own frame: the dialog's look must not give it another.
            // SAFETY: a control of this dialog.
            unsafe { SetWindowLongPtrW(GetDlgItem(hwnd, CANDIDATE as i32), GWLP_USERDATA, 1) };
            theme::dress(hwnd);
            widgets::dress(hwnd);
            pictures(hwnd);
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
                    widgets::password_box(candidate);
                    SendMessageW(GetDlgItem(hwnd, NUMBER as i32), EM_SETSEL, 0, -1);
                    SetFocus(GetDlgItem(hwnd, NUMBER as i32));
                }
                // SAFETY: the labels of this dialog.
                unsafe {
                    for id in [NUMBER_LABEL, SEPARATOR_LABEL] {
                        theme::style_text(GetDlgItem(hwnd, id as i32), Face::Body, Tone::Plain, true);
                    }
                    theme::style_text(GetDlgItem(hwnd, INFO as i32), Face::Small, Tone::Quiet, true);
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
        WM_HSCROLL => {
            super::modal::touch();
            // SAFETY: a lookup of the slider of this dialog.
            if lp as HWND == unsafe { GetDlgItem(hwnd, SLIDER as i32) } {
                let at = widgets::position(lp as HWND).to_string();
                if at != text(hwnd, NUMBER) {
                    set_text(hwnd, NUMBER, &at);
                }
            }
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
                    if id == NUMBER {
                        follow_box(hwnd);
                    }
                    s.settings = next;
                    generate(hwnd, s, ok);
                });
                1
            } else if notice == BN_CLICKED
                && (id == COPY
                    || id as i32 == IDOK && STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.copies)))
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

/// The controls; their places are set by [`arrange`], in pixels.
fn template(copies: bool) -> Template {
    const PLACE: [i16; 4] = [0; 4];
    const TEXT: u16 = 0x0082;
    const BUTTON: u16 = 0x0080;
    let (title, take, close) = if copies {
        (TITLE, "Copy", "Close")
    } else {
        ("Generate password", "Use", "Cancel")
    };
    let check = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
    let edit = WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32;
    let push = BS_PUSHBUTTON as u32 | WS_TABSTOP;
    Template::build(title, [200, 200], |t| {
        let radio = (BS_AUTORADIOBUTTON | BS_PUSHLIKE) as u32;
        t.item(BUTTON, radio | WS_GROUP | WS_TABSTOP, CHARS, PLACE, "Characters");
        t.item(BUTTON, radio, PHRASE, PLACE, "Passphrase");
        t.item(TEXT, WS_GROUP, 0xFFFF, PLACE, "New password");
        // No border of Windows': the box draws its own.
        t.item(
            0x0081,
            WS_TABSTOP | (ES_AUTOHSCROLL | ES_READONLY) as u32,
            CANDIDATE,
            PLACE,
            "",
        );
        // SS_NOPREFIX: an ampersand is only itself.
        t.item(TEXT, 0x80, STRENGTH, PLACE, "");
        t.item(TEXT, 0, NUMBER_LABEL, PLACE, "");
        // TBS_NOTICKS | TBS_FIXEDLENGTH
        t.item_of(widgets::TRACKBAR, WS_TABSTOP | 0x0050, SLIDER, PLACE, "");
        t.item(TEXT, 0, NUMBER_NAME, PLACE, "");
        t.item(0x0081, edit | ES_NUMBER as u32, NUMBER, PLACE, "");
        t.item(BUTTON, check, LOWER, PLACE, "Lowercase a-z");
        t.item(BUTTON, check, UPPER, PLACE, "Uppercase A-Z");
        t.item(BUTTON, check, DIGITS, PLACE, "Digits 0-9");
        t.item(BUTTON, check, SYMBOLS, PLACE, "Symbols");
        t.item(
            BUTTON,
            check,
            LOOKALIKES,
            PLACE,
            "Leave out look-alike characters",
        );
        t.item(BUTTON, check, CAPITALIZE, PLACE, "Capitalize words");
        t.item(BUTTON, check, ADD_DIGIT, PLACE, "Add a digit");
        t.item(TEXT, 0, SEPARATOR_LABEL, PLACE, "Separator");
        t.item(0x0081, edit, SEPARATOR, PLACE, "");
        t.item(TEXT, 0, INFO, PLACE, "");
        t.item(BUTTON, push, AGAIN, PLACE, "Generate again");
        if !copies {
            t.item(BUTTON, push, COPY, PLACE, "Copy");
        }
        t.item(
            BUTTON,
            BS_DEFPUSHBUTTON as u32 | WS_TABSTOP,
            IDOK as u16,
            PLACE,
            take,
        );
        t.item(BUTTON, push, IDCANCEL as u16, PLACE, close);
        if copies { 22 } else { 23 }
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
    widgets::init();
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
