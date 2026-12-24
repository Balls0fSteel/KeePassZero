//! The expiry a person types, in the script and the terminal app. Always UTC: neither the
//! core nor this tool knows a time zone.

use kpz_core::Timestamp;

pub(crate) const BAD: &str = "write the date as YYYY-MM-DD or YYYY-MM-DD HH:MM (UTC)";

/// `None` for an empty text. A day alone means its first second.
pub(crate) fn parse(text: &str) -> Result<Option<Timestamp>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let full = match text.len() {
        10 => format!("{text} 00:00:00"),
        16 => format!("{text}:00"),
        _ => text.to_owned(),
    };
    Timestamp::parse_iso8601(&full).map(Some).ok_or(BAD)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_days_and_times() {
        let show = |s| parse(s).map(|t| t.map(|t| t.to_rfc3339()));
        assert_eq!(show(" "), Ok(None));
        assert_eq!(show("2030-01-31"), Ok(Some("2030-01-31T00:00:00Z".into())));
        assert_eq!(show("2030-01-31 07:05"), Ok(Some("2030-01-31T07:05:00Z".into())));
        assert_eq!(
            show("2030-01-31T07:05:09Z"),
            Ok(Some("2030-01-31T07:05:09Z".into()))
        );
        for bad in [
            "tomorrow",
            "2030-02-31",
            "31.01.2030",
            "2030-1-1",
            "2030-01-31 25:00",
        ] {
            assert!(parse(bad).is_err());
        }
    }
}
