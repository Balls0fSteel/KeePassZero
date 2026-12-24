//! The question before an unusually expensive unlock, as in the other apps: a hostile file
//! can ask for gigabytes of memory before its password is checked.
use crate::KdfCost;
use std::sync::{Mutex, MutexGuard};

/// What `check` says about a cost nobody has allowed. A client that sees it at an unlock
/// asks with `question`, and after `allow` tries again.
pub const ASK: &str = "Unlocking this database asks for unusually much memory or work.";

#[derive(Default)]
struct State {
    asked: Option<KdfCost>,
    allowed: Vec<KdfCost>,
}

static STATE: Mutex<State> = Mutex::new(State {
    asked: None,
    allowed: Vec::new(),
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the key derivation of this file may run. What the user allowed holds until the
/// program ends, for exactly that cost.
pub fn check(bytes: &[u8]) -> Result<(), &'static str> {
    let cost = crate::kdf_cost_slice(bytes).map_err(|_| "Cannot read the KDBX header.")?;
    let mut state = state();
    if !cost.unusual || state.allowed.contains(&cost) {
        return Ok(());
    }
    state.asked = Some(cost);
    Err(ASK)
}

/// The text for the user about the last refused cost.
pub fn question() -> Option<String> {
    let state = state();
    let cost = state.asked.as_ref()?;
    let what = match cost.memory_bytes {
        0 => format!("{} rounds of work", cost.rounds),
        memory => format!(
            "{} MiB of memory and {} passes over it",
            memory.div_ceil(1 << 20),
            cost.rounds
        ),
    };
    Some(format!(
        "It needs {what} before the password can be checked. If the file came from someone else, it may be made to freeze your computer. Go on only if you know this file."
    ))
}

/// The user said yes to `shown`, the text of `question`. When another file was asked about
/// meanwhile this allows nothing, and the next try asks again.
pub fn allow(shown: &str) {
    if question().as_deref() == Some(shown) {
        let mut state = state();
        if let Some(cost) = state.asked.take() {
            state.allowed.push(cost);
        }
    }
}

/// This very file was unlocked before, so its cost was agreed to then.
pub fn agree(bytes: &[u8]) {
    if let Ok(cost) = crate::kdf_cost_slice(bytes)
        && cost.unusual
    {
        state().allowed.push(cost);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_unusual_cost_is_asked_about_once_and_only_that_one() {
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/");
        let file = std::fs::read_dir(fixture)
            .unwrap()
            .flatten()
            .filter_map(|f| std::fs::read(f.path()).ok())
            .find(|b| {
                // KDBX 3.1: version 4 would also check a hash of the changed header.
                b.get(10) == Some(&3)
                    && crate::kdf_cost_slice(b)
                        .is_ok_and(|c| !c.unusual && c.memory_bytes == 0 && c.rounds > 0)
            })
            .unwrap();
        assert_eq!(check(&file), Ok(()));
        // The rounds of AES-KDF are stored as eight bytes; make them unusual.
        let rounds = crate::kdf_cost_slice(&file).unwrap().rounds.to_le_bytes();
        let with = |rounds_now: u64| {
            let mut file = file.clone();
            let at = file.windows(8).position(|w| w == rounds).unwrap();
            file.splice(at..at + 8, rounds_now.to_le_bytes());
            file
        };
        let (one, two) = (with(300_000_000), with(300_000_001));
        assert_eq!(check(&one), Err(ASK));
        let shown = question().unwrap();
        assert!(shown.contains("300000000 rounds"));
        // Another window asks about its own file: the answer is not for that one.
        assert_eq!(check(&two), Err(ASK));
        allow(&shown);
        assert_eq!(check(&two), Err(ASK));
        assert_eq!(check(&one), Err(ASK));
        allow(&question().unwrap());
        assert_eq!(check(&one), Ok(()));
        assert_eq!(check(&two), Err(ASK));
        agree(&two);
        assert_eq!(check(&two), Ok(()));
    }
}
