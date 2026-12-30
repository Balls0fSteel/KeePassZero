# Desktop QR screenshots

**Goal.** Choose a screenshot or paste an image on Mac, Windows and GTK. Read a
browser's nearby-device passkey request or an authenticator setup code locally.

- [x] Recognize a single code. Reject ambiguous images and unrelated links.
- [x] Offer an isolated, temporary QR for a nearby phone while the browser is
  waiting. No passkey can be extracted from this request. Never open a QR URL.
- [x] Route time-based setup links through the normal review and save flows.
- [x] Test with synthetic codes and a dotted browser QR, keeping the latter
  out of the repository, fixtures and logs.
- [x] Update the guides and dependency notices.

The browser and phone still run the live exchange (D33, D34). No network,
Bluetooth, camera or screen recording permission is added to the desktop apps.

## Checks

- Both Vision on the Mac and the Windows and Linux reader recognized the dotted
  browser screenshot. Only synthetic requests are used in automated tests.
- The Mac app built and 329 UI package tests passed in two groups. Vision read
  the synthetic request back from the rendered Mac view and found no QR on the
  preceding confirmation screen.
- With the optional desktop reader enabled, 802 Rust workspace tests passed.
  Formatting, Clippy, doctests and dependency checks passed. Tests cover dark backgrounds,
  rotation, spaced dots, a full screen, clipboard bitmaps, limits and invalid input.
- All 61 Linux tests passed under Xvfb, including paste, replace, show for phone
  and lock. After one timeout, the GTK lifecycle test passed in the full suite and
  twice more on its own.
- Windows ARM64 Clippy checked the application and native tests. The test guest
  did not reach its login service. Run `native_pasted_qr_keeps_passkey_requests_out_of_setup`
  and the [Windows checklist](../../WINDOWS-MANUAL-TESTS.md) on a Windows desktop.
- The last check needs a phone and a browser prompt that is still waiting. See the
  [Mac](../../MANUAL-TESTS.md), [Linux](../../LINUX-MANUAL-TESTS.md) and
  [phone](../../IPHONE-MANUAL-TESTS.md#autofill-on-the-device) checklists.
