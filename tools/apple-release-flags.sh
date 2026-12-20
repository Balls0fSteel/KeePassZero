# Source in the repository root before compiling Rust for an Apple bundle.
# Panic locations can retain absolute paths even after stripping debug symbols.
# Cargo's unit separator keeps paths with spaces intact. Last matching remap wins.
flags=${CARGO_ENCODED_RUSTFLAGS-}
if [[ -z "${CARGO_ENCODED_RUSTFLAGS+x}" && -n "${RUSTFLAGS:-}" ]]; then
    read -r -a supplied <<< "${RUSTFLAGS//$'\n'/ }"
    flags=$(IFS=$'\x1f'; echo "${supplied[*]}")
fi
for mapping in "$HOME=build" "${CARGO_HOME:-$HOME/.cargo}=cargo" \
    "${RUSTUP_HOME:-$HOME/.rustup}=rustup" "$PWD=src"; do
    flags="${flags:+$flags$'\x1f'}--remap-path-prefix=$mapping"
done
export CARGO_ENCODED_RUSTFLAGS="$flags"
unset RUSTFLAGS
