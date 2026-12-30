//! A single website sign-in or registration. Only an account index and the result of fresh,
//! local verification can leave the question dialog.
use super::{ALLOW, Answer, Question, Template, show, wide};
use crate::{
    control::Control,
    dialog::MARGIN,
    draw,
    theme::{self, Face, Tone, px},
};
use kpz_ffi::{
    BrowserPasskeyChoice, BrowserPasskeyRequest, BrowserVerification, Vault,
    desktop::browser_gate::verify_passkey_user,
};
use std::cell::Cell;
use std::path::Path;
use std::sync::{Arc, mpsc};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Controls::EM_EMPTYUNDOBUFFER, WindowsAndMessaging::*},
};

pub(super) const TITLE: &str = "Sign in with a passkey";
pub(super) const CREATE: &str = "Create passkey";
pub(super) const ACCOUNT: u16 = 2010;
const LABEL: u16 = 2011;
pub(super) const PASSWORD: u16 = 2012;
const STATUS: u16 = 2013;

pub(super) fn choose(
    owner: HWND,
    asked_by: &str,
    request: &BrowserPasskeyRequest,
    database: &Arc<Vault>,
    key_file: Option<&Path>,
    abort: &dyn Fn() -> bool,
) -> Option<BrowserPasskeyChoice> {
    if request.accounts.is_empty() {
        return None;
    }
    let (title, question, account) = if let Some(name) = &request.create_for {
        let destination = if request.accounts.len() == 1 {
            "KeePassZero will save a new entry in “Browser Passwords”."
        } else {
            "Save to"
        };
        (
            CREATE,
            "Create a passkey for",
            format!("Account: {name}\n\n{destination}"),
        )
    } else {
        (TITLE, "Sign in to", "Choose an account".to_owned())
    };
    let text = format!(
        "{question} {}?\nPasskey for: {}\n\nAsked by: {asked_by}\nConnection: {}\n\n{account}",
        request.origin, request.rp_id, request.association,
    );
    let prompt = Prompt {
        request,
        database,
        key_file,
        job: Cell::new(None),
    };
    match show(owner, title, &text, Question::Passkey(prompt), abort) {
        Answer::Passkey(choice) => Some(choice),
        _ => None,
    }
}

pub(super) struct Prompt<'a> {
    request: &'a BrowserPasskeyRequest,
    database: &'a Arc<Vault>,
    key_file: Option<&'a Path>,
    job: Cell<Option<(u32, mpsc::Receiver<bool>)>>,
}

fn child(hwnd: HWND, id: u16) -> Control {
    // SAFETY: controls of the current modal dialog, on the UI thread.
    Control(unsafe { GetDlgItem(hwnd, i32::from(id)) })
}

impl Prompt<'_> {
    fn picker(&self) -> bool {
        self.request.create_for.is_none() || self.request.accounts.len() > 1
    }

    pub(super) fn action(&self) -> &'static str {
        if self.request.create_for.is_some() {
            CREATE
        } else {
            "Sign in"
        }
    }

    pub(super) fn fields(&self, t: &mut Template) -> u16 {
        let mut count = 1;
        if self.picker() {
            let style = WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32;
            t.item(0x0085, style, ACCOUNT, [0; 4], "");
            count += 1;
        }
        t.item(0x0082, 0, STATUS, [0; 4], "");
        let hint = match self.request.verification {
            BrowserVerification::Discouraged => return count,
            BrowserVerification::Required => "Master password required to verify it’s you",
            BrowserVerification::Preferred => "Master password (leave blank to skip verification)",
        };
        t.item(0x0082, 0, LABEL, [0; 4], hint);
        t.item(
            0x0081,
            WS_TABSTOP | (ES_PASSWORD | ES_AUTOHSCROLL) as u32,
            PASSWORD,
            [0; 4],
            "",
        );
        count + 2
    }

    pub(super) fn arrange(&self, hwnd: HWND, mut y: i32, width: i32) -> Option<i32> {
        let x = px(MARGIN);
        if self.picker() {
            let account = child(hwnd, ACCOUNT);
            for (i, label) in self.request.accounts.iter().enumerate() {
                // A missing item would shift all later account indices. Fail closed.
                if account.message(CB_ADDSTRING, 0, wide(label).as_ptr() as isize) != i as isize {
                    return None;
                }
            }
            if self.request.accounts.len() == 1 {
                account.pick(0);
            } else if self.request.create_for.is_some()
                && let Some(index) = self.request.suggested_index
                && (index as usize) < self.request.accounts.len()
            {
                account.pick(index as usize);
            }
            // SAFETY: this dialog's combo box. The height includes the expanded list.
            unsafe { MoveWindow(account.0, x, y, width, px(220), 0) };
            y += px(40);
        }
        // SAFETY: all controls are children of this dialog.
        unsafe {
            if self.request.verification != BrowserVerification::Discouraged {
                let label = child(hwnd, LABEL);
                theme::style_text(label.0, Face::Body, Tone::Plain, true);
                MoveWindow(label.0, x, y, width, px(24), 0);
                y += px(26);
                theme::place_edit(child(hwnd, PASSWORD).0, &draw::rect(x, y, width, px(34)), 0, 0);
                y += px(42);
            }
            let status = child(hwnd, STATUS);
            theme::style_text(status.0, Face::Body, Tone::Quiet, true);
            MoveWindow(status.0, x, y, width, px(24), 0);
        }
        Some(y + px(24))
    }

    pub(super) fn wipe(&self, hwnd: HWND) {
        if self.request.verification != BrowserVerification::Discouraged {
            let edit = child(hwnd, PASSWORD);
            edit.set("");
            edit.message(EM_EMPTYUNDOBUFFER, 0, 0);
        }
    }

    fn busy(&self, hwnd: HWND, busy: bool) {
        if self.picker() {
            child(hwnd, ACCOUNT).enable(!busy);
        }
        for id in [PASSWORD, ALLOW] {
            child(hwnd, id).enable(!busy);
        }
        if busy {
            child(hwnd, STATUS).set("Verifying…");
            child(hwnd, IDCANCEL as u16).focus();
        } else {
            child(hwnd, STATUS).set("Could not verify your master password. Try again.");
            child(hwnd, PASSWORD).focus();
        }
    }

    pub(super) fn approve(&self, hwnd: HWND) -> Option<BrowserPasskeyChoice> {
        if let Some(job) = self.job.take() {
            self.job.set(Some(job));
            return None;
        }
        let status = child(hwnd, STATUS);
        let index = if !self.picker() {
            0
        } else {
            let account = child(hwnd, ACCOUNT);
            let Some(index) = account.choice().filter(|&i| i < self.request.accounts.len()) else {
                status.set(if self.request.create_for.is_some() {
                    "Choose where to save this passkey."
                } else {
                    "Choose an account to sign in."
                });
                account.focus();
                return None;
            };
            u32::try_from(index).ok()?
        };
        let presence = Some(BrowserPasskeyChoice {
            index,
            verified: false,
        });
        if self.request.verification == BrowserVerification::Discouraged {
            return presence;
        }
        let edit = child(hwnd, PASSWORD);
        let password = edit.input();
        self.wipe(hwnd);
        let Some(password) = password else {
            self.busy(hwnd, false);
            return None;
        };
        if password.is_empty() {
            if self.request.verification == BrowserVerification::Preferred {
                return presence;
            }
            status.set("Enter your master password to continue.");
            edit.focus();
            return None;
        }
        // Keep Deny, expiry and lock responsive while the key file and KDF are
        // checked. A closed dialog drops its receiver, discarding any late answer.
        let vault = self.database.clone();
        let key = self.key_file.map(Path::to_owned);
        let (send, receive) = mpsc::channel();
        if std::thread::Builder::new()
            .spawn(move || {
                let _ = send.send(verify_passkey_user(&vault, &password, key.as_deref()));
            })
            .is_err()
        {
            self.busy(hwnd, false);
            return None;
        }
        self.job.set(Some((index, receive)));
        self.busy(hwnd, true);
        None
    }

    pub(super) fn poll(&self, hwnd: HWND) -> Option<BrowserPasskeyChoice> {
        let (index, receive) = self.job.take()?;
        match receive.try_recv() {
            Ok(true) => {
                return Some(BrowserPasskeyChoice {
                    index,
                    verified: true,
                });
            }
            Ok(false) | Err(mpsc::TryRecvError::Disconnected) => self.busy(hwnd, false),
            Err(mpsc::TryRecvError::Empty) => self.job.set(Some((index, receive))),
        }
        None
    }
}
