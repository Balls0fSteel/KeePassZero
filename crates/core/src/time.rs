//! Times in a KDBX document.
//!
//! KDBX 4 stores base64 of a little-endian `i64` count of seconds since
//! 0001-01-01T00:00:00Z; KDBX 3.1 stores ISO 8601 text. [`Timestamp`] is that count of
//! seconds (proleptic Gregorian calendar, UTC). [`Time`] is one time element as read: the
//! raw text is kept, so an odd value is never "repaired" and a save can write it back.
//!
//! Date math is the days-from-civil algorithm, written here (no date crate).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;

const SECS_PER_DAY: i64 = 86_400;

/// Days from 0001-01-01 to 1970-01-01.
const DAYS_YEAR1_TO_UNIX: i64 = 719_162;

/// Seconds from 0001-01-01T00:00:00Z to the Unix epoch.
pub const UNIX_EPOCH_SECONDS: i64 = DAYS_YEAR1_TO_UNIX * SECS_PER_DAY;

/// Seconds since 0001-01-01T00:00:00Z, UTC, proleptic Gregorian calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(pub i64);

/// A calendar date and time of day in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Timestamp {
    /// 0001-01-01T00:00:00Z.
    pub const YEAR_ONE: Timestamp = Timestamp(0);

    pub fn from_unix(unix_seconds: i64) -> Option<Timestamp> {
        unix_seconds.checked_add(UNIX_EPOCH_SECONDS).map(Timestamp)
    }

    pub fn to_unix(self) -> Option<i64> {
        self.0.checked_sub(UNIX_EPOCH_SECONDS)
    }

    /// From a calendar date and time (UTC). `None` for an invalid date or time of day.
    pub fn from_civil(c: Civil) -> Option<Timestamp> {
        if !(1..=12).contains(&c.month)
            || c.day < 1
            || c.day > days_in_month(c.year, c.month)
            || c.hour > 23
            || c.minute > 59
            || c.second > 59
        {
            return None;
        }
        let days = days_from_civil(c.year, c.month, c.day)?.checked_add(DAYS_YEAR1_TO_UNIX)?;
        let secs = i64::from(c.hour) * 3600 + i64::from(c.minute) * 60 + i64::from(c.second);
        days.checked_mul(SECS_PER_DAY)?.checked_add(secs).map(Timestamp)
    }

    pub fn to_civil(self) -> Civil {
        let days = self.0.div_euclid(SECS_PER_DAY);
        let rem = self.0.rem_euclid(SECS_PER_DAY);
        // `days` is at most ~1.07e14 in magnitude, far from overflow in the steps below.
        let (year, month, day) = civil_from_days(days - DAYS_YEAR1_TO_UNIX);
        Civil {
            year,
            month,
            day,
            hour: u32::try_from(rem / 3600).unwrap_or(0),
            minute: u32::try_from(rem % 3600 / 60).unwrap_or(0),
            second: u32::try_from(rem % 60).unwrap_or(0),
        }
    }

    /// RFC 3339 in UTC, e.g. `2024-01-02T03:04:05Z`. Years outside 0000-9999 (which RFC
    /// 3339 cannot express) are written with as many digits as needed and a sign if negative.
    pub fn to_rfc3339(self) -> String {
        let c = self.to_civil();
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            c.year, c.month, c.day, c.hour, c.minute, c.second
        )
    }

    /// KDBX 4 form: base64 of the little-endian `i64`.
    pub fn to_kdbx4(self) -> String {
        B64.encode(self.0.to_le_bytes())
    }

    /// Parse the KDBX 4 form. `None` unless it is base64 of exactly 8 bytes.
    pub fn parse_kdbx4(text: &str) -> Option<Timestamp> {
        let bytes = B64.decode(text.trim()).ok()?;
        let arr: [u8; 8] = bytes.as_slice().try_into().ok()?;
        Some(Timestamp(i64::from_le_bytes(arr)))
    }

    /// Parse ISO 8601 / RFC 3339 as KDBX 3.1 writes it: `YYYY-MM-DDTHH:MM:SS`, optional
    /// fraction (ignored: the raw text keeps it), then `Z`, `+HH:MM`, `-HH:MM`, `+HHMM` or
    /// nothing (taken as UTC; the core has no time zone, D6).
    pub fn parse_iso8601(text: &str) -> Option<Timestamp> {
        let s = text.trim().as_bytes();
        let num = |from: usize, len: usize| -> Option<u32> {
            let part = s.get(from..from.checked_add(len)?)?;
            if !part.iter().all(u8::is_ascii_digit) {
                return None;
            }
            std::str::from_utf8(part).ok()?.parse().ok()
        };
        let sep = |at: usize, allowed: &[u8]| s.get(at).is_some_and(|c| allowed.contains(c));
        if !(sep(4, b"-") && sep(7, b"-") && sep(10, b"Tt ") && sep(13, b":") && sep(16, b":")) {
            return None;
        }
        let civil = Civil {
            year: i64::from(num(0, 4)?),
            month: num(5, 2)?,
            day: num(8, 2)?,
            hour: num(11, 2)?,
            minute: num(14, 2)?,
            second: num(17, 2)?,
        };
        let base = Timestamp::from_civil(civil)?;
        let mut i = 19;
        if s.get(i) == Some(&b'.') {
            i += 1;
            let start = i;
            while s.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            if i == start {
                return None;
            }
        }
        let offset_secs: i64 = match s.get(i) {
            None => 0,
            Some(b'Z' | b'z') if i + 1 == s.len() => 0,
            Some(&sign @ (b'+' | b'-')) => {
                let (hh, mm) = if s.len() == i + 6 && sep(i + 3, b":") {
                    (num(i + 1, 2)?, num(i + 4, 2)?)
                } else if s.len() == i + 5 {
                    (num(i + 1, 2)?, num(i + 3, 2)?)
                } else {
                    return None;
                };
                if hh > 23 || mm > 59 {
                    return None;
                }
                let off = i64::from(hh) * 3600 + i64::from(mm) * 60;
                if sign == b'+' { off } else { -off }
            }
            _ => return None,
        };
        // Local time = UTC + offset, so UTC = local - offset.
        base.0.checked_sub(offset_secs).map(Timestamp)
    }
}

impl std::fmt::Display for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

/// One time element as read: the raw text, and its value when it parses.
///
/// `Debug` shows only the parsed value: the raw text is file content.
#[derive(Clone, PartialEq, Eq)]
pub struct Time {
    raw: String,
    value: Option<Timestamp>,
}

/// How a time element was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeEncoding {
    /// KDBX 4: base64 seconds.
    Binary,
    /// KDBX 3.1: ISO 8601 text.
    Text,
    /// Neither parses; only the raw text is kept.
    Unparsed,
}

impl std::fmt::Debug for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.value {
            Some(ts) => write!(f, "Time({ts})"),
            None => f.write_str("Time(<unparsed, redacted>)"),
        }
    }
}

impl Time {
    /// Read a time element's text, in either encoding. Never fails: an unparseable value is
    /// kept as raw text with no [`Timestamp`].
    pub fn parse(raw: &str) -> Time {
        let value = Timestamp::parse_kdbx4(raw).or_else(|| Timestamp::parse_iso8601(raw));
        Time {
            raw: raw.to_owned(),
            value,
        }
    }

    /// A new time in the KDBX 4 encoding.
    pub fn kdbx4(ts: Timestamp) -> Time {
        Time {
            raw: ts.to_kdbx4(),
            value: Some(ts),
        }
    }

    pub fn value(&self) -> Option<Timestamp> {
        self.value
    }

    /// The text exactly as read.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn encoding(&self) -> TimeEncoding {
        if self.value.is_none() {
            TimeEncoding::Unparsed
        } else if Timestamp::parse_kdbx4(&self.raw).is_some() {
            TimeEncoding::Binary
        } else {
            TimeEncoding::Text
        }
    }
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

pub(crate) fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> Option<i64> {
    let y = if m <= 2 { y.checked_sub(1)? } else { y };
    let era = if y >= 0 { y } else { y.checked_sub(399)? } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = i64::from((m + 9) % 12); // March = 0
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era.checked_mul(146_097)?.checked_add(doe - 719_468)
}

/// Inverse of [`days_from_civil`].
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let y = if m <= 2 { y + 1 } else { y };
    (y, u32::try_from(m).unwrap_or(1), u32::try_from(d).unwrap_or(1))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn civil(year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> Civil {
        Civil {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    #[test]
    fn year_one_is_zero() {
        assert_eq!(Timestamp::from_civil(civil(1, 1, 1, 0, 0, 0)), Some(Timestamp(0)));
        assert_eq!(Timestamp(0).to_rfc3339(), "0001-01-01T00:00:00Z");
        assert_eq!(Timestamp(-1).to_rfc3339(), "0000-12-31T23:59:59Z");
    }

    #[test]
    fn unix_epoch() {
        assert_eq!(Timestamp::from_unix(0), Some(Timestamp(62_135_596_800)));
        assert_eq!(Timestamp(62_135_596_800).to_rfc3339(), "1970-01-01T00:00:00Z");
        assert_eq!(
            Timestamp::from_unix(1_700_000_000).unwrap().to_rfc3339(),
            "2023-11-14T22:13:20Z"
        );
        assert_eq!(
            Timestamp::from_unix(1_700_000_000).unwrap().to_unix(),
            Some(1_700_000_000)
        );
        assert_eq!(Timestamp::from_unix(i64::MAX), None);
        assert_eq!(Timestamp(i64::MIN).to_unix(), None);
    }

    #[test]
    fn leap_years() {
        assert!(Timestamp::from_civil(civil(2024, 2, 29, 0, 0, 0)).is_some());
        assert!(Timestamp::from_civil(civil(2000, 2, 29, 0, 0, 0)).is_some());
        assert!(Timestamp::from_civil(civil(1900, 2, 29, 0, 0, 0)).is_none());
        assert!(Timestamp::from_civil(civil(2023, 2, 29, 0, 0, 0)).is_none());
        assert!(Timestamp::from_civil(civil(2023, 4, 31, 0, 0, 0)).is_none());
        let a = Timestamp::from_civil(civil(2024, 2, 28, 0, 0, 0)).unwrap();
        let b = Timestamp::from_civil(civil(2024, 3, 1, 0, 0, 0)).unwrap();
        assert_eq!(b.0 - a.0, 2 * 86_400);
        let a = Timestamp::from_civil(civil(2100, 2, 28, 0, 0, 0)).unwrap();
        let b = Timestamp::from_civil(civil(2100, 3, 1, 0, 0, 0)).unwrap();
        assert_eq!(b.0 - a.0, 86_400);
    }

    #[test]
    fn civil_round_trip_every_day_over_years() {
        // Every day from year 1 through 2500 and a stretch before year 1.
        let start = Timestamp::from_civil(civil(1, 1, 1, 0, 0, 0)).unwrap().0 / 86_400 - 800;
        let end = Timestamp::from_civil(civil(2500, 12, 31, 0, 0, 0)).unwrap().0 / 86_400;
        let mut prev: Option<Civil> = None;
        for day in start..=end {
            let ts = Timestamp(day * 86_400 + 3_723);
            let c = ts.to_civil();
            assert_eq!((c.hour, c.minute, c.second), (1, 2, 3));
            // from_civil accepts proleptic years <= 0 too.
            assert_eq!(Timestamp::from_civil(c), Some(ts), "{c:?}");
            if let Some(p) = prev {
                let next_day = p.day < days_in_month(p.year, p.month);
                if next_day {
                    assert_eq!((c.year, c.month, c.day), (p.year, p.month, p.day + 1));
                } else if p.month < 12 {
                    assert_eq!((c.year, c.month, c.day), (p.year, p.month + 1, 1));
                } else {
                    assert_eq!((c.year, c.month, c.day), (p.year + 1, 1, 1));
                }
            }
            prev = Some(c);
        }
    }

    #[test]
    fn far_values_do_not_panic() {
        for v in [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX] {
            let ts = Timestamp(v);
            let _ = ts.to_rfc3339();
            let _ = ts.to_unix();
            assert_eq!(Timestamp::parse_kdbx4(&ts.to_kdbx4()), Some(ts));
        }
    }

    #[test]
    fn kdbx4_encoding() {
        let ts = Timestamp::from_civil(civil(2024, 1, 2, 3, 4, 5)).unwrap();
        let text = ts.to_kdbx4();
        assert_eq!(Timestamp::parse_kdbx4(&text), Some(ts));
        assert_eq!(B64.decode(&text).unwrap(), ts.0.to_le_bytes());
        assert_eq!(Timestamp::parse_kdbx4("AAAA"), None); // 3 bytes
        assert_eq!(Timestamp::parse_kdbx4("2024-01-02T03:04:05Z"), None);
    }

    #[test]
    fn iso8601() {
        let ts = Timestamp::from_civil(civil(2024, 1, 2, 3, 4, 5)).unwrap();
        assert_eq!(Timestamp::parse_iso8601("2024-01-02T03:04:05Z"), Some(ts));
        assert_eq!(Timestamp::parse_iso8601("2024-01-02T03:04:05"), Some(ts));
        assert_eq!(Timestamp::parse_iso8601("2024-01-02T03:04:05.123Z"), Some(ts));
        assert_eq!(Timestamp::parse_iso8601("2024-01-02T05:04:05+02:00"), Some(ts));
        assert_eq!(Timestamp::parse_iso8601("2024-01-02T01:34:05-0130"), Some(ts));
        assert_eq!(
            Timestamp::parse_iso8601("0001-01-01T00:00:00Z"),
            Some(Timestamp(0))
        );
        for bad in [
            "",
            "2024-13-02T03:04:05Z",
            "2024-02-30T03:04:05Z",
            "2024-01-02T24:00:00Z",
            "2024-01-02T03:04:60Z",
            "2024-01-02T03:04:05Zjunk",
            "2024-01-02T03:04:05.Z",
            "2024/01/02T03:04:05Z",
            "+024-01-02T03:04:05Z",
            "2024-01-02T03:04:05+2:00",
        ] {
            assert_eq!(Timestamp::parse_iso8601(bad), None, "{bad}");
        }
    }

    #[test]
    fn time_keeps_raw() {
        let t = Time::parse("2024-01-02T03:04:05.5Z");
        assert_eq!(t.raw(), "2024-01-02T03:04:05.5Z");
        assert_eq!(t.encoding(), TimeEncoding::Text);
        assert_eq!(t.value().unwrap().to_rfc3339(), "2024-01-02T03:04:05Z");
        let t = Time::parse("not a time");
        assert_eq!(t.value(), None);
        assert_eq!(t.raw(), "not a time");
        assert_eq!(t.encoding(), TimeEncoding::Unparsed);
        let t = Time::kdbx4(Timestamp(63_000_000_000));
        assert_eq!(t.encoding(), TimeEncoding::Binary);
        assert_eq!(Time::parse(t.raw()), t);
    }
}
