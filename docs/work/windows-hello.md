# Windows Hello quick unlock (D23)

Goal: the Windows client unlocks a database through Windows Hello with the D20 material,
without a new dependency if possible. Code: `crates/ffi/src/bin/windows/hello.rs`, hooks in
`ui.rs` and `settings.rs`. User-facing description: `docs/WINDOWS.md`, section
"Windows Hello quick unlock".

## Done

- [x] Spike: API choice and determinism (below)
- [x] Store, file format, expiry, refusals, removal (unit tests with fakes)
- [x] Real DPAPI tests in the VM
- [x] Unlock screen button, default action, forget, settings switch, hooks after unlock,
  save, master-key change
- [x] Docs: WINDOWS.md, WINDOWS-MANUAL-TESTS.md, SECURITY_DESIGN.md
- [ ] Hand check on a machine with Windows Hello set up (manual tests list). Key creation and
  the real prompt are unverified.

## Spike findings

**Option A (NCrypt, Microsoft Passport KSP, `windows-sys`)** was chosen. No new dependency: only
the `Win32_Security_Cryptography` feature of the `windows-sys` already in the lock file. DPAPI
(`CryptProtectData`) is in the same feature. Option B (`KeyCredentialManager` through the
`windows` crate) was not needed: nothing found in the spike makes A unworkable. If the hand
check shows that creating the key or signing fails on a machine with Hello, B is the fallback
(`RequestCreateAsync`, `RequestSignAsync`; a new dependency to justify under D17, with
`cargo deny check licenses bans sources`).

**Key.** RSA 2048 in "Microsoft Passport Key Storage Provider". Every `NCryptSignHash` with it
needs the Hello gesture; `NCRYPT_WINDOW_HANDLE_PROPERTY` ties the prompt to our window and
`NCRYPT_USE_CONTEXT_PROPERTY` gives its caption.

**Key name.** The provider accepts only `<user SID>//<app>//<key>`. Probed in the VM
(Windows 11 ARM64, no Hello): a bare name gives `NTE_INVALID_PARAMETER` (0x80090027), a name
with a non-SID prefix `ERROR_INVALID_SID` (0x80070539), and `<SID>//KeePassZero//Probe`
passes the name check and fails with `NTE_BAD_KEYSET` (0x80090016), which is how the provider
says Hello is not provisioned for the user. So `available()` is "the provider opens and an
unfinalized key can be started" (no gesture, the handle is dropped); that is inferred from the
error shapes, not seen succeeding.

**Review fix (wave 7, after the security review).** `available()` runs on every password unlock and
used to create its probe under the one real key name with `NCRYPT_OVERWRITE_KEY_FLAG`. If a provider applies
the overwrite before finalising, every unlock would destroy the key all databases' quick unlock
shares. Now: the flag is gone; `available()` opens the real key (true when it exists) and otherwise
starts an unfinalised key under a separate probe name (`<SID>//KeePassZero//HelloProbe`), where
`NTE_EXISTS` also counts as "can make keys"; creating the real key treats `NTE_EXISTS` as "use the
existing one". Hand check: "Two databases, one key" in WINDOWS-MANUAL-TESTS.md. At start the program
also removes expired or unreadable `.bin` files and `.tmp-*` files older than ten minutes.

**Determinism.** Signing uses PKCS#1 v1.5 padding (`BCRYPT_PKCS1_PADDING_INFO`, SHA-256) over
SHA-256(challenge). PKCS#1 v1.5 signing has no random input, so a given key and challenge give
the same signature, and the DPAPI entropy (SHA-256 of the signature) is reproducible. ECDSA
and PSS would not be. Verified only with a deterministic fake in tests; the real key is part
of the hand check (arm, lock, quick unlock must open).

**Hello in the VM.** Not set up (the provider opens, key creation fails with
`NTE_BAD_KEYSET`). The VM's sign-in options were not touched. DPAPI works there, so its tests
ran for real.

## Decisions

- One app-wide switch (default on), not ask-once per database: Hello not set up means nothing
  is shown or written; the owner's hand check can change this.
- One gesture after every password unlock to write the file (the entropy needs a signature).
  Saves and quick unlocks that had to run the KDF refresh the file with the session's kept
  entropy, so they need no gesture (D20's "refresh after every save", without a prompt each
  time). Dates stay those of the password unlock.
- Expiry is the constant 7 days (D20 names a setting; none yet on Windows).
- File name: first 16 bytes of SHA-256 over a tag and the lowercased canonical path, in hex.
  A path hash can be guessed by someone who guesses the path; it names no path in clear.
- Window tests never reach the real folder or key (`Store::standard()` is `None` in test builds).
