# Changelog

Newest first. Entries are not rewritten; corrections go in a new entry.

## 2026-12-16_222047_1797456047: Foundation (M0)

Wrote the design the app will be built from. No program code yet.

- **Owner's choices:** Swift and SwiftUI frontends over a Rust core through UniFFI; Mac
  first, iPhone and iPad next; our own KDBX engine instead of the `keepass` crate; 1.0
  includes system AutoFill with passkeys, one-time codes, hardware keys and
  browser-extension support.
- **Decisions D1-D17** recorded in `docs/DECISIONS.md`: the "Zero" principles, lossless
  round-trip, the clean-room rule towards GPL KeePass apps, a core without I/O, native
  window tabs, Liquid Glass the system way on macOS 26 and iOS 26, always sandboxed,
  verified saves with merge, memory and clipboard handling, Secure Enclave quick unlock,
  interop by KeePassXC's conventions, dependency policy.
- **Documents:** architecture, KDBX notes, security design, UX, testing, roadmap M0-M9,
  backlog, and the work file for M1.
- **Why our own engine:** the `keepass` crate (checked this day, 0.10.x) still calls KDBX4
  writing experimental and drops fields it does not parse on save. It stays a test oracle.
- **Repository rules:** `AGENTS.md` with the privacy section; `.gitignore` blocks database
  and key files outside `tests/fixtures/` and all signing material.
- **Privacy guard:** `tools/privacy-check.sh` with pre-commit, commit-msg and pre-push
  hooks, enabled in this clone through `core.hooksPath`. Tested on planted leaks.
- **Left open:** distribution, bundle ID prefix and author name, commit time zone, local
  interop tooling (PLAN.md, questions).
