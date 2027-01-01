# VaultBadger for Brave, Chrome and Firefox on Windows

Use the [Windows browser preview 2](https://github.com/Balls0fSteel/VaultBadger/releases/tag/browser-preview-2).
The portable Windows programs are unsigned. Start with a disposable browser profile
and a synthetic KDBX 4 database. Firefox needs version 153 or newer and preview 2.
Preview 1 supports only Brave and Chrome. Beta 7 lacks the VaultBadger connection.
You can keep KeePassXC-Browser and its existing pairings.

## Set up

1. Extract the whole Windows ZIP to a new folder you control. Keep both
   executables together. Quit any other running copy of VaultBadger,
   including the tray icon. Run `vaultbadger-windows-…exe`. The browser starts
   the matching proxy automatically.
2. In **Settings**, enable **Browser support**. In **Browser integration and
   passkeys**, check that support is listening. Under **VaultBadger extension**,
   choose **Register** for **Brave and Chromium**, **Chrome** or **Firefox**. Close the dialog.
   Registration only tells Windows where the browser can find the proxy.
3. In the registered profile, install VaultBadger from
   [Firefox Add-ons](https://addons.mozilla.org/firefox/addon/vaultbadger/) or the
   [Chrome Web Store](https://chromewebstore.google.com/detail/comkdniddfndmdkfkhenophapopaenpp)
   once the relevant store approves and publishes it. Firefox asks about data
   passed to the local Windows app. If you tested the
   original unpacked preview, remove it, revoke its pairing and choose **Repair**
   in the desktop setup if offered. Pair the new extension separately.
4. Unlock the test database. Open a login page and click **VaultBadger** in
   Extensions or press **Alt+Shift+9** if available. Choose **Pair database**.
   Compare both fingerprints, give the connection a distinct name and choose
   **Pair** in the desktop app only if they match. Look for **Connected · Database paired**.
   Repeat for each profile and database.

## Use it

- Check the site in the panel. **Fill login** requests matching entries. Approve
  the site in the desktop app. If prompted, select the account and click **Fill
  login** again. The extension leaves submission to you.
- **Find accounts** retrieves matches without changing any fields. Use it on
  a second login page to select an account and **Fill one-time code**, or before
  **Update selected login**. You can also choose **Generate & fill**, then save.
  **Save new login** reads the username and password from the current page.
  Confirm saves in the app and check the save result before leaving.
- For passkeys, enable **Use passkeys on this site**, allow access for the
  specific host and reload. This permission covers all ports for that host.
  Use only one passkey extension per site. Start **Add passkey** or sign in on
  the site. Check the site and account in VaultBadger. Enter the master password
  only in the desktop prompt if required. Keep any key file available.
- To return to the browser's passkeys, turn the switch off and reload.
  A declined request ends there. Conditional prompts, requests for a roaming
  authenticator and some WebAuthn extensions stay with the browser.

## Limits and removal

- Use visible, top-level HTTPS pages. HTTP is allowed only on `localhost` for
  testing. Embedded frames, private windows, split code fields and some custom
  forms are unsupported. Reopen the panel after navigating or reloading.
- If the connection is unavailable, check the desktop app, **Browser support**,
  the matching proxy and the registration. Use **Repair** if the files moved,
  restart the browser and reconnect. Leave setup dialogs closed during pairing.
- For KeePassXC-Browser choose **Set up** under **Other extension** in the desktop
  dialog. Its registration is independent and can conflict with KeePassXC's own
  connection. The app asks before replacing one.
- Before deleting the preview, revoke its pairing in the desktop dialog, remove
  its connection for each browser, then remove the extension in each profile.
  **Forget pairing** clears only the local browser token. Revoke in the database
  too.
