//! Database settings, key derivation and cipher, emptying the recycle bin and
//! moving a group. The rules and parsing have no Win32 in them, so they run in
//! tests without a desktop; the settings form at the end is the only part that
//! needs one. Every change here is saved by the same verified, merging write as
//! an entry edit. The preview refuses key derivation costs it would not open
//! again (`session::check_cost`), so the form refuses them first.
use super::saving::SettingsChange;
use kpz_ffi::{
    CipherKind, DatabaseSettings, GroupInfo, KdfSettings, KdfWeakness, UNUSUAL_AES_ROUNDS,
    UNUSUAL_ARGON2_MEMORY, UNUSUAL_ARGON2_WORK, VaultInfo, kdf_settings_weakness,
};

#[cfg(windows)]
use super::form::{self, Answers, Item};

/// The actions behind the Database button, in list order.
pub const ACTIONS: [&str; 7] = [
    "Change master key…",
    "Database settings…",
    "Empty the recycle bin…",
    "Move the selected group…",
    "Password health…",
    "Import…",
    "Export as CSV…",
];

pub const TEXT_LIMIT: usize = 256;
pub const DESCRIPTION_LIMIT: usize = 4096;
/// Largest Argon2 memory the preview creates or opens.
pub const ARGON_MEMORY_MAX_MIB: u64 = 512;
pub const ARGON_MEMORY_MIN_MIB: u64 = 8;
pub const ARGON_ITERATIONS_MAX: u64 = 1000;
pub const ARGON_LANES_MAX: u32 = 64;
pub const AES_ROUNDS_MIN: u64 = 10_000;
const MIB: u64 = 1 << 20;
const HISTORY_ITEMS_MAX: i32 = 10_000;
const HISTORY_SIZE_MAX_MIB: u64 = 1024;

/// KDF names in drop-down order.
pub const KDF_NAMES: [&str; 3] = ["Argon2id", "Argon2d", "AES-KDF"];
/// Cipher names in drop-down order.
pub const CIPHER_NAMES: [&str; 3] = ["AES-256", "ChaCha20", "Twofish"];

/// What the open database has now.
#[derive(Clone)]
pub struct Current {
    pub settings: DatabaseSettings,
    pub kdf: KdfSettings,
    pub cipher: CipherKind,
}

/// The settings sheet as text, one field per box.
pub struct Fields<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub user_name: &'a str,
    pub recycle_bin: bool,
    pub history_items: &'a str,
    pub history_size_mib: &'a str,
    pub kdf: usize,
    pub memory_mib: &'a str,
    /// Argon2 iterations, or AES-KDF rounds.
    pub rounds: &'a str,
    pub lanes: &'a str,
    pub cipher: usize,
}

/// Initial text of the key derivation boxes.
pub struct KdfText {
    pub kind: usize,
    pub memory_mib: String,
    pub rounds: String,
    pub lanes: String,
}

pub fn kdf_text(kdf: &KdfSettings) -> KdfText {
    let mib = |bytes: u64| {
        if bytes.is_multiple_of(MIB) {
            (bytes / MIB).to_string()
        } else {
            format!("{:.3}", bytes as f64 / MIB as f64)
        }
    };
    match *kdf {
        KdfSettings::Argon2id {
            memory,
            iterations,
            parallelism,
        }
        | KdfSettings::Argon2d {
            memory,
            iterations,
            parallelism,
        } => KdfText {
            kind: usize::from(matches!(kdf, KdfSettings::Argon2d { .. })),
            memory_mib: mib(memory),
            rounds: iterations.to_string(),
            lanes: parallelism.to_string(),
        },
        // Sensible numbers for the boxes that AES-KDF does not use.
        KdfSettings::AesKdf { rounds } => KdfText {
            kind: 2,
            memory_mib: "64".into(),
            rounds: rounds.to_string(),
            lanes: "2".into(),
        },
    }
}

pub fn cipher_index(cipher: CipherKind) -> usize {
    match cipher {
        CipherKind::Aes256 => 0,
        CipherKind::ChaCha20 => 1,
        CipherKind::Twofish => 2,
    }
}

fn cipher_at(index: usize) -> Option<CipherKind> {
    [CipherKind::Aes256, CipherKind::ChaCha20, CipherKind::Twofish]
        .get(index)
        .copied()
}

/// Whether the preview opens a database with this derivation (the same limits as
/// `session::check_cost`: nothing unusual, Argon2 memory up to 512 MiB).
pub fn kdf_within_limits(kdf: &KdfSettings) -> Result<(), &'static str> {
    match *kdf {
        KdfSettings::AesKdf { rounds } => {
            if rounds > UNUSUAL_AES_ROUNDS {
                return Err("Too many AES-KDF rounds for this version.");
            }
        }
        KdfSettings::Argon2id {
            memory,
            iterations,
            parallelism,
        }
        | KdfSettings::Argon2d {
            memory,
            iterations,
            parallelism,
        } => {
            if memory > ARGON_MEMORY_MAX_MIB * MIB || memory > UNUSUAL_ARGON2_MEMORY {
                return Err("Argon2 memory above 512 MiB is not supported in this version.");
            }
            if memory.saturating_mul(iterations) > UNUSUAL_ARGON2_WORK {
                return Err("Memory times iterations is too large for this version.");
            }
            if parallelism == 0 || iterations == 0 {
                return Err("Iterations and parallelism must be at least 1.");
            }
        }
    }
    Ok(())
}

fn whole(text: &str, what: &'static str) -> Result<u64, String> {
    let t = text.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("{what}: enter a whole number."));
    }
    t.parse()
        .map_err(|_| format!("{what}: that number is too large."))
}

/// New key derivation parameters from the boxes, within the preview limits.
pub fn parse_kdf(kind: usize, memory_mib: &str, rounds: &str, lanes: &str) -> Result<KdfSettings, String> {
    let kdf = if kind == 2 {
        let rounds = whole(rounds, "AES-KDF rounds")?;
        if rounds < AES_ROUNDS_MIN {
            return Err(format!("AES-KDF rounds: use at least {AES_ROUNDS_MIN}."));
        }
        KdfSettings::AesKdf { rounds }
    } else if kind < 2 {
        let memory = whole(memory_mib, "Argon2 memory")?;
        if !(ARGON_MEMORY_MIN_MIB..=ARGON_MEMORY_MAX_MIB).contains(&memory) {
            return Err(format!(
                "Argon2 memory: use {ARGON_MEMORY_MIN_MIB} to {ARGON_MEMORY_MAX_MIB} MiB."
            ));
        }
        let iterations = whole(rounds, "Argon2 iterations")?;
        if !(1..=ARGON_ITERATIONS_MAX).contains(&iterations) {
            return Err(format!("Argon2 iterations: use 1 to {ARGON_ITERATIONS_MAX}."));
        }
        let parallelism = whole(lanes, "Argon2 parallelism")?;
        if !(1..=u64::from(ARGON_LANES_MAX)).contains(&parallelism) {
            return Err(format!("Argon2 parallelism: use 1 to {ARGON_LANES_MAX}."));
        }
        let (memory, parallelism) = (memory * MIB, parallelism as u32);
        if kind == 0 {
            KdfSettings::Argon2id {
                memory,
                iterations,
                parallelism,
            }
        } else {
            KdfSettings::Argon2d {
                memory,
                iterations,
                parallelism,
            }
        }
    } else {
        return Err("Choose a key derivation function.".into());
    };
    kdf_within_limits(&kdf)?;
    Ok(kdf)
}

fn plain_text(raw: &str, limit: usize, what: &str) -> Result<String, String> {
    if raw.chars().count() > limit {
        return Err(format!("{what} is too long."));
    }
    if raw.chars().any(char::is_control) {
        return Err(format!("{what} cannot contain control characters."));
    }
    Ok(raw.to_owned())
}

pub fn history_size_text(bytes: i64) -> String {
    match u64::try_from(bytes) {
        Err(_) => String::new(),
        Ok(b) if b.is_multiple_of(MIB) => (b / MIB).to_string(),
        Ok(b) => format!("{:.3}", b as f64 / MIB as f64),
    }
}

fn history_items(text: &str) -> Result<i32, String> {
    if text.trim().is_empty() {
        return Ok(-1);
    }
    let n = whole(text, "Versions kept")?;
    i32::try_from(n)
        .ok()
        .filter(|n| *n <= HISTORY_ITEMS_MAX)
        .ok_or_else(|| {
            format!("Versions kept: use 0 to {HISTORY_ITEMS_MAX}, or leave it blank for no limit.")
        })
}

fn history_size(text: &str, original: i64) -> Result<i64, String> {
    // An untouched box keeps the exact stored size, which need not be whole MiB.
    if text == history_size_text(original) {
        return Ok(original);
    }
    if text.trim().is_empty() {
        return Ok(-1);
    }
    let value: f64 = text
        .trim()
        .parse()
        .map_err(|_| "History size: enter a number of MiB.".to_owned())?;
    if !value.is_finite() || value < 0.0 || value > HISTORY_SIZE_MAX_MIB as f64 {
        return Err(format!(
            "History size: use 0 to {HISTORY_SIZE_MAX_MIB} MiB, or leave it blank for no limit."
        ));
    }
    Ok((value * MIB as f64).round() as i64)
}

/// The change the sheet asks for. KDF and cipher come back `None` when unchanged.
pub fn build(current: &Current, f: &Fields) -> Result<SettingsChange, String> {
    let settings = DatabaseSettings {
        name: plain_text(f.name.trim(), TEXT_LIMIT, "The name")?,
        description: plain_text(f.description.trim(), DESCRIPTION_LIMIT, "The description")?,
        default_user_name: plain_text(f.user_name.trim(), TEXT_LIMIT, "The default user name")?,
        recycle_bin_enabled: f.recycle_bin,
        history_max_items: history_items(f.history_items)?,
        history_max_size: history_size(f.history_size_mib, current.settings.history_max_size)?,
        color: current.settings.color.clone(),
    };
    let before = kdf_text(&current.kdf);
    let kdf_same = f.kdf == before.kind
        && f.rounds == before.rounds
        && (f.kdf == 2 || (f.memory_mib == before.memory_mib && f.lanes == before.lanes));
    let kdf = if kdf_same {
        None
    } else {
        Some(parse_kdf(f.kdf, f.memory_mib, f.rounds, f.lanes)?)
    };
    let cipher = cipher_at(f.cipher).ok_or("Choose a cipher.")?;
    Ok(SettingsChange {
        settings,
        kdf,
        cipher: (cipher != current.cipher).then_some(cipher),
    })
}

/// The inline warning for key derivation below the floor (D27), the same words as the Mac.
pub fn weakness_text(weakness: KdfWeakness) -> &'static str {
    match weakness {
        KdfWeakness::LowMemory => {
            "Less than 32 MiB of memory makes guessing the password much cheaper for an attacker. Use 64 MiB or more."
        }
        KdfWeakness::FewIterations => {
            "Fewer than 2 iterations makes guessing the password cheaper for an attacker. Use 2 or more."
        }
        KdfWeakness::FewRounds => {
            "Fewer than 100,000 rounds makes guessing the password much cheaper for an attacker. Use millions."
        }
    }
}

/// The line said once after unlock when the database's key derivation is already below the
/// floor (D27, R21): never a question, never a refusal. `None` when it reaches the floor.
pub fn unlock_warning(info: &VaultInfo) -> Option<String> {
    kdf_settings_weakness(info.kdf).map(|weakness| {
        format!(
            "Weak key derivation: {} Open Database settings to change it.",
            weakness_text(weakness)
        )
    })
}

/// The settings form's weak-key-derivation rule (D27): a **new** weak setting is shown as a
/// warning and needs the same Save pressed a second time (`warned` remembers what was warned
/// about); it is never refused. Settings that are unchanged (an already-weak file that keeps
/// them) pass at once: the note on the form already says so.
pub fn weak_gate(
    warned: &mut Option<KdfSettings>,
    current: &KdfSettings,
    requested: Option<&KdfSettings>,
) -> Result<(), String> {
    let Some(requested) = requested.filter(|r| *r != current) else {
        return Ok(());
    };
    let Some(weakness) = kdf_settings_weakness(*requested) else {
        *warned = None;
        return Ok(());
    };
    if warned.as_ref() == Some(requested) {
        return Ok(());
    }
    *warned = Some(*requested);
    Err(format!(
        "{} Press Save again to keep these numbers anyway.",
        weakness_text(weakness)
    ))
}

/// The line about the key derivation settings the database has now: what the form says
/// about the floor, and a warning when the file is already below it (never a question).
pub fn kdf_note(current: &KdfSettings) -> String {
    let base = "Key derivation: higher numbers slow every unlock, for you and for an attacker. Change the numbers when you change the algorithm. Limits: Argon2 8 to 512 MiB, AES-KDF at least 10000 rounds. Below 32 MiB, 2 iterations (Argon2) or 100,000 rounds (AES-KDF) you are warned.";
    match kdf_settings_weakness(*current) {
        Some(weakness) => format!(
            "{base} This database is already below that: {} It stays as it is unless you change it.",
            weakness_text(weakness)
        ),
        None => base.to_owned(),
    }
}

/// Everything below the root that a group can move into: not itself, nothing under
/// it, not its parent (no change), and nothing in or under the recycle bin. The id and an
/// indented label of each, in tree order.
pub fn move_group_targets(folders: &[GroupInfo], id: &str) -> Vec<(String, String)> {
    let under = |g: &GroupInfo, ancestor: &str| {
        let mut at = Some(g);
        for _ in 0..=folders.len() {
            let Some(cur) = at else { return false };
            if cur.id == ancestor {
                return true;
            }
            at = cur
                .parent_id
                .as_deref()
                .and_then(|p| folders.iter().find(|f| f.id == p));
        }
        false
    };
    let parent = folders
        .iter()
        .find(|g| g.id == id)
        .and_then(|g| g.parent_id.clone());
    folders
        .iter()
        .filter(|g| {
            !g.is_recycle_bin
                && !g.in_recycle_bin
                && parent.as_deref() != Some(g.id.as_str())
                && !under(g, id)
        })
        .map(|g| {
            (
                g.id.clone(),
                format!("{}{}", "  ".repeat(g.depth as usize), g.name),
            )
        })
        .collect()
}

/// Whether a group may be chosen for moving: any but the root and the recycle bin
/// side of the tree.
pub fn can_move_group(group: Option<&GroupInfo>) -> Result<&GroupInfo, &'static str> {
    let group = group.ok_or("Select a group to move.")?;
    if group.parent_id.is_none() {
        Err("The root group cannot be moved.")
    } else if group.is_recycle_bin || group.in_recycle_bin {
        Err("Groups in the recycle bin cannot be moved. Delete them for good or leave them.")
    } else {
        Ok(group)
    }
}

/// How many entries and groups the recycle bin holds, or why there is nothing to empty.
pub fn bin_items(info: &VaultInfo, folders: &[GroupInfo]) -> Result<u64, &'static str> {
    if info.recycle_bin_id.is_none() {
        return Err("This database has no recycle bin.");
    }
    let groups = folders.iter().filter(|g| g.in_recycle_bin).count() as u64;
    match info.entries_in_recycle_bin + groups {
        0 => Err("The recycle bin is already empty."),
        n => Ok(n),
    }
}

pub fn empty_bin_text(items: u64) -> String {
    format!(
        "Delete everything in the recycle bin for good? That is {items} item{}. It cannot be recovered afterwards, except from an older backup.",
        if items == 1 { "" } else { "s" }
    )
}

// ---------------------------------------------------------------- form

#[cfg(windows)]
thread_local! {
    static CURRENT: std::cell::RefCell<Option<Current>> = const { std::cell::RefCell::new(None) };
    /// The weak key derivation the form has already warned about.
    static WARNED: std::cell::RefCell<Option<KdfSettings>> = const { std::cell::RefCell::new(None) };
}

#[cfg(windows)]
fn fields_of(a: &Answers) -> Fields<'_> {
    Fields {
        name: a.text(1),
        description: a.text(2),
        user_name: a.text(3),
        recycle_bin: a.check(4),
        history_items: a.text(5),
        history_size_mib: a.text(6),
        kdf: a.choice(8),
        memory_mib: a.text(9),
        rounds: a.text(10),
        lanes: a.text(11),
        cipher: a.choice(12),
    }
}

#[cfg(windows)]
fn edit(label: &str, initial: String) -> Item {
    Item::Edit {
        label: label.into(),
        initial,
        masked: false,
        browse: None,
    }
}

/// The database settings sheet. `None` on Cancel or when nothing changed.
#[cfg(windows)]
pub fn ask_settings(owner: windows_sys::Win32::Foundation::HWND, current: Current) -> Option<SettingsChange> {
    let kdf = kdf_text(&current.kdf);
    let s = &current.settings;
    let items = vec![
        Item::Note("Changes are saved at once. Blank limits mean no limit.".into()),
        edit("Database name", s.name.clone()),
        edit("Description", s.description.clone()),
        edit("Default user name for new entries", s.default_user_name.clone()),
        Item::Check {
            label: "Move deleted entries to the recycle bin".into(),
            initial: s.recycle_bin_enabled,
        },
        edit("Versions kept per entry", {
            if s.history_max_items < 0 {
                String::new()
            } else {
                s.history_max_items.to_string()
            }
        }),
        edit(
            "History size per entry (MiB)",
            history_size_text(s.history_max_size),
        ),
        Item::Note(kdf_note(&current.kdf)),
        Item::Combo {
            label: "Key derivation function".into(),
            items: KDF_NAMES.map(String::from).to_vec(),
            selected: kdf.kind,
        },
        edit("Argon2 memory (MiB)", kdf.memory_mib),
        edit("Argon2 iterations, or AES-KDF rounds", kdf.rounds),
        edit("Argon2 parallelism", kdf.lanes),
        Item::Combo {
            label: "Encryption cipher".into(),
            items: CIPHER_NAMES.map(String::from).to_vec(),
            selected: cipher_index(current.cipher),
        },
    ];
    CURRENT.with_borrow_mut(|c| *c = Some(current));
    WARNED.with_borrow_mut(|w| *w = None);
    let answers = form::run(owner, "Database settings", items, "Save", |a| {
        CURRENT
            .with_borrow(|c| {
                c.as_ref().map(|c| {
                    let change = build(c, &fields_of(a))?;
                    WARNED.with_borrow_mut(|w| weak_gate(w, &c.kdf, change.kdf.as_ref()))
                })
            })
            .unwrap_or(Err("Cannot read the settings.".into()))
    });
    let current = CURRENT.with_borrow_mut(Option::take);
    let (answers, current) = answers.zip(current)?;
    let change = build(&current, &fields_of(&answers)).ok()?;
    let unchanged = change.settings == current.settings && change.kdf.is_none() && change.cipher.is_none();
    (!unchanged).then_some(change)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, parent: Option<&str>, depth: u32, bin: bool, in_bin: bool) -> GroupInfo {
        GroupInfo {
            id: id.into(),
            parent_id: parent.map(Into::into),
            name: id.into(),
            notes: None,
            path: vec![],
            depth,
            icon_id: None,
            custom_icon_id: None,
            tags: vec![],
            entry_count: 0,
            group_count: 0,
            total_entry_count: 0,
            is_recycle_bin: bin,
            in_recycle_bin: in_bin,
            expires_at: None,
        }
    }

    // root > work > deep, root > other, root > bin > old
    fn tree() -> Vec<GroupInfo> {
        vec![
            group("root", None, 0, false, false),
            group("work", Some("root"), 1, false, false),
            group("deep", Some("work"), 2, false, false),
            group("other", Some("root"), 1, false, false),
            group("bin", Some("root"), 1, true, false),
            group("old", Some("bin"), 2, false, true),
        ]
    }

    fn current() -> Current {
        Current {
            settings: DatabaseSettings {
                name: "Vault".into(),
                description: String::new(),
                default_user_name: String::new(),
                recycle_bin_enabled: true,
                history_max_items: 10,
                history_max_size: 6 * 1024 * 1024,
                color: "#112233".into(),
            },
            kdf: KdfSettings::Argon2id {
                memory: 64 * MIB,
                iterations: 2,
                parallelism: 2,
            },
            cipher: CipherKind::Aes256,
        }
    }

    fn same_fields(c: &Current) -> (String, String, String) {
        let t = kdf_text(&c.kdf);
        (t.memory_mib, t.rounds, t.lanes)
    }

    #[test]
    fn an_untouched_sheet_changes_nothing_and_keeps_the_color() -> Result<(), String> {
        let c = current();
        let (memory, rounds, lanes) = same_fields(&c);
        let size = history_size_text(c.settings.history_max_size);
        let f = Fields {
            name: "Vault",
            description: "",
            user_name: "",
            recycle_bin: true,
            history_items: "10",
            history_size_mib: &size,
            kdf: 0,
            memory_mib: &memory,
            rounds: &rounds,
            lanes: &lanes,
            cipher: 0,
        };
        let change = build(&c, &f)?;
        assert!(change.settings == c.settings && change.kdf.is_none() && change.cipher.is_none());
        assert_eq!(change.settings.color, "#112233");
        Ok(())
    }

    #[test]
    fn text_and_history_boxes_are_parsed_and_bounded() -> Result<(), String> {
        let c = current();
        let (memory, rounds, lanes) = same_fields(&c);
        let with = |name: &str, items: &str, size: &str| {
            let f = Fields {
                name,
                description: " about ",
                user_name: "me",
                recycle_bin: false,
                history_items: items,
                history_size_mib: size,
                kdf: 0,
                memory_mib: &memory,
                rounds: &rounds,
                lanes: &lanes,
                cipher: 1,
            };
            build(&c, &f)
        };
        let change = with(" New name ", "", "")?;
        assert_eq!(change.settings.name, "New name");
        assert_eq!(change.settings.description, "about");
        assert_eq!(change.settings.default_user_name, "me");
        assert!(!change.settings.recycle_bin_enabled);
        assert_eq!(
            (
                change.settings.history_max_items,
                change.settings.history_max_size
            ),
            (-1, -1)
        );
        assert_eq!(change.cipher, Some(CipherKind::ChaCha20));
        let change = with("n", "0", "1.5")?;
        assert_eq!(
            (
                change.settings.history_max_items,
                change.settings.history_max_size
            ),
            (0, 1_572_864)
        );
        assert!(with("n", "10001", "").is_err());
        assert!(with("n", "-1", "").is_err());
        assert!(with("n", "x", "").is_err());
        assert!(with("n", "5", "-2").is_err());
        assert!(with("n", "5", "5000").is_err());
        assert!(with("n", "5", "abc").is_err());
        assert!(with("a\tb", "5", "").is_err());
        assert!(with(&"x".repeat(1000), "5", "").is_err());
        Ok(())
    }

    #[test]
    fn history_size_that_is_not_whole_mib_is_kept_when_untouched() {
        let odd = 1_000_000;
        let text = history_size_text(odd);
        assert_eq!(history_size(&text, odd), Ok(odd));
        assert_eq!(history_size("", -1), Ok(-1));
        assert_eq!(history_size("2", odd), Ok(2 * 1024 * 1024));
    }

    #[test]
    fn key_derivation_is_bounded_by_what_the_preview_opens() -> Result<(), String> {
        assert_eq!(
            parse_kdf(0, "64", "3", "4")?,
            KdfSettings::Argon2id {
                memory: 64 * MIB,
                iterations: 3,
                parallelism: 4
            }
        );
        assert!(matches!(
            parse_kdf(1, "8", "1", "1")?,
            KdfSettings::Argon2d { .. }
        ));
        assert_eq!(
            parse_kdf(2, "", "60000", "")?,
            KdfSettings::AesKdf { rounds: 60_000 }
        );
        for bad in [
            parse_kdf(0, "7", "2", "2"),
            parse_kdf(0, "513", "2", "2"),
            parse_kdf(0, "64", "0", "2"),
            parse_kdf(0, "64", "1001", "2"),
            parse_kdf(0, "64", "2", "0"),
            parse_kdf(0, "64", "2", "65"),
            parse_kdf(0, "512", "1000", "2"),
            parse_kdf(0, "6x", "2", "2"),
            parse_kdf(0, "", "2", "2"),
            parse_kdf(2, "", "9999", ""),
            parse_kdf(2, "", "200000001", ""),
            parse_kdf(3, "64", "2", "2"),
        ] {
            assert!(bad.is_err());
        }
        // 16 GiB of memory times iterations is still fine, one more is not.
        assert!(parse_kdf(0, "512", "32", "2").is_ok());
        assert!(parse_kdf(0, "512", "33", "2").is_err());
        Ok(())
    }

    #[test]
    fn a_changed_kdf_and_an_unchanged_one_are_told_apart() -> Result<(), String> {
        let c = current();
        fn f<'a>(kdf: usize, memory: &'a str, rounds: &'a str, lanes: &'a str) -> Fields<'a> {
            Fields {
                name: "Vault",
                description: "",
                user_name: "",
                recycle_bin: true,
                history_items: "10",
                history_size_mib: "6",
                kdf,
                memory_mib: memory,
                rounds,
                lanes,
                cipher: 0,
            }
        }
        assert!(build(&c, &f(0, "64", "2", "2"))?.kdf.is_none());
        assert!(build(&c, &f(0, "128", "2", "2"))?.kdf.is_some());
        assert_eq!(
            build(&c, &f(2, "64", "60000", "2"))?.kdf,
            Some(KdfSettings::AesKdf { rounds: 60_000 })
        );
        // Switching algorithm with the old numbers is refused rather than weakened.
        assert!(build(&c, &f(2, "64", "2", "2")).is_err());
        // An AES-KDF database that stays AES-KDF keeps its small round count.
        let aes = Current {
            kdf: KdfSettings::AesKdf { rounds: 10 },
            ..current()
        };
        assert!(build(&aes, &f(2, "64", "10", "2"))?.kdf.is_none());
        Ok(())
    }

    #[test]
    fn move_targets_exclude_self_descendants_parent_and_the_bin() {
        let t = tree();
        let ids =
            |id: &str| -> Vec<String> { move_group_targets(&t, id).into_iter().map(|(i, _)| i).collect() };
        // work: not itself, not deep (below it), not root (its parent), not bin or old.
        assert_eq!(ids("work"), ["other"]);
        assert_eq!(ids("deep"), ["root", "other"]);
        assert_eq!(ids("other"), ["work", "deep"]);
        let labels: Vec<_> = move_group_targets(&t, "other")
            .into_iter()
            .map(|(_, l)| l)
            .collect();
        assert_eq!(labels, ["  work", "    deep"]);
        assert!(can_move_group(t.get(1)).is_ok());
        assert!(can_move_group(t.first()).is_err());
        assert!(can_move_group(t.get(4)).is_err());
        assert!(can_move_group(t.get(5)).is_err());
        assert!(can_move_group(None).is_err());
    }

    #[test]
    fn the_bin_prompt_counts_what_would_go() {
        let t = tree();
        let mut info = info_stub();
        assert_eq!(bin_items(&info, &t), Err("This database has no recycle bin."));
        info.recycle_bin_id = Some("bin".into());
        // One group (old) and no entries.
        assert_eq!(bin_items(&info, &t), Ok(1));
        info.entries_in_recycle_bin = 2;
        assert_eq!(bin_items(&info, &t), Ok(3));
        let empty: Vec<_> = t.iter().filter(|g| !g.in_recycle_bin).cloned().collect();
        info.entries_in_recycle_bin = 0;
        assert_eq!(bin_items(&info, &empty), Err("The recycle bin is already empty."));
        assert!(empty_bin_text(1).contains("1 item.") && empty_bin_text(3).contains("3 items"));
    }

    fn info_stub() -> VaultInfo {
        VaultInfo {
            version_major: 4,
            version_minor: 1,
            needs_upgrade: false,
            missing_header_hash: false,
            cipher: CipherKind::Aes256,
            kdf: KdfSettings::AesKdf { rounds: 10 },
            compression: kpz_ffi::CompressionKind::Gzip,
            name: None,
            description: None,
            default_user_name: None,
            root_group_id: "root".into(),
            recycle_bin_id: None,
            recycle_bin_enabled: true,
            group_count: 0,
            entry_count: 0,
            entries_in_recycle_bin: 0,
            history_entry_count: 0,
            attachment_count: 0,
            damaged_attachment_count: 0,
            custom_icon_count: 0,
            duplicate_uuid_count: 0,
        }
    }

    fn argon(memory_mib: u64, iterations: u64) -> KdfSettings {
        KdfSettings::Argon2id {
            memory: memory_mib << 20,
            iterations,
            parallelism: 2,
        }
    }

    #[test]
    fn a_new_weak_setting_is_warned_about_once_and_then_allowed_never_refused() {
        let current = argon(64, 3);
        let mut warned = None;
        // A strong change and an unchanged form pass at once.
        assert!(weak_gate(&mut warned, &current, None).is_ok());
        assert!(weak_gate(&mut warned, &current, Some(&argon(128, 3))).is_ok());
        assert!(weak_gate(&mut warned, &current, Some(&current)).is_ok());
        // 8 MiB: warned (with the words of the Mac), then the same numbers pass.
        let weak = argon(8, 3);
        let text = weak_gate(&mut warned, &current, Some(&weak))
            .err()
            .unwrap_or_default();
        assert!(text.contains("Less than 32 MiB") && text.contains("Save again"));
        assert!(weak_gate(&mut warned, &current, Some(&weak)).is_ok());
        // Different weak numbers are warned about again; so is 1 iteration.
        let one = argon(64, 1);
        assert!(weak_gate(&mut warned, &current, Some(&one)).is_err());
        assert!(weak_gate(&mut warned, &current, Some(&one)).is_ok());
        // AES-KDF below 100,000 rounds.
        let aes = KdfSettings::AesKdf { rounds: 20_000 };
        let text = weak_gate(&mut warned, &current, Some(&aes))
            .err()
            .unwrap_or_default();
        assert!(text.contains("100,000 rounds"));
        assert!(weak_gate(&mut warned, &current, Some(&aes)).is_ok());
        // Going strong again clears the memory: weak numbers are asked about again after that.
        assert!(weak_gate(&mut warned, &current, Some(&argon(128, 3))).is_ok());
        assert!(weak_gate(&mut warned, &current, Some(&weak)).is_err());
    }

    #[test]
    fn a_file_that_is_already_weak_keeps_its_settings_without_a_question_but_with_a_note() {
        let current = argon(8, 1);
        let mut warned = None;
        assert!(weak_gate(&mut warned, &current, Some(&current)).is_ok());
        assert!(weak_gate(&mut warned, &current, None).is_ok());
        let note = kdf_note(&current);
        assert!(note.contains("already below") && note.contains("stays as it is"));
        // A healthy file gets the floor stated and no accusation.
        let good = kdf_note(&argon(64, 3));
        assert!(good.contains("you are warned") && !good.contains("already below"));
        // The preview's own limits still stand: they refuse numbers it cannot open.
        assert!(parse_kdf(0, "4", "3", "2").is_err());
        assert!(parse_kdf(0, "8", "1", "2").is_ok());
    }

    #[test]
    fn a_weak_database_is_told_about_once_at_unlock_and_a_healthy_one_is_not() {
        let mut info = info_stub();
        info.kdf = argon(8, 1);
        let text = unlock_warning(&info).unwrap_or_default();
        assert!(text.contains("Weak key derivation") && text.contains("Database settings"));
        assert!(text.contains("32 MiB"));
        info.kdf = argon(64, 3);
        assert_eq!(unlock_warning(&info), None);
        info.kdf = KdfSettings::AesKdf { rounds: 99_999 };
        assert!(unlock_warning(&info).is_some_and(|t| t.contains("100,000")));
    }
}
