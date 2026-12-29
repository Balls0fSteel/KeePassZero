//! Times in the user's own time zone, the date box, and the order of text in the user's
//! language.
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, SYSTEMTIME},
    Globalization::LCMapStringEx,
    Graphics::Gdi::InvalidateRect,
    System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        TzSpecificLocalTimeToSystemTime,
    },
    UI::{
        Controls::{
            BST_CHECKED, DTM_CLOSEMONTHCAL, DTM_GETMONTHCAL, DTM_GETSYSTEMTIME, DTM_SETFORMATW,
            DTM_SETSYSTEMTIME, ICC_DATE_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
        },
        Input::KeyboardAndMouse::EnableWindow,
        WindowsAndMessaging::{BM_GETCHECK, BM_SETCHECK, SendMessageW},
    },
};
use windows_sys::core::w;

/// Seconds between 1601, where Windows counts from, and 1970.
const EPOCH: i64 = 11_644_473_600;

/// A minute on the user's clock: year, month, day, hour, minute.
pub type Minute = [u16; 5];

fn local(unix: i64) -> Option<SYSTEMTIME> {
    let ticks = u64::try_from(unix.checked_add(EPOCH)?.checked_mul(10_000_000)?).ok()?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: plain conversions between live structures.
    unsafe {
        (FileTimeToSystemTime(&file, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) != 0)
            .then_some(local)
    }
}

/// The Unix time of a minute on the user's clock.
pub fn unix(minute: Minute) -> Option<i64> {
    let [year, month, day, hour, minute] = minute;
    let local = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        ..Default::default()
    };
    let (mut utc, mut file) = (SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: plain conversions between live structures.
    let done = unsafe {
        TzSpecificLocalTimeToSystemTime(null(), &local, &mut utc) != 0
            && SystemTimeToFileTime(&utc, &mut file) != 0
    };
    let ticks = u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime);
    done.then(|| (ticks / 10_000_000) as i64 - EPOCH)
}

/// `YYYY-MM-DD HH:MM` on the user's clock.
pub fn text(unix: i64) -> String {
    local(unix).map_or_else(
        || "unknown time".into(),
        |t| {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
            )
        },
    )
}

/// [`text`] with the seconds, for versions made within a minute.
pub fn text_with_seconds(unix: i64) -> String {
    let seconds = local(unix).map_or(0, |t| t.wSecond);
    format!("{}:{seconds:02}", text(unix))
}

/// Bytes that compare the way the user's language sorts `text`: accents and case count only
/// between texts that are the same without them, and numbers go by their value.
pub fn sort_key(text: &str) -> Vec<u8> {
    const SORTKEY: u32 = 0x400;
    const DIGITS_AS_NUMBERS: u32 = 8;
    let source: Vec<u16> = text.encode_utf16().take(256).collect();
    let map = |destination: *mut u16, room: i32| {
        // SAFETY: both buffers have the lengths passed; a null locale is the user's.
        unsafe {
            LCMapStringEx(
                null(),
                SORTKEY | DIGITS_AS_NUMBERS,
                source.as_ptr(),
                source.len() as i32,
                destination,
                room,
                null(),
                null(),
                0,
            )
        }
    };
    // For a sort key the lengths are in bytes.
    let mut key = vec![0u8; usize::try_from(map(null_mut(), 0)).unwrap_or(0)];
    if source.is_empty() || key.is_empty() || map(key.as_mut_ptr().cast(), key.len() as i32) == 0 {
        return text.to_lowercase().into_bytes();
    }
    key
}

/// Make the date box known to Windows. Call it before creating one.
pub fn register_date_box() {
    // SAFETY: registers a class of the system, once per process in effect.
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_DATE_CLASSES,
        })
    };
}

/// A date and time picker with a switch beside it, off while there is no date.
#[derive(Clone, Copy)]
pub struct DateBox {
    pub picker: HWND,
    pub on: HWND,
}
impl DateBox {
    fn message(self, msg: u32, wp: usize, lp: isize) -> isize {
        // SAFETY: a live control of this thread; pointers passed here outlive the call.
        unsafe { SendMessageW(self.picker, msg, wp, lp) }
    }

    pub fn set_up(self) {
        // The quoted spaces keep the text off the frame.
        self.message(DTM_SETFORMATW, 0, w!("'  'yyyy-MM-dd  HH:mm") as isize);
    }

    fn is_on(self) -> bool {
        // SAFETY: a query of the switch, a check box of this thread.
        unsafe { SendMessageW(self.on, BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
    }

    /// The switch was turned: the date can be changed only while it is on.
    pub fn follow_switch(self) {
        // SAFETY: a control of this thread.
        unsafe {
            EnableWindow(self.picker, i32::from(self.is_on()));
            InvalidateRect(self.picker, null(), 0);
        }
    }

    /// Turn the switch, as a click does.
    fn turn(self, on: bool) {
        // SAFETY: a message to a check box of this thread.
        unsafe { SendMessageW(self.on, BM_SETCHECK, usize::from(on), 0) };
        self.follow_switch();
    }

    /// Show a time. Without one the switch is off and `offer` is there for when it is turned on.
    /// `false` when it cannot show this time.
    pub fn show(self, unix: Option<i64>, offer: i64) -> bool {
        self.message(DTM_CLOSEMONTHCAL, 0, 0);
        let set = |at: i64| {
            local(at).is_some_and(|t| self.message(DTM_SETSYSTEMTIME, 0, (&raw const t) as isize) != 0)
        };
        // The box would go on showing the date it had: off, it claims nothing.
        let shown = unix.is_some_and(set);
        self.turn(shown);
        shown || (unix.is_none() && set(offer))
    }

    /// The time chosen, or `None` while the switch is off.
    pub fn chosen(self) -> Option<Minute> {
        let mut t = SYSTEMTIME::default();
        (self.is_on() && self.message(DTM_GETSYSTEMTIME, 0, (&raw mut t) as isize) == 0)
            .then_some([t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute])
    }

    /// The calendar below the box is open.
    pub fn open(self) -> bool {
        self.message(DTM_GETMONTHCAL, 0, 0) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minute_goes_to_the_clock_and_back() {
        for at in [0, 86_400 * 365, 1_700_000_040, 4_102_444_800] {
            let t = local(at).map(|t| [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute]);
            assert_eq!(t.and_then(unix), Some(at));
            assert_eq!(text(at).len(), 16);
        }
        assert_eq!(text(i64::MIN), "unknown time");
        assert_eq!(unix([2026, 13, 1, 0, 0]), None);
    }

    #[test]
    fn text_sorts_like_the_language_does() {
        let mut words = ["zebra", "Éva", "eve", "a10", "A2", ""];
        words.sort_by_cached_key(|w| sort_key(w));
        assert_eq!(words, ["", "A2", "a10", "Éva", "eve", "zebra"]);
    }
}
