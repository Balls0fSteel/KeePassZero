// Windows executable metadata, only for the native client on MSVC: the application
// manifest (common controls v6, asInvoker, DPI, long paths), the icon and a VERSIONINFO resource.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=windows/keepasszero.manifest");
    println!("cargo:rerun-if-changed=../../packaging/windows/KeePassZero.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_WINDOWS_UI").is_none()
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let manifest = Path::new(&dir).join("windows").join("keepasszero.manifest");
    println!("cargo:rustc-link-arg-bin=keepasszero-windows=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bin=keepasszero-windows=/MANIFESTUAC:NO");
    println!(
        "cargo:rustc-link-arg-bin=keepasszero-windows=/MANIFESTINPUT:{}",
        manifest.display()
    );
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");
    if let Some(res) = version_resource() {
        println!("cargo:rustc-link-arg-bin=keepasszero-windows={}", res.display());
    } else if cfg!(windows) {
        println!(
            "cargo:error=Cannot embed the application icon and version. Check the Windows SDK and rc.exe output."
        );
    } else {
        println!("cargo:warning=Windows resources unavailable for cross-check");
    }
}

/// Compiles the icon and a VERSIONINFO resource with the Windows SDK's rc.exe (no extra crates).
fn version_resource() -> Option<PathBuf> {
    let out = PathBuf::from(std::env::var_os("OUT_DIR")?);
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut parts = version
        .split(|c: char| !c.is_ascii_digit())
        .map(|p| p.parse::<u16>().unwrap_or(0));
    let (a, b, c) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    let icon = Path::new(&std::env::var_os("CARGO_MANIFEST_DIR")?)
        .join("../../packaging/windows/KeePassZero.ico")
        .to_string_lossy()
        .replace('\\', "/");
    // The icon with the lowest number is the one Explorer shows.
    let rc = format!(
        "#include <winver.h>\n\
         1 ICON \"{icon}\"\n\
         1 VERSIONINFO\n FILEVERSION {a},{b},{c},0\n PRODUCTVERSION {a},{b},{c},0\n\
         FILEOS VOS_NT_WINDOWS32\n FILETYPE VFT_APP\n\
         BEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n BLOCK \"040904B0\"\n BEGIN\n\
         VALUE \"ProductName\", \"KeePassZero\\0\"\n\
         VALUE \"FileDescription\", \"KeePassZero password manager\\0\"\n\
         VALUE \"InternalName\", \"keepasszero-windows\\0\"\n\
         VALUE \"OriginalFilename\", \"keepasszero-windows.exe\\0\"\n\
         VALUE \"FileVersion\", \"{version}\\0\"\n\
         VALUE \"ProductVersion\", \"{version}\\0\"\n\
         VALUE \"LegalCopyright\", \"PolyForm Noncommercial 1.0.0\\0\"\n\
         END\n END\n BLOCK \"VarFileInfo\"\n BEGIN\n VALUE \"Translation\", 0x0409, 1200\n END\n END\n"
    );
    let rc_file = out.join("version.rc");
    let res_file = out.join("version.res");
    std::fs::write(&rc_file, rc).ok()?;
    let rc_exe = find_rc()?;
    let mut cmd = std::process::Command::new(&rc_exe);
    cmd.arg("/nologo").arg("/fo").arg(&res_file);
    // winver.h lives in the SDK's um include folder, beside rc.exe's version folder.
    for inc in sdk_includes(&rc_exe) {
        cmd.arg("/I").arg(inc);
    }
    cmd.arg(&rc_file);
    let ok = cmd.status().ok()?.success();
    ok.then_some(res_file)
}

fn find_rc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RC") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let host = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    let root = kits_root()?.join("bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(host).join("rc.exe").is_file() || p.join("x64").join("rc.exe").is_file())
        .collect();
    versions.sort();
    let newest = versions.pop()?;
    let exact = newest.join(host).join("rc.exe");
    Some(if exact.is_file() {
        exact
    } else {
        newest.join("x64").join("rc.exe")
    })
}

fn kits_root() -> Option<PathBuf> {
    for var in ["WindowsSdkDir", "ProgramFiles(x86)"] {
        if let Some(v) = std::env::var_os(var) {
            let p = PathBuf::from(v);
            let p = if var == "WindowsSdkDir" {
                p
            } else {
                p.join("Windows Kits").join("10")
            };
            if p.join("bin").is_dir() {
                return Some(p);
            }
        }
    }
    None
}

fn sdk_includes(rc_exe: &Path) -> Vec<PathBuf> {
    // <kits>/bin/<version>/<arch>/rc.exe -> <kits>/Include/<version>/{um,shared}
    let version_dir = rc_exe.parent().and_then(Path::parent);
    let kits = version_dir.and_then(Path::parent).and_then(Path::parent);
    match (kits, version_dir.and_then(Path::file_name)) {
        (Some(k), Some(v)) => ["um", "shared"]
            .iter()
            .map(|s| k.join("Include").join(v).join(s))
            .collect(),
        _ => Vec::new(),
    }
}
