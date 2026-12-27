//! What the Windows, Linux and terminal apps show alike: names for the standard icons, the
//! kinds of character in a shown password, and how many backups to keep.

/// A plain name for each of KeePass's 69 standard icons, by index, for pickers and screen readers.
pub const ICON_NAMES: [&str; 69] = [
    "Key",
    "Globe",
    "Warning",
    "Server",
    "Pin",
    "People",
    "Puzzle piece",
    "Note",
    "Network",
    "Contact card",
    "Document",
    "Camera",
    "Antenna",
    "Key ring",
    "Lightning bolt",
    "Scanner",
    "Star badge",
    "Disc",
    "Display",
    "Envelope",
    "Gear",
    "Clipboard",
    "New document",
    "Windows",
    "Power warning",
    "Tray",
    "Drive",
    "Disk",
    "Unknown document",
    "Locked window",
    "Terminal",
    "Printer",
    "Grid",
    "Play",
    "Sliders",
    "Computer",
    "Archive box",
    "Bank",
    "PC",
    "Clock",
    "Magnifying glass",
    "Flag",
    "Memory chip",
    "Bin",
    "Paper note",
    "Cross",
    "Information",
    "Parcel",
    "Folder",
    "Open folder",
    "Zipped document",
    "Open lock",
    "Locked document",
    "Check mark",
    "Pencil",
    "Picture",
    "Book",
    "List",
    "Person with key",
    "Tools",
    "House",
    "Star",
    "Paw print",
    "Leaf",
    "Apple",
    "Letter W",
    "Dollar",
    "Certificate",
    "Phone",
];

/// The name of standard icon `id`; the key for an unknown one, as all apps draw it.
pub fn icon_name(id: u32) -> &'static str {
    usize::try_from(id)
        .ok()
        .and_then(|i| ICON_NAMES.get(i))
        .unwrap_or(&ICON_NAMES[0])
}

/// A character of a shown password, as it is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharKind {
    /// Letters of any script, and spaces.
    Letter,
    Digit,
    Symbol,
}

pub fn char_kind(c: char) -> CharKind {
    if c.is_numeric() {
        CharKind::Digit
    } else if c.is_alphabetic() || c.is_whitespace() {
        CharKind::Letter
    } else {
        CharKind::Symbol
    }
}

/// `text` as runs of one kind: the kind and the run's bytes in `text`. Nothing is copied, so
/// the caller's wiped buffer stays the only one.
pub fn runs(text: &str) -> impl Iterator<Item = (CharKind, std::ops::Range<usize>)> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, first) = chars.next()?;
        let kind = char_kind(first);
        while chars.next_if(|(_, c)| char_kind(*c) == kind).is_some() {}
        let end = chars.peek().map_or(text.len(), |(i, _)| *i);
        Some((kind, start..end))
    })
}

pub const BACKUPS_DEFAULT: u32 = 10;
pub const BACKUPS_MIN: u32 = 1;
pub const BACKUPS_MAX: u32 = 100;

/// How many backups of a database a save keeps. A settings file changed by hand cannot turn
/// them off.
pub fn clamp_backups(count: u32) -> u32 {
    count.clamp(BACKUPS_MIN, BACKUPS_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_have_different_names() {
        let mut names = ICON_NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 69);
        assert_eq!(icon_name(68), "Phone");
        assert_eq!(icon_name(69), "Key");
        assert_eq!(icon_name(u32::MAX), "Key");
    }

    #[test]
    fn runs_cover_the_text_in_order() {
        use CharKind::*;
        let text = "ab12-\u{e9}x \u{663}!?";
        let found: Vec<_> = runs(text).map(|(k, r)| (k, &text[r])).collect();
        assert_eq!(
            found,
            [
                (Letter, "ab"),
                (Digit, "12"),
                (Symbol, "-"),
                (Letter, "\u{e9}x "),
                (Digit, "\u{663}"),
                (Symbol, "!?")
            ]
        );
        assert_eq!(runs("").count(), 0);
    }

    #[test]
    fn backups_stay_in_range() {
        assert_eq!(clamp_backups(0), 1);
        assert_eq!(clamp_backups(7), 7);
        assert_eq!(clamp_backups(5000), 100);
    }
}
