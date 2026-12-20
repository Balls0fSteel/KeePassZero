# Linux desktop feasibility

**Recommendation.** Build a Rust GTK 4 client with an AppImage as the first
download. Keep Mac and Windows 1.0 independent of this work. Revisit Flatpak
after proving safe saves through the document portal. The current release
scope and dependency policy remain in effect.

## What ran

The investigation is complete when the core has run on Linux, a toolkit has
exercised the actual vault and file store, and the remaining work is scoped.
Results below use revision `af3a8d5` and synthetic data.

- [x] On Debian 13 ARM64, Rust 1.100.1 passed 612 workspace tests and all
  nine ignored tests in release mode. Six doc-test targets contained no tests.
  The external KeePassXC CLI was absent, so its live interoperability checks
  did not run.
- [x] All 182 tests enabled for the Windows client on Linux passed. They
  exercise portable logic and fakes. Win32 controls and OS services are excluded.
  On emulated x86-64, all 55 selected store, save, watch and sync tests passed.
- [x] A disposable Rust program linked `kpz-ffi`, `kpz-store` and gtk4-rs
  0.10.3 against GTK 4.18.6. Under Xvfb it opened a fixture using a password
  widget, mapped two windows, applied a title edit, saved with read-back
  verification and a backup, locked and reopened the file, and checked the
  change. This passed on ARM64 and emulated x86-64. The probe was removed.
- [x] Inspected the dependency graph and package requirements. The probe added
  39 normal/build dependency names beyond the two workspace libraries, excluding
  the probe itself. Its ARM64 binary resolved about 70 dynamic loader entries.
  These include host libraries. Do not copy the whole list into a package.

These were development binaries on a machine with GTK installed. No AppImage,
Flatpak, real Wayland session, physical security key or sync provider was tested.
The VM lacked the packaging tools. No system packages were installed.

## Implementation boundaries

- Add a Linux-only executable with safe Rust GTK bindings. Call
  [Vault](../../../crates/ffi/src/vault.rs) directly from Rust. Keep expensive
  work off the GTK thread, cancel stale results and clear sensitive widgets,
  clipboard ownership and all draft windows on lock.
- Extract reusable logic from the [Windows client](../../../crates/ffi/src/bin/windows/)
  in small steps. Start with `session.rs`, `saving.rs`, `sync.rs` and
  `watch.rs`. Inject Linux storage paths and platform operations. Preserve
  Windows behavior and run both suites after each move. Keep backup and recovery
  data in private, persistent per-user storage, outside synced folders.
- Use a searchable three-pane library with a [column view](https://docs.gtk.org/gtk4/class.ColumnView.html),
  independent resizable entry editors, a responsive one-time code row and
  keyboard navigation. Test GNOME and KDE, Wayland and X11, clipboard managers,
  suspend, session lock, idle lock and crash recovery.
- The existing browser protocol is useful. Its Unix proxy defaults to an Apple
  group container. Linux still needs host registration, a private socket and
  peer validation. Treat USB access and quick unlock as separate designs.

GTK fits the native UI decision D2 and the tested Rust integration.
[Qt with CXX-Qt](https://kdab.github.io/cxx-qt/book/) would add a bridge and a
second UI toolchain. [Iced](https://iced.rs/) is a Rust alternative if a
custom-drawn interface becomes acceptable.

**Before adopting GTK**, resolve the scope of D17. The [Rust bindings](https://gtk-rs.org/faq)
are MIT and [GTK itself](https://docs.gtk.org/gtk4/) is LGPL-2.1-or-later.
Record a narrowly scoped decision for the runtime and any bundled libraries,
review the complete dependency and redistribution terms, and update the
notices before shipping. This investigation adds no dependencies.

## Estimated effort

One developer familiar with the codebase, in cumulative engineering time.
The ranges assume the existing file format and merge rules stay unchanged.

| Milestone | Time | Acceptance test |
|---|---:|---|
| Read-only preview | 1–2 weeks | Open with password and key file, browse, search, copy, show codes and lock. Exercise a first AppImage on a clean system. |
| Editable beta | 3–5 weeks | Create and edit groups and entries, edit two entries independently, save, back up, recover and handle outside changes. |
| Daily-use AppImage | 5–8 weeks | Add generator, history, fields, attachments, settings, sync-folder and failure tests. Verify both architectures and desktop integration. |
| Broader desktop parity | 10–16+ weeks | Include hardware keys, browser integration, a reviewed quick-unlock design, accessibility and release hardening. |

Flatpak adds roughly 1–3 weeks if portal operations work. A different storage
design or browser sandbox integration needs a fresh estimate. Store review time
and operating a remote sync service are excluded.

## Packaging order and stop conditions

1. **AppImage first.** Build one AppDir per architecture on the oldest supported
   distribution. Include the GTK libraries and resources missing on target
   systems, desktop file, icon, notices and checksums. Pin the runtime and tools.
   Test on clean systems without development packages, including a machine
   without FUSE access. Verify launch, icons, dialogs, file association, saves
   and upgrades. Budget for rebuilding bundled dependencies after fixes.
   See [AppImage packaging guidance](https://docs.appimage.org/reference/best-practices.html)
   and [runtime requirements](https://docs.appimage.org/user-guide/troubleshooting/fuse.html).
2. **Prove safe local writes.** Test the [store](../../../crates/store/src/lib.rs)
   against ordinary files and locally synced directories. Check sibling temporary
   files, read-back, backup rotation, rename, hard links for exclusive creation,
   directory sync, external replacements, simultaneous writers and recovery
   after interruption. Never fall back to overwriting a live database in place.
3. **Flatpak trial.** Use a GNOME runtime and [minimal permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html).
   Compare a [file grant with a directory grant](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html)
   in a real sandbox. Repeat the write tests, restart, revoke access, and check
   conflict-copy discovery. A single file grant cannot be assumed to provide
   access to its siblings. Offer a folder picker or read-only access where
   necessary. Keep network and blanket home access off.
4. **Consider Flathub separately.** A private Flatpak test needs no store
   submission. Review [Flathub requirements](https://docs.flathub.org/docs/for-app-authors/requirements)
   for source availability, release history, licensing and redistribution
   before proposing a listing. Keep public metadata under the project's privacy rules.
