// Enable themed Windows controls only for the native executable.
fn main() {
    if std::env::var_os("CARGO_FEATURE_WINDOWS_UI").is_some()
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=keepasszero-windows=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=keepasszero-windows=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}
