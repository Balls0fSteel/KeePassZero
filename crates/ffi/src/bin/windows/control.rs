//! A child control, by its handle: the messages the window sends to its own controls.
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::InvalidateRect,
    UI::{
        Input::KeyboardAndMouse::{EnableWindow, SetFocus},
        WindowsAndMessaging::*,
    },
};
use zeroize::Zeroizing;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[derive(Copy, Clone)]
pub struct Control(pub HWND);
impl Control {
    pub fn set(self, text: &str) {
        unsafe {
            SetWindowTextW(self.0, wide(text).as_ptr());
        }
    }
    pub fn focus(self) {
        unsafe {
            SetFocus(self.0);
        }
    }
    pub fn enable(self, b: bool) {
        unsafe {
            EnableWindow(self.0, b.into());
        }
    }
    pub fn message(self, msg: u32, wp: usize, lp: isize) -> isize {
        unsafe { SendMessageW(self.0, msg, wp, lp) }
    }
    pub fn input(self) -> Option<Zeroizing<String>> {
        // SAFETY: a synchronous read on the owning thread, including a terminator.
        unsafe {
            let n = GetWindowTextLengthW(self.0);
            let mut buf = Zeroizing::new(vec![0u16; n as usize + 1]);
            if GetWindowTextW(self.0, buf.as_mut_ptr(), n + 1) != n {
                return None;
            }
            buf.pop();
            String::from_utf16(&buf).ok().map(Zeroizing::new)
        }
    }
    pub fn reset(self) {
        self.message(LB_RESETCONTENT, 0, 0);
    }
    /// A check box is ticked.
    pub fn checked(self) -> bool {
        self.message(BM_GETCHECK, 0, 0) == 1
    }
    pub fn set_checked(self, on: bool) {
        self.message(BM_SETCHECK, usize::from(on), 0);
    }
    /// The chosen line of a drop-down list.
    pub fn choice(self) -> Option<usize> {
        usize::try_from(self.message(CB_GETCURSEL, 0, 0)).ok()
    }
    pub fn pick(self, index: usize) {
        self.message(CB_SETCURSEL, index, 0);
    }
    pub fn drop_reset(self) {
        self.message(CB_RESETCONTENT, 0, 0);
    }
    pub fn drop_add(self, text: &str) {
        self.message(CB_ADDSTRING, 0, wide(text).as_ptr() as isize);
    }
    pub fn add(self, s: &str) -> bool {
        self.message(LB_ADDSTRING, 0, wide(s).as_ptr() as isize) >= 0
    }
    pub fn first(self) {
        self.message(LB_SETCURSEL, 0, 0);
    }
    pub fn index(self) -> usize {
        self.message(LB_GETCURSEL, 0, 0) as usize
    }
    /// Draw it again soon.
    pub fn redraw(self) {
        // SAFETY: a live control of this thread.
        unsafe {
            InvalidateRect(self.0, std::ptr::null(), 0);
        }
    }
}

/// Stops a list from drawing while it is filled; dropping it draws the result.
pub struct Quiet(Control);
impl Quiet {
    pub fn new(list: Control) -> Self {
        list.message(WM_SETREDRAW, 0, 0);
        Self(list)
    }
}
impl Drop for Quiet {
    fn drop(&mut self) {
        self.0.message(WM_SETREDRAW, 1, 0);
        // SAFETY: a live control of this thread.
        unsafe {
            InvalidateRect(self.0.0, std::ptr::null(), 1);
        }
    }
}
