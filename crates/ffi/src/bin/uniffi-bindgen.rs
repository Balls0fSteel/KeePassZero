//! UniFFI's general binding generator (Kotlin for the Android app), built from the workspace
//! so no global tool is needed (D7). Used by `tools/build-android.sh`; needs the `bindgen`
//! feature.

fn main() {
    uniffi::uniffi_bindgen_main();
}
