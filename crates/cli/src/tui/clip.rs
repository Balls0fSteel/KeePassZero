//! The clipboard through the terminal (OSC 52). There is no answer: a terminal that does not
//! know the sequence, or does not allow it, ignores it. Clearing is the same write with a
//! space, so whatever took the value takes the clearing, too. (An empty write means nothing
//! to some terminals.)
use std::time::Duration;
use zeroize::Zeroizing;

pub(super) const CLEAR_AFTER: Duration = Duration::from_secs(30);
/// Terminals drop longer sequences.
const LIMIT: usize = 16 << 10;

/// tmux and screen keep every copy in a buffer list of their own, which clearing does not
/// reach. The Linux console has no clipboard.
pub(super) fn supported(tmux: bool, screen: bool, term: &str) -> bool {
    !(tmux || screen || term == "linux" || term.starts_with("tmux") || term.starts_with("screen"))
}

pub(super) fn here() -> bool {
    let set = |name| std::env::var_os(name).is_some();
    let term = std::env::var("TERM").unwrap_or_default();
    supported(set("TMUX"), set("STY"), &term)
}

/// The sequence that puts `value` on the clipboard, or `None` when it is too long.
pub(super) fn sequence(value: &[u8]) -> Option<Zeroizing<String>> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if value.len() > LIMIT {
        return None;
    }
    let mut out = Zeroizing::new(String::with_capacity(value.len().div_ceil(3) * 4 + 16));
    out.push_str("\x1b]52;c;");
    for part in value.chunks(3) {
        let byte = |i: usize| part.get(i).copied().map_or(0, u32::from);
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            let index = (bits >> (18 - 6 * i)) & 63;
            out.push(match ALPHABET.get(index as usize) {
                Some(c) if i <= part.len() => char::from(*c),
                _ => '=',
            });
        }
    }
    out.push_str("\x1b\\");
    Some(out)
}

pub(super) fn clearing() -> Zeroizing<String> {
    sequence(b" ").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_bounds() {
        let text = |v: &[u8]| sequence(v).map(|s| s.to_string());
        for (value, encoded) in [
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(text(value.as_bytes()), Some(format!("\x1b]52;c;{encoded}\x1b\\")));
        }
        assert_eq!(clearing().as_str(), "\x1b]52;c;IA==\x1b\\");
        assert!(text(&vec![b'x'; LIMIT + 1]).is_none());
        assert!(supported(false, false, "xterm-256color"));
        assert!(!supported(true, false, "xterm") && !supported(false, false, "screen.xterm"));
    }
}
