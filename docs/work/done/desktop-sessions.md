# Desktop sessions

Goal and completion criteria: return to the same group and entry after lock
and relaunch, preserve authentication, exercise native clients and verify that
the Mac search field stays inside the right column.

- [x] Remember local selection IDs per database. Restore only after authentication.
  Leave passwords masked, clear searches and never write view state into KDBX.
  Mac and Windows follow recent file retention. GTK uses the private per-file
  state directory. Windows and GTK show a flat group list with indentation.
- [x] Mac Debug app built. All 229 UI tests passed, including relaunch,
  missing groups, recents disabled and simulated Touch ID. Inspected the
  short-window snapshot. Hardware prompts and interactive resizing still
  need the [Mac checks](../../MANUAL-TESTS.md).
- [x] Debian ARM64 passed 17 tests and Clippy. Packaged with the host SquashFS
  tool. The AppImage in extraction mode opened two windows and restored the
  codes list and entry after a full quit and restart in a virtual display.
- [x] Windows ARM64 passed Clippy, unsigned MSIX packaging and a portable
  executable launch with a mixed-case extension and spaces. Session tests
  passed on all four final desktop runs. Two full runs passed 258/258.
  One run refused a browser set-login and one hit pipe connection timeouts
  in the silent-client and rapid-disconnect tests. All three passed on a
  focused rerun alongside the session tests. Track separately in PLAN.md.
- [x] Updated the [Windows](../../WINDOWS-MANUAL-TESTS.md) and
  [Linux](../../LINUX-MANUAL-TESTS.md) manual checks. Installed associations,
  biometric hardware and physical sleep remain manual.
