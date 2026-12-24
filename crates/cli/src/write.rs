//! Commands that write: create, edit, merge, passwd, settings, import, verify.
//!
//! Every save goes through `kpz-store` (D11): written to a temporary file, read back and
//! checked to open to the same vault, then put in place atomically, with optional rolling
//! backups. When another app changed the file since it was read, the newer file is merged
//! in first and the save is tried again.

use std::io::{BufRead, Read};
use std::path::Path;
use std::process::ExitCode;

use kpz_core::{MergeReport, NewDatabase, SaveError, Timestamp, Vault, VaultSaveOptions};
use kpz_kdbx::CompositeKey;
use kpz_kdbx::crypto::cipher::Cipher;
use kpz_kdbx::crypto::kdf::Kdf;
use kpz_kdbx::header::Compression;
use kpz_store::{Backups, FileIdentity, StoreError};
use zeroize::Zeroizing;

use crate::commands::Esc;
use crate::{Args, credentials, exit_code, hw_device, read_key};
use kpz_ffi::desktop::{dbsettings, keys};
use kpz_hwkey::SoftwareKey;

/// Provisional default for new databases until M2 measures the AutoFill budget
/// (KDBX.md, "New databases"): Argon2id, 64 MiB, 2 iterations, 2 lanes.
const DEFAULT_KDF: (u64, u64, u32) = (64 << 20, 2, 2);

pub(crate) fn run(args: &Args) -> ExitCode {
    let result = match args.command.as_str() {
        "create" => create(args),
        "edit" => edit(args),
        "merge" => merge(args),
        "import" => import(args),
        "passwd" => passwd(args),
        "settings" => settings(args),
        "verify" => verify(args),
        _ => Err(Failure::usage()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(f) => {
            eprintln!("kpz: {}", f.message);
            f.code
        }
    }
}

/// A message safe to print (no path, no content) and an exit code.
struct Failure {
    message: String,
    code: ExitCode,
}

impl Failure {
    fn other(message: impl Into<String>) -> Self {
        Failure {
            message: message.into(),
            code: ExitCode::from(5),
        }
    }
    fn usage() -> Self {
        Failure::bad_usage("unknown command")
    }
    fn bad_usage(message: &str) -> Self {
        Failure {
            message: message.into(),
            code: ExitCode::from(1),
        }
    }
}

impl From<kpz_kdbx::Error> for Failure {
    fn from(e: kpz_kdbx::Error) -> Self {
        Failure {
            message: e.to_string(),
            code: exit_code(&e),
        }
    }
}

impl From<SaveError> for Failure {
    fn from(e: SaveError) -> Self {
        match e {
            SaveError::Kdbx(k) => k.into(),
            SaveError::UpgradeNotAllowed => {
                Failure::other("this is a KDBX 3.1 database; saving converts it to KDBX 4.1 (add --upgrade)")
            }
            other => Failure::other(other.to_string()),
        }
    }
}

impl From<kpz_hwkey::HwKeyError> for Failure {
    fn from(e: kpz_hwkey::HwKeyError) -> Self {
        match e {
            kpz_hwkey::HwKeyError::Kdbx(k) => k.into(),
            other => Failure::other(other.to_string()),
        }
    }
}

impl From<StoreError> for Failure {
    fn from(e: StoreError) -> Self {
        if matches!(e, StoreError::Exists) {
            return Failure::other("the file exists; create does not overwrite");
        }
        Failure::other(e.to_string())
    }
}

pub(crate) fn now() -> Timestamp {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    Timestamp::from_unix(secs).unwrap_or(Timestamp::YEAR_ONE)
}

fn backups(args: &Args) -> Option<Backups> {
    args.backups.as_ref().map(|dir| Backups {
        dir: dir.clone(),
        keep: args.keep.unwrap_or(3),
    })
}

/// The rest of stdin (after any password lines), as the change script.
fn read_script() -> Result<Zeroizing<String>, Failure> {
    let fail = || Failure::other("cannot read the change script from stdin");
    // Read in chunks and grow by hand, so no buffer is freed with values still in it.
    let mut buf: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(64 * 1024));
    let mut chunk = Zeroizing::new([0u8; 16 * 1024]);
    let mut stdin = std::io::stdin().lock();
    loop {
        let n = stdin.read(chunk.as_mut_slice()).map_err(|_| fail())?;
        if n == 0 {
            break;
        }
        let part = chunk.get(..n).unwrap_or_default();
        if buf.len() + n > 16 << 20 {
            return Err(Failure::other("change script exceeds 16 MiB"));
        }
        if buf.len() + n > buf.capacity() {
            let mut bigger = Zeroizing::new(Vec::with_capacity((buf.len() + n).max(buf.capacity() * 2)));
            bigger.extend_from_slice(&buf);
            buf = bigger;
        }
        buf.extend_from_slice(part);
    }
    let text = std::str::from_utf8(&buf).map_err(|_| Failure::other("the change script is not UTF-8"))?;
    Ok(Zeroizing::new(text.to_owned()))
}

/// New credentials: password from the next stdin line (`--password-stdin`) or a prompt
/// asked twice; `--new-key-file` adds a key file, `--create-key-file` a new one written
/// first; `--new-no-password` leaves out the password.
fn new_credentials(args: &Args) -> Result<CompositeKey, Failure> {
    let mut key = CompositeKey::new();
    if !args.new_no_password {
        let password: Zeroizing<String> = if args.password_stdin {
            let mut line = Zeroizing::new(String::with_capacity(1024));
            let n = std::io::stdin()
                .lock()
                .read_line(&mut line)
                .map_err(|_| Failure::other("cannot read the new password from stdin"))?;
            if n == 0 {
                return Err(Failure::other("no new password on stdin"));
            }
            let t = line.strip_suffix('\n').unwrap_or(&line);
            Zeroizing::new(t.strip_suffix('\r').unwrap_or(t).to_owned())
        } else {
            let a = Zeroizing::new(
                crate::prompt_password("New password: ")
                    .map_err(|_| Failure::other("cannot read the password"))?,
            );
            let b = Zeroizing::new(
                crate::prompt_password("Repeat: ").map_err(|_| Failure::other("cannot read the password"))?,
            );
            if a != b {
                return Err(Failure::other("the passwords differ"));
            }
            a
        };
        key = key.with_password(password.as_bytes());
    }
    if let Some(path) = &args.new_key_file {
        let bytes = Zeroizing::new(
            crate::bounded(path, crate::KEY_LIMIT).map_err(|_| Failure::other("cannot read the key file"))?,
        );
        key = key.with_key_file(&bytes)?;
    }
    if let Some(path) = &args.create_key_file {
        // Kept if a later step fails: it holds nothing yet and was new.
        let (made, _) = keys::credentials(keys::KeyRequest {
            password: None,
            key: keys::KeyChoice::Create(path.clone()),
        })
        .map_err(Failure::other)?;
        let made = made
            .key_file
            .ok_or_else(|| Failure::other("cannot make a key file"))?;
        key = key.with_key_file(made.as_bytes())?;
    }
    if key.is_empty() && !args.hwkey_fake {
        return Err(Failure::other("the new credentials are empty"));
    }
    Ok(key)
}

fn parse_cipher(s: Option<&str>) -> Result<Cipher, Failure> {
    Ok(match s.unwrap_or("chacha20") {
        "chacha20" => Cipher::ChaCha20,
        "aes" => Cipher::Aes256Cbc,
        "twofish" => Cipher::TwofishCbc,
        _ => return Err(Failure::bad_usage("unknown cipher (chacha20, aes, twofish)")),
    })
}

/// `argon2id:<MiB>:<iterations>:<lanes>` or `aes:<rounds>`.
fn parse_kdf(s: Option<&str>) -> Result<Kdf, Failure> {
    let bad = || Failure::bad_usage("bad --kdf (argon2id:<MiB>:<iterations>:<lanes> or aes:<rounds>)");
    let Some(s) = s else {
        let (m, i, p) = DEFAULT_KDF;
        return Ok(Kdf::new_argon2id(m, i, p)?);
    };
    let parts: Vec<&str> = s.split(':').collect();
    match parts.as_slice() {
        ["argon2id", m, i, p] => {
            let m: u64 = m.parse().map_err(|_| bad())?;
            let i: u64 = i.parse().map_err(|_| bad())?;
            let p: u32 = p.parse().map_err(|_| bad())?;
            Ok(Kdf::new_argon2id(m.checked_mul(1 << 20).ok_or_else(bad)?, i, p)?)
        }
        ["aes", r] => Ok(Kdf::new_aes(r.parse().map_err(|_| bad())?)?),
        _ => Err(bad()),
    }
}

/// Serialize and encrypt `vault` with `key` (password and key file). With a hardware key
/// the device is asked for the response to the new KDF seed first, before anything is
/// written. Returns the bytes and the full key that opens them.
fn encrypt(
    vault: &Vault,
    key: &CompositeKey,
    hw: Option<&SoftwareKey>,
    options: &VaultSaveOptions,
) -> Result<(Vec<u8>, CompositeKey), Failure> {
    let Some(dev) = hw else {
        return Ok((vault.save(key, options)?, key.clone()));
    };
    vault.check_savable(options.allow_upgrade)?;
    let keys = kpz_hwkey::prepare_save(key, &vault.header().kdf, options.kdbx.renew_kdf_seed, dev, None)?;
    Ok((
        vault.save_derived(&keys.derived, options.allow_upgrade)?,
        keys.composite,
    ))
}

#[cfg(all(feature = "tui", target_os = "linux"))]
fn reconcile(
    vault: &mut Vault,
    key: &CompositeKey,
    path: &Path,
    disk: &FileIdentity,
) -> Result<bool, Failure> {
    use kpz_linux::saving;
    let path = path
        .canonicalize()
        .map_err(|_| Failure::other("file unavailable"))?;
    if vault.needs_upgrade() || !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("kdbx")) {
        return Ok(false);
    }
    let root = saving::recovery_root().ok_or_else(|| Failure::other("private state folder unavailable"))?;
    if saving::recovery_path(&root, &path) {
        return Err(Failure::other("recovery copies are read-only"));
    }
    let digest = kpz_store::path_digest(&path).map_err(|_| Failure::other("file unavailable"))?;
    let folder = saving::prepare_folder(&root, &digest).map_err(Failure::other)?;
    let checkpoint = folder.join(kpz_linux::sync::CHECKPOINT);
    let at = now();
    let report = kpz_ffi::desktop::sync::collect_with(&path, disk, Some(&checkpoint), None, |bytes| {
        let mut other = Vault::open(&bytes, key).map_err(|_| ())?;
        if vault.root().id().is_nil() || vault.root().id() != other.root().id() {
            return Err(());
        }
        let mut combined = vault.clone();
        let delta = combined.merge(&other, at).map_err(|_| ())?;
        if delta.skipped_ambiguous != 0 || other.merge(&combined, at).map_err(|_| ())?.skipped_ambiguous != 0
        {
            return Err(());
        }
        *vault = combined;
        Ok(delta.changed())
    });
    if report.checkpoint_failed {
        return Err(Failure::other(
            "cannot reconcile local checkpoint. Inspect Recover before saving",
        ));
    }
    if report.skipped {
        eprintln!("kpz: some conflict copies could not be merged. Originals kept.");
    }
    Ok(report.changed())
}

#[cfg(all(feature = "tui", target_os = "linux"))]
pub(crate) fn remember_new(path: &Path, bytes: &[u8], id: &FileIdentity) -> Result<(), ()> {
    use kpz_linux::saving;
    let root = saving::recovery_root().ok_or(())?;
    let digest = kpz_store::path_digest(path).map_err(|_| ())?;
    let folder = saving::prepare_folder(&root, &digest).map_err(|_| ())?;
    let _guard = saving::writer(&folder).map_err(|_| ())?;
    if folder
        .join(kpz_linux::sync::CHECKPOINT)
        .try_exists()
        .map_err(|_| ())?
        || kpz_store::load_bounded(path, crate::DB_LIMIT)
            .map_err(|_| ())?
            .identity
            != *id
    {
        return Err(());
    }
    kpz_linux::sync::record(&folder, bytes, id, None).map_err(|_| ())
}

/// Encrypt with `key`, then save through `kpz-store`. `identity: None` creates a new file
/// and never replaces one. When the file changed since `identity` was taken, open it as
/// it is now with `read_key` (the old credentials for `passwd`), merge it into `vault`
/// and try once more.
fn save(
    path: &Path,
    vault: &mut Vault,
    key: &CompositeKey,
    read_base: &CompositeKey,
    identity: Option<&FileIdentity>,
    args: &Args,
) -> Result<(), Failure> {
    let hw = hw_device(args).map_err(Failure::other)?;
    if identity.is_none() {
        let (bytes, full) = encrypt(vault, key, hw.as_ref(), &VaultSaveOptions::default())?;
        if bytes.len() as u64 > crate::DB_LIMIT {
            return Err(Failure::other("edited database exceeds 512 MiB"));
        }
        let v: &Vault = vault;
        let _id = kpz_store::save_new(path, &bytes, |b| v.verify_saved(b, &full).is_ok())?;
        #[cfg(all(feature = "tui", target_os = "linux"))]
        if remember_new(path, &bytes, &_id).is_err() {
            eprintln!("kpz: created file, but local checkpoint unavailable");
        }
        return Ok(());
    }
    let options = VaultSaveOptions {
        allow_upgrade: args.upgrade,
        ..VaultSaveOptions::default()
    };
    #[cfg(all(feature = "tui", target_os = "linux"))]
    let (_guard, backups, resolved, folder) = {
        use kpz_linux::saving;
        use std::os::unix::fs::MetadataExt;
        let root =
            saving::recovery_root().ok_or_else(|| Failure::other("private state folder unavailable"))?;
        let source = path
            .canonicalize()
            .map_err(|_| Failure::other("file unavailable"))?;
        if saving::recovery_path(&root, &source)
            || !source
                .metadata()
                .is_ok_and(|m| m.is_file() && m.nlink() == 1 && !m.permissions().readonly())
        {
            return Err(Failure::other(
                "cannot replace a read-only, recovery or multiply linked file",
            ));
        }
        std::fs::File::options()
            .write(true)
            .open(&source)
            .map_err(|_| Failure::other("file is not writable"))?;
        let digest = kpz_store::path_digest(&source).map_err(|_| Failure::other("file unavailable"))?;
        let dir = saving::prepare_folder(&root, &digest).map_err(Failure::other)?;
        let guard = saving::writer(&dir).map_err(Failure::other)?;
        (
            guard,
            backups(args).or_else(|| {
                Some(Backups {
                    dir: dir.clone(),
                    keep: args.keep.unwrap_or(10),
                })
            }),
            source,
            dir,
        )
    };
    #[cfg(not(all(feature = "tui", target_os = "linux")))]
    let backups = backups(args);
    let mut expected = identity.cloned();
    for attempt in 0..2 {
        let (bytes, full) = encrypt(vault, key, hw.as_ref(), &options)?;
        if bytes.len() as u64 > crate::DB_LIMIT {
            return Err(Failure::other("edited database exceeds 512 MiB"));
        }
        let v: &Vault = vault;
        #[cfg(all(feature = "tui", target_os = "linux"))]
        let path = {
            if path.canonicalize().as_ref().ok() != Some(&resolved)
                || !std::fs::symlink_metadata(&resolved).is_ok_and(|m| {
                    use std::os::unix::fs::MetadataExt;
                    m.is_file() && m.nlink() == 1 && !m.permissions().readonly()
                })
            {
                return Err(Failure::other("database moved or access changed"));
            }
            resolved.as_path()
        };
        match kpz_store::save(path, &bytes, expected.as_ref(), backups.as_ref(), |b| {
            v.verify_saved(b, &full).is_ok()
        }) {
            Ok(_id) => {
                #[cfg(all(feature = "tui", target_os = "linux"))]
                if kpz_linux::sync::record(&folder, &bytes, &_id, expected.as_ref()).is_err() {
                    eprintln!("kpz: saved file, but local checkpoint unavailable. Check Recover.");
                }
                return Ok(());
            }
            Err(StoreError::Changed) if attempt == 0 => {
                let loaded = kpz_store::load_bounded(path, crate::DB_LIMIT)?;
                let theirs_key = read_key(read_base, hw.as_ref(), &loaded.bytes).map_err(Failure::other)?;
                let theirs = Vault::open(&loaded.bytes, &theirs_key)?;
                if vault.root().id().is_nil() || vault.root().id() != theirs.root().id() {
                    return Err(Failure::other("database replaced by a different file"));
                }
                let report = vault
                    .merge(&theirs, now())
                    .map_err(|e| Failure::other(e.to_string()))?;
                print_report("merged changes made meanwhile", &report);
                expected = Some(loaded.identity);
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(Failure::other("the file keeps changing; nothing was saved"))
}

fn print_report(what: &str, r: &MergeReport) {
    println!(
        "{what}\tentries +{} ~{} >{} -{}\tgroups +{} ~{} >{} -{}\thistory +{}",
        r.entries_added,
        r.entries_updated,
        r.entries_moved,
        r.entries_deleted,
        r.groups_added,
        r.groups_updated,
        r.groups_moved,
        r.groups_deleted,
        r.history_added
    );
}

fn create(args: &Args) -> Result<(), Failure> {
    if args.file.exists() {
        return Err(Failure::other("the file exists; create does not overwrite"));
    }
    let key = new_credentials(args)?;
    let db = NewDatabase {
        name: "Database".to_owned(),
        cipher: parse_cipher(args.cipher.as_deref())?,
        kdf: parse_kdf(args.kdf.as_deref())?,
        compression: Compression::Gzip,
    };
    let now = now();
    let mut vault = Vault::create(db, now).map_err(|e| Failure::other(e.to_string()))?;
    let mut lines = Vec::new();
    if args.script {
        let script = read_script()?;
        lines = crate::script::apply(&mut vault, &script, now).map_err(Failure::other)?;
    }
    save(&args.file, &mut vault, &key, &key, None, args)?;
    // New UUIDs are printed only once they are saved.
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

fn load(args: &Args) -> Result<(kpz_store::Loaded, CompositeKey, Vault, bool), Failure> {
    if !args.file.is_file() {
        return Err(Failure::other("cannot read the database file"));
    }
    let loaded = kpz_store::load_bounded(&args.file, crate::DB_LIMIT)?;
    let key = credentials(args).map_err(Failure::other)?;
    let hw = hw_device(args).map_err(Failure::other)?;
    let full = read_key(&key, hw.as_ref(), &loaded.bytes).map_err(Failure::other)?;
    let vault = Vault::open(&loaded.bytes, &full)?;
    // Resolve the baseline before applying user commands. A later merge
    // must not quietly undo a scripted edit or retarget it by title.
    #[cfg(all(feature = "tui", target_os = "linux"))]
    if args.command != "verify" {
        let mut vault = vault;
        let changed = reconcile(&mut vault, &key, &args.file, &loaded.identity)?;
        return Ok((loaded, key, vault, changed));
    }
    Ok((loaded, key, vault, false))
}

fn edit(args: &Args) -> Result<(), Failure> {
    let (loaded, key, mut vault, _) = load(args)?;
    let script = read_script()?;
    let lines = crate::script::apply(&mut vault, &script, now()).map_err(Failure::other)?;
    save(&args.file, &mut vault, &key, &key, Some(&loaded.identity), args)?;
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

fn merge(args: &Args) -> Result<(), Failure> {
    let (loaded, key, mut vault, reconciled) = load(args)?;
    let other_path = args.other.as_ref().ok_or_else(Failure::usage)?;
    let other_bytes = crate::bounded(other_path, crate::DB_LIMIT)
        .map_err(|_| Failure::other("cannot read the other database file"))?;
    let hw = hw_device(args).map_err(Failure::other)?;
    let other_key = read_key(&key, hw.as_ref(), &other_bytes).map_err(Failure::other)?;
    let other = Vault::open(&other_bytes, &other_key)?;
    let report = vault
        .merge(&other, now())
        .map_err(|e| Failure::other(e.to_string()))?;
    print_report("merged", &report);
    if !report.changed() && !reconciled {
        return Ok(());
    }
    save(&args.file, &mut vault, &key, &key, Some(&loaded.identity), args)
}

/// Add the entries of another program's export in a new group "Imported".
fn import(args: &Args) -> Result<(), Failure> {
    let path = args.other.as_ref().ok_or_else(Failure::usage)?;
    let bytes = crate::bounded(path, kpz_core::import::MAX_IMPORT_BYTES as u64)
        .map(Zeroizing::new)
        .map_err(|_| Failure::other("cannot read the export file, or it is too large"))?;
    let file = kpz_core::ImportFile::read(&bytes).map_err(|e| Failure::other(e.to_string()))?;
    let (loaded, key, mut vault, _) = load(args)?;
    let now = now();
    let failed = |e: kpz_core::EditError| Failure::other(e.to_string());
    let s = vault.import_summary(&file, now).map_err(failed)?;
    let skip = !args.duplicates;
    let group = vault.import(&file, None, "Imported", skip, now).map_err(failed)?;
    if group.is_some() {
        save(&args.file, &mut vault, &key, &key, Some(&loaded.identity), args)?;
    }
    let skipped = if skip { s.already_here } else { 0 };
    println!(
        "imported\t{}\talready here\t{skipped}\tcodes\t{}",
        s.entries - skipped,
        s.codes
    );
    for (what, n) in [
        ("passkeys", s.left_out.passkeys),
        ("files", s.left_out.files),
        ("old passwords", s.left_out.old_passwords),
    ] {
        if n > 0 {
            println!("left out\t{what}\t{n}");
        }
    }
    Ok(())
}

fn passwd(args: &Args) -> Result<(), Failure> {
    let (loaded, old, mut vault, _) = load(args)?;
    let key = new_credentials(args)?;
    vault.credentials_changed(now());
    save(&args.file, &mut vault, &key, &old, Some(&loaded.identity), args)
}

/// Print the settings, or change the key derivation and the cipher. The other settings are
/// `setting` lines of a change script: what they hold is the user's own text.
fn settings(args: &Args) -> Result<(), Failure> {
    if args.kdf.is_none() && args.cipher.is_none() {
        let bytes = crate::bounded(&args.file, crate::DB_LIMIT)
            .map_err(|_| Failure::other("cannot read the database file"))?;
        let key = credentials(args).map_err(Failure::other)?;
        let hw = hw_device(args).map_err(Failure::other)?;
        let vault = Vault::open(
            &bytes,
            &read_key(&key, hw.as_ref(), &bytes).map_err(Failure::other)?,
        )?;
        let s = vault.database_settings();
        println!("name\t{}", Esc::line(&s.name));
        println!("description\t{}", Esc::line(&s.description));
        println!("default-user-name\t{}", Esc::line(&s.default_user_name));
        println!(
            "recycle-bin\t{}",
            if s.recycle_bin_enabled { "yes" } else { "no" }
        );
        let items = u32::try_from(s.history_max_items).map_or("unlimited".into(), |n| n.to_string());
        println!("history-items\t{items}");
        let mib = match dbsettings::history_size_text(s.history_max_size) {
            text if text.is_empty() => "unlimited".into(),
            text => text,
        };
        println!("history-mib\t{mib}");
        println!("cipher\t{}", vault.header().cipher.name());
        println!("kdf\t{}", vault.header().kdf.describe());
        return Ok(());
    }
    // Checked before the password is asked for.
    let kdf = args.kdf.as_deref().map(|s| parse_kdf(Some(s))).transpose()?;
    let cipher = args
        .cipher
        .as_deref()
        .map(|s| parse_cipher(Some(s)))
        .transpose()?;
    if let Some(kdf) = &kdf {
        let wanted = kpz_ffi::KdfSettings::from(kdf);
        dbsettings::kdf_within_limits(&wanted).map_err(Failure::other)?;
        if let Some(weak) = kpz_ffi::kdf_settings_weakness(wanted) {
            eprintln!("kpz: {}", dbsettings::weakness_text(weak));
        }
    }
    let (loaded, key, mut vault, _) = load(args)?;
    let now = now();
    if let Some(kdf) = kdf {
        vault.set_kdf(kdf, now);
    }
    if let Some(cipher) = cipher {
        vault.set_cipher(cipher, now);
    }
    save(&args.file, &mut vault, &key, &key, Some(&loaded.identity), args)
}

/// Open the file, then save it in memory and check the result reads back the same. Writes
/// nothing.
fn verify(args: &Args) -> Result<(), Failure> {
    let (_loaded, key, vault, _) = load(args)?;
    let options = VaultSaveOptions {
        allow_upgrade: true,
        ..VaultSaveOptions::default()
    };
    let hw = hw_device(args).map_err(Failure::other)?;
    let (bytes, full) = encrypt(&vault, &key, hw.as_ref(), &options)?;
    vault.verify_saved(&bytes, &full)?;
    let c = vault.counts();
    println!("ok\tgroups {}\tentries {}", c.groups, c.entries);
    if c.duplicate_uuids > 0 {
        println!("duplicate uuids\t{}", c.duplicate_uuids);
    }
    if c.damaged_attachments > 0 {
        println!("damaged attachments\t{}", c.damaged_attachments);
    }
    Ok(())
}
