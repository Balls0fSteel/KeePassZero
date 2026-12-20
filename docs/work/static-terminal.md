# One static Linux binary for CLI and TUI

## Goal and acceptance

Ship a separate `kpz-static` download per architecture. The same executable
supports existing CLI commands and `kpz-static tui [file]`. Keep no-argument
and redirected CLI behavior stable. Never start a full-screen interface in a
pipeline. GTK stays in the AppImage.

Done means both artifacts pass the CLI compatibility suite, a scripted
terminal session and verified save/recovery tests in a minimal environment
without GTK, an installed dynamic loader, network access or helper commands.
Require native ARM64 and x86-64 acceptance before public release.

## What we proved

- [x] Built the existing CLI alone as static PIE on Debian for both GNU/Linux
      targets. `readelf -l -d` showed no interpreter or required shared objects.
      ARM64 ran natively and x86-64 through QEMU. Each verified a fixture,
      the GTK editor's saved file, a backup and an encrypted pending draft.
      This proves the current CLI only. No terminal UI dependency was added.

Reproduce in a configured Linux build environment, once per target. The
x86-64 cross target needs a linker and static C runtime for that architecture.

```bash
target=aarch64-unknown-linux-gnu  # also x86_64-unknown-linux-gnu
CARGO_INCREMENTAL=0 RUSTFLAGS="-C target-feature=+crt-static" \
  nice -n 19 cargo build --locked --release --target "$target" -p kpz-cli
readelf -l -d "target/$target/release/kpz"
```

## Implementation sequence

1. **Keep one command dispatcher.** Add a `tui` Cargo feature to
   [kpz-cli](../../crates/cli/src/main.rs). Dispatch the explicit subcommand
   before parsing file commands. Require terminal input and output via
   `IsTerminal`. Keep exit codes, stdout, stdin scripts and password prompts
   unchanged. Audit the existing test-only options before promoting the CLI
   to a supported user tool. Bound every file read and keep secrets out of
   arguments, shell history, diagnostics and panic reports.
2. **Prove the terminal layer first.** Trial Crossterm for terminal events and
   Ratatui for rendering, with only required features enabled. Check licences,
   transitive dependencies, static linking, binary size and notices before
   adoption. Keep the renderer behind a small interface to test at fixed sizes.
   Repeat the GNU static build. Compare musl builds if portability or runtime
   file lookups fail the minimal-system tests.
3. **Share session operations.** Move GTK-independent reading and saving from
   [Linux](../../crates/linux/src/) into a small platform-neutral module or
   crate. Keep one implementation of bounded open, protected-field handling,
   checked snapshots, private storage, writer exclusion, merge, draft staging
   and recovery. Confirm CLI and TUI never link GTK or require D-Bus. Use the
   same recovery location and writer lock for all Linux writers. Preserve CLI
   script semantics and document any change to backup defaults first.
4. **Build a keyboard-first reader.** Use an alternate screen, hidden password
   prompt, group and entry lists, search, details, masked fields and on-demand
   codes. Support narrow terminals and Unicode cell widths. Sanitize controls
   and escape sequences in every filename and database value before rendering.
   Keep the clipboard off by default, including OSC 52 over SSH. Lock on idle
   and before suspension. Clear secret-bearing buffers, restore echo, cursor
   and terminal mode on normal exit, errors and handled interruptions.
5. **Add editing and recovery.** Support explicit save, discard, draft on
   lock, backup inspection and exclusive restore. Exercise competing GTK and
   terminal writers, unavailable storage, failed verification, key files,
   legacy upgrades and stale unlock completions. Never send secrets to an
   external editor or a plaintext temporary file.
6. **Package and verify.** Produce versioned static PIE files and checksums
   separately from AppImages. Fail builds with an ELF interpreter or NEEDED
   entry. Test with a private pseudo-terminal and disposable fixtures, including
   resize, paste, Unicode, interrupted unlock, suspend/resume and terminal
   cleanup. Test a minimal root with no library tree, a real console, SSH and
   a multiplexer. Record any runtime data dependencies and redistribution
   requirements. Review privacy, licences and release authorization before
   publishing.
