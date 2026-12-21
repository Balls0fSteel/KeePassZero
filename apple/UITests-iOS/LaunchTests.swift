import XCTest

final class LaunchTests: XCTestCase {
    @MainActor
    func testFilesAndSettings() throws {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.buttons["Settings"].waitForExistence(timeout: 10))
        app.buttons["Settings"].tap()
        XCTAssertTrue(app.switches["Remember databases"].waitForExistence(timeout: 4))
        app.buttons["Done"].tap()
        let open = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Open Database'")).firstMatch
        XCTAssertTrue(open.waitForExistence(timeout: 4))
        open.tap()
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 8))
        cancel.tap()
        XCTAssertTrue(open.waitForExistence(timeout: 5))
    }

    #if targetEnvironment(simulator) && KPZ_TEST_FILES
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
