import XCTest

final class WritingTests: XCTestCase {
    @MainActor
    func testFormatSelectionAndContinueAtCaret() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        let editor = app.textViews.firstMatch
        func tap(_ label: String) {
            let button = app.buttons[label]
            XCTAssertTrue(button.waitForExistence(timeout: 8))
            button.tap()
        }
        // Use only in a disposable simulator with no pending capture.
        tap("Quick Capture")
        XCTAssertTrue(editor.waitForExistence(timeout: 8))
        editor.tap()
        tap("Bold")
        editor.typeText("Milk")
        XCTAssertEqual(editor.value as? String, "**Milk**")
        // Select the word between the Markdown markers using a native double tap.
        editor.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 35, dy: 18)).doubleTap()
        tap("Bold")
        XCTAssertEqual(editor.value as? String, "Milk")
        tap("Italic")
        XCTAssertEqual(editor.value as? String, "_Milk_")
        tap("Toggle Task")
        XCTAssertEqual(editor.value as? String, "- [ ] _Milk_")
        tap("Toggle Task")
        XCTAssertEqual(editor.value as? String, "- [x] _Milk_")
        tap("Heading")
        XCTAssertEqual(editor.value as? String, "# - [x] _Milk_")
        tap("Dismiss Keyboard")
        tap("Save")
        XCTAssertTrue(app.buttons["Quick Capture"].waitForExistence(timeout: 8))
    }
}
