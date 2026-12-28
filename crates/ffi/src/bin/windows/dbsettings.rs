//! The database settings form. Its rules are shared: `kpz_ffi::desktop::dbsettings`.
#[cfg(windows)]
use kpz_ffi::KdfSettings;
pub use kpz_ffi::desktop::dbsettings::*;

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

#[cfg(windows)]
thread_local! {
    static CURRENT: std::cell::RefCell<Option<Current>> = const { std::cell::RefCell::new(None) };
    /// The weak key derivation the form has already warned about.
    static WARNED: std::cell::RefCell<Option<KdfSettings>> = const { std::cell::RefCell::new(None) };
}

#[cfg(windows)]
fn fields_of(a: &Answers) -> Fields<'_> {
    Fields {
        name: a.text(2),
        description: a.text(3),
        user_name: a.text(4),
        recycle_bin: a.check(5),
        history_items: a.text(7),
        history_size_mib: a.text(8),
        kdf: a.choice(KDF),
        memory_mib: a.text(KDF + 1),
        rounds: a.text(KDF + 2),
        lanes: a.text(KDF + 3),
        cipher: a.choice(16),
    }
}

/// Where the key derivation function is among the items; its numbers follow it.
#[cfg(windows)]
const KDF: usize = 11;

/// AES-KDF has neither memory nor parallelism.
#[cfg(windows)]
fn shown(a: &Answers, item: usize) -> bool {
    !(item == KDF + 1 || item == KDF + 3) || a.choice(KDF) != 2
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
        Item::Heading("Database"),
        edit("Database name", s.name.clone()),
        edit("Description", s.description.clone()),
        edit("Default user name for new entries", s.default_user_name.clone()),
        Item::Check {
            label: "Move deleted entries to the recycle bin".into(),
            initial: s.recycle_bin_enabled,
        },
        Item::Heading("History"),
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
        Item::Heading("Key derivation"),
        Item::Note(kdf_note(&current.kdf)),
        Item::Combo {
            label: "Key derivation function".into(),
            items: KDF_NAMES.map(String::from).to_vec(),
            selected: kdf.kind,
        },
        edit("Argon2 memory (MiB)", kdf.memory_mib),
        edit("Argon2 iterations, or AES-KDF rounds", kdf.rounds),
        edit("Argon2 parallelism", kdf.lanes),
        Item::Heading("Encryption"),
        Item::Combo {
            label: "Encryption cipher".into(),
            items: CIPHER_NAMES.map(String::from).to_vec(),
            selected: cipher_index(current.cipher),
        },
    ];
    CURRENT.with_borrow_mut(|c| *c = Some(current));
    WARNED.with_borrow_mut(|w| *w = None);
    let rules = form::Rules {
        check: |a| {
            CURRENT
                .with_borrow(|c| {
                    c.as_ref().map(|c| {
                        let change = build(c, &fields_of(a))?;
                        WARNED.with_borrow_mut(|w| weak_gate(w, &c.kdf, change.kdf.as_ref()))
                    })
                })
                .unwrap_or(Err("Cannot read the settings.".into()))
        },
        confirm: |_, _| true,
        shown,
        follow: |_, _| None,
    };
    let answers = form::run_with(owner, "Database settings", items, "Save", rules);
    let current = CURRENT.with_borrow_mut(Option::take);
    let (answers, current) = answers.zip(current)?;
    let change = build(&current, &fields_of(&answers)).ok()?;
    let unchanged = change.settings == current.settings && change.kdf.is_none() && change.cipher.is_none();
    (!unchanged).then_some(change)
}
