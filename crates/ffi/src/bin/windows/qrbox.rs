//! Setup from a hidden key, a setup link, or a screenshot. Decoding runs
//! outside the UI thread, so Cancel and a lock can always close the prompt.
use super::*;
use kpz_ffi::desktop::qr;
use std::cell::OnceCell;

const EDIT: i32 = 1001;
const LABEL: i32 = 1002;
const FILE: i32 = 1003;
const PASTE: i32 = 1004;
const PICTURE: i32 = 1005;
const SHOW: i32 = 1006;
pub(super) const TITLE: &str = "Read QR code or set up a one-time code";
const HINT: &str = "Enter a setup link or key below, or use a screenshot of a passkey request or authenticator QR code. Press Windows+Shift+S to copy the code with its white border.";
const FAILED: &str = "Could not read the image.";
type Found = Result<qr::Code, &'static str>;

#[derive(Default)]
struct Prompt {
    job: Cell<Option<mpsc::Receiver<Found>>>,
    phone: OnceCell<(Instant, qr::PhoneCode)>,
    setup: Cell<Option<saving::Result<otpsetup::Setup>>>,
}

fn child(hwnd: HWND, id: i32) -> Control {
    // SAFETY: controls of this dialog on its own thread.
    Control(unsafe { GetDlgItem(hwnd, id) })
}

fn layout(hwnd: HWND, text: &str, phone: bool, show: bool) {
    let width = px(460);
    let margin = px(dialog::MARGIN);
    let inner = width - 2 * margin;
    let label = child(hwnd, LABEL);
    label.set(text);
    let words: Vec<_> = text.encode_utf16().collect();
    let height = draw::measure(&words, Face::Body, Some(inner), DT_NOPREFIX).cy;
    let mut y = margin + height + px(12);
    // SAFETY: all controls are children of this live dialog.
    unsafe {
        let control = |id| child(hwnd, id).0;
        MoveWindow(label.0, margin, margin, inner, height, 0);
        for id in [EDIT, FILE, PASTE, IDOK] {
            ShowWindow(control(id), if phone { SW_HIDE } else { SW_SHOWNA });
        }
        ShowWindow(control(SHOW), if phone && !show { SW_SHOWNA } else { SW_HIDE });
        ShowWindow(control(PICTURE), if show { SW_SHOWNA } else { SW_HIDE });
        let cancel = child(hwnd, IDCANCEL);
        if phone {
            cancel.set("Close");
            if show {
                let size = px(300).min((dialog::room(hwnd) - y - px(144)).max(px(180)));
                MoveWindow(control(PICTURE), (width - size) / 2, y, size, size, 1);
                y += size;
            } else {
                MoveWindow(control(SHOW), margin, y, inner, px(34), 1);
                y += px(34);
            }
            dialog::footer(hwnd, width, y + px(16), &[(cancel.0, px(104))]);
            cancel.focus();
        } else {
            theme::place_edit(control(EDIT), &draw::rect(margin, y, inner, px(34)), 0, 0);
            y += px(46);
            let half = (inner - px(8)) / 2;
            MoveWindow(control(FILE), margin, y, half, px(34), 1);
            MoveWindow(control(PASTE), margin + half + px(8), y, half, px(34), 1);
            dialog::footer(
                hwnd,
                width,
                y + px(54),
                &[(cancel.0, px(104)), (control(IDOK), px(104))],
            );
        }
    }
}

fn draw_code(item: &DRAWITEMSTRUCT, code: &qr::PhoneCode) {
    let width = item.rcItem.right - item.rcItem.left;
    let side = code.side() as i32;
    let size = width / (side + 8);
    let start = (width - size * side) / 2;
    draw::fill(item.hDC, &item.rcItem, 0xffffff);
    for (row, cells) in code.rows().enumerate() {
        for (col, &dark) in cells.iter().enumerate() {
            if dark != 0 {
                let x = start + col as i32 * size;
                let y = start + row as i32 * size;
                draw::fill(item.hDC, &draw::rect(x, y, size, size), 0);
            }
        }
    }
}

fn busy(hwnd: HWND, value: bool) {
    for id in [EDIT, FILE, PASTE, IDOK] {
        child(hwnd, id).enable(!value);
    }
}

impl Prompt {
    fn start(&self, hwnd: HWND, work: impl FnOnce() -> Found + Send + 'static) {
        let (send, receive) = mpsc::channel();
        if std::thread::Builder::new()
            .spawn(move || {
                let _ = send.send(work());
            })
            .is_err()
        {
            layout(hwnd, FAILED, false, false);
            return;
        }
        self.job.set(Some(receive));
        busy(hwnd, true);
        child(hwnd, LABEL).set("Reading QR code…");
        child(hwnd, IDCANCEL).focus();
    }

    fn poll(&self, hwnd: HWND) {
        let Some(job) = self.job.take() else { return };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => Err(FAILED),
            Err(mpsc::TryRecvError::Empty) => return self.job.set(Some(job)),
        };
        let edit = child(hwnd, EDIT);
        match result {
            Ok(qr::Code::Phone(code)) => {
                edit.set("");
                edit.message(EM_EMPTYUNDOBUFFER, 0, 0);
                let _ = self.phone.set((Instant::now(), code));
                layout(hwnd, qr::PHONE, true, false);
            }
            Ok(qr::Code::Setup(setup)) => {
                busy(hwnd, false);
                let link = Zeroizing::new(wide(setup.uri.as_str()));
                edit.message(WM_SETTEXT, 0, link.as_ptr() as isize);
                edit.message(EM_EMPTYUNDOBUFFER, 0, 0);
                layout(
                    hwnd,
                    "One-time code found. Choose OK to continue with this setup link.",
                    false,
                    false,
                );
                child(hwnd, IDOK).focus();
            }
            Err(reason) => {
                busy(hwnd, false);
                layout(hwnd, reason, false, false);
                edit.focus();
            }
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    // SAFETY: the shared prompt lives through DialogBoxIndirectParamW. Only
    // this UI thread touches its cells. No borrow spans a nested message loop.
    let prompt = unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
        }
        (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Prompt).as_ref()
    };
    let Some(prompt) = prompt else { return 0 };
    let edit = child(hwnd, EDIT);
    let close = |ok: bool| {
        edit.set("");
        edit.message(EM_EMPTYUNDOBUFFER, 0, 0);
        // SAFETY: the live dialog on its own thread.
        unsafe { EndDialog(hwnd, isize::from(ok)) };
    };
    match msg {
        WM_INITDIALOG => {
            modal::arm(hwnd);
            widgets::dress(hwnd);
            theme::style_text(child(hwnd, LABEL).0, Face::Body, theme::Tone::Plain, true);
            edit.message(EM_SETLIMITTEXT, 32768, 0);
            layout(hwnd, HINT, false, false);
            edit.focus();
            return 0;
        }
        WM_TIMER if wp == modal::TIMER => {
            if modal::on_timer(hwnd, wp)
                || prompt
                    .phone
                    .get()
                    .is_some_and(|(at, _)| at.elapsed().as_secs() >= 90)
            {
                close(false);
            } else {
                prompt.poll(hwnd);
            }
        }
        WM_DRAWITEM if wp == PICTURE as usize && lp != 0 => {
            if let Some((_, code)) = prompt.phone.get() {
                // SAFETY: Windows supplies the owner-draw item during WM_DRAWITEM.
                draw_code(unsafe { &*(lp as *const DRAWITEMSTRUCT) }, code);
            }
        }
        WM_COMMAND if wp >> 16 == 0 => {
            modal::touch();
            let id = (wp & 0xffff) as i32;
            if id == IDCANCEL || modal::must_close() {
                close(false);
            } else if prompt.phone.get().is_some() {
                if id == SHOW {
                    layout(hwnd, qr::SCAN, true, true);
                }
            } else {
                match id {
                    FILE => {
                        if let Some(path) = pick_file(hwnd, None, true)
                            && !modal::must_close()
                        {
                            prompt.start(hwnd, move || qr::file(&path));
                        }
                    }
                    PASTE => match clipboard::screenshot(hwnd) {
                        Ok((bytes, dib)) => prompt.start(hwnd, move || qr::image(&bytes, dib)),
                        Err(reason) => layout(hwnd, reason, false, false),
                    },
                    IDOK if unsafe { IsWindowEnabled(edit.0) } != 0 => {
                        let value = edit
                            .input()
                            .ok_or(otpsetup::EMPTY)
                            .and_then(|v| otpsetup::read(&v));
                        prompt.setup.set(Some(value));
                        close(true);
                    }
                    _ => return 0,
                }
            }
        }
        _ => return 0,
    }
    1
}

pub(super) fn prompt(owner: HWND) -> saving::Result<Option<otpsetup::Setup>> {
    let template = dialog::Template::build(TITLE, [240, 120], |t| {
        t.item(0x0082, 0, LABEL as u16, [0; 4], "");
        t.item(
            0x0081,
            WS_TABSTOP | (ES_PASSWORD | ES_AUTOHSCROLL) as u32,
            EDIT as u16,
            [0; 4],
            "",
        );
        for (id, name) in [
            (FILE, "Choose QR &image…"),
            (PASTE, "&Paste screenshot"),
            (SHOW, "&Show QR code for phone"),
            (IDOK, "OK"),
            (IDCANCEL, "Cancel"),
        ] {
            let style = if id == IDOK {
                BS_DEFPUSHBUTTON
            } else {
                BS_PUSHBUTTON
            };
            t.item(0x0080, WS_TABSTOP | style as u32, id as u16, [0; 4], name);
        }
        t.item(0x0082, 0xD, PICTURE as u16, [0; 4], ""); // SS_OWNERDRAW
        8
    })
    .aligned();
    let state = Prompt::default();
    // SAFETY: state and template outlive the modal call.
    let ok = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null_mut()),
            template.as_ptr().cast(),
            owner,
            Some(procedure),
            &raw const state as isize,
        )
    };
    if ok == 1 {
        state.setup.take().transpose()
    } else {
        Ok(None)
    }
}
