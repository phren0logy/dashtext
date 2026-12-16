import XCTest

final class SharingTests: XCTestCase {
    func testQueuedSharesStayIndependentAndPreserveText() throws {
        let files = FileManager.default
        let directory = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? files.removeItem(at: directory) }
        let inbox = SharedInbox(directory: directory)
        XCTAssertTrue(try inbox.pending().isEmpty)
        let content = " # Shared 🧑🏽‍💻  \n\n> quotation\n"
        try inbox.enqueue(content)
        let first = try XCTUnwrap(inbox.pending().first)
        try inbox.enqueue(content)
        try inbox.enqueue("https://example.org/path?q=1#section")
        let queued = try inbox.pending()
        XCTAssertEqual(queued.count, 3)
        XCTAssertEqual(first, queued.first)
        XCTAssertEqual(try String(contentsOf: first, encoding: .utf8), content)
        try files.removeItem(at: first)
        XCTAssertEqual(try inbox.pending(), Array(queued.dropFirst()))
    }

    func testAppendKeepsUnfinishedMarkdownIntact() {
        let text = "  1. Item  \n"
        XCTAssertEqual(SharedInbox.appending(text, to: ""), text)
        XCTAssertEqual(SharedInbox.appending(text, to: "# Title "), "# Title \n" + text)
        XCTAssertEqual(SharedInbox.appending(text, to: "Draft\n\n"), "Draft\n\n" + text)
    }
}
