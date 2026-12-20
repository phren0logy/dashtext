import XCTest

#if targetEnvironment(simulator)
// Replaces a library. Only run on an empty disposable DashPhase-* simulator.
final class RecoveryTests: XCTestCase {
    @MainActor
    func testRecovery() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["SIMULATOR_DEVICE_NAME"]?.hasPrefix("DashPhase-") == true)
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchEnvironment["DASHTEXT_SYNC_OFF"] = "1"
        app.launch()
        func match(_ query: XCUIElementQuery, _ text: String) -> XCUIElement {
            query.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
        }
        func see(_ element: XCUIElement) {
            XCTAssertTrue(element.waitForExistence(timeout: 8))
        }
        func tap(_ element: XCUIElement) {
            see(element)
            if !element.isHittable { app.swipeUp() }
            element.tap()
        }
        func open() {
            tap(app.buttons["Settings"])
            tap(app.buttons["Backups & Recovery"])
        }
        func close() {
            tap(app.navigationBars.buttons.firstMatch)
            tap(app.buttons["Done"])
        }
        let saved = match(app.buttons, "Verified when saved")
        let safety = match(app.buttons, "Before restore")
        let row = match(app.buttons, "SyntheticPhase")
        see(app.staticTexts["Your Inbox is empty"])
        open()
        see(saved)
        tap(app.buttons["Back Up Now"])
        see(app.staticTexts["Local backup verified."])
        close()
        tap(app.buttons["Quick Capture"])
        tap(app.textViews.firstMatch)
        app.textViews.firstMatch.typeText("SyntheticPhase")
        tap(app.buttons["Save"])
        see(row)
        open()
        tap(saved)
        see(match(app.staticTexts, "0 drafts"))
        tap(app.buttons["Restore…"])
        tap(app.buttons["Replace Library"])
        see(app.staticTexts["Library restored. Automatic sync is off."])
        tap(safety)
        see(match(app.staticTexts, "1 drafts"))
        tap(app.buttons["Cancel"])
        close()
        see(app.staticTexts["Your Inbox is empty"])
        XCTAssertFalse(row.exists)
        app.terminate()
        app.launch()
        see(app.buttons["Settings"])
        see(app.staticTexts["Your Inbox is empty"])
        XCTAssertFalse(row.exists)
        open()
        see(safety)
    }
}
#endif
