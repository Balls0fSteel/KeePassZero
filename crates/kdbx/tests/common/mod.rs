//! Shared helpers for the fixture-based integration tests: the fixture table (mirrors
//! `tests/fixtures/MANIFEST.md`), loaders, and a flat view of the XML tree.
//!
//! Fixture contents are synthetic and public, but failure messages still avoid printing
//! field values: they name the fixture, the entry index and the field.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::{Argon2Kind, Kdf};
use kpz_kdbx::header::Compression;
use kpz_kdbx::xml::{Document, Element, Value};
use kpz_kdbx::{CompositeKey, Kdbx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KdfKind {
    Aes,
    Argon2d,
    Argon2id,
}

pub fn kdf_kind(kdf: &Kdf) -> KdfKind {
    match kdf {
        Kdf::Aes { .. } => KdfKind::Aes,
        Kdf::Argon2 {
            kind: Argon2Kind::D, ..
        } => KdfKind::Argon2d,
        Kdf::Argon2 {
            kind: Argon2Kind::Id, ..
        } => KdfKind::Argon2id,
    }
}

/// One row of `MANIFEST.md`.
pub struct Fixture {
    pub file: &'static str,
    pub password: Option<&'static str>,
    pub key_file: Option<&'static str>,
    pub version: (u16, u16),
    pub cipher: Cipher,
    pub kdf: KdfKind,
    pub compression: Compression,
    /// `Group` elements under `Root`, the root group and the recycle bin included.
    pub groups: usize,
    /// `Entry` elements under `Root`, history excluded.
    pub entries: usize,
    /// (title, user name) pairs that must exist as one entry.
    pub samples: &'static [(&'static str, &'static str)],
    /// Very expensive KDF (about a million AES-KDF rounds): only in `#[ignore]`d tests.
    pub slow: bool,
}

pub const FIXTURES: &[Fixture] = &[
    Fixture {
        file: "k3_aeskdf6000_salsa20_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (3, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 5,
        entries: 6,
        samples: &[
            ("Sample Entry", "User Name"),
            ("Sample Entry #2", "Michael321"),
            ("test entry", "jdoe"),
            ("", ""),
        ],
        slow: false,
    },
    Fixture {
        file: "k3_aeskdf1m_salsa20_pw_attachments.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (3, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 1,
        entries: 2,
        samples: &[("first", ""), ("second", "")],
        slow: true,
    },
    Fixture {
        file: "k3_aeskdf6000_chacha20inner_pw.kdbx",
        password: Some("password"),
        key_file: None,
        version: (3, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 2,
        entries: 1,
        samples: &[(
            "IntelliJ Platform DB \u{2014} 7c2d7f7f-81a9-418a-8ecf-9b2687c21daa",
            "",
        )],
        slow: false,
    },
    Fixture {
        file: "k3_aeskdf100_keyfile_arbitrary.kdbx",
        password: None,
        key_file: Some("keyfile_arbitrary128.key"),
        version: (3, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("Test key", "jdoe")],
        slow: false,
    },
    Fixture {
        file: "k3_aeskdf100_keyfile_xmlv1.kdbx",
        password: None,
        key_file: Some("keyfile_xmlv1.key"),
        version: (3, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 5,
        entries: 6,
        samples: &[
            ("Test", "tester"),
            ("One more", "to"),
            ("Whatever", "it"),
            ("In another group", "demouser"),
        ],
        slow: false,
    },
    Fixture {
        file: "k41_aeskdf1820589_aes_pw_history.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("ASDF", "ghj")],
        slow: true,
    },
    Fixture {
        file: "k41_aeskdf100_aes_pw_customdata.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 3,
        entries: 4,
        samples: &[
            ("entry with custom data", "abc"),
            ("entry that was moved", "abc"),
            ("entry with no quality check", "jdoe"),
        ],
        slow: false,
    },
    Fixture {
        file: "k40_aeskdf10_aes_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("test entry", "jdoe")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d_aes_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 1,
        entries: 2,
        samples: &[("Test", "user"), ("", "")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d_twofish_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::TwofishCbc,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("test", "test")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d_chacha20_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::ChaCha20,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("test", "test")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2id_aes_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Argon2id,
        compression: Compression::Gzip,
        groups: 1,
        entries: 2,
        samples: &[("Test", "user"), ("", "")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2id_twofish_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::TwofishCbc,
        kdf: KdfKind::Argon2id,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("test", "test")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2id_chacha20_pw.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::ChaCha20,
        kdf: KdfKind::Argon2id,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("test", "test")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d_aes_keyfile_arbitrary.kdbx",
        password: None,
        key_file: Some("keyfile_arbitrary128.key"),
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("Test", "user")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d_aes_pw_keyfile_xmlv2.kdbx",
        password: Some("demopass"),
        key_file: Some("keyfile_xmlv2_a.keyx"),
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("secret", "")],
        slow: false,
    },
    Fixture {
        file: "k40_aeskdf100_aes_pw_keyfile_xmlv2_tabs.kdbx",
        password: Some("demopass"),
        key_file: Some("keyfile_xmlv2_b_tabs.keyx"),
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 7,
        entries: 2,
        samples: &[("Sample Entry", "User Name"), ("Sample Entry #2", "Michael321")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d_aes_pw_recyclebin.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 2,
        entries: 3,
        samples: &[("Test", "user"), ("deleted entry", "")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d64m_aes_pw_totp.kdbx",
        password: Some("test"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 1,
        entries: 1,
        samples: &[("this entry has totp", "")],
        slow: false,
    },
    Fixture {
        file: "k40_argon2d_aes_pw_pykeepass_history.kdbx",
        password: Some("demopass"),
        key_file: None,
        version: (4, 0),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Argon2d,
        compression: Compression::Gzip,
        groups: 2,
        entries: 2,
        samples: &[("Changed entry", "user"), ("Other entry", "other user")],
        slow: false,
    },
    Fixture {
        file: "gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx",
        password: Some("fixturepass"),
        key_file: Some("gen_keyfile_raw32.key"),
        version: (4, 1),
        cipher: Cipher::ChaCha20,
        kdf: KdfKind::Argon2id,
        compression: Compression::None,
        groups: 2,
        entries: 2,
        samples: &[
            ("Caf\u{e9} \u{65e5}\u{672c}\u{8a9e} \u{1f511}", "second-user"),
            ("Nested entry", "nested"),
        ],
        slow: false,
    },
    Fixture {
        file: "gen_k41_twofish_aeskdf100_gzip_keyfile_hex64.kdbx",
        password: None,
        key_file: Some("gen_keyfile_hex64.key"),
        version: (4, 1),
        cipher: Cipher::TwofishCbc,
        kdf: KdfKind::Aes,
        compression: Compression::Gzip,
        groups: 1,
        entries: 3,
        samples: &[("Hex key entry 0", "user0"), ("Hex key entry 2", "user2")],
        slow: false,
    },
    Fixture {
        file: "gen_k41_aes_aeskdf100_nocomp_pw_empty.kdbx",
        password: Some("fixturepass"),
        key_file: None,
        version: (4, 1),
        cipher: Cipher::Aes256Cbc,
        kdf: KdfKind::Aes,
        compression: Compression::None,
        groups: 1,
        entries: 0,
        samples: &[],
        slow: false,
    },
    Fixture {
        file: "gen_k41_chacha20_argon2id_pw_otp_refs.kdbx",
        password: Some("fixturepass"),
        key_file: None,
        version: (4, 1),
        cipher: Cipher::ChaCha20,
        kdf: KdfKind::Argon2id,
        compression: Compression::Gzip,
        groups: 2,
        entries: 6,
        samples: &[
            ("RFC 6238 SHA-1", "alice@example.com"), // privacy-check: allow
            ("Reference", "{REF:U@T:RFC 6238 SHA-1}"),
        ],
        slow: false,
    },
];

pub fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

/// Read a file from `tests/fixtures/`.
pub fn read_file(name: &str) -> Vec<u8> {
    let path = fixture_dir().join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read fixture file {name}: {}", e.kind()))
}

pub fn fixture(file: &str) -> &'static Fixture {
    FIXTURES
        .iter()
        .find(|f| f.file == file)
        .unwrap_or_else(|| panic!("no fixture row named {file}"))
}

impl Fixture {
    pub fn bytes(&self) -> Vec<u8> {
        read_file(self.file)
    }

    pub fn key_file_bytes(&self) -> Option<Vec<u8>> {
        self.key_file.map(read_file)
    }

    /// The correct credentials.
    pub fn key(&self) -> CompositeKey {
        build_key(self.password, self.key_file_bytes().as_deref(), self.file)
    }

    pub fn open(&self) -> kpz_kdbx::Result<Kdbx> {
        kpz_kdbx::open(&self.bytes(), &self.key())
    }
}

pub fn build_key(password: Option<&str>, key_file: Option<&[u8]>, what: &str) -> CompositeKey {
    let mut key = CompositeKey::new();
    if let Some(p) = password {
        key = key.with_password(p.as_bytes());
    }
    if let Some(k) = key_file {
        key = key
            .with_key_file(k)
            .unwrap_or_else(|e| panic!("fixture {what}: key file rejected: {e}"));
    }
    key
}

// ---- A flat view of the XML tree -------------------------------------------------------

/// Everything the differential test compares for one entry. Deliberately without a
/// `Debug` impl: mismatches are reported by field name, never by value.
#[derive(Clone, PartialEq, Eq)]
pub struct EntryView {
    pub title: String,
    pub user: String,
    pub password: String,
    pub url: String,
    pub notes: String,
    /// All `String` fields (standard ones included) with non-empty values, by key.
    pub fields: BTreeMap<String, String>,
    pub attachments: usize,
}

impl EntryView {
    /// Name of the first field that differs, if any.
    pub fn first_difference(&self, other: &EntryView) -> Option<&'static str> {
        if self.title != other.title {
            Some("title")
        } else if self.user != other.user {
            Some("user name")
        } else if self.password != other.password {
            Some("password")
        } else if self.url != other.url {
            Some("url")
        } else if self.notes != other.notes {
            Some("notes")
        } else if self.fields != other.fields {
            Some("custom string fields")
        } else if self.attachments != other.attachments {
            Some("attachment count")
        } else {
            None
        }
    }
}

pub struct Flat {
    /// Group names, pre-order: the group, then its entries, then its sub-groups.
    pub groups: Vec<String>,
    /// Entries in the same order (history excluded).
    pub entries: Vec<EntryView>,
}

pub fn value_text(v: &Value) -> String {
    match v {
        Value::None => String::new(),
        Value::Text(t) => t.as_str().to_owned(),
        Value::Protected(s) | Value::ProtectedBytes(s) | Value::SealedText(s) => {
            s.open_string().as_str().to_owned()
        }
    }
}

fn child_text(e: &Element, name: &str) -> String {
    e.child(name).map(|c| value_text(&c.value)).unwrap_or_default()
}

/// The `Root/Group` element, if the document has one.
pub fn root_group(doc: &Document) -> Option<&Element> {
    doc.root.child("Root")?.child("Group")
}

pub fn entry_view(e: &Element) -> EntryView {
    let mut fields = BTreeMap::new();
    for s in e.children_named("String") {
        let key = child_text(s, "Key");
        let value = child_text(s, "Value");
        if !value.is_empty() {
            fields.insert(key, value);
        }
    }
    let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
    EntryView {
        title: get("Title"),
        user: get("UserName"),
        password: get("Password"),
        url: get("URL"),
        notes: get("Notes"),
        attachments: e.children_named("Binary").count(),
        fields,
    }
}

fn flatten_group(g: &Element, out: &mut Flat) {
    out.groups.push(child_text(g, "Name"));
    for e in g.children_named("Entry") {
        out.entries.push(entry_view(e));
    }
    for sub in g.children_named("Group") {
        flatten_group(sub, out);
    }
}

pub fn flatten(doc: &Document, what: &str) -> Flat {
    let root = root_group(doc).unwrap_or_else(|| panic!("fixture {what}: no Root/Group in the document"));
    let mut out = Flat {
        groups: Vec::new(),
        entries: Vec::new(),
    };
    flatten_group(root, &mut out);
    out
}

/// Deterministic pseudo-random bytes (xorshift64*), for "random file" tests.
pub fn pseudo_random(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 56) as u8
        })
        .collect()
}
