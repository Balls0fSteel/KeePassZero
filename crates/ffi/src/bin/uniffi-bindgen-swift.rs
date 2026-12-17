//! UniFFI's Swift binding generator, built from the workspace so no global tool is needed
//! (D7). Used by `tools/build-xcframework.sh`; needs the `bindgen` feature.

fn main() {
    uniffi::uniffi_bindgen_swift();
}
