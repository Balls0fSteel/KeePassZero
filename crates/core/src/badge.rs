//! The letter tile the apps show for an entry that has no icon of its own (D42): a letter and
//! colours made from the title alone, so that one entry looks the same in every app. Nothing
//! is stored and nothing is downloaded.

/// What to draw for one entry. Colours are `0xRRGGBB`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    /// The first letter or digit of the title, as a capital. Empty when the title has none:
    /// the app shows its key icon in these colours then.
    pub letter: String,
    pub background: u32,
    pub text: u32,
}

/// Background and letter: for a light window, then for a dark one.
const COLOURS: [[u32; 4]; 8] = [
    [0xCDEBE7, 0x0A5A55, 0x0F4A46, 0xA6EBE3], // teal
    [0xD6E4FB, 0x1F4C94, 0x20407A, 0xBAD3FC], // blue
    [0xE4DCFA, 0x55399B, 0x46327E, 0xD8CBFC], // violet
    [0xF8D9E8, 0x8E2A60, 0x6F2550, 0xFBC4DE], // pink
    [0xFBDDD5, 0x94341D, 0x742E1D, 0xFCC9BC], // red
    [0xFAE6C4, 0x7A4A00, 0x5E3D0C, 0xF7D79B], // amber
    [0xD9EDCF, 0x33611B, 0x2D4F1C, 0xC2E8B0], // green
    [0xDDE3EA, 0x3E4E60, 0x3A4754, 0xCBD6E2], // slate
];

/// The badge of an entry with this title.
pub fn badge(title: &str, dark: bool) -> Badge {
    let title = title.trim();
    let letter = title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    // FNV-1a over the lower case, so that a changed capital keeps the colour, and MurmurHash3's
    // last step, so that titles that differ in one letter spread over the colours.
    let mut hash = title
        .chars()
        .flat_map(char::to_lowercase)
        .fold(0x811C_9DC5_u32, |hash, c| {
            (hash ^ u32::from(c)).wrapping_mul(0x0100_0193)
        });
    hash = (hash ^ (hash >> 16)).wrapping_mul(0x85EB_CA6B);
    hash = (hash ^ (hash >> 13)).wrapping_mul(0xC2B2_AE35);
    hash ^= hash >> 16;
    let [light_back, light_text, dark_back, dark_text] = COLOURS
        .get(hash as usize % COLOURS.len())
        .copied()
        .unwrap_or_default();
    let (background, text) = if dark {
        (dark_back, dark_text)
    } else {
        (light_back, light_text)
    };
    Badge {
        letter,
        background,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letter_is_the_first_letter_or_digit() {
        for (title, letter) in [
            ("Northwind Bank", "N"),
            ("  élan", "É"),
            ("[old] shop", "O"),
            ("1Mail", "1"),
            ("ßig", "SS"),
            ("メール", "メ"),
            ("—", ""),
            ("", ""),
        ] {
            assert_eq!(badge(title, false).letter, letter, "{title}");
        }
    }

    #[test]
    fn the_colour_depends_on_the_title_only() {
        assert_eq!(badge("Example Mail", false), badge(" example mail ", false));
        let dark = badge("Example Mail", true);
        let light = badge("Example Mail", false);
        assert_eq!(dark.letter, light.letter);
        assert_ne!(dark.background, light.background);
        // The same in every version: people learn the colours of their entries.
        assert_eq!(light.background, badge("EXAMPLE MAIL", false).background);
    }

    #[test]
    fn common_titles_use_all_colours() {
        let mut seen: Vec<u32> = (0..64)
            .map(|n| badge(&format!("Shop {n}"), false).background)
            .collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), COLOURS.len());
    }

    /// WCAG AA for text of any size: at least 4.5 to 1.
    #[test]
    fn every_letter_can_be_read() {
        fn light(rgb: u32) -> f64 {
            let part = |shift: u32| {
                let v = f64::from((rgb >> shift) & 0xFF) / 255.0;
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
        }
        for [a, b, c, d] in COLOURS {
            for (back, text) in [(a, b), (c, d)] {
                let (x, y) = (light(back), light(text));
                let contrast = (x.max(y) + 0.05) / (x.min(y) + 0.05);
                assert!(contrast >= 4.5, "{back:06x} {text:06x}: {contrast:.2}");
            }
        }
    }
}
