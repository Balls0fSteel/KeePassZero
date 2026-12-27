import XCTest

/// Pictures of the app's main pages for a design review, with the demo database of
/// `tools/demo-db.py` in On My iPhone as `Demo.kdbx`. Skips itself without that file.
/// Set `TEST_RUNNER_KPZ_TOUR` to the folder for the pictures.
final class TourTests: XCTestCase {
    @MainActor private let app = XCUIApplication()
    private var folder: URL?

    @MainActor
    private func shot(_ name: String) {
        guard let folder else { return }
        Thread.sleep(forTimeInterval: 0.6)
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: folder.appending(path: "\(name).png"))
    }

    @MainActor
    private func any(_ text: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", text)).firstMatch
    }

    @MainActor
    private func tapIfThere(_ element: XCUIElement, wait: TimeInterval = 4) -> Bool {
        guard element.waitForExistence(timeout: wait) else { return false }
        element.tap()
        return true
    }

    @MainActor
    func testTour() throws {
        guard let path = ProcessInfo.processInfo.environment["KPZ_TOUR"] else { throw XCTSkip("no folder for pictures") }
        folder = URL(filePath: path)
        app.launch()
        shot("01-home")
        if tapIfThere(app.buttons["New Database"].firstMatch) {
            shot("02-new-database")
            _ = tapIfThere(app.buttons["Cancel"].firstMatch)
        }
        if tapIfThere(app.buttons["Settings"].firstMatch) {
            shot("03-settings")
            app.swipeUp()
            shot("03-settings-2")
            // With large text the last row is several screens down.
            for _ in 0..<8 where !app.buttons["Licences"].firstMatch.isHittable { app.swipeUp() }
            if tapIfThere(app.buttons["Licences"].firstMatch) {
                shot("03-licences")
                for (page, name) in [("KeePassZero Licence", "03-licence"), ("Third-Party Notices", "03-notices")] {
                    guard tapIfThere(app.buttons[page].firstMatch) else { continue }
                    shot(name)
                    for _ in 0..<3 { app.swipeUp(velocity: .fast) }
                    shot(name + "-2")
                    // Not the first match, which is a button of the page behind the sheet.
                    app.navigationBars[page].buttons.firstMatch.tap()
                }
                app.navigationBars["Licences"].buttons.firstMatch.tap()
            }
            _ = tapIfThere(app.buttons["Done"].firstMatch)
        }
        app.buttons.matching(NSPredicate(format: "label CONTAINS 'Open Database'")).firstMatch.tap()
        let item = app.cells.matching(NSPredicate(format: "label CONTAINS 'Demo'")).firstMatch
        if !item.waitForExistence(timeout: 4), tapIfThere(any("Browse")) {
            _ = tapIfThere(app.cells["DOC.sidebar.item.On My iPhone"], wait: 3)
        }
        guard item.waitForExistence(timeout: 6) else { throw XCTSkip("no demo database on this device") }
        item.tap()
        let field = app.secureTextFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 6))
        // Ready for typing without a tap, also after a wrong password.
        let keyboard = app.keyboards.firstMatch
        XCTAssertTrue(keyboard.waitForExistence(timeout: 5), "the password field has the focus")
        shot("04-unlock")
        app.typeText("wrong\n")
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Wrong password'")).firstMatch
            .waitForExistence(timeout: 8))
        XCTAssertTrue(keyboard.waitForExistence(timeout: 5), "and has it again after an error")
        Thread.sleep(forTimeInterval: 1)
        shot("05-unlock-wrong")
        app.typeText("demo")
        app.buttons["Unlock"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Lock"].waitForExistence(timeout: 10))
        // The app goes on where the last tour ended.
        if app.navigationBars["Entry"].exists { back() }
        shot("06-library")
        if tapIfThere(any("All Entries")) { shot("07-groups"); _ = tapIfThere(app.buttons["Done"].firstMatch) }
        if tapIfThere(app.buttons["Database Options"].firstMatch) {
            shot("08-menu")
            if tapIfThere(app.buttons["Password Health"].firstMatch) {
                shot("09-health")
                back()
            }
        }
        let search = app.searchFields.firstMatch
        if !search.exists { app.swipeDown() }
        if tapIfThere(search) { search.typeText("north"); shot("10-search") }
        XCTAssertTrue(tapIfThere(button("Northwind Bank")), "the result of the search")
        XCTAssertTrue(app.navigationBars["Entry"].waitForExistence(timeout: 6))
        shot("11-entry")
        if tapIfThere(app.buttons["Copy Password"].firstMatch) { shot("12-copied") }
        app.swipeUp()
        shot("13-entry-2")
        if tapIfThere(app.buttons["Edit"].firstMatch) {
            shot("14-edit")
            app.swipeUp()
            shot("15-edit-2")
            _ = tapIfThere(app.buttons["Cancel"].firstMatch)
        }
        back()
        // The search hides the way back to the databases.
        _ = tapIfThere(app.buttons["close"].firstMatch)
        // The first page once it knows a database.
        _ = tapIfThere(app.buttons["Databases"].firstMatch)
        if tapIfThere(button("Password Generator")) {
            shot("17-generator")
            _ = tapIfThere(app.buttons["Done"].firstMatch)
        }
        shot("16-home-recent")
    }

    /// Back to the page before.
    @MainActor
    private func back() {
        _ = tapIfThere(app.navigationBars.buttons.element(boundBy: 0))
        Thread.sleep(forTimeInterval: 0.5)
    }

    @MainActor
    private func button(_ text: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", text)).firstMatch
    }
}
