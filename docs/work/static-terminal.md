# Static Linux terminal client

## Goal and acceptance

One executable per architecture with scripted commands and explicit
`kpz-static tui [file] [--key-file path]`. Keep GTK in the AppImage. The
local build is complete. Public acceptance needs the remaining gates below.
See [D30](../DECISIONS.md), the [guide and build instructions](../LINUX-TERMINAL.md)
and [owner checklist](../LINUX-MANUAL-TESTS.md#static-cli-and-tui).

## Implementation

- [x] Feature-gate the combined dispatcher, preserve scripts, limit inputs,
      require a terminal for the TUI and disable the test hardware key.
- [x] Share the Linux session library, per-path lock and recovery policy.
      The combined CLI defaults to ten rolling backups. Explicit custom CLI
      backup folders retain their default of three.
- [x] Implement browsing, search, group and entry editing, protected fields,
      codes, lock, suspend, verified save, merge, draft and exclusive restore.
      Use Crossterm for terminal events and a small cell-aware renderer.
- [x] Package raw static PIE binaries, archives with notices and SHA-256 files.
      Added an opt-in GTK cross-client test and a CI job for the static binary.
      CI itself awaits an authorized push.

## Local verification

| Environment | Result |
|---|---|
| Debian 13 and Ubuntu 26.04, native ARM64 | Workspace 612 regular and 9 expensive tests per VM, doctests, Clippy, 12 GTK/session tests under Xvfb with a concurrent terminal writer, 37 combined CLI test cases per VM |
| Debian, x86-64 under QEMU | Static build and 37 combined CLI cases. Native GTK also accepted a competing x86-64 terminal writer |
| Both architectures | No ELF interpreter or NEEDED entry. All eight scripted groups passed in private PTYs and again with no library tree, network or helpers in the guest root. Only the x86-64 run also mounts the static emulator |
| Interactive checks | Real reveal and idle deadlines on both ARM64 guests, SSH on both, GNU Screen on Ubuntu, job suspension, termination and echo restoration |
| Independent reader | Five of the 37 CLI cases self-skip on Linux without KeePassXC. All 33 default CLI cases passed on the Mac with KeePassXC required. KeePassXC also read the actual Linux merged and recovered files from each architecture |
| Other regressions | 182 portable Windows tests on Debian, default Mac workspace lint and formatting |

The [subsequent synchronization run](done/linux-sync.md) added a ninth PTY group.
The original scripted tests cover an immediate response to a password prompt, stdin
scripts with a separate controlling terminal, cancellation, Unicode paste,
resize during confirmation, editing and clearing protected data, key files,
upgrade consent, TOTP, compatible concurrent changes, writer exclusion,
blocked storage, ten-copy rotation, draft inspection and refused overwrite.
An emulated run caught echo still enabled at prompt display. The static CLI
now enters raw mode first. A synthetic failed encryption and a stale unlock
are checked in the Rust tests. A real encryption failure is not induced by
the PTY harness.

## Before public distribution

- [x] [Native x86-64 terminal and three-client trials](done/linux-replicas.md)
      on three Linux releases.
- [ ] A physical text console, additional terminal
      emulators and manual provider, interruption and disk-space trials.
- [ ] Review static GNU runtime distribution, corresponding source and
      relinking materials. Recheck licences and consider musl if appropriate.
- [ ] Run hosted CI and establish authenticated distribution with owner approval.
