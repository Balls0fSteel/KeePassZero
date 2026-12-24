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
