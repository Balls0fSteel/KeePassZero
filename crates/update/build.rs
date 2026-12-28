//! A manifest that says "as the user who starts it". Without one, Windows takes any program with
//! "update" in its name for an installer and asks for an administrator; that goes for the test
//! programs of this crate, too.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTUAC:level='asInvoker' uiAccess='false'");
    }
}
