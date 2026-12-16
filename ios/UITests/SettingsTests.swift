import XCTest

final class SettingsTests: XCTestCase {
    @MainActor
    func testSettingsPersistWithoutRequestingPermissions() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        func tap(_ element: XCUIElement) {
            XCTAssertTrue(element.waitForExistence(timeout: 8))
            element.tap()
        }
        tap(app.buttons["Settings"])
        let punctuation = app.switches["Automatic Punctuation"].firstMatch
        XCTAssertTrue(punctuation.waitForExistence(timeout: 8))
        let initial = punctuation.value as? String
        XCTAssertNotNil(initial)
        // Tap the trailing switch rather than the center of its label.
        func toggle() {
            punctuation.coordinate(withNormalizedOffset: CGVector(dx: 0.92, dy: 0.5)).tap()
        }
        toggle()
        let changed = punctuation.value as? String
        XCTAssertNotEqual(initial, changed)
        XCTAssertTrue(app.buttons["Save Backup to Files…"].exists)
        tap(app.buttons["Done"])
        app.terminate()
        app.launch()
        tap(app.buttons["Settings"])
        XCTAssertTrue(punctuation.waitForExistence(timeout: 8))
        XCTAssertEqual(punctuation.value as? String, changed)
        toggle()
        XCTAssertEqual(punctuation.value as? String, initial)
        tap(app.buttons["Set Up Wispr Flow"])
        XCTAssertTrue(app.navigationBars["Wispr Flow"].waitForExistence(timeout: 8))
    }
}
