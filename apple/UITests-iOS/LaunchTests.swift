import XCTest

final class LaunchTests: XCTestCase {
    @MainActor
    func testFilesAndSettings() throws {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.buttons["Settings"].waitForExistence(timeout: 10))
        app.buttons["Settings"].tap()
        let idle = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Lock after inactivity'")).firstMatch
        XCTAssertTrue(idle.waitForExistence(timeout: 4))
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label CONTAINS 'Clear copied passwords after'"))
            .firstMatch.exists)
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "settings"
        shot.lifetime = .keepAlways
        add(shot)
        let remember = app.switches["Remember databases"]
        for _ in 0..<4 where !remember.exists { app.swipeUp() }
        XCTAssertTrue(remember.waitForExistence(timeout: 4))
        app.buttons["Done"].tap()
        let open = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Open Database'")).firstMatch
        XCTAssertTrue(open.waitForExistence(timeout: 4))
        open.tap()
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 8))
        cancel.tap()
        XCTAssertTrue(open.waitForExistence(timeout: 5))
    }

    /// The key file of a new database counts only once it is saved in Files.
    @MainActor
    func testANewKeyFileIsUsedOnlyOnceSaved() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        let new = app.buttons["New Database"]
        XCTAssertTrue(new.waitForExistence(timeout: 10))
        new.tap()
        let name = app.textFields["Name"]
        XCTAssertTrue(name.waitForExistence(timeout: 5))
        name.tap()
        name.typeText("Demo")
        let create = app.buttons["Create a new key file"]
        let saved = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'New key file saved.'")).firstMatch
        func start() {
            create.tap()
            let ask = app.alerts["Create a new key file?"]
            XCTAssertTrue(ask.waitForExistence(timeout: 5))
            ask.buttons["Create…"].tap()
        }
        start()
        let save = app.buttons["DOCPicker.actionButton"].firstMatch
        XCTAssertTrue(save.waitForExistence(timeout: 45))
        let picker = XCTAttachment(screenshot: app.screenshot())
        picker.name = "key-file-picker"
        picker.lifetime = .keepAlways
        add(picker)
        XCTAssertEqual(Self.keysLeftBehind(), 1, "the file waits for its place, and no older one is left")
        // Inside a folder, where the file window opens after an earlier run, Cancel is in no bar.
        let bar = app.navigationBars.containing(.button, identifier: "DOCPicker.actionButton")
        let cancel = bar.buttons["Cancel"]
        for _ in 0..<4 where !cancel.waitForExistence(timeout: 2) {
            bar.buttons["BackButton"].firstMatch.tap()
        }
        cancel.tap()
        XCTAssertTrue(save.waitForNonExistence(timeout: 8))
        XCTAssertEqual(Self.keysLeftBehind(), 0, "a cancelled key file is not left behind")
        XCTAssertFalse(saved.exists)
        XCTAssertTrue(app.staticTexts["None"].exists)

        start()
        XCTAssertTrue(save.waitForExistence(timeout: 45))
        save.tap()
        // The file of an earlier run on this simulator is still there.
        let both = app.buttons["Keep Both"]
        var used = saved.waitForExistence(timeout: 5)
        if !used, both.exists {
            both.tap()
            used = saved.waitForExistence(timeout: 10)
        }
        let form = XCTAttachment(screenshot: app.screenshot())
        form.name = "new-key-file"
        form.lifetime = .keepAlways
        add(form)
        XCTAssertTrue(used)
        XCTAssertEqual(Self.keysLeftBehind(), 0)
        app.buttons["Cancel"].firstMatch.tap()
    }

    /// Key files in the temporary folders of the apps on this simulator, which the test can read.
    private static func keysLeftBehind() -> Int {
        let files = FileManager.default
        let apps = URL(filePath: NSHomeDirectory()).deletingLastPathComponent()
        return ((try? files.contentsOfDirectory(at: apps, includingPropertiesForKeys: nil)) ?? []).reduce(0) { sum, app in
            let all = files.enumerator(at: app.appending(path: "tmp"), includingPropertiesForKeys: nil)
            return sum + (all?.filter { ($0 as? URL)?.lastPathComponent.hasPrefix("VaultBadger Key") == true }.count ?? 0)
        }
    }

    @MainActor
    func testTheGeneratorOpensFromHomeAndClosesWithTheApp() throws {
        let app = XCUIApplication()
        app.launch()
        let open = app.buttons["Password Generator"]
        XCTAssertTrue(app.buttons["Settings"].waitForExistence(timeout: 10))
        for _ in 0..<3 where !open.isHittable { app.swipeUp() }
        open.tap()
        let copy = app.buttons["Copy"]
        XCTAssertTrue(copy.waitForExistence(timeout: 5))
        let password = app.staticTexts["Generated password"]
        XCTAssertTrue(password.exists)
        copy.tap()
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "generator"
        shot.lifetime = .keepAlways
        add(shot)
        app.buttons["Done"].tap()
        XCTAssertTrue(copy.waitForNonExistence(timeout: 5))
        open.tap()
        XCTAssertTrue(copy.waitForExistence(timeout: 5))
        XCUIDevice.shared.press(.home)
        app.activate()
        XCTAssertTrue(open.waitForExistence(timeout: 5))
        XCTAssertTrue(copy.waitForNonExistence(timeout: 5))
    }

    @MainActor
    func testScanScreenOpensAndCloses() throws {
        let app = XCUIApplication()
        app.resetAuthorizationStatus(for: .camera)
        app.launch()
        let scan = app.buttons["Scan QR Code"]
        XCTAssertTrue(scan.waitForExistence(timeout: 10))
        scan.tap()
        let allow = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts.buttons["Allow"].firstMatch
        if allow.waitForExistence(timeout: 5) { allow.tap() }
        XCTAssertTrue(app.navigationBars["Scan QR Code"].waitForExistence(timeout: 5))
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.lifetime = .keepAlways
        add(shot)
        app.buttons["Cancel"].tap()
        XCTAssertTrue(scan.waitForExistence(timeout: 5))
    }

    /// Only in a build with an ID for a cloud service, which may be a made-up one: the
    /// system asks before it shows the service's page, and turning back is no error.
    @MainActor
    func testCloudSignInCanBeCancelled() throws {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.buttons["Settings"].waitForExistence(timeout: 10))
        // The row's accessibility label includes the configured service names.
        let open = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Open from Cloud Storage'")).firstMatch
        try XCTSkipUnless(open.waitForExistence(timeout: 3), "This build names no cloud service")
        open.tap()
        let signIn = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Sign In to'")).firstMatch
        XCTAssertTrue(signIn.waitForExistence(timeout: 5))
        signIn.tap()
        let ask = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts.firstMatch
        XCTAssertTrue(ask.waitForExistence(timeout: 10))
        ask.buttons["Cancel"].tap()
        XCTAssertTrue(ask.waitForNonExistence(timeout: 5))
        XCTAssertTrue(signIn.waitForExistence(timeout: 5))
        XCTAssertTrue(signIn.isEnabled)
        XCTAssertFalse(app.images["exclamationmark.triangle"].exists)
        app.buttons["Cancel"].firstMatch.tap()
        XCTAssertTrue(open.waitForExistence(timeout: 5))
    }

    /// A one-time-code setup link reaches the app and waits for a database.
    @MainActor
    func testSetupLinkWaitsForADatabase() throws {
        let app = XCUIApplication()
        app.launch()
        app.open(try XCTUnwrap(URL(string: "otpauth://totp/Example:demo?secret=JBSWY3DPEHPK3PXP&issuer=Example")))
        let banner = app.staticTexts["Unlock a database to add the one-time code for Example."]
        XCTAssertTrue(banner.waitForExistence(timeout: 10))
        app.buttons["Cancel setting up the one-time code"].tap()
        XCTAssertTrue(banner.waitForNonExistence(timeout: 5))
        app.open(try XCTUnwrap(URL(string: "otpauth://totp/Example")))
        XCTAssertTrue(app.staticTexts["This link does not hold a readable one-time code."]
            .waitForExistence(timeout: 10))
    }

    #if targetEnvironment(simulator) && KPZ_TEST_FILES
    // Same preparation as the test below, which must run first: it leaves the fixture in
    // the recent list.
    @MainActor
    func testTheSetupLinkIsStoredInANewEntry() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        // Opens the app anew: the link arrives before any database is chosen.
        app.open(try XCTUnwrap(URL(string: "otpauth://totp/Example:demo?secret=JBSWY3DPEHPK3PXP&issuer=Example")))
        XCTAssertTrue(app.staticTexts["Unlock a database to add the one-time code for Example."]
            .waitForExistence(timeout: 10))
        app.buttons.matching(NSPredicate(format: "label CONTAINS 'LibraryTest'")).firstMatch.tap()
        let field = app.secureTextFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("demopass")
        app.buttons["Unlock"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Set Up Code"].waitForExistence(timeout: 8))
        let store = app.buttons["Add Code"]
        XCTAssertFalse(store.isEnabled)
        app.cells.containing(NSPredicate(format: "label == 'New Entry'")).firstMatch.tap()
        XCTAssertTrue(store.isEnabled)
        let sheet = XCTAttachment(screenshot: app.screenshot())
        sheet.name = "setup-sheet"
        sheet.lifetime = .keepAlways
        add(sheet)
        store.tap()
        XCTAssertTrue(app.navigationBars["Entry"].waitForExistence(timeout: 8))
        XCTAssertTrue(app.staticTexts["Example"].waitForExistence(timeout: 5))
        let entry = XCTAttachment(screenshot: app.screenshot())
        entry.name = "setup-entry"
        entry.lifetime = .keepAlways
        add(entry)
    }

    // Run only on a fresh English simulator with the synthetic fixture in
    // On My iPhone, as described in docs/work/done/iphone-preview.md.
    @MainActor
    func testSelectFileAndRestoreAfterLock() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        app.buttons.matching(NSPredicate(format: "label CONTAINS 'Open Database'")).firstMatch.tap()
        func find(_ text: String) -> XCUIElement {
            app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", text)).firstMatch
        }
        XCTAssertTrue(app.buttons["Cancel"].firstMatch.waitForExistence(timeout: 10))
        let item = app.cells.matching(NSPredicate(format: "label CONTAINS 'LibraryTest'")).firstMatch
        if !item.waitForExistence(timeout: 2), find("Browse").waitForExistence(timeout: 4) {
            find("Browse").tap()
            if app.cells["DOC.sidebar.item.On My iPhone"].waitForExistence(timeout: 3) {
                app.cells["DOC.sidebar.item.On My iPhone"].tap()
            }
        }
        let visible = item.waitForExistence(timeout: 6)
        XCTAssertTrue(visible)
        item.tap()
        let field = app.secureTextFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("demopass")
        app.buttons["Unlock"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Lock"].waitForExistence(timeout: 6))
        app.buttons["Database Options"].tap()
        XCTAssertTrue(app.buttons["Merge Another File…"].waitForExistence(timeout: 4))
        let menu = XCTAttachment(screenshot: app.screenshot())
        menu.name = "database-options"
        menu.lifetime = .keepAlways
        add(menu)
        app.buttons["Password Generator"].tap()
        XCTAssertTrue(app.buttons["Copy"].waitForExistence(timeout: 4))
        app.buttons["Done"].tap()
        // The open file itself holds nothing new.
        app.buttons["Database Options"].tap()
        app.buttons["Merge Another File…"].tap()
        XCTAssertTrue(item.waitForExistence(timeout: 10))
        item.tap()
        let merge = app.alerts["Merge this file into the database?"]
        XCTAssertTrue(merge.waitForExistence(timeout: 8))
        merge.buttons["Merge"].tap()
        let nothing = app.alerts["Nothing to merge"]
        XCTAssertTrue(nothing.waitForExistence(timeout: 8))
        nothing.buttons["OK"].tap()
        find("All Entries").tap()
        XCTAssertTrue(app.buttons["Done"].waitForExistence(timeout: 4))
        app.buttons["Done"].tap()
        find("test entry").tap()
        XCTAssertTrue(app.navigationBars["Entry"].waitForExistence(timeout: 4))
        XCUIDevice.shared.press(.home)
        app.activate()
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        XCTAssertFalse(app.navigationBars["Entry"].exists)
        field.tap()
        field.typeText("demopass")
        app.buttons["Unlock"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Entry"].waitForExistence(timeout: 5))
        app.buttons["Edit"].firstMatch.tap()
        let title = app.textFields.firstMatch
        XCTAssertTrue(title.waitForExistence(timeout: 6))
        title.tap()
        title.typeText(" updated")
        app.buttons["Save"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["test entry updated"].waitForExistence(timeout: 8))
        app.buttons["Lock"].firstMatch.tap()
        XCTAssertTrue(field.waitForExistence(timeout: 8))
        field.tap()
        field.typeText("demopass")
        app.buttons["Unlock"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["test entry updated"].waitForExistence(timeout: 8))
        app.buttons["Lock"].firstMatch.tap()
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        app.buttons["Databases"].tap()
        app.buttons["Recover a Backup"].tap()
        XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Save Copy'"))
            .firstMatch.waitForExistence(timeout: 6))
        app.buttons["Done"].firstMatch.tap()
    }
    #endif
}
