//! What the terminal can show: its own 16 colours, so that light and dark themes both work, a
//! 24-bit accent where COLORTERM says so, or none at all. Line art falls back to ASCII where
//! the locale is not UTF-8. Only the fixed strings here ever reach the terminal as styles.

/// What a piece of text is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ink {
    Normal,
    Bold,
    Dim,
    /// Titles and the frame of the part that has the keys.
    Accent,
    Heading,
    /// The chosen row of the part that has the keys.
    Selected,
    /// The chosen row of a part that has not.
    Chosen,
    /// Where one types, and the one that is typed in.
    Field,
    /// An empty one with what to type.
    Hint,
    Warn,
    Good,
    Fair,
    Bad,
    /// Digits and symbols of a shown password.
    Digit,
    Symbol,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Colors {
    None,
    Basic,
    True,
}

#[derive(Clone, Copy)]
pub(super) struct Theme {
    pub colors: Colors,
    pub ascii: bool,
    /// The terminal says its background is light.
    pub light: bool,
}

impl Theme {
    pub fn detect() -> Self {
        Self::from(|name| std::env::var(name).ok())
    }

    pub fn from(var: impl Fn(&str) -> Option<String>) -> Self {
        let set = |name: &str| var(name).filter(|v| !v.is_empty());
        let term = set("TERM").unwrap_or_default();
        let mono = set("NO_COLOR").is_some()
            || term == "dumb"
            || term.starts_with("vt1")
            || term.starts_with("vt2")
            || term.ends_with("-mono")
            || term.ends_with("-m");
        let full = matches!(set("COLORTERM").as_deref(), Some("truecolor" | "24bit"));
        // The first one set decides, as for every program.
        let locale = set("LC_ALL")
            .or_else(|| set("LC_CTYPE"))
            .or_else(|| set("LANG"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        // "foreground;background", set by some terminals. 7 and 15 are the light ones.
        let light = set("COLORFGBG").is_some_and(|v| matches!(v.rsplit(';').next(), Some("7" | "15")));
        Self {
            colors: if mono {
                Colors::None
            } else if full {
                Colors::True
            } else {
                Colors::Basic
            },
            ascii: !(locale.contains("utf-8") || locale.contains("utf8")),
            light,
        }
    }

    /// The SGR parameters. Without colours only bold, faint, underline and reverse.
    pub fn sgr(self, ink: Ink) -> &'static str {
        use Colors::{Basic, True};
        use Ink::*;
        match (ink, self.colors) {
            (Normal, _) => "0",
            (Bold, _) => "1",
            (Dim, _) => "2",
            (Field, _) => "4",
            (Hint, _) => "2;4",
            (Accent, True) => "38;2;62;134;204",
            (Accent, Basic) if self.light => "34",
            (Accent, Basic) => "36",
            (Accent, _) => "1",
            (Heading, True) => "1;38;2;62;134;204",
            (Heading, Basic) if self.light => "1;34",
            (Heading, Basic) => "1;36",
            (Heading, _) => "1",
            (Selected, True) => "48;2;47;101;160;38;2;255;255;255",
            (Selected, _) => "7",
            (Chosen, True) => "1;38;2;62;134;204",
            (Chosen, Basic) if self.light => "1;34",
            (Chosen, Basic) => "1;36",
            (Chosen, _) => "1;4",
            // Not yellow, which nobody can read on white.
            (Warn, True) => "1;38;2;196;82;150",
            (Warn, Basic) => "1;35",
            (Good, True) => "38;2;46;160;90",
            (Good, Basic) => "32",
            (Fair, True) => "38;2;190;135;20",
            (Fair, Basic) => "33",
            (Bad, True) => "38;2;210;70;70",
            (Bad, Basic) => "31",
            (Digit, True) => "1;38;2;62;134;204",
            (Digit, Basic) => "1;34",
            (Symbol, True) => "1;38;2;196;82;150",
            (Symbol, Basic) => "1;35",
            (Warn | Digit | Symbol | Good | Fair | Bad, Colors::None) => "1",
        }
    }

    pub fn glyphs(self) -> &'static Glyphs {
        if self.ascii { &ASCII } else { &UNICODE }
    }

    /// One of our own texts, never a value: its signs as this terminal has them.
    pub fn fixed(self, text: &str) -> std::borrow::Cow<'_, str> {
        if !self.ascii || text.is_ascii() {
            return text.into();
        }
        text.replace("↑↓←→", "Arrows")
            .replace("↑↓", "Up/Dn")
            .replace("←→", "<- ->")
            .replace(['·', '•'], "-")
            .replace('…', "...")
            .into()
    }
}

pub(super) struct Glyphs {
    /// Corners: top left, top right, bottom left, bottom right.
    pub corners: [&'static str; 4],
    pub across: &'static str,
    pub down: &'static str,
    /// Where a rule meets the frame: left, right.
    pub joints: [&'static str; 2],
    /// Before the chosen row.
    pub pointer: &'static str,
    pub dot: &'static str,
    pub more: &'static str,
    pub star: &'static str,
    pub full: &'static str,
    pub empty: &'static str,
    /// Tree: a line passing, a branch, the last branch.
    pub tree: [&'static str; 3],
    pub newline: char,
}

const UNICODE: Glyphs = Glyphs {
    corners: ["╭", "╮", "╰", "╯"],
    across: "─",
    down: "│",
    joints: ["├", "┤"],
    pointer: "›",
    dot: "·",
    more: "…",
    star: "★",
    full: "━",
    empty: "─",
    tree: ["│ ", "├ ", "└ "],
    newline: '↵',
};

const ASCII: Glyphs = Glyphs {
    corners: ["+", "+", "+", "+"],
    across: "-",
    down: "|",
    joints: ["+", "+"],
    pointer: ">",
    dot: "-",
    more: "~",
    star: "*",
    full: "#",
    empty: ".",
    tree: ["| ", "|-", "`-"],
    newline: '|',
};

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(vars: &[(&str, &str)]) -> Theme {
        Theme::from(|name| vars.iter().find(|v| v.0 == name).map(|v| v.1.to_owned()))
    }

    #[test]
    fn the_terminal_decides_colours_and_lines() {
        let plain = theme(&[("TERM", "xterm"), ("LANG", "en_US.UTF-8")]);
        assert!(plain.colors == Colors::Basic && !plain.ascii && !plain.light);
        let full = theme(&[("COLORTERM", "truecolor"), ("LC_CTYPE", "C.utf8")]);
        assert!(full.colors == Colors::True && !full.ascii);
        // LC_ALL wins, and no locale at all is not UTF-8.
        assert!(theme(&[("LC_ALL", "C"), ("LANG", "C.UTF-8")]).ascii && theme(&[]).ascii);
        for vars in [
            [("NO_COLOR", "1"), ("COLORTERM", "truecolor")],
            [("TERM", "vt100"), ("COLORTERM", "24bit")],
            [("TERM", "xterm-mono"), ("LANG", "C.UTF-8")],
        ] {
            assert!(theme(&vars).colors == Colors::None);
        }
        assert!(theme(&[("COLORFGBG", "0;default;15")]).light);
        assert_eq!(theme(&[]).fixed("Copy… · ↑↓ Move"), "Copy... - Up/Dn Move");
    }
}
