//! `kpz-release`: the owner's side of updates (D46). It makes the key and signs the list of versions.
//! It runs on the owner's computer, never in a hosted build. See docs/WINDOWS.md.
//!
//! - `kpz-release keygen KEY-FILE`: makes a key, writes it to a new file only its owner can read, and
//!   prints the public half for `crates/update/src/keys.rs`.
//! - `kpz-release sign KEY-FILE OUT DIR...`: writes the signed list `OUT` for the setup programs in
//!   each folder: at most one with a release and one with a test version. Each folder has the setup
//!   programs of both architectures and the `SHA256SUMS` they must match.
//! - `kpz-release show LIST`: checks a list with the keys of this build and prints what is in it.
//!
//! `KEY-FILE` can be `-`: the key is then read from standard input, for one kept in a password
//! manager.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use kpz_update::keys;
use kpz_update::list::{File, LARGEST_SETUP, List, Release, measure, public_text, setup_name};
use kpz_update::version::Version;
use p256::ecdsa::SigningKey;
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use zeroize::Zeroizing;

const ARCHS: [&str; 2] = ["x64", "arm64"];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["keygen", file] => keygen(Path::new(file)),
        ["sign", key, out, folders @ ..] if (1..=2).contains(&folders.len()) => {
            read_key(key).and_then(|key| sign(&key, Path::new(out), folders, &keys::trusted()))
        }
        ["show", list] => show(Path::new(list), &keys::trusted()),
        _ => Err("usage: kpz-release keygen KEY-FILE | sign KEY-FILE OUT DIR [DIR] | show LIST".into()),
    };
    match result {
        Ok(text) => print!("{text}"),
        Err(text) => {
            eprintln!("kpz-release: {text}");
            std::process::exit(1);
        }
    }
}

type Outcome = Result<String, String>;

/// A new file that only the user can read, where the system has such a thing.
fn private_file(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn keygen(path: &Path) -> Outcome {
    let mut seed = Zeroizing::new([0u8; 32]);
    // A random number is no key only if it is 0 or too large: practically never.
    let key = loop {
        getrandom::fill(seed.as_mut()).map_err(|_| "no random numbers")?;
        if let Ok(key) = SigningKey::from_slice(seed.as_ref()) {
            break key;
        }
    };
    let pem = key
        .to_pkcs8_pem(LineEnding::LF)
        .map_err(|_| "cannot write the key")?;
    let mut file = private_file(path).map_err(|e| format!("the key file cannot be made: {}", e.kind()))?;
    file.write_all(pem.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("the key file cannot be written: {}", e.kind()))?;
    Ok(format!(
        "The key is written. Keep a copy of it in a safe place: without it no installed app can be updated.\n\
         Its public half, for TRUSTED in crates/update/src/keys.rs:\n{}\n",
        public_text(&key)
    ))
}

fn read_key(file: &str) -> Result<SigningKey, String> {
    let mut text = Zeroizing::new(String::new());
    if file == "-" {
        std::io::stdin().read_to_string(&mut text).map(drop)
    } else {
        fs::File::open(file)
            .and_then(|mut f| f.read_to_string(&mut text))
            .map(drop)
    }
    .map_err(|e| format!("the key cannot be read: {}", e.kind()))?;
    SigningKey::from_pkcs8_pem(text.trim()).map_err(|_| "this is not a key of kpz-release".into())
}

/// The one version whose setup programs are in the folder, checked against its `SHA256SUMS`.
fn release_in(folder: &Path) -> Result<Release, String> {
    let entries = fs::read_dir(folder).map_err(|e| format!("a folder cannot be read: {}", e.kind()))?;
    let mut versions: Vec<Version> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name
            .strip_prefix("vaultbadger-setup-")
            .or_else(|| name.strip_prefix("keepasszero-setup-"))
        else {
            continue;
        };
        let version = ARCHS
            .iter()
            .find_map(|a| rest.strip_suffix(&format!("-{a}.exe")))
            .and_then(Version::parse)
            .ok_or(format!("{name} has an unexpected name"))?;
        if !versions.contains(&version) {
            versions.push(version);
        }
    }
    let [version] = versions.as_slice() else {
        return Err("a folder must have the setup programs of exactly one version".into());
    };
    let sums = fs::read_to_string(folder.join("SHA256SUMS")).map_err(|_| "a folder has no SHA256SUMS")?;
    let mut files = Vec::new();
    for arch in ARCHS {
        let name = setup_name(version, arch);
        let file = fs::File::open(folder.join(&name)).map_err(|_| format!("{name} is missing"))?;
        let file = measure(file, LARGEST_SETUP).map_err(|e| format!("{name}: {}", e.kind()))?;
        let line = format!("{}  {name}", hex(&file));
        if !sums.lines().any(|l| l == line) {
            return Err(format!("{name} does not match SHA256SUMS"));
        }
        // Old updaters hard-code their own filename. Check the compatibility download
        // against the same digest before signing a list for both generations.
        let alias = format!("keepasszero-setup-{version}-{arch}.exe");
        if name != alias {
            let copy = fs::File::open(folder.join(&alias)).map_err(|_| format!("{alias} is missing"))?;
            if measure(copy, LARGEST_SETUP).ok().as_ref() != Some(&file)
                || !sums.lines().any(|l| l == format!("{}  {alias}", hex(&file)))
            {
                return Err(format!("{alias} must match {name} and SHA256SUMS"));
            }
        }
        files.push((arch.to_owned(), file));
    }
    Ok(Release {
        version: version.clone(),
        files,
    })
}

fn hex(file: &File) -> String {
    file.sha256.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn sign(key: &SigningKey, out: &Path, folders: &[&str], trusted: &[String]) -> Outcome {
    if !trusted.contains(&public_text(key)) {
        return Err(
            "no app would accept this key: its public half is not in crates/update/src/keys.rs".into(),
        );
    }
    let mut list = List::default();
    for folder in folders {
        let release = release_in(Path::new(folder))?;
        let place = if release.version.is_test() {
            &mut list.test
        } else {
            &mut list.stable
        };
        if place.replace(release).is_some() {
            return Err("two folders have the same kind of version".into());
        }
    }
    let text = list.sign(key);
    fs::write(out, &text).map_err(|e| format!("the list cannot be written: {}", e.kind()))?;
    // What the apps will do with it.
    show(out, trusted)
}

fn show(path: &Path, trusted: &[String]) -> Outcome {
    let text = fs::read(path).map_err(|e| format!("the list cannot be read: {}", e.kind()))?;
    let list = List::open(&text, trusted).map_err(|e| format!("the list is refused: {e:?}"))?;
    let mut out = String::from("The signature is good.\n");
    for (name, release) in [("release", &list.stable), ("test version", &list.test)] {
        let Some(release) = release else {
            let _ = writeln!(out, "{name}: none");
            continue;
        };
        let _ = writeln!(out, "{name}: {}", release.version);
        for (arch, file) in &release.files {
            let _ = writeln!(out, "  {} {} bytes {arch}", hex(file), file.size);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl Dir {
        fn new() -> Self {
            let mut nonce = [0u8; 8];
            getrandom::fill(&mut nonce).unwrap();
            let path = std::env::temp_dir().join(format!("kpz-release-{:016x}", u64::from_be_bytes(nonce)));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        /// A folder as a build leaves it.
        fn dist(&self, version: &str) -> String {
            let folder = self.0.join(version);
            fs::create_dir(&folder).unwrap();
            let mut sums = String::new();
            for arch in ARCHS {
                let name = setup_name(&Version::parse(version).unwrap(), arch);
                let bytes = format!("setup {version} {arch}");
                for filename in [name.clone(), format!("keepasszero-setup-{version}-{arch}.exe")] {
                    fs::write(folder.join(&filename), &bytes).unwrap();
                    let _ = writeln!(
                        sums,
                        "{}  {filename}",
                        hex(&measure(bytes.as_bytes(), 100).unwrap())
                    );
                    if name.starts_with("keepasszero-") {
                        break;
                    }
                }
            }
            fs::write(folder.join("SHA256SUMS"), sums).unwrap();
            folder.to_str().unwrap().to_owned()
        }
    }

    #[test]
    fn a_key_signs_a_list_that_names_the_files() {
        let dir = Dir::new();
        let file = dir.0.join("key.pem");
        let said = keygen(&file).unwrap();
        assert!(keygen(&file).is_err(), "a key is never replaced");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let key = read_key(file.to_str().unwrap()).unwrap();
        let public = said.lines().last().unwrap().to_owned();
        assert_eq!(public, public_text(&key));
        assert!(!said.contains("PRIVATE"));

        let (stable, test) = (dir.dist("1.0.0"), dir.dist("1.1.0-beta.1"));
        let out = dir.0.join("update.txt");
        let trusted = [public];
        let said = sign(&key, &out, &[&test, &stable], &trusted).unwrap();
        assert!(said.contains("release: 1.0.0\n") && said.contains("test version: 1.1.0-beta.1\n"));
        let list = List::open(&fs::read(&out).unwrap(), &trusted).unwrap();
        let (version, wanted) = list.newer(&Version::parse("0.9.0").unwrap(), "arm64").unwrap();
        let setup = fs::File::open(Path::new(&stable).join(setup_name(version, "arm64"))).unwrap();
        assert_eq!(measure(setup, 100).unwrap(), *wanted);

        let old = dir.dist("1.0.0-beta.6");
        assert!(release_in(Path::new(&old)).is_ok());
        let alias = Path::new(&test).join("keepasszero-setup-1.1.0-beta.1-x64.exe");
        fs::write(&alias, "different").unwrap();
        assert!(release_in(Path::new(&test)).is_err());
        fs::remove_file(alias).unwrap();
        assert!(release_in(Path::new(&test)).is_err());

        // What must not be signed.
        assert!(sign(&key, &out, &[&stable], &[]).is_err(), "a key nobody trusts");
        assert!(sign(&key, &out, &[&stable, &stable], &trusted).is_err());
        assert!(sign(&key, &out, &[dir.0.to_str().unwrap()], &trusted).is_err());
        let one = Path::new(&stable).join("vaultbadger-setup-1.0.0-x64.exe");
        fs::write(&one, "changed").unwrap();
        assert!(
            sign(&key, &out, &[&stable], &trusted).is_err(),
            "not the file of SHA256SUMS"
        );
        fs::remove_file(&one).unwrap();
        assert!(
            sign(&key, &out, &[&stable], &trusted).is_err(),
            "both architectures"
        );
    }
}
