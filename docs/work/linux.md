# Linux desktop

The [feasibility study](done/linux-feasibility.md) sets out the milestones.
The first goal is a local read-only GTK 4 preview on ARM64 and x86-64.
The [guide](../LINUX.md) covers builds and limitations. See D28 for the dependency decision.

## Reader milestone

- [x] Reuse the Rust vault and bounded reads. Open password, key-only and combined
      examples. Cancel stale unlocks, lock on demand and after inactivity, and
      listen for desktop lock and sleep notifications.
- [x] Browse groups, filter entries, mask passwords, copy fields and display
      time-based codes. Protect newer clipboard contents.
- [x] Produce local Type 2 AppImages, embed licences and notices, validate
      desktop files and check runtime hashes before packaging.
- [ ] Pass the [manual desktop checks](../LINUX-MANUAL-TESTS.md) on clean
      installations and real Wayland sessions. Confirm notification coverage
      across desktops and test file associations and icons after integration.

## Local verification

Debian 13 with GTK 4.18.6 and Ubuntu 26.04 with GTK 4.22.4 ran on ARM64.
Both had development libraries. Tests used synthetic files and Xvfb.

- Both systems passed 612 regular release workspace tests, nine expensive
  fixtures and the doc-test command (six targets, no examples). External
  KeePassXC CLI checks skipped because the executable was absent. Debian
  passed 182 portable Windows client tests. Ubuntu passed workspace Clippy
  with the Linux feature. Formatting passed.
- Four Linux tests passed three consecutive runs per system. They check
  credentials, corruption, filtering, cancelled unlock, code and password
  copying, clipboard replacement, simulated expiry and idle time, and close.
  A blocking clipboard read in the original harness hung on Debian. The
  harness now pumps GTK callbacks with a deadline.
- Debian built both architectures with release optimization, LTO disabled
  and 16 codegen units. Packaging used squashfs-tools 4.6.1. Both runtime
  digests matched, a bad runtime was refused and the output checksums and
  embedded notices were verified.
- Both desktops launched the ARM64 AppImage normally and in extract-and-run
  mode. Checked unlock, search, resize, lock and file dialog invocation.
  Debian also checked actual 30-second clipboard expiry and replacement
  from an external clipboard client on both architectures.
- QEMU on Debian ran the four x86-64 Linux tests, extracted the x86-64 image
  with its runtime and launched its unpacked payload. Native x86-64 startup
  and FUSE mounting on that architecture remain unverified.

## Next milestones

1. Prove editing on disposable files. Share the portable Windows save and
   recovery logic incrementally. Verify backups, read-back, failure recovery,
   external edits, conflict copies and locking before enabling writes.
2. Before public packaging, settle minimum library versions, test on clean
   desktops, review all runtime and library redistribution materials (D28),
   and establish an authenticated release and update process.
3. Revisit Flatpak document access, hardware keys, browser integration and
   quick unlock separately. No direct storage service is part of this preview.
