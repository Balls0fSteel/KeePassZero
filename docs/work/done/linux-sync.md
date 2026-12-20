# Linux synchronization after save and across sessions

Goal and acceptance criteria were to retain authenticated changes across a
late replacement, lock and restart, reconcile recognized OneDrive conflict
copies and keep the original siblings recoverable. See [D31](../../DECISIONS.md),
the [Linux guide](../../LINUX.md#automatic-merging-and-onedrive) and
[manual acceptance tests](../../LINUX-MANUAL-TESTS.md#onedrive-and-late-changes).

- [x] Share Windows discovery, polling and authenticated merge checks.
- [x] Integrate the GTK and terminal reader lifecycles, private encrypted
      checkpoints, verified backups and recovery. Update static CLI writers.
- [x] Package both architectures, exercise real clients and document user tests.

## Local validation

- Debian 13 and Ubuntu 26.04 ARM64 passed the 612 regular release workspace
  tests and nine expensive fixtures, doctest command and Linux Clippy. The
  185 shared-library and portable Windows cases passed on both. Native
  Windows UI execution was outside this Linux run.
- All 17 Linux tests with GTK under Xvfb passed on both systems and under
  x86-64 QEMU on Debian. The lifecycle test includes a competing static CLI
  writer, two editors, a delayed primary, a second delivery as a conflict
  copy, a locked delivery and the encrypted draft and recovery paths.
- Both static binaries passed the CLI suite and nine PTY test groups in a
  normal environment and in isolated roots without a library tree or
  network. Five CLI interop cases self-skip on Linux without KeePassXC.
  The Mac ran 136 CLI and FFI tests with KeePassXC required.
- Debian built the executables. The installed host squashfs-tools 4.7.5
  assembled the staged AppDirs with the pinned runtimes. ARM64 AppImages
  ran normally and in extract-and-run mode on both guests. On Debian the
  x86-64 runtime extracted the image and QEMU ran the unpacked application.
  Each run checked save, live merge, sibling retention, lock and restart.
- A real polling cycle detected a replacement with unchanged length and
  modification time. Removing the primary left it absent and offered
  checkpoint recovery after the retry window.
- Exchanged independent synthetic revisions between the two guests. One
  received a primary replacement and the other received the combined file
  as a sibling. Both changes survived and KeePassXC confirmed the result.

These initial tests simulated delivery. The subsequent [OneDrive trial](linux-onedrive.md)
covered uploads, online-only files and downloads using a shared folder.
The [three-client trial](linux-replicas.md) covered native x86-64 terminal
clients with controlled delivery. The [Nextcloud trials](linux-nextcloud.md)
added native x86-64 GTK in extraction mode and genuine conflict files.
Independent OneDrive clients remain an owner check.
