import XCTest

final class CaptureTests: XCTestCase {
    @MainActor
    func testResumeSaveEditAndRelaunch() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        let title = "Note " + String(UUID().uuidString.prefix(8))
        let body = "# " + title + "\n\n- Milk"
        let editor = app.textViews.firstMatch
        func tap(_ element: XCUIElement) {
            XCTAssertTrue(element.waitForExistence(timeout: 8))
            element.tap()
        }
        // Use a fresh disposable simulator. Never replace a pending capture.
        tap(app.buttons["Quick Capture"])
        tap(editor)
        editor.typeText(body)
        tap(app.buttons["Close"])
        XCTAssertTrue(app.buttons["Resume capture"].waitForExistence(timeout: 8))
        app.terminate()
        app.launch()
        tap(app.buttons["Resume capture"])
        XCTAssertTrue(editor.waitForExistence(timeout: 8))
        XCTAssertEqual(editor.value as? String, body)
        tap(app.buttons["Save"])
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", title)).firstMatch
        tap(row)
        tap(editor)
        editor.typeKey("a", modifierFlags: .command)
        editor.typeText(body + "\n- Bread")
        tap(app.buttons["Save"])
        XCTAssertTrue(row.waitForExistence(timeout: 8))
        app.terminate()
        app.launch()
        tap(row)
        XCTAssertTrue(editor.waitForExistence(timeout: 8))
        XCTAssertEqual(editor.value as? String, body + "\n- Bread")
    }
}
