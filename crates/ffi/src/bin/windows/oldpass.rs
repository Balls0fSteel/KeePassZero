//! The password of an earlier version of an entry: dots until the user asks to see it, and Copy
//! through the window's clipboard, which clears it again. The text on screen is a plain label, so
//! nothing can be selected and copied around that. Only the UI thread calls it, and the callback
//! reads thread-local state.
use super::{
    clipboard::Clipboard,
    details::DOTS,
    dialog::{Template, wide},
    session,
};
use std::{
    cell::RefCell,
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{DT_EDITCONTROL, DT_NOPREFIX, DT_WORDBREAK},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};
use zeroize::Zeroizing;

pub const TITLE: &str = "Password of this version";
const VALUE: u16 = 1201;
const NOTE: u16 = 1202;
const SHOW: u16 = 1203;
/// Label styles: break long lines as a text box does, and take `&` as it is.
const SS_EDITCONTROL: u32 = 0x2000;
const SS_NOPREFIX: u32 = 0x80;

struct State {
    password: Zeroizing<String>,
    /// Since when the password is on screen.
    shown: Option<Instant>,
    /// How long it stays there.
    limit: Duration,
    owner: HWND,
    clipboard: Clipboard,
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

fn set_text(hwnd: HWND, id: u16, value: &str) {
    let text = Zeroizing::new(wide(value));
    // SAFETY: the control belongs to this dialog; the text outlives the call.
    unsafe {
        SetWindowTextW(GetDlgItem(hwnd, id as i32), text.as_ptr());
    }
}

/// Whether the whole password has room in the dialog.
fn fits(hwnd: HWND, password: &str) -> bool {
    use super::{
        draw,
        theme::{self, Face},
    };
    let _scale = theme::scoped(hwnd);
    let text = Zeroizing::new(password.encode_utf16().collect::<Vec<_>>());
    let mut r = RECT::default();
    // SAFETY: a query of a control of this dialog.
    unsafe { GetClientRect(GetDlgItem(hwnd, i32::from(VALUE)), &mut r) };
    let flags = DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX;
    draw::measure(&text, Face::Mono, Some(r.right), flags).cy <= r.bottom
}

/// Show the password, or dots again.
fn show(hwnd: HWND, s: &mut State, on: bool) {
    s.shown = on.then(Instant::now);
    set_text(hwnd, VALUE, if on { &s.password } else { DOTS });
    set_text(hwnd, SHOW, if on { "Hide password" } else { "Show password" });
    if !fits(hwnd, &s.password) {
        let note = "Only the start is shown. Copy takes the whole password.";
        set_text(hwnd, NOTE, if on { note } else { "" });
    }
}

/// The password on a card, the line about copying under it, then the buttons.
fn arrange(hwnd: HWND) {
    use super::{
        dialog::{self, MARGIN},
        draw,
        theme::{self, Face, Tone, px},
        widgets,
    };
    // SAFETY: the controls belong to this dialog.
    unsafe {
        let control = |id: i32| GetDlgItem(hwnd, id);
        let (value, note) = (control(i32::from(VALUE)), control(i32::from(NOTE)));
        theme::style_text(value, Face::Mono, Tone::Plain, true);
        theme::style_text(note, Face::Small, Tone::Quiet, true);
        let width = px(460);
        let wide = width - 2 * px(MARGIN);
        let card = draw::rect(px(MARGIN), px(20), wide, px(100));
        MoveWindow(
            value,
            card.left + px(14),
            card.top + px(12),
            wide - px(28),
            px(76),
            0,
        );
        MoveWindow(note, px(MARGIN), card.bottom + px(8), wide, px(20), 0);
        widgets::dress(hwnd);
        let top = card.bottom + px(8 + 20 + 12);
        let buttons = [(control(IDCANCEL), px(104)), (control(IDOK), px(104))];
        dialog::footer(hwnd, width, top, &buttons);
        MoveWindow(
            control(i32::from(SHOW)),
            px(MARGIN),
            top + px(16),
            px(150),
            px(34),
            0,
        );
        widgets::set_cards(
            hwnd,
            widgets::Cards {
                cards: vec![card],
                rules: vec![draw::rect(0, top, width, px(1).max(1))],
            },
        );
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            set_text(hwnd, VALUE, DOTS);
            // SAFETY: the control belongs to this dialog.
            unsafe { SetFocus(GetDlgItem(hwnd, SHOW as i32)) };
            super::modal::arm(hwnd);
            arrange(hwnd);
            0 // focus was set above
        }
        WM_TIMER => {
            // A lock, suspend or the idle time is waiting behind this dialog.
            if super::modal::on_timer(hwnd, wp) {
                // SAFETY: the same window procedure, on the same thread, for the Close path.
                return unsafe { procedure(hwnd, WM_COMMAND, IDCANCEL as usize, 0) };
            }
            STATE.with_borrow_mut(|state| {
                let Some(s) = state else { return };
                // The window's own timer waits behind this dialog.
                s.clipboard.clear(s.owner, false);
                // SAFETY: a query of a window of this thread, or of none.
                let minimized = unsafe { IsIconic(s.owner) } != 0;
                if s.shown
                    .is_some_and(|at| minimized || session::expired(at, Instant::now(), s.limit))
                {
                    show(hwnd, s, false);
                }
            });
            0
        }
        WM_COMMAND => {
            super::modal::touch();
            let id = (wp & 0xffff) as i32;
            if id == SHOW as i32 {
                STATE.with_borrow_mut(|state| {
                    if let Some(s) = state {
                        show(hwnd, s, s.shown.is_none());
                    }
                });
                1
            } else if id == IDOK {
                let copied = STATE.with_borrow_mut(|state| {
                    let s = state.as_mut()?;
                    s.clipboard.copy(s.owner, &s.password)
                });
                set_text(
                    hwnd,
                    NOTE,
                    &match copied {
                        Some(()) => format!(
                            "Copied. Clears in {} seconds or on lock.",
                            session::clipboard().as_secs()
                        ),
                        None => "Cannot copy this value.".to_owned(),
                    },
                );
                1
            } else if id == IDCANCEL {
                set_text(hwnd, VALUE, "");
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

/// Show the dialog until it is closed. A shown password is hidden again after `limit`.
pub fn run(owner: HWND, password: Zeroizing<String>, limit: Duration, clipboard: &mut Clipboard) {
    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            password,
            shown: None,
            limit,
            owner,
            clipboard: std::mem::take(clipboard),
        });
    });
    let aligned = Template::build(TITLE, [250, 112], |t| {
        t.item(0x0082, SS_EDITCONTROL | SS_NOPREFIX, VALUE, [7, 7, 236, 56], DOTS);
        t.item(0x0082, 0, NOTE, [7, 70, 236, 10], "");
        for (id, x, width, text, style) in [
            (SHOW, 7, 70, "Show password", BS_PUSHBUTTON),
            (IDOK as u16, 134, 50, "Copy", BS_DEFPUSHBUTTON),
            (IDCANCEL as u16, 190, 53, "Close", BS_PUSHBUTTON),
        ] {
            t.item(0x0080, style as u32 | WS_TABSTOP, id, [x, 91, width, 14], text);
        }
        5
    })
    .aligned();
    // SAFETY: the template outlives the call; the procedure only reads thread-local state.
    unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            aligned.as_ptr().cast(),
            owner,
            Some(procedure),
            0,
        );
    }
    if let Some(state) = STATE.with_borrow_mut(Option::take) {
        *clipboard = state.clipboard;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn press(dialog: HWND, id: i32) {
        // SAFETY: a message to a dialog of this process.
        unsafe { SendMessageW(dialog, WM_COMMAND, id as usize, 0) };
    }

    pub const REVEAL: i32 = SHOW as i32;

    /// What the dialog shows, and the line under it.
    pub fn texts(dialog: HWND) -> [String; 2] {
        [VALUE, NOTE].map(|id| {
            let mut buffer = [0u16; 256];
            // SAFETY: reads a control of a dialog of this process into a buffer of that size.
            let got = unsafe {
                SendMessageW(
                    GetDlgItem(dialog, id as i32),
                    WM_GETTEXT,
                    buffer.len(),
                    buffer.as_mut_ptr() as isize,
                )
            };
            String::from_utf16_lossy(buffer.get(..got.max(0) as usize).unwrap_or(&[]))
        })
    }
}
