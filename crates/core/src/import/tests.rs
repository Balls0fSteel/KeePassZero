#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::io::Write;

use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;

use super::*;
use crate::edit::NewDatabase;

const NOW: Timestamp = Timestamp(63_900_000_000);

fn vault() -> Vault {
    Vault::create(
        NewDatabase {
            name: "Root".into(),
            cipher: Cipher::ChaCha20,
            kdf: Kdf::new_aes(10).unwrap(),
            compression: Compression::None,
        },
        NOW,
    )
    .unwrap()
}

fn imported(bytes: &[u8]) -> Vault {
    let mut v = vault();
    let file = ImportFile::read(bytes).unwrap();
    v.import(&file, None, "Imported", true, NOW).unwrap().unwrap();
    v
}

fn get(v: &Vault, title: &str, field: &str) -> Option<String> {
    let id = id(v, title);
    v.reveal(&id, field).map(|s| s.as_str().to_owned())
}

fn id(v: &Vault, title: &str) -> Uuid {
    v.entries(false)
        .iter()
        .find(|i| i.entry.plain("Title") == Some(title))
        .unwrap_or_else(|| panic!("no such entry"))
        .entry
        .id()
}

fn path(v: &Vault, title: &str) -> String {
    let all = v.entries(false);
    let i = all
        .iter()
        .find(|i| i.entry.plain("Title") == Some(title))
        .unwrap();
    i.path.join("/")
}

#[test]
fn chrome_with_quotes_newlines_and_unicode() {
    let v = imported(
        "name,url,username,password,note\r\n\
         Shop,https://shop.example/login,ann,\"a,\"\"b\"\"\r\nc\",\r\n\
         ,https://www.nameless.example/x,bob, spaced ,ünï\r\n"
            .as_bytes(),
    );
    assert_eq!(get(&v, "Shop", "Password").unwrap(), "a,\"b\"\r\nc");
    assert_eq!(get(&v, "www.nameless.example", "Password").unwrap(), " spaced ");
    assert_eq!(get(&v, "www.nameless.example", "Notes").unwrap(), "ünï");
    assert_eq!(path(&v, "Shop"), "Root/Imported");
    let e = v.entry(&id(&v, "Shop")).unwrap();
    assert!(e.field("Password").unwrap().is_protected());
}

#[test]
fn firefox_times_and_no_title() {
    let v = imported(
        b"\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\
          \"https://a.example\",\"u\",\"p\",\"Realm\",\"\",\"{1}\",\"1600000000000\",\"1600000000001\",\"1650000000000\"\n",
    );
    let e = v.entry(&id(&v, "a.example")).unwrap();
    let t = e.times.as_ref().unwrap();
    assert_eq!(
        t.creation_time.as_ref().unwrap().value(),
        Timestamp::from_unix(1_600_000_000)
    );
    assert_eq!(
        t.last_modification_time.as_ref().unwrap().value(),
        Timestamp::from_unix(1_650_000_000)
    );
    assert_eq!(get(&v, "a.example", "httpRealm").unwrap(), "Realm");
    assert_eq!(get(&v, "a.example", "guid"), None);
}

#[test]
fn lastpass_folders_notes_and_codes() {
    let v = imported(
        b"url,username,password,totp,extra,name,grouping,fav\n\
          https://m.example,me,pw,JBSWY3DPEHPK3PXP,more,Mail,Work\\Mail,1\n\
          http://sn,,,,secret text,Note,,0\n\
          https://bad.example,me,pw,not a code!,,Bad,,0\n",
    );
    assert_eq!(path(&v, "Mail"), "Root/Imported/Work/Mail");
    assert_eq!(v.entry(&id(&v, "Mail")).unwrap().tags(), ["Favorite"]);
    assert!(v.otp(&id(&v, "Mail"), NOW).unwrap().is_some());
    assert_eq!(get(&v, "Note", "URL").unwrap(), "");
    assert_eq!(get(&v, "Note", "Notes").unwrap(), "secret text");
    // An unreadable code is kept, protected.
    assert_eq!(get(&v, "Bad", UNREAD_CODE).unwrap(), "not a code!");
    assert!(
        v.entry(&id(&v, "Bad"))
            .unwrap()
            .field(UNREAD_CODE)
            .unwrap()
            .is_protected()
    );
}

#[test]
fn unknown_and_surplus_columns_are_kept() {
    let v = imported(b"Title;Password;PIN;Title;\nBank;pw;1234;Second;x;y\n");
    assert_eq!(get(&v, "Bank", "PIN").unwrap(), "1234");
    assert_eq!(get(&v, "Bank", "Title (2)").unwrap(), "Second");
    assert_eq!(get(&v, "Bank", "Column 5").unwrap(), "x");
    assert_eq!(get(&v, "Bank", "Column 6").unwrap(), "y");
}

#[test]
fn keepass1_backslashes_and_keepassxc_root() {
    let v = imported(
        b"\"Account\",\"Login Name\",\"Password\",\"Web Site\",\"Comments\"\r\n\
          \"A\",\"u\",\"x\\\"y\\\\z\",\"\",\"\"\r\n",
    );
    assert_eq!(get(&v, "A", "Password").unwrap(), "x\"y\\z");
    let v = imported(
        b"\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Icon\",\"Last Modified\",\"Created\"\n\
          \"Passwords/Mail\",\"A\",\"u\",\"back\\slash\",\"\",\"\",\"\",\"0\",\"2021-01-02T03:04:05Z\",\"2020-01-02T03:04:05Z\"\n\
          \"Passwords\",\"B\",\"u\",\"p\",\"\",\"\",\"\",\"0\",\"\",\"\"\n",
    );
    assert_eq!(path(&v, "A"), "Root/Imported/Mail");
    assert_eq!(path(&v, "B"), "Root/Imported");
    assert_eq!(get(&v, "A", "Password").unwrap(), "back\\slash");
}

#[test]
fn several_addresses() {
    let v = imported(
        b"folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
          ,,login,X,,\"a: 1\nplain\",0,\"https://a.example,https://b.example/?q=1\",u,p,steam://JBSWY3DP\n\
          ,,login,Y,,,0,\"https://a.example/?q=1,2\",u,p,\n",
    );
    assert_eq!(get(&v, "X", "URL").unwrap(), "https://a.example");
    assert_eq!(get(&v, "X", "KP2A_URL").unwrap(), "https://b.example/?q=1");
    assert_eq!(get(&v, "X", "a").unwrap(), "1");
    assert_eq!(get(&v, "X", "Field").unwrap(), "plain");
    assert_eq!(v.otp(&id(&v, "X"), NOW).unwrap().unwrap().code.len(), 5);
    assert_eq!(get(&v, "Y", "URL").unwrap(), "https://a.example/?q=1,2");
}

#[test]
fn refuses_what_it_cannot_read() {
    let err = |b: &[u8]| ImportFile::read(b).unwrap_err();
    assert_eq!(err(b""), ImportError::NotRecognized);
    assert_eq!(err(b"hello"), ImportError::NotRecognized);
    assert_eq!(err(b"name,url\na,b\n"), ImportError::NotRecognized);
    assert_eq!(err(b"name,password\n"), ImportError::Empty);
    assert_eq!(err(b"name,password\na,\"b\n"), ImportError::Damaged);
    // Not UTF-8: a wrong guess would change passwords.
    assert_eq!(err(b"name,password\na,\xE9\n"), ImportError::NotRecognized);
    assert_eq!(
        err(b"{\"encrypted\":true,\"data\":\"x\"}"),
        ImportError::Encrypted
    );
    assert_eq!(err(b"{\"a\":1}"), ImportError::NotRecognized);
    assert_eq!(err(b"{\"items\":["), ImportError::Damaged);
    // Shaped like an Enpass export: no header, names beside the values; items without a kind.
    assert_eq!(
        err(b"A,Username,ann,Password,pw-one,Website,https://a.example\nB,Username,bob,Password,pw-two,Website,https://b.example\n"),
        ImportError::NotRecognized
    );
    assert_eq!(
        err(br#"{"folders":[],"items":[{"title":"A","fields":[{"label":"Password","type":"password","value":"x"}]}]}"#),
        ImportError::NotRecognized
    );
    assert_eq!(err(b"PK\x03\x04"), ImportError::Damaged);
}

#[test]
fn utf16() {
    let mut b = vec![0xFF, 0xFE];
    for u in "name,password\nÄ,ö\n".encode_utf16() {
        b.extend(u.to_le_bytes());
    }
    assert_eq!(get(&imported(&b), "Ä", "Password").unwrap(), "ö");
}

const BITWARDEN: &str = r#"{
  "encrypted": false,
  "folders": [{"id": "f1", "name": "Work/Mail"}],
  "items": [
    {"id": "1", "folderId": "f1", "type": 1, "name": "Login", "notes": null, "favorite": true,
     "fields": [{"name": "PIN", "value": "42", "type": 1}, {"name": "Password", "value": "z", "type": 0}],
     "login": {"uris": [{"match": null, "uri": "https://a.example"}, {"uri": "https://b.example"}],
               "username": "u", "password": "p", "totp": "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=8",
               "fido2Credentials": [{"rpId": "a.example"}]},
     "passwordHistory": [{"password": "old"}, {"password": "older"}],
     "creationDate": "2023-01-01T00:00:00.000Z", "revisionDate": "2024-01-01T00:00:00.000Z"},
    {"id": "2", "folderId": null, "type": 3, "name": "Card",
     "card": {"cardholderName": "Ann", "number": "4111", "expMonth": "1", "code": "123", "brand": null}}
  ]}"#;

#[test]
fn bitwarden_json() {
    let v = imported(BITWARDEN.as_bytes());
    assert_eq!(path(&v, "Login"), "Root/Imported/Work/Mail");
    assert_eq!(get(&v, "Login", "KP2A_URL").unwrap(), "https://b.example");
    assert_eq!(get(&v, "Login", "PIN").unwrap(), "42");
    assert_eq!(get(&v, "Login", "Password").unwrap(), "p");
    assert_eq!(get(&v, "Login", "Password (2)").unwrap(), "z");
    assert_eq!(v.otp(&id(&v, "Login"), NOW).unwrap().unwrap().code.len(), 8);
    assert_eq!(get(&v, "Card", "Cardholder name").unwrap(), "Ann");
    let card = v.entry(&id(&v, "Card")).unwrap();
    assert!(card.field("Number").unwrap().is_protected());
    assert!(card.field("Brand").is_none());
    let s = vault()
        .import_summary(&ImportFile::read(BITWARDEN.as_bytes()).unwrap(), NOW)
        .unwrap();
    assert_eq!((s.entries, s.codes, s.already_here), (2, 1, 0));
    assert_eq!((s.left_out.passkeys, s.left_out.old_passwords), (1, 2));
}

/// A ZIP archive with one member, deflated or stored.
fn zip(name: &str, data: &[u8], deflate: bool) -> Vec<u8> {
    let packed = if deflate {
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(data).unwrap();
        z.finish().unwrap()
    } else {
        data.to_vec()
    };
    let sizes = [packed.len() as u32, data.len() as u32];
    let method: u16 = if deflate { 8 } else { 0 };
    let common = |out: &mut Vec<u8>| {
        out.extend([0, 0]);
        out.extend(method.to_le_bytes());
        out.extend([0; 8]);
        sizes.iter().for_each(|s| out.extend(s.to_le_bytes()));
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0, 0]);
    };
    let mut out = b"PK\x03\x04\x14\x00".to_vec();
    common(&mut out);
    out.extend(name.as_bytes());
    out.extend(&packed);
    let at = out.len() as u32;
    out.extend(b"PK\x01\x02\x14\x00\x14\x00");
    common(&mut out);
    out.extend([0; 14]);
    out.extend(name.as_bytes());
    let size = out.len() as u32 - at;
    out.extend(b"PK\x05\x06\x00\x00\x00\x00\x01\x00\x01\x00");
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

const ONEPUX: &str = r#"{"accounts": [{"attrs": {}, "vaults": [
  {"attrs": {"name": "Private"}, "items": [
    {"favIndex": 1, "createdAt": 1600000000, "updatedAt": 1650000000, "state": "archived",
     "details": {
       "loginFields": [{"value": "u", "name": "user", "fieldType": "T", "designation": "username"},
                       {"value": "p", "name": "pass", "fieldType": "P", "designation": "password"},
                       {"value": "on", "name": "remember", "fieldType": "C"}],
       "notesPlain": "n",
       "sections": [{"title": "", "fields": [
         {"title": "one-time password", "id": "TOTP_1", "value": {"totp": "JBSWY3DPEHPK3PXP"}},
         {"title": "PIN", "value": {"concealed": "99"}},
         {"title": "Expires", "value": {"monthYear": 202512}},
         {"title": "Born", "value": {"date": 0}},
         {"title": "Mail", "value": {"email": {"email_address": "ann.b.example", "provider": null}}},
         {"title": "Home", "value": {"address": {"street": "S 1", "city": ""}}},
         {"title": "Scan", "value": {"file": {"fileName": "x"}}}]}],
       "passwordHistory": [{"value": "old", "time": 1}]},
     "overview": {"title": "Site", "url": "https://a.example",
                  "urls": [{"label": "", "url": "https://a.example"}, {"url": "https://b.example"}],
                  "tags": ["x", "y"]}}]},
  {"attrs": {"name": "Shared"}, "items": []}]}]}"#;

#[test]
fn onepassword_1pux() {
    for deflate in [true, false] {
        let file = zip("export.data", ONEPUX.as_bytes(), deflate);
        let v = imported(&file);
        assert_eq!(path(&v, "Site"), "Root/Imported/Private");
        let e = v.entry(&id(&v, "Site")).unwrap();
        assert_eq!(e.tags(), ["x", "y", "Favorite", "Archived"]);
        for (name, value) in [
            ("UserName", "u"),
            ("Password", "p"),
            ("Notes", "n"),
            ("KP2A_URL", "https://b.example"),
            ("PIN", "99"),
            ("Expires", "2025-12"),
            ("Born", "1970-01-01"),
            ("Mail", "ann.b.example"),
            ("Home street", "S 1"),
        ] {
            assert_eq!(get(&v, "Site", name).as_deref(), Some(value), "{name}");
        }
        assert!(e.field("remember").is_none());
        assert!(v.otp(&id(&v, "Site"), NOW).unwrap().is_some());
        let s = vault()
            .import_summary(&ImportFile::read(&file).unwrap(), NOW)
            .unwrap();
        assert_eq!((s.left_out.files, s.left_out.old_passwords), (1, 1));
    }
    assert_eq!(
        ImportFile::read(&zip("other", b"{}", true)).unwrap_err(),
        ImportError::NotRecognized
    );
}

#[test]
fn a_broken_archive_never_panics() {
    let good = zip("export.data", ONEPUX.as_bytes(), true);
    for i in 0..good.len() {
        let _ = ImportFile::read(&good[..i]);
        let mut b = good.clone();
        b[i] ^= 0xFF;
        let _ = ImportFile::read(&b);
    }
}

#[test]
fn importing_twice_adds_nothing() {
    let mut v = vault();
    let file = ImportFile::read(BITWARDEN.as_bytes()).unwrap();
    v.import(&file, None, "One", true, NOW).unwrap().unwrap();
    let later = Timestamp(NOW.0 + 100);
    assert_eq!(v.import_summary(&file, later).unwrap().already_here, 2);
    let groups = v.groups().len();
    assert_eq!(v.import(&file, None, "Two", true, later).unwrap(), None);
    assert_eq!(v.groups().len(), groups);
    // An entry that changed is not "the same", and the user can ask for copies.
    let e = id(&v, "Card");
    v.edit_entry(&e, vec![EntryChange::SetTags(Some("new".into()))], later)
        .unwrap();
    assert_eq!(v.import_summary(&file, later).unwrap().already_here, 1);
    assert!(v.import(&file, None, "Two", false, later).unwrap().is_some());
    assert_eq!(v.entries(false).len(), 4);
}

#[test]
fn deep_folders_stay_within_the_group_limit() {
    let deep = vec!["f"; 200].join("/");
    let v = imported(format!("folder,name,password\n{deep},A,p\n").as_bytes());
    let all = v.entries(false);
    assert!(all[0].path.len() <= MAX_FOLDERS + 2);
    assert!(path(&v, "A").matches('f').count() == 200);
}

#[test]
fn exported_csv_comes_back_the_same() {
    let v = imported(BITWARDEN.as_bytes());
    let csv = v.export_csv();
    let back = imported(&csv);
    // The root group's name is dropped again; "Imported" is a folder now.
    assert_eq!(path(&back, "Login"), "Root/Imported/Imported/Work/Mail");
    for f in ["UserName", "Password", "URL", "Notes", "otp"] {
        assert_eq!(get(&back, "Login", f), get(&v, "Login", f), "{f}");
    }
    let (a, b) = (id(&v, "Login"), id(&back, "Login"));
    let (a, b) = (v.entry(&a).unwrap(), back.entry(&b).unwrap());
    assert_eq!(a.tags(), b.tags());
    let modified = |e: &Entry| {
        e.times
            .as_ref()
            .unwrap()
            .last_modification_time
            .as_ref()
            .unwrap()
            .value()
    };
    assert_eq!(modified(a), modified(b));
}

/// Characters a KDBX file cannot hold in plain text would make every later save fail its
/// check, so they are left out on the way in; a protected value keeps them.
#[test]
fn characters_a_file_cannot_hold_do_not_block_saving() {
    use crate::settings::GroupChange;
    let csv = "folder,name,url,username,password,no\u{3}te 2\n\
               W\u{1}ork,A\u{1}B,https://a.example,de\u{2}mo,p\u{4}w,x\u{ffff}y\n";
    let mut v = imported(csv.as_bytes());
    assert_eq!(get(&v, "AB", "Password").as_deref(), Some("p\u{4}w"));
    assert_eq!(get(&v, "AB", "note 2").as_deref(), Some("xy"));
    let id = id(&v, "AB");
    let set = |name: &str, value: &str| EntryChange::SetField {
        name: name.into(),
        value: FieldValue::Plain(value.into()),
    };
    v.edit_entry(
        &id,
        vec![
            set("Notes", "\u{1}"),
            set("UserName", "n\u{0}ew\tuser\r\n"),
            // The name as stored: the field from the import, not a second one.
            set("no\u{3}te 2", "changed"),
            EntryChange::SetTags(Some("a\u{8};b".into())),
            EntryChange::SetAttachment {
                name: "f\u{1f}.txt".into(),
                data: kpz_kdbx::secret::SecretBytes::new(vec![0, 1, 2]),
                protected: false,
            },
        ],
        NOW,
    )
    .unwrap();
    assert_eq!(get(&v, "AB", "note 2").as_deref(), Some("changed"));
    assert_eq!(get(&v, "AB", "UserName").as_deref(), Some("new\tuser\r\n"));
    let root = v.root().id();
    let group = v.add_group(&root, "G\u{1}", NOW).unwrap();
    v.edit_group(&group, vec![GroupChange::SetNotes("n\u{b}".into())], NOW)
        .unwrap();
    let mut settings = v.database_settings();
    settings.description = "d\u{c}".into();
    v.set_database_settings(&settings, NOW).unwrap();
    v.set_database_custom_data("k\u{1}", Some("v\u{2}"), NOW);
    assert_eq!(v.database_custom_data("k"), Some("v"));

    let key = kpz_kdbx::CompositeKey::new().with_password(b"demo");
    let bytes = v.save(&key, &crate::VaultSaveOptions::default()).unwrap();
    let saved = Vault::open(&bytes, &key).unwrap();
    v.verify_opened(&saved).unwrap();
    // The same file again brings nothing new except the entry that was edited.
    let file = ImportFile::read(csv.as_bytes()).unwrap();
    assert_eq!(
        imported(csv.as_bytes())
            .import_summary(&file, NOW)
            .unwrap()
            .already_here,
        1
    );
}

#[test]
fn onepassword_items_with_their_login_in_sections_can_be_filled() {
    let json = r#"{"accounts": [{"vaults": [{"attrs": {"name": "P"}, "items": [
      {"overview": {"title": "Server"}, "details": {"sections": [{"fields": [
        {"id": "url", "title": "URL", "value": {"string": "https://s.example"}},
        {"id": "username", "title": "username", "value": {"string": "admin"}},
        {"id": "password", "title": "password", "value": {"concealed": "first"}}]},
       {"title": "Console", "fields": [
        {"id": "x1", "title": "username", "value": {"string": "root"}},
        {"id": "x2", "title": "Password", "value": {"string": "second"}}]}]}}]}]}]}"#;
    let v = imported(&zip("export.data", json.as_bytes(), true));
    for (name, value) in [
        ("URL", "https://s.example"),
        ("UserName", "admin"),
        ("Password", "first"),
        ("username (2)", "root"),
        ("Password (2)", "second"),
    ] {
        assert_eq!(get(&v, "Server", name).as_deref(), Some(value), "{name}");
    }
    let e = v.entry(&id(&v, "Server")).unwrap();
    assert!(e.field("Password (2)").unwrap().is_protected());
    assert!(!e.field("username (2)").unwrap().is_protected());
}

#[test]
fn unknown_csv_columns_that_sound_secret_are_protected() {
    let v = imported(
        b"name,password,cvc,Card Number,pin,shipping,Recovery code,custom_fields\n\
          Card,p,123,4111,9999,home,abc,[x],extra\n\
          Other,p,,,,,,[],\n",
    );
    let e = v.entry(&id(&v, "Card")).unwrap();
    for (name, value, protected) in [
        ("cvc", "123", true),
        ("Card Number", "4111", true),
        ("pin", "9999", true),
        ("shipping", "home", false),
        ("Recovery code", "abc", true),
        ("custom_fields", "[x]", true),
        ("Column 9", "extra", true),
    ] {
        assert_eq!(get(&v, "Card", name).as_deref(), Some(value), "{name}");
        assert_eq!(e.field(name).unwrap().is_protected(), protected, "{name}");
    }
    assert!(
        v.entry(&id(&v, "Other"))
            .unwrap()
            .field("custom_fields")
            .is_none()
    );
}

#[test]
fn csv_with_several_addresses_folder_rows_and_a_separator_hint() {
    let v = imported(
        b"\r\nsep=;\r\nname;url;additional_urls;username;password;type\r\n\
          Work;;;;;folder\r\n\
          Two;\"https://a.example, https://b.example\";\"[\"\"https://c.example\"\"]\";u;p;password\r\n\
          Comma;https://a.example/x,y;;u;p;password\r\n",
    );
    assert_eq!(v.entries(false).len(), 2);
    for (title, name, value) in [
        ("Two", "URL", "https://a.example"),
        ("Two", "KP2A_URL", "https://b.example"),
        ("Two", "KP2A_URL_1", "https://c.example"),
        ("Comma", "URL", "https://a.example/x,y"),
    ] {
        assert_eq!(get(&v, title, name).as_deref(), Some(value), "{title} {name}");
    }
}
