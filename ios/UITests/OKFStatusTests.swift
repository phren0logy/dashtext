import XCTest

final class OKFStatusTests: XCTestCase {
    // Use a disposable simulator with an empty outbox.
    @MainActor
    func testLocalQueueStatusBeforeSaving() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        func tap(_ label: String) {
            let button = app.buttons[label].firstMatch
            XCTAssertTrue(button.waitForExistence(timeout: 8))
            button.tap()
        }
        tap("Quick Capture")
        let editor = app.textViews.firstMatch
        XCTAssertTrue(editor.waitForExistence(timeout: 8))
        editor.tap()
        editor.typeText("Synthetic OKF note")
        tap("Share")
        tap("Save OKF Note…")
        let count = app.staticTexts["okf-pending-count"]
        XCTAssertTrue(count.waitForExistence(timeout: 8))
        XCTAssertEqual(count.label, "Pending on this iPhone · 0")
        XCTAssertTrue(app.staticTexts.matching(
            NSPredicate(format: "label CONTAINS %@", "Delivery to other devices is unconfirmed")
        ).firstMatch.exists)
        XCTAssertFalse(app.buttons["Retry Pending Notes"].exists)
        tap("Done")
        XCTAssertEqual(editor.value as? String, "Synthetic OKF note")
    }
}
