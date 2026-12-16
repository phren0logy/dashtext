import XCTest

final class OrganizeTests: XCTestCase {
    @MainActor
    func testFlagTagSearchArchiveAndReturn() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        let title = "Memo " + String(UUID().uuidString.prefix(8))
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", title)).firstMatch
        func tap(_ element: XCUIElement) {
            XCTAssertTrue(element.waitForExistence(timeout: 8))
            element.tap()
        }
        func command(_ title: String) {
            XCTAssertTrue(row.waitForExistence(timeout: 8))
            row.press(forDuration: 1)
            tap(app.buttons[title])
        }
        func folder(_ name: String) {
            tap(app.buttons["Show drafts"])
            tap(app.buttons[name])
        }
        tap(app.buttons["Quick Capture"])
        let editor = app.textViews.firstMatch
        tap(editor)
        editor.typeText(title + "\nDiscuss travel")
        tap(app.buttons["Save"])
        command("Flag")
        folder("Flagged")
        command("Tags…")
        let tags = app.descendants(matching: .any)["draft-tags"]
        tap(tags)
        tags.typeText("work, trip")
        tap(app.buttons["Save"])
        command("Archive")
        folder("Archive")
        let search = app.searchFields.firstMatch
        tap(search)
        search.typeText("tag:trip travel\n")
        command("Move to Inbox")
        XCTAssertTrue(row.waitForNonExistence(timeout: 8))
        tap(app.buttons["close"])
        folder("Inbox")
        command("Unflag")
        tap(row)
        XCTAssertTrue(editor.waitForExistence(timeout: 8))
        XCTAssertEqual(editor.value as? String, title + "\nDiscuss travel")
    }
}
