//! The icon beside the clock (the notification area): how it looks, what it says and what a click
//! on it means. What the app then does is in `away.rs`.

/// What closing the last window does while the program is to keep running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// Hide it. The database stays as it is.
    Hide,
    /// A save runs: hide when it has ended well.
    Wait,
    /// Lock first, as closing does: a changed form becomes a draft, an unlock that runs stops.
    LockFirst,
    /// Close as without the icon, with the question about a draft that is only in memory.
    Close,
}

/// What a window is in the middle of when it is closed.
#[derive(Clone, Copy, Default)]
pub struct Doing {
    /// An encrypted draft that could not be stored.
    pub emergency: bool,
    pub writing: bool,
    /// The form is open and something was changed in it.
    pub typed: bool,
    pub unlocking: bool,
}

pub fn leave(doing: Doing) -> Leave {
    match doing {
        Doing { emergency: true, .. } => Leave::Close,
        Doing { writing: true, .. } => Leave::Wait,
        Doing { typed: true, .. } | Doing { unlocking: true, .. } => Leave::LockFirst,
        _ => Leave::Hide,
    }
}

/// What the user wants from the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Open,
    /// The menu, at this place on the screen.
    Menu(i32, i32),
}

/// From the parameters of the icon's message. The numbers are the ones of `shellapi.h` and
/// `winuser.h`: `NIN_SELECT` (a click), `NIN_KEYSELECT` (Enter or the space bar) and
/// `WM_CONTEXTMENU` (a right click or the menu key).
pub fn wish(wp: usize, lp: isize) -> Option<Wish> {
    match lp as u16 {
        0x400 | 0x401 => Some(Wish::Open),
        0x7B => Some(Wish::Menu(
            i32::from(wp as u16 as i16),
            i32::from((wp >> 16) as u16 as i16),
        )),
        _ => None,
    }
}

/// The words over the icon. Never a name or a path: anyone who passes can read them.
pub fn tip(unlocked: bool) -> &'static str {
    if unlocked {
        "VaultBadger: unlocked"
    } else {
        "VaultBadger: locked"
    }
}

/// Pixels in blue, green, red and opacity, without their colours: the icon while all is locked.
pub fn grey(pixels: &mut [u8]) {
    for [blue, green, red, _] in pixels.as_chunks_mut::<4>().0 {
        let light = (u32::from(*blue) * 11 + u32::from(*green) * 59 + u32::from(*red) * 30) / 100;
        [*blue, *green, *red] = [light as u8; 3];
    }
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use super::*;
    use std::cell::RefCell;
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::HWND,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::LoadIconWithScaleDown, HiDpi::*, Shell::*, WindowsAndMessaging::*},
    };
    use windows_sys::core::w;

    /// The message the icon sends to its window.
    pub const MESSAGE: u32 = WM_APP + 1;
    /// The timer on its window that tries again after Explorer did not answer.
    pub const RETRY: usize = 1;

    struct Shown {
        window: HWND,
        unlocked: bool,
        dpi: u32,
        picture: HICON,
        /// Explorer has it.
        there: bool,
    }
    thread_local! { static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) }; }
    #[cfg(test)]
    thread_local! {
        /// Tests show no icon and say here whether one would be there.
        pub static PRETEND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Whether the user can see the icon, so that a window may hide behind it.
    pub fn there() -> bool {
        #[cfg(test)]
        if PRETEND.get() {
            return true;
        }
        SHOWN.with_borrow(|s| s.as_ref().is_some_and(|s| s.there))
    }

    /// Show the icon of `window` as it must be now, or with `None` take it away. Cheap when
    /// nothing changed.
    pub fn show(window: HWND, unlocked: Option<bool>) {
        let Some(unlocked) = unlocked else {
            remove();
            return;
        };
        let dpi = taskbar_dpi();
        let same = SHOWN.with_borrow(|s| s.as_ref().is_some_and(|s| s.unlocked == unlocked && s.dpi == dpi));
        if same {
            return;
        }
        let picture = picture(SM_CXSMICON, dpi, unlocked);
        let before = SHOWN.with_borrow_mut(|s| {
            let there = s.as_ref().is_some_and(|s| s.there);
            s.replace(Shown {
                window,
                unlocked,
                dpi,
                picture,
                there,
            })
        });
        put();
        if let Some(before) = before {
            // SAFETY: a picture made here that Explorer has copied and nothing shows now.
            unsafe { DestroyIcon(before.picture) };
        }
    }

    /// Explorer started again: it has no icon of ours any more.
    pub fn again() {
        SHOWN.with_borrow_mut(|s| {
            if let Some(s) = s {
                s.there = false;
            }
        });
        put();
    }

    /// Give the icon to Explorer. While that does not work, a timer tries again: at a sign-in
    /// this program can be there before the taskbar is.
    pub fn put() {
        SHOWN.with_borrow_mut(|s| {
            let Some(s) = s else { return };
            let mut data = about(s.window);
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
            data.uCallbackMessage = MESSAGE;
            data.hIcon = s.picture;
            copy(&mut data.szTip, tip(s.unlocked));
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            // SAFETY: a structure with its size set, about a window of this thread.
            unsafe {
                // An icon that was added although Explorer answered too late can be changed.
                let had = s.there;
                s.there = Shell_NotifyIconW(NIM_MODIFY, &data) != 0;
                if !s.there {
                    s.there = Shell_NotifyIconW(NIM_ADD, &data) != 0;
                }
                if s.there {
                    if !had {
                        Shell_NotifyIconW(NIM_SETVERSION, &data);
                    }
                    KillTimer(s.window, RETRY);
                } else {
                    SetTimer(s.window, RETRY, 2000, None);
                }
            }
        });
    }

    pub fn remove() {
        if let Some(s) = SHOWN.take() {
            // SAFETY: as above; the picture was made here.
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &about(s.window));
                KillTimer(s.window, RETRY);
                DestroyIcon(s.picture);
            }
        }
    }

    /// Say once that the program still runs.
    pub fn tell(title: &str, text: &str) {
        SHOWN.with_borrow(|s| {
            let Some(s) = s.as_ref().filter(|s| s.there) else {
                return;
            };
            let mut data = about(s.window);
            data.uFlags = NIF_INFO;
            data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
            copy(&mut data.szInfoTitle, title);
            copy(&mut data.szInfo, text);
            data.hBalloonIcon = picture(SM_CXICON, s.dpi, true);
            // SAFETY: as above.
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &data);
                DestroyIcon(data.hBalloonIcon);
            }
        });
    }

    fn about(window: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            ..Default::default()
        }
    }

    /// `text` with a NUL after it, cut if it must be.
    fn copy(into: &mut [u16], text: &str) {
        let last = into.len().saturating_sub(1);
        for (to, unit) in into.iter_mut().take(last).zip(text.encode_utf16()) {
            *to = unit;
        }
    }

    /// The taskbar can be on a display with another scale than the windows.
    fn taskbar_dpi() -> u32 {
        // SAFETY: plain queries.
        unsafe {
            let bar = FindWindowW(w!("Shell_TrayWnd"), std::ptr::null());
            match if bar.is_null() { 0 } else { GetDpiForWindow(bar) } {
                0 => GetDpiForSystem(),
                dpi => dpi,
            }
        }
    }

    /// Each window owns two icons. Replace them on a scale change and detach them at destruction.
    pub fn window_icons(window: HWND, dpi: Option<u32>) {
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let icon = dpi.map_or(null_mut(), |dpi| picture(metric, dpi, true));
            // SAFETY: only called for our own window. WM_SETICON returns the previous
            // per-window handle, which we created here and Windows no longer uses.
            unsafe {
                let old = SendMessageW(window, WM_SETICON, kind as usize, icon as isize) as HICON;
                if !old.is_null() {
                    DestroyIcon(old);
                }
            }
        }
    }

    /// The icon of the program in one of the sizes of Windows.
    fn picture(size: SYSTEM_METRICS_INDEX, dpi: u32, unlocked: bool) -> HICON {
        // SAFETY: the first icon in this program, or one of the system; both are freed here
        // unless they are given back.
        unsafe {
            let side = GetSystemMetricsForDpi(size, dpi);
            let mut icon: HICON = null_mut();
            LoadIconWithScaleDown(GetModuleHandleW(std::ptr::null()), 1 as _, side, side, &mut icon);
            if icon.is_null() {
                icon = CopyIcon(LoadIconW(null_mut(), IDI_APPLICATION));
            }
            if unlocked {
                return icon;
            }
            let locked = without_colour(icon);
            if locked.is_null() {
                return icon;
            }
            DestroyIcon(icon);
            locked
        }
    }

    /// A grey copy of `icon`, or null.
    fn without_colour(icon: HICON) -> HICON {
        // SAFETY: bitmaps and a context that are freed here, and a buffer of the size that the
        // header asks for.
        unsafe {
            let mut info = ICONINFO::default();
            if GetIconInfo(icon, &mut info) == 0 {
                return null_mut();
            }
            let mut size = BITMAP::default();
            GetObjectW(info.hbmColor, size_of::<BITMAP>() as i32, (&raw mut size).cast());
            let mut made = null_mut();
            if size.bmWidth > 0 && size.bmHeight > 0 && size.bmWidth <= 256 && size.bmHeight <= 256 {
                let mut header = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: size.bmWidth,
                        biHeight: size.bmHeight,
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let rows = size.bmHeight as u32;
                let mut pixels = vec![0u8; (size.bmWidth * size.bmHeight * 4) as usize];
                let screen = GetDC(null_mut());
                let bits = pixels.as_mut_ptr().cast();
                if GetDIBits(screen, info.hbmColor, 0, rows, bits, &mut header, DIB_RGB_COLORS) != 0 {
                    grey(&mut pixels);
                    let bits = pixels.as_ptr().cast();
                    if SetDIBits(screen, info.hbmColor, 0, rows, bits, &header, DIB_RGB_COLORS) != 0 {
                        made = CreateIconIndirect(&info);
                    }
                }
                ReleaseDC(null_mut(), screen);
            }
            DeleteObject(info.hbmColor);
            DeleteObject(info.hbmMask);
            made
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn both_looks_can_be_made_at_every_scale() {
            for dpi in [96, 144, 192, 288] {
                for unlocked in [true, false] {
                    let icon = picture(SM_CXICON, dpi, unlocked);
                    assert!(!icon.is_null());
                    // SAFETY: made above.
                    unsafe { DestroyIcon(icon) };
                }
            }
            let mut text = [7u16; 4];
            text[3] = 0;
            copy(&mut text, "abcdef");
            assert_eq!(text, [97, 98, 99, 0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_hides_only_what_has_nothing_unsaved() {
        let idle = Doing::default();
        assert_eq!(leave(idle), Leave::Hide);
        assert_eq!(leave(Doing { typed: true, ..idle }), Leave::LockFirst);
        assert_eq!(
            leave(Doing {
                unlocking: true,
                ..idle
            }),
            Leave::LockFirst
        );
        // The form of a save that runs may come back: wait for it.
        assert_eq!(
            leave(Doing {
                writing: true,
                typed: true,
                ..idle
            }),
            Leave::Wait
        );
        assert_eq!(
            leave(Doing {
                emergency: true,
                writing: true,
                ..idle
            }),
            Leave::Close
        );
    }

    #[test]
    fn clicks_and_keys_on_the_icon_are_read() {
        // The place comes in the other parameter, and can be left of or above the first display.
        let at = (((-5i16) as u16 as usize) << 16) | (-300i16) as u16 as usize;
        assert_eq!(wish(at, 0x0001_0400), Some(Wish::Open));
        assert_eq!(wish(at, 0x0001_0401), Some(Wish::Open));
        assert_eq!(wish(at, 0x0001_007B), Some(Wish::Menu(-300, -5)));
        // A plain move, press or release does nothing: version 4 sends those as well.
        for other in [0x200, 0x201, 0x202, 0x204, 0x205, 0x406] {
            assert_eq!(wish(at, other), None);
        }
    }

    #[test]
    fn the_tip_names_the_state_only_and_grey_keeps_the_shape() {
        assert_eq!(
            (tip(true), tip(false)),
            ("VaultBadger: unlocked", "VaultBadger: locked")
        );
        let mut pixels = [0, 0, 255, 128, 90, 90, 90, 0];
        grey(&mut pixels);
        assert_eq!(pixels, [76, 76, 76, 128, 90, 90, 90, 0]);
    }
}
