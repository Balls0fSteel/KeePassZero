//! Model tests on hand-built documents (the container reader is tested in kpz-kdbx).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]

use std::io::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::inner_stream::InnerStreamKind;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::{Compression, OuterHeader, Version};
use kpz_kdbx::inner_header::{Binary, InnerHeader};
use kpz_kdbx::secret::{SecretBytes, SecretString};
use kpz_kdbx::xml::{Document, Element, Value};

use crate::time::{Civil, TimeEncoding, Timestamp};
use crate::uuid::Uuid;
use crate::vault::Vault;

// ------------------------------------------------------------------ builders

fn el(name: &str, children: Vec<Element>) -> Element {
    Element {
        name: name.to_owned(),
        attrs: Vec::new(),
        value: Value::None,
        children,
    }
}

fn t(name: &str, text: &str) -> Element {
    Element {
        name: name.to_owned(),
        attrs: Vec::new(),
        value: if text.is_empty() {
            Value::None
        } else {
            Value::Text(text.to_owned())
        },
        children: Vec::new(),
    }
}

fn with_attr(mut e: Element, k: &str, v: &str) -> Element {
    e.attrs.push((k.to_owned(), v.to_owned()));
    e
}

fn uid(n: u8) -> Uuid {
    let mut b = [0u8; 16];
    b[0] = n;
    b[15] = 0xee;
    Uuid(b)
}

fn u(name: &str, n: u8) -> Element {
    t(name, &uid(n).to_base64())
}

fn field(key: &str, value: &str) -> Element {
    el("String", vec![t("Key", key), t("Value", value)])
}

fn pfield(key: &str, secret: &str) -> Element {
    el(
        "String",
        vec![
            t("Key", key),
            Element {
                name: "Value".to_owned(),
                attrs: vec![("Protected".to_owned(), "True".to_owned())],
                value: Value::Protected(SecretString::new(secret.to_owned())),
                children: Vec::new(),
            },
        ],
    )
}

fn binref(name: &str, r: &str) -> Element {
    el(
        "Binary",
        vec![t("Key", name), with_attr(t("Value", ""), "Ref", r)],
    )
}

fn ts(y: i64, mo: u32, d: u32) -> Timestamp {
    Timestamp::from_civil(Civil {
        year: y,
        month: mo,
        day: d,
        hour: 10,
        minute: 20,
        second: 30,
    })
    .unwrap()
}

/// A time element in the encoding of the given major version.
fn tm(name: &str, v4: bool, when: Timestamp) -> Element {
    if v4 {
        t(name, &when.to_kdbx4())
    } else {
        t(name, &when.to_rfc3339())
    }
}

fn times(v4: bool, extra: Vec<Element>) -> Element {
    let mut c = vec![
        tm("CreationTime", v4, ts(2020, 2, 29)),
        tm("LastModificationTime", v4, ts(2021, 3, 1)),
        tm("LastAccessTime", v4, ts(2022, 4, 2)),
        tm("ExpiryTime", v4, ts(2030, 12, 31)),
        t("Expires", "True"),
        t("UsageCount", "7"),
        tm("LocationChanged", v4, ts(2019, 1, 1)),
    ];
    c.extend(extra);
    el("Times", c)
}

fn header(major: u16, minor: u16) -> OuterHeader {
    OuterHeader {
        version: Version { major, minor },
        cipher: Cipher::ChaCha20,
        compression: Compression::Gzip,
        master_seed: vec![0; 32],
        iv: vec![0; 12],
        kdf: Kdf::Aes {
            seed: [0; 32],
            rounds: 1,
        },
        kdf_parameters: None,
        public_custom_data: None,
        stream_start_bytes: None,
        inner_stream: None,
        unknown: Vec::new(),
        header_len: 0,
    }
}

const SECRETS: &[&str] = &[
    "Secret Bank Title",
    "alice-user-name",
    "hunter2-password",
    "https://bank.example/login",
    "private note text",
    "9876-pin",
    "Old Title Version",
    "old-password-1",
    "Personal Group Name",
    "Sub Group Name",
    "plain custom value",
    "My Private Database",
    "browser-assoc-key",
    "file-name-secret.txt",
];

fn entry_e1(v4: bool) -> Element {
    el(
        "Entry",
        vec![
            u("UUID", 10),
            t("IconID", "12"),
            u("CustomIconUUID", 99),
            t("ForegroundColor", "#FF0000"),
            t("BackgroundColor", "#00FF00"),
            t("OverrideURL", "cmd://x"),
            t("QualityCheck", "False"),
            t("Tags", "work, bank;  money ,"),
            u("PreviousParentGroup", 3),
            times(v4, vec![]),
            field("Title", "Secret Bank Title"),
            field("UserName", "alice-user-name"),
            pfield("Password", "hunter2-password"),
            field("URL", "https://bank.example/login"),
            field("Notes", "private note text"),
            pfield("PIN", "9876-pin"),
            field("Custom plain", "plain custom value"),
            field("Empty", ""),
            binref("file-name-secret.txt", "0"),
            binref("second.bin", "1"),
            el(
                "AutoType",
                vec![
                    t("Enabled", "True"),
                    t("DataTransferObfuscation", "0"),
                    t("DefaultSequence", "{USERNAME}{TAB}{PASSWORD}{ENTER}"),
                    el(
                        "Association",
                        vec![t("Window", "Bank*"), t("KeystrokeSequence", "{PASSWORD}")],
                    ),
                ],
            ),
            el(
                "CustomData",
                vec![el(
                    "Item",
                    vec![t("Key", "KPXC_x"), t("Value", "browser-assoc-key")],
                )],
            ),
            el(
                "History",
                vec![
                    el(
                        "Entry",
                        vec![
                            u("UUID", 10),
                            times(v4, vec![]),
                            field("Title", "Old Title Version"),
                            pfield("Password", "old-password-1"),
                            binref("old.bin", "0"),
                        ],
                    ),
                    el(
                        "Entry",
                        vec![
                            u("UUID", 10),
                            field("Title", "Old Title Version"),
                            pfield("Password", "old-password-1"),
                            binref("gone.bin", "42"),
                        ],
                    ),
                ],
            ),
            with_attr(el("FutureEntryThing", vec![t("Inner", "x")]), "flag", "1"),
        ],
    )
}

fn meta(v4: bool, binaries: Option<Element>) -> Element {
    let mut c = vec![
        t("Generator", "TestGen"),
        tm("SettingsChanged", v4, ts(2023, 5, 5)),
        t("DatabaseName", "My Private Database"),
        tm("DatabaseNameChanged", v4, ts(2023, 5, 6)),
        t("DatabaseDescription", "desc"),
        tm("DatabaseDescriptionChanged", v4, ts(2023, 5, 7)),
        t("DefaultUserName", "alice-user-name"),
        tm("DefaultUserNameChanged", v4, ts(2023, 5, 8)),
        t("MaintenanceHistoryDays", "365"),
        t("Color", "#123456"),
        tm("MasterKeyChanged", v4, ts(2023, 5, 9)),
        t("MasterKeyChangeRec", "-1"),
        t("MasterKeyChangeForce", "-1"),
        t("MasterKeyChangeForceOnce", "False"),
        el(
            "MemoryProtection",
            vec![
                t("ProtectTitle", "False"),
                t("ProtectUserName", "False"),
                t("ProtectPassword", "True"),
                t("ProtectURL", "False"),
                t("ProtectNotes", "False"),
            ],
        ),
        el(
            "CustomIcons",
            vec![el(
                "Icon",
                vec![
                    u("UUID", 99),
                    t("Data", &B64.encode(b"\x89PNG fake")),
                    t("Name", "bank icon"),
                    tm("LastModificationTime", v4, ts(2024, 1, 1)),
                ],
            )],
        ),
        t("RecycleBinEnabled", "True"),
        u("RecycleBinUUID", 4),
        tm("RecycleBinChanged", v4, ts(2023, 6, 1)),
        u("EntryTemplatesGroup", 0),
        tm("EntryTemplatesGroupChanged", v4, ts(2023, 6, 2)),
        t("HistoryMaxItems", "10"),
        t("HistoryMaxSize", "6291456"),
        u("LastSelectedGroup", 2),
        u("LastTopVisibleGroup", 1),
    ];
    if let Some(b) = binaries {
        c.push(b);
    }
    c.push(el(
        "CustomData",
        vec![el(
            "Item",
            vec![
                t("Key", "plugin.setting"),
                t("Value", "on"),
                tm("LastModificationTime", v4, ts(2024, 2, 2)),
            ],
        )],
    ));
    c.push(with_attr(t("FutureMeta", "kept"), "v", "2"));
    el("Meta", c)
}

/// A document with every modelled element plus unknown and odd ones.
fn document(v4: bool, binaries: Option<Element>) -> Document {
    let sub = el(
        "Group",
        vec![
            u("UUID", 2),
            t("Name", "Sub Group Name"),
            t("Name", "duplicate name is unknown"),
            t("IconID", "48"),
            el(
                "Entry",
                vec![
                    u("UUID", 11),
                    t("IconID", "not a number"),
                    el("Times", vec![t("CreationTime", "garbage time")]),
                    field("Title", "Second entry"),
                    el("String", vec![t("Key", "NoValue")]),
                ],
            ),
        ],
    );
    let bin = el(
        "Group",
        vec![
            u("UUID", 4),
            t("Name", "Recycle Bin"),
            el(
                "Group",
                vec![
                    u("UUID", 5),
                    t("Name", "Deleted sub"),
                    el("Entry", vec![u("UUID", 13), field("Title", "Deep binned")]),
                ],
            ),
            el("Entry", vec![u("UUID", 12), field("Title", "Binned")]),
        ],
    );
    let root_group = with_attr(
        el(
            "Group",
            vec![
                u("UUID", 1),
                t("Name", "Personal Group Name"),
                t("Notes", "group notes"),
                t("IconID", "49"),
                u("CustomIconUUID", 99),
                times(v4, vec![t("FutureTime", "x")]),
                t("IsExpanded", "True"),
                t("DefaultAutoTypeSequence", "{PASSWORD}"),
                t("EnableAutoType", "null"),
                t("EnableSearching", "False"),
                u("LastTopVisibleEntry", 10),
                t("PreviousParentGroup", &Uuid::NIL.to_base64()),
                t("Tags", "g1;g2"),
                el(
                    "CustomData",
                    vec![el("Item", vec![t("Key", "gk"), t("Value", "gv")])],
                ),
                entry_e1(v4),
                sub,
                bin,
            ],
        ),
        "extra",
        "attr",
    );
    let root = el(
        "Root",
        vec![
            root_group,
            el(
                "DeletedObjects",
                vec![el(
                    "DeletedObject",
                    vec![u("UUID", 77), tm("DeletionTime", v4, ts(2024, 3, 3))],
                )],
            ),
            t("FutureRootThing", "r"),
        ],
    );
    let file = with_attr(
        el(
            "KeePassFile",
            vec![meta(v4, binaries), root, el("FutureTop", vec![])],
        ),
        "xmlns:x",
        "urn:test",
    );
    Document { root: file }
}

fn v4_vault() -> Vault {
    let inner = InnerHeader {
        stream: InnerStreamKind::ChaCha20,
        stream_key: SecretBytes::new(vec![1; 64]),
        binaries: vec![
            Binary {
                flags: 1,
                data: SecretBytes::new(b"attachment one".to_vec()),
            },
            Binary {
                flags: 0,
                data: SecretBytes::new(vec![0, 1, 2, 255]),
            },
        ],
        unknown: Vec::new(),
    };
    Vault::from_parts(header(4, 1), Some(inner), document(true, None)).unwrap()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn v3_binaries() -> Element {
    el(
        "Binaries",
        vec![
            with_attr(
                with_attr(t("Binary", &B64.encode(gzip(b"gzipped attachment"))), "ID", "0"),
                "Compressed",
                "True",
            ),
            with_attr(t("Binary", &B64.encode(b"plain attachment")), "ID", "1"),
            with_attr(t("Binary", "!!! not base64"), "ID", "2"),
        ],
    )
}

fn v3_vault() -> Vault {
    Vault::from_parts(header(3, 1), None, document(false, Some(v3_binaries()))).unwrap()
}

// ------------------------------------------------------------------ losslessness

fn count(e: &Element) -> usize {
    1 + e.children.iter().map(count).sum::<usize>()
}

/// Child order of differently named siblings is not significant; order among same-named
/// siblings (entries, fields, groups) is kept by the stable sort. Empty text equals none.
fn normalize(e: &Element) -> Element {
    let mut children: Vec<Element> = e.children.iter().map(normalize).collect();
    children.sort_by(|a, b| a.name.cmp(&b.name));
    Element {
        name: e.name.clone(),
        attrs: e.attrs.clone(),
        value: match &e.value {
            Value::Text(t) if t.is_empty() => Value::None,
            v => v.clone(),
        },
        children,
    }
}

fn assert_lossless(original: &Document, vault: &Vault) {
    let rebuilt = vault.to_document();
    assert_eq!(count(&original.root), count(&rebuilt.root), "element count");
    assert!(
        normalize(&original.root) == normalize(&rebuilt.root),
        "rebuilt document differs from the original"
    );
}

#[test]
fn lossless_v4() {
    assert_lossless(&document(true, None), &v4_vault());
}

#[test]
fn lossless_v3() {
    assert_lossless(&document(false, Some(v3_binaries())), &v3_vault());
}

#[test]
fn unknown_and_odd_elements_are_kept_in_place() {
    let v = v4_vault();
    let f = v.file();
    assert_eq!(f.attrs, vec![("xmlns:x".to_owned(), "urn:test".to_owned())]);
    assert_eq!(names(&f.unknown), ["FutureTop"]);
    assert_eq!(names(&f.root.unknown), ["FutureRootThing"]);
    assert_eq!(names(&v.meta().unknown), ["FutureMeta"]);
    let root = v.root();
    assert_eq!(root.attrs, vec![("extra".to_owned(), "attr".to_owned())]);
    assert_eq!(names(&root.times.as_ref().unwrap().unknown), ["FutureTime"]);
    let e1 = v.entry(&uid(10)).unwrap();
    assert_eq!(names(&e1.unknown), ["FutureEntryThing"]);
    assert_eq!(
        e1.unknown[0].element.attrs,
        vec![("flag".to_owned(), "1".to_owned())]
    );
    // A duplicate known element is kept, not merged or dropped.
    let sub = v.group(&uid(2)).unwrap();
    assert_eq!(sub.name(), "Sub Group Name");
    assert_eq!(names(&sub.unknown), ["Name"]);
    // An unparseable value is kept as an unknown element, never "repaired".
    let e2 = v.entry(&uid(11)).unwrap();
    assert_eq!(e2.icon_id, None);
    assert_eq!(names(&e2.unknown), ["IconID", "String"]);
    // An unparseable time is kept as raw text.
    let ct = e2.times.as_ref().unwrap().creation_time.as_ref().unwrap();
    assert_eq!((ct.raw(), ct.value()), ("garbage time", None));
}

fn names(v: &[crate::model::Unknown]) -> Vec<&str> {
    v.iter().map(|u| u.element.name.as_str()).collect()
}

// ------------------------------------------------------------------ field coverage

#[test]
fn meta_fields() {
    for (v, v4) in [(v4_vault(), true), (v3_vault(), false)] {
        let m = v.meta();
        assert_eq!(m.generator.as_deref(), Some("TestGen"));
        assert_eq!(m.database_name.as_deref(), Some("My Private Database"));
        assert_eq!(m.database_description.as_deref(), Some("desc"));
        assert_eq!(m.default_user_name.as_deref(), Some("alice-user-name"));
        let when = |t: &Option<crate::Time>| t.as_ref().unwrap().value().unwrap();
        assert_eq!(when(&m.settings_changed), ts(2023, 5, 5));
        assert_eq!(when(&m.database_name_changed), ts(2023, 5, 6));
        assert_eq!(when(&m.database_description_changed), ts(2023, 5, 7));
        assert_eq!(when(&m.default_user_name_changed), ts(2023, 5, 8));
        assert_eq!(when(&m.master_key_changed), ts(2023, 5, 9));
        assert_eq!(when(&m.recycle_bin_changed), ts(2023, 6, 1));
        assert_eq!(when(&m.entry_templates_group_changed), ts(2023, 6, 2));
        let enc = m.settings_changed.as_ref().unwrap().encoding();
        assert_eq!(
            enc,
            if v4 {
                TimeEncoding::Binary
            } else {
                TimeEncoding::Text
            }
        );
        assert_eq!(m.maintenance_history_days, Some(365));
        assert_eq!(m.color.as_deref(), Some("#123456"));
        assert_eq!(m.master_key_change_rec, Some(-1));
        assert_eq!(m.master_key_change_force, Some(-1));
        assert_eq!(m.master_key_change_force_once, Some(false));
        let mp = m.memory_protection.as_ref().unwrap();
        assert_eq!(
            (
                mp.protect_title,
                mp.protect_user_name,
                mp.protect_password,
                mp.protect_url,
                mp.protect_notes
            ),
            (Some(false), Some(false), Some(true), Some(false), Some(false))
        );
        let icon = m.custom_icons.as_ref().unwrap().get(&uid(99)).unwrap();
        assert_eq!(icon.data.as_deref(), Some(&b"\x89PNG fake"[..]));
        assert_eq!(icon.name.as_deref(), Some("bank icon"));
        assert_eq!(
            icon.last_modification_time.as_ref().unwrap().value(),
            Some(ts(2024, 1, 1))
        );
        assert_eq!(m.recycle_bin_enabled, Some(true));
        assert_eq!(m.recycle_bin(), Some(uid(4)));
        assert_eq!(m.entry_templates_group, Some(uid(0)));
        assert_eq!(m.history_max_items, Some(10));
        assert_eq!(m.history_max_size, Some(6_291_456));
        assert_eq!(m.last_selected_group, Some(uid(2)));
        assert_eq!(m.last_top_visible_group, Some(uid(1)));
        let cd = m.custom_data.as_ref().unwrap();
        assert_eq!(cd.get("plugin.setting"), Some("on"));
        assert_eq!(
            cd.items[0].last_modification_time.as_ref().unwrap().value(),
            Some(ts(2024, 2, 2))
        );
        assert_eq!(m.binaries.is_some(), !v4);
    }
}

#[test]
fn group_fields() {
    let v = v4_vault();
    let g = v.root();
    assert_eq!(g.uuid, Some(uid(1)));
    assert_eq!(g.name(), "Personal Group Name");
    assert_eq!(g.notes.as_deref(), Some("group notes"));
    assert_eq!(g.icon_id, Some(49));
    assert_eq!(g.custom_icon_uuid, Some(uid(99)));
    let tm = g.times.as_ref().unwrap();
    assert_eq!(tm.creation_time.as_ref().unwrap().value(), Some(ts(2020, 2, 29)));
    assert_eq!(
        tm.last_modification_time.as_ref().unwrap().value(),
        Some(ts(2021, 3, 1))
    );
    assert_eq!(
        tm.last_access_time.as_ref().unwrap().value(),
        Some(ts(2022, 4, 2))
    );
    assert_eq!(tm.expiry_time.as_ref().unwrap().value(), Some(ts(2030, 12, 31)));
    assert_eq!(
        tm.location_changed.as_ref().unwrap().value(),
        Some(ts(2019, 1, 1))
    );
    assert_eq!((tm.expires, tm.usage_count), (Some(true), Some(7)));
    assert_eq!(g.is_expanded, Some(true));
    assert_eq!(g.default_auto_type_sequence.as_deref(), Some("{PASSWORD}"));
    assert_eq!(g.enable_auto_type, Some(None));
    assert_eq!(g.enable_searching, Some(Some(false)));
    assert_eq!(g.last_top_visible_entry, Some(uid(10)));
    assert_eq!(g.previous_parent_group, Some(Uuid::NIL));
    assert_eq!(g.tags(), ["g1", "g2"]);
    assert_eq!(g.custom_data.as_ref().unwrap().get("gk"), Some("gv"));
    assert_eq!((g.entries.len(), g.groups.len()), (1, 2));
}

#[test]
fn entry_fields() {
    let v = v4_vault();
    let e = v.entry(&uid(10)).unwrap();
    assert_eq!(e.icon_id, Some(12));
    assert_eq!(e.custom_icon_uuid, Some(uid(99)));
    assert_eq!(e.foreground_color.as_deref(), Some("#FF0000"));
    assert_eq!(e.background_color.as_deref(), Some("#00FF00"));
    assert_eq!(e.override_url.as_deref(), Some("cmd://x"));
    assert_eq!(e.quality_check, Some(false));
    assert_eq!(e.tags.as_deref(), Some("work, bank;  money ,"));
    assert_eq!(e.tags(), ["work", "bank", "money"]);
    assert_eq!(e.previous_parent_group, Some(uid(3)));
    assert_eq!(e.expiry().unwrap().value(), Some(ts(2030, 12, 31)));
    let names: Vec<_> = e.fields.iter().map(|f| f.name()).collect();
    assert_eq!(
        names,
        [
            "Title",
            "UserName",
            "Password",
            "URL",
            "Notes",
            "PIN",
            "Custom plain",
            "Empty"
        ]
    );
    assert_eq!(e.plain("Title"), Some("Secret Bank Title"));
    assert_eq!(e.plain("UserName"), Some("alice-user-name"));
    assert_eq!(e.plain("URL"), Some("https://bank.example/login"));
    assert_eq!(e.plain("Notes"), Some("private note text"));
    assert_eq!(e.plain("Password"), None);
    assert!(e.field("Password").unwrap().is_protected());
    assert!(e.field("PIN").unwrap().is_protected());
    assert!(!e.field("Title").unwrap().is_protected());
    assert!(e.field("Empty").unwrap().is_empty());
    let at = e.auto_type.as_ref().unwrap();
    assert_eq!(at.enabled, Some(true));
    assert_eq!(at.data_transfer_obfuscation, Some(0));
    assert_eq!(
        at.default_sequence.as_deref(),
        Some("{USERNAME}{TAB}{PASSWORD}{ENTER}")
    );
    assert_eq!(at.associations[0].window.as_deref(), Some("Bank*"));
    assert_eq!(
        at.associations[0].keystroke_sequence.as_deref(),
        Some("{PASSWORD}")
    );
    assert_eq!(
        e.custom_data.as_ref().unwrap().get("KPXC_x"),
        Some("browser-assoc-key")
    );
}

#[test]
fn history_entries() {
    let v = v4_vault();
    let e = v.entry(&uid(10)).unwrap();
    let h = e.history();
    assert_eq!(h.len(), 2);
    assert_eq!(h[0].plain("Title"), Some("Old Title Version"));
    assert_eq!(
        h[0].field("Password").unwrap().reveal().as_str(),
        "old-password-1"
    );
    assert!(h[0].times.is_some() && h[1].times.is_none());
    assert_eq!(
        v.binary_data(&h[0].attachments[0]).unwrap().as_bytes(),
        b"attachment one"
    );
    assert!(h[1].attachments[0].is_damaged());
    // History versions are not current entries.
    assert_eq!(
        v.entries(true)
            .iter()
            .filter(|i| i.entry.uuid == Some(uid(10)))
            .count(),
        1
    );
}

#[test]
fn attachments_v4() {
    let v = v4_vault();
    let id = uid(10);
    assert_eq!(
        v.attachment_data(&id, "file-name-secret.txt").unwrap().as_bytes(),
        b"attachment one"
    );
    assert_eq!(
        v.attachment_data(&id, "second.bin").unwrap().as_bytes(),
        [0, 1, 2, 255]
    );
    assert_eq!(v.entry(&id).unwrap().attachments[0].reference(), Some("0"));
    assert_eq!(v.binary_count(), 2);
}

#[test]
fn attachments_v4_bad_ref_is_damaged_not_fatal() {
    let mut doc = document(true, None);
    // Point E1's first attachment at a binary that does not exist.
    let g = &mut doc.root.children[1].children[0];
    let e1 = g.children.iter_mut().find(|c| c.name == "Entry").unwrap();
    let b = e1.children.iter_mut().find(|c| c.name == "Binary").unwrap();
    b.children[1].attrs[0].1 = "5".to_owned();
    let inner = InnerHeader {
        stream: InnerStreamKind::ChaCha20,
        stream_key: SecretBytes::new(vec![1; 64]),
        binaries: vec![Binary {
            flags: 0,
            data: SecretBytes::new(b"only".to_vec()),
        }],
        unknown: Vec::new(),
    };
    let v = Vault::from_parts(header(4, 0), Some(inner), doc.clone()).unwrap();
    let e = v.entry(&uid(10)).unwrap();
    assert!(e.attachments[0].is_damaged());
    assert_eq!(e.attachments[0].reference(), Some("5"));
    assert!(e.attachments[1].is_damaged()); // Ref 1 is out of range with one binary.
    let snap = v.entry_snapshot(&uid(10)).unwrap();
    assert!(snap.attachments.iter().all(|a| a.damaged && a.size.is_none()));
    // Damaged: E1's two, history: "old.bin" (Ref 0) resolves, "gone.bin" does not.
    assert_eq!(v.counts().damaged_attachments, 3);
    assert_lossless(&doc, &v);
}

#[test]
fn attachments_v3() {
    let v = v3_vault();
    let id = uid(10);
    assert_eq!(
        v.attachment_data(&id, "file-name-secret.txt").unwrap().as_bytes(),
        b"gzipped attachment"
    );
    assert_eq!(
        v.attachment_data(&id, "second.bin").unwrap().as_bytes(),
        b"plain attachment"
    );
    assert_eq!(v.binary_count(), 3);
    // Ref to an undecodable binary is damaged.
    let mut doc = document(false, Some(v3_binaries()));
    let e1 = doc.root.children[1].children[0]
        .children
        .iter_mut()
        .find(|c| c.name == "Entry")
        .unwrap();
    e1.children.push(binref("broken.bin", "2"));
    let v = Vault::from_parts(header(3, 1), None, doc.clone()).unwrap();
    let e = v.entry(&id).unwrap();
    assert!(e.attachment("broken.bin").unwrap().is_damaged());
    assert!(!e.attachment("second.bin").unwrap().is_damaged());
    assert_lossless(&doc, &v);
}

#[test]
fn empty_compressed_v3_binary_is_an_empty_attachment() {
    // KeePass writes an empty attachment as `<Binary ID="n" Compressed="True"/>`.
    let mut binaries = v3_binaries();
    binaries.children.push(with_attr(
        with_attr(el("Binary", vec![]), "ID", "3"),
        "Compressed",
        "True",
    ));
    let mut doc = document(false, Some(binaries));
    let id = uid(10);
    let entry = doc.root.children[1].children[0]
        .children
        .iter_mut()
        .find(|c| c.name == "Entry")
        .unwrap();
    entry.children.push(binref("empty.txt", "3"));
    let v = Vault::from_parts(header(3, 1), None, doc.clone()).unwrap();
    let e = v.entry(&id).unwrap();
    assert!(!e.attachment("empty.txt").unwrap().is_damaged());
    assert!(v.attachment_data(&id, "empty.txt").unwrap().is_empty());
    assert_lossless(&doc, &v);
}

#[test]
fn times_both_encodings() {
    let v4 = v4_vault();
    let v3 = v3_vault();
    for v in [&v4, &v3] {
        let t = v.entry(&uid(10)).unwrap().times.as_ref().unwrap();
        assert_eq!(t.creation_time.as_ref().unwrap().value(), Some(ts(2020, 2, 29)));
        assert_eq!(t.usage_count, Some(7));
    }
    let raw4 = v4
        .root()
        .times
        .as_ref()
        .unwrap()
        .creation_time
        .as_ref()
        .unwrap()
        .raw()
        .to_owned();
    let raw3 = v3
        .root()
        .times
        .as_ref()
        .unwrap()
        .creation_time
        .as_ref()
        .unwrap()
        .raw()
        .to_owned();
    assert_eq!(raw3, "2020-02-29T10:20:30Z");
    assert_eq!(B64.decode(raw4).unwrap(), ts(2020, 2, 29).0.to_le_bytes());
}

// ------------------------------------------------------------------ walking and counts

#[test]
fn groups_and_entries() {
    let v = v4_vault();
    let groups = v.groups();
    let paths: Vec<String> = groups.iter().map(|g| g.path.join("/")).collect();
    assert_eq!(
        paths,
        [
            "Personal Group Name",
            "Personal Group Name/Sub Group Name",
            "Personal Group Name/Recycle Bin",
            "Personal Group Name/Recycle Bin/Deleted sub",
        ]
    );
    let bin: Vec<bool> = groups.iter().map(|g| g.in_recycle_bin).collect();
    assert_eq!(bin, [false, false, true, true]);
    assert_eq!(groups.iter().map(|g| g.depth).collect::<Vec<_>>(), [0, 1, 1, 2]);
    assert_eq!(groups[3].parent.unwrap().uuid, Some(uid(4)));

    let live: Vec<Uuid> = v.entries(false).iter().map(|i| i.entry.id()).collect();
    assert_eq!(live, [uid(10), uid(11)]);
    let all: Vec<Uuid> = v.entries(true).iter().map(|i| i.entry.id()).collect();
    assert_eq!(all, [uid(10), uid(11), uid(12), uid(13)]);

    assert!(v.entry(&uid(12)).is_some());
    assert!(v.entry(&uid(99)).is_none());
    assert_eq!(v.group(&uid(5)).unwrap().name(), "Deleted sub");

    let c = v.counts();
    assert_eq!(
        c,
        crate::Counts {
            groups: 4,
            entries: 4,
            entries_in_recycle_bin: 2,
            history_entries: 2,
            attachments: 2,
            damaged_attachments: 1,
            binaries: 2,
            custom_icons: 1,
            deleted_objects: 1,
            duplicate_uuids: 0,
        }
    );
    let d = &v.deleted_objects()[0];
    assert_eq!(d.uuid, Some(uid(77)));
    assert_eq!(d.deletion_time.as_ref().unwrap().value(), Some(ts(2024, 3, 3)));

    let gs = v.group_snapshots();
    assert!(gs[2].is_recycle_bin && !gs[3].is_recycle_bin && gs[3].in_recycle_bin);
    assert_eq!(gs[0].tags, ["g1", "g2"]);
    assert_eq!(gs[0].expires_at, Some(ts(2030, 12, 31)));
}

#[test]
fn recycle_bin_disabled_counts_nothing_as_binned() {
    let mut doc = document(true, None);
    let meta = &mut doc.root.children[0];
    let rb = meta
        .children
        .iter_mut()
        .find(|c| c.name == "RecycleBinEnabled")
        .unwrap();
    rb.value = Value::Text("False".to_owned());
    let v = Vault::from_parts(header(4, 1), None, doc).unwrap();
    assert_eq!(v.recycle_bin(), None);
    assert_eq!(v.entries(false).len(), 4);
}

#[test]
fn info_summary() {
    let i = v4_vault().info();
    assert_eq!(i.version, Version { major: 4, minor: 1 });
    assert_eq!(i.cipher, "ChaCha20");
    assert_eq!(i.compression, Compression::Gzip);
    assert!(!i.kdf.is_empty());
    assert_eq!(i.counts.entries, 4);
}

// ------------------------------------------------------------------ structure errors

#[test]
fn only_missing_root_fails() {
    let no_root = Document {
        root: el("KeePassFile", vec![meta(true, None)]),
    };
    let err = Vault::from_parts(header(4, 1), None, no_root).unwrap_err();
    assert_eq!(err, kpz_kdbx::Error::damaged("xml: missing Root"));

    let no_group = Document {
        root: el(
            "KeePassFile",
            vec![el("Root", vec![el("DeletedObjects", vec![])])],
        ),
    };
    let err = Vault::from_parts(header(4, 1), None, no_group).unwrap_err();
    assert_eq!(err, kpz_kdbx::Error::damaged("xml: missing root group"));

    let wrong = Document {
        root: el("Other", vec![]),
    };
    assert!(Vault::from_parts(header(4, 1), None, wrong).is_err());

    // No Meta, empty root group: fine.
    let bare = Document {
        root: el("KeePassFile", vec![el("Root", vec![el("Group", vec![])])]),
    };
    let v = Vault::from_parts(header(4, 1), None, bare.clone()).unwrap();
    assert!(v.file().meta.is_none());
    assert_eq!(v.meta().generator, None);
    assert_eq!(v.counts().groups, 1);
    assert_lossless(&bare, &v);
}

// ------------------------------------------------------------------ secrets

#[test]
fn reveal_and_snapshots_without_secrets() {
    let v = v4_vault();
    let id = uid(10);
    assert_eq!(v.reveal(&id, "Password").unwrap().as_str(), "hunter2-password");
    assert_eq!(v.reveal(&id, "PIN").unwrap().as_str(), "9876-pin");
    assert_eq!(v.reveal(&id, "Title").unwrap().as_str(), "Secret Bank Title");
    assert!(v.reveal(&id, "Nope").is_none());
    assert!(v.reveal(&uid(200), "Password").is_none());

    let s = v.entry_snapshot(&id).unwrap();
    assert_eq!(s.title.as_deref(), Some("Secret Bank Title"));
    assert_eq!(s.user_name.as_deref(), Some("alice-user-name"));
    assert_eq!(s.url.as_deref(), Some("https://bank.example/login"));
    assert_eq!(s.tags, ["work", "bank", "money"]);
    assert_eq!(s.history_count, 2);
    assert_eq!(s.expires_at, Some(ts(2030, 12, 31)));
    assert_eq!(s.custom_icon, Some(uid(99)));
    let pw = s.field("Password").unwrap();
    assert!(pw.protected && pw.has_value && pw.value.is_none());
    let empty = s.field("Empty").unwrap();
    assert!(!empty.has_value);
    assert_eq!(s.attachments[0].size, Some(14));
    // No protected value anywhere in the snapshots.
    for snap in v.entry_snapshots(true) {
        for f in &snap.fields {
            if f.protected {
                assert!(f.value.is_none());
            }
        }
        let all = format!(
            "{:?}{:?}{:?}{:?}",
            snap.title,
            snap.user_name,
            snap.notes,
            snap.fields.iter().map(|f| &f.value).collect::<Vec<_>>()
        );
        for secret in ["hunter2-password", "9876-pin", "old-password-1"] {
            assert!(!all.contains(secret));
        }
    }
}

#[test]
fn debug_output_has_no_user_content() {
    for v in [v4_vault(), v3_vault()] {
        let mut out = format!("{v:?}");
        out += &format!("{:?}", v.file().root);
        out += &format!("{:?}", v.root());
        out += &format!("{:?}", v.meta());
        out += &format!("{:?}", v.entry_snapshots(true));
        out += &format!("{:?}", v.group_snapshots());
        for i in v.entries(true) {
            out += &format!("{:?}{:?}{:?}", i.entry, i.entry.fields, i.entry.attachments);
            out += &format!("{:?}{:?}", i.entry.custom_data, i.entry.auto_type);
            out += &format!("{:?}", i.entry.history());
        }
        assert!(!out.is_empty());
        for secret in SECRETS {
            assert!(!out.contains(secret), "Debug output contains {secret:?}");
        }
    }
}

// ------------------------------------------------------------------ review fixes

fn mini(group_children: Vec<Element>, meta_children: Vec<Element>) -> Document {
    let mut g = vec![u("UUID", 1), t("Name", "Root")];
    g.extend(group_children);
    Document {
        root: el(
            "KeePassFile",
            vec![el("Meta", meta_children), el("Root", vec![el("Group", g)])],
        ),
    }
}

fn v4_from(doc: Document, binaries: usize) -> Vault {
    let inner = InnerHeader {
        stream: InnerStreamKind::ChaCha20,
        stream_key: SecretBytes::new(vec![1; 64]),
        binaries: (0..binaries)
            .map(|i| Binary {
                flags: 0,
                data: SecretBytes::new(vec![u8::try_from(i).unwrap(); 3]),
            })
            .collect(),
        unknown: Vec::new(),
    };
    Vault::from_parts(header(4, 1), Some(inner), doc).unwrap()
}

#[test]
fn sensitive_names_are_hidden_even_when_unprotected() {
    let doc = mini(
        vec![el(
            "Entry",
            vec![
                u("UUID", 10),
                field("Title", "visible title"),
                field("Password", "plain-pw-value"),
                field("otp", "otpauth://totp/x?secret=OTPSECRETVALUE"),
                field("TOTP Seed", "SEEDSECRETVALUE"),
                field("TOTP Settings", "30;6"),
                field("TimeOtp-Secret-Base32", "TIMEOTPSECRET"),
                field("HmacOtp-Secret-Hex", "HMACOTPSECRET"),
                field("KPEX_PASSKEY_PRIVATE_KEY_PEM", "pem-placeholder-PEMSECRET"),
            ],
        )],
        vec![],
    );
    let v = v4_from(doc.clone(), 0);
    let s = v.entry_snapshot(&uid(10)).unwrap();
    for name in [
        "Password",
        "otp",
        "TOTP Seed",
        "TimeOtp-Secret-Base32",
        "HmacOtp-Secret-Hex",
        "KPEX_PASSKEY_PRIVATE_KEY_PEM",
    ] {
        let f = s.field(name).unwrap();
        assert!(f.value.is_none(), "{name} value in snapshot");
        assert!(f.sensitive && !f.protected && f.has_value, "{name} flags");
        assert!(!v.reveal(&uid(10), name).unwrap().is_empty());
        assert_eq!(v.entry(&uid(10)).unwrap().plain(name), None);
    }
    let settings = s.field("TOTP Settings").unwrap();
    assert_eq!(settings.value.as_deref(), Some("30;6"));
    assert!(!settings.sensitive);
    assert_eq!(s.title.as_deref(), Some("visible title"));
    assert_eq!(v.reveal(&uid(10), "Password").unwrap().as_str(), "plain-pw-value");
    // The file's flags are unchanged: the rebuild writes them unprotected, as read.
    assert_lossless(&doc, &v);
}

/// Unmodelled elements that come before or between modelled ones of the same name.
fn order_document() -> Document {
    let odd_string = el(
        "String",
        vec![with_attr(t("Key", "odd"), "x", "1"), t("Value", "v")],
    );
    let history = el(
        "History",
        vec![
            t("Entry", "odd history entry"),
            el("Entry", vec![u("UUID", 10), field("Title", "h1")]),
            el("Entry", vec![with_attr(u("UUID", 10), "a", "b")]),
            el("Entry", vec![u("UUID", 10), field("Title", "h2")]),
        ],
    );
    let entry = el(
        "Entry",
        vec![
            u("UUID", 10),
            odd_string.clone(),
            field("Title", "first"),
            odd_string,
            field("UserName", "second"),
            el("Binary", vec![t("Key", "no value")]),
            binref("a.bin", "0"),
            el(
                "CustomData",
                vec![
                    el("Item", vec![t("Value", "item without key")]),
                    el("Item", vec![t("Key", "k1"), t("Value", "v1")]),
                    el(
                        "Item",
                        vec![t("Key", "k2"), t("Value", "v2"), t("Key", "dup key")],
                    ),
                ],
            ),
            history,
        ],
    );
    mini(
        vec![
            with_attr(t("Notes", "odd notes"), "q", "1"),
            t("Notes", "notes"),
            t("Notes", "duplicate notes"),
            t("Entry", "odd entry"),
            entry,
            t("Group", "odd group"),
            el("Group", vec![u("UUID", 2), t("Name", "child")]),
            t("Group", "odd group 2"),
        ],
        vec![
            with_attr(t("Generator", "odd generator"), "z", "1"),
            t("Generator", "gen"),
            el(
                "CustomIcons",
                vec![
                    t("Icon", "odd icon"),
                    el("Icon", vec![u("UUID", 99), t("Data", "AAEC")]),
                ],
            ),
        ],
    )
}

#[test]
fn same_named_siblings_keep_their_order() {
    let doc = order_document();
    let v = v4_from(doc.clone(), 1);
    assert_lossless(&doc, &v);
    let e = v.entry(&uid(10)).unwrap();
    // The odd text-only `Entry` is kept; the one with an attribute on its UUID is an entry.
    assert_eq!(e.history().len(), 3);
    assert_eq!(e.plain("Title"), Some("first"));
}

#[test]
fn wrapped_base64_is_read() {
    let wrap = |s: &str| {
        let mut out = String::from("\n  ");
        for (i, c) in s.chars().enumerate() {
            if i > 0 && i % 8 == 0 {
                out.push_str("\r\n\t ");
            }
            out.push(c);
        }
        out + "\n"
    };
    let icon = b"\x89PNG wrapped icon data";
    let meta = vec![
        el(
            "CustomIcons",
            vec![el(
                "Icon",
                vec![u("UUID", 99), t("Data", &wrap(&B64.encode(icon)))],
            )],
        ),
        el(
            "Binaries",
            vec![
                with_attr(
                    with_attr(t("Binary", &wrap(&B64.encode(gzip(b"wrapped gzip")))), "ID", "0"),
                    "Compressed",
                    "True",
                ),
                with_attr(t("Binary", &wrap(&B64.encode(b"wrapped plain data"))), "ID", "1"),
            ],
        ),
    ];
    let doc = mini(
        vec![el(
            "Entry",
            vec![u("UUID", 10), binref("a", "0"), binref("b", "1")],
        )],
        meta,
    );
    let v = Vault::from_parts(header(3, 1), None, doc.clone()).unwrap();
    assert_eq!(
        v.attachment_data(&uid(10), "a").unwrap().as_bytes(),
        b"wrapped gzip"
    );
    assert_eq!(
        v.attachment_data(&uid(10), "b").unwrap().as_bytes(),
        b"wrapped plain data"
    );
    let icons = v.meta().custom_icons.as_ref().unwrap();
    assert_eq!(icons.get(&uid(99)).unwrap().data.as_deref(), Some(&icon[..]));
    assert_lossless(&doc, &v);
}

#[test]
fn time_debug_hides_raw_text() {
    let t = crate::Time::parse("raw-user-content-in-time");
    assert!(!format!("{t:?}").contains("raw-user-content"));
    let t = crate::Time::kdbx4(ts(2024, 1, 2));
    let d = format!("{t:?}");
    assert!(!d.contains(t.raw()), "{d}");
    assert!(d.contains("2024-01-02T10:20:30Z"), "{d}");
}

#[test]
fn duplicate_uuids_can_be_acted_on_exactly() {
    let dup = |title: &str, pw: &str, r: &str| {
        el(
            "Entry",
            vec![
                u("UUID", 10),
                field("Title", title),
                pfield("Password", pw),
                binref("a", r),
            ],
        )
    };
    let doc = mini(
        vec![
            dup("first dup", "pw-one", "0"),
            el(
                "Group",
                vec![u("UUID", 2), t("Name", "g"), dup("second dup", "pw-two", "1")],
            ),
        ],
        vec![],
    );
    let v = v4_from(doc, 2);
    assert_eq!(v.duplicate_uuids(), [uid(10)]);
    assert_eq!(v.counts().duplicate_uuids, 1);
    let items = v.entries(true);
    assert_eq!(items.len(), 2);
    // UUID lookups give the first match.
    assert_eq!(v.entry(&uid(10)).unwrap().plain("Title"), Some("first dup"));
    // Item-based calls act on exactly the entry held.
    let second = &items[1];
    assert_eq!(v.snapshot_of(second).title.as_deref(), Some("second dup"));
    assert_eq!(v.snapshot_of(second).group_path, ["Root", "g"]);
    assert_eq!(v.reveal_in(second.entry, "Password").unwrap().as_str(), "pw-two");
    assert_eq!(
        v.attachment_data_of(second.entry, "a").unwrap().as_bytes(),
        [1, 1, 1]
    );
    assert_eq!(
        v.attachment_data_of(items[0].entry, "a").unwrap().as_bytes(),
        [0, 0, 0]
    );
    assert_eq!(
        v.reveal_in(items[0].entry, "Password").unwrap().as_str(),
        "pw-one"
    );
}

fn gzip_zeros(len: usize) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let chunk = vec![0u8; 1 << 20];
    let mut left = len;
    while left > 0 {
        let n = left.min(chunk.len());
        e.write_all(&chunk[..n]).unwrap();
        left -= n;
    }
    e.finish().unwrap()
}

fn v3_pool_of(parts: &[(&[u8], bool)]) -> Element {
    el(
        "Binaries",
        parts
            .iter()
            .enumerate()
            .map(|(i, (data, compressed))| {
                let b = with_attr(t("Binary", &B64.encode(data)), "ID", &i.to_string());
                if *compressed {
                    with_attr(b, "Compressed", "True")
                } else {
                    b
                }
            })
            .collect(),
    )
}

#[test]
fn v3_binaries_share_one_budget() {
    use crate::vault::decode_v3_pool;
    let over = kpz_kdbx::Error::LimitExceeded("attachments");
    let plain = [7u8; 40];
    let zipped = gzip(&[9u8; 40]);
    let pool = v3_pool_of(&[(&plain, false), (&zipped, true), (&plain, false)]);
    // Each binary fits the budget on its own; together they do not.
    assert_eq!(decode_v3_pool(&pool, 119).err(), Some(over.clone()));
    assert_eq!(decode_v3_pool(&pool, 120).unwrap().len(), 3);
    // A gzip bomb is cut off at what is left of the budget.
    let bomb = gzip_zeros(1000);
    let pool = v3_pool_of(&[(&plain, false), (&bomb, true)]);
    assert_eq!(decode_v3_pool(&pool, 1039).err(), Some(over));
    assert_eq!(decode_v3_pool(&pool, 1040).unwrap().len(), 2);
    // Undecodable data is not over budget, only damaged.
    let pool = v3_pool_of(&[(b"not gzip", true)]);
    assert!(decode_v3_pool(&pool, 1).unwrap()[0].data.is_none());
}

#[test]
#[ignore = "decodes about 1 GiB; run in release"]
fn v3_binaries_beyond_max_payload_fail_the_open() {
    // Two binaries, each under MAX_PAYLOAD, together over it.
    let each = kpz_kdbx::limits::MAX_PAYLOAD / 2 + (64 << 20);
    let bomb = gzip_zeros(each);
    let doc = mini(vec![], vec![v3_pool_of(&[(&bomb, true), (&bomb, true)])]);
    let err = Vault::from_parts(header(3, 1), None, doc).unwrap_err();
    assert_eq!(err, kpz_kdbx::Error::LimitExceeded("attachments"));
}
