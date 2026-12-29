//! The signs for the standard icons of a KeePass file, by their number. All are in both
//! "Segoe Fluent Icons" and "Segoe MDL2 Assets" but three, in the order of `looks::ICON_NAMES`.

/// Signs those fonts do not have; `draw::icon` draws them. The numbers are at the end of the
/// private range, where the fonts have nothing.
pub const PAW: char = '\u{F8F0}';
pub const APPLE: char = '\u{F8F1}';
pub const LETTER_W: char = '\u{F8F2}';

/// The sign for icon `id`; the key (icon 0) for a number no list names.
pub fn icon_glyph(id: u32) -> char {
    const SIGNS: [u16; 69] = [
        0xE8D7, 0xE774, 0xE7BA, 0xE968, 0xE718, 0xE716, 0xEA86, 0xE70B, 0xE839, 0xE779, // 0
        0xE8A5, 0xE722, 0xEC05, 0xE192, 0xE945, 0xE8FE, 0xE735, 0xE958, 0xE7F4, 0xE715, // 10
        0xE713, 0xE77F, 0xE7C3, 0xECA5, 0xE7E8, 0xE896, 0xEDA2, 0xE74E, 0xE9CE, 0xE7EF, // 20
        0xE756, 0xE749, 0xF0E2, 0xE768, 0xE9E9, 0xE977, 0xE7B8, 0xE825, 0xE7F8, 0xE823, // 30
        0xE721, 0xE7C1, 0xE950, 0xE74D, 0xF000, 0xE711, 0xE946, 0xEBD2, 0xE8B7, 0xE838, // 40
        0xE8E5, 0xE785, 0xE72E, 0xE73E, 0xE70F, 0xE91B, 0xE82D, 0xEA37, 0xEF58, 0xEC7A, // 50
        0xE80F, 0xE734, 0xF8F0, 0xEC0A, 0xF8F1, 0xF8F2, 0xE8C7, 0xEB95, 0xE8EA, // 60
    ];
    let sign = SIGNS.get(id as usize).copied().unwrap_or(0xE8D7);
    char::from_u32(u32::from(sign)).unwrap_or('\u{E8D7}')
}

/// The sign that stands on an entry's tile or before a group instead of the usual one; `None`
/// for the plain key (0), which stands for "no icon chosen", and for a number no list names.
pub fn standard(id: u32) -> Option<char> {
    (1..69).contains(&id).then(|| icon_glyph(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_but_the_plain_key_has_a_sign() {
        assert_eq!(standard(0), None);
        assert!((1..69).all(|id| standard(id).is_some()));
        assert_eq!(standard(69), None);
        assert_eq!(icon_glyph(0), '\u{E8D7}');
        assert_eq!(icon_glyph(u32::MAX), '\u{E8D7}');
        assert_eq!(icon_glyph(68), '\u{E8EA}');
    }
}
