# Support purchase (D26)

Goal: KeePassZero stays free and nothing is locked; on Apple platforms an optional in-app
purchase only helps development (tips, and/or a support subscription). Mac now, iPhone/iPad
later with the same code.

## Built
- `KPZPlatform/SupportStore.swift`: `SupportStore` protocol, `StoreKitSupportStore` (StoreKit 2),
  `SupportConfiguration` (reads `KPZSupportProducts` from Info.plist).
- `KPZUI/Models/SupportModel.swift`, `Views/SupportView.swift`; a "Support" tab in `SettingsView`
  (shown only when product IDs exist). App wiring: `KeePassZeroApp.swift` (AppDelegate).
- Build setting `KPZ_SUPPORT_PRODUCTS` (space-separated IDs): empty in `Base.xcconfig`, example in
  `Local.xcconfig.example`, passed through `Config/MacInfo.plist`.
- `apple/Config/Support.storekit` (fake IDs: two consumable tips, one monthly subscription), referenced
  by the shared scheme's Run action only. It is not in the app bundle.
- Tests: `SupportTests` (fake store), `SupportConfigurationTests`, `supportPaneSnapshot`.

## D1 and privacy
The app opens no connection itself; StoreKit talks to Apple through the system. StoreKit is untouched until
the user opens the Support tab (products load then; the `Transaction.updates` listener starts then and at
later launches, via the `supportPaneOpened` flag, the only thing stored). Verified transactions are
finished, unverified ones ignored. Nothing is logged.

## Not verified here
`SKTestSession` needs a signed host app; not run. Check by hand: Run from Xcode with the scheme (uses the
StoreKit config; set `KPZ_SUPPORT_PRODUCTS` in `Local.xcconfig` to the fake IDs), buy each product, check
the subscription's manage and Restore, Ask to Buy via Xcode's Transaction Manager. "Manage subscription"
uses the system sheet where the OS has it, else opens the App Store's subscriptions page.

## Owner steps (App Store Connect)
1. Accept the Paid Applications Agreement; add banking and tax details.
2. Create the in-app purchases. Recommended: consumable tips first (for example small, medium, large). A
   subscription only with a review note: "A voluntary support subscription. It unlocks nothing; every
   feature is free without it." Apple expects subscriptions to give ongoing value, so it may be refused.
3. Put the product IDs in `apple/Config/Local.xcconfig` as `KPZ_SUPPORT_PRODUCTS` (untracked).
4. Test with the StoreKit config, then with a Sandbox account on a signed build.
5. App review notes: the purchases unlock nothing, are optional, and appear only in Settings > Support.
