// swiftc ios/Share/ShareImport.swift ios/Tests/ShareImportTests.swift -o <temporary path>
import CoreGraphics
import CoreText
import ImageIO
import Foundation
import UniformTypeIdentifiers

@main
struct ShareImportTests {
    static func main() async throws {
        let page = URL(string: "https://example.org/a(b)?c=d#anchor")!
        let title = "A [sample]\npage"
        let passage = "Hello 🧑🏽‍💻  \r\n\nשלום"
        let expectedLink = "[A \\[sample\\] page](https://example.org/a%28b%29?c=d#anchor)"
        let quote = "> Hello 🧑🏽‍💻  \n> \n> שלום\n\n" + expectedLink
        let formatted = try ShareImport.markdown(text: passage, title: title, source: page)
        precondition(formatted == quote)
        let link = try ShareImport.markdown(text: page.absoluteString, title: title, source: page)
        precondition(link == expectedLink)
        let raw = try ShareImport.markdown(text: passage, title: title, source: nil)
        precondition(raw.utf8.elementsEqual(passage.utf8))
        for bad in ["file:///private/note", "https://user:secret@example.org/", "javascript:alert(1)"] {
            do {
                _ = try ShareImport.markdown(text: nil, title: nil, source: URL(string: bad)!)
                preconditionFailure("Accepted unsafe link")
            } catch ShareImport.Failure.unsafeLink {}
        }

        let item = NSExtensionItem()
        item.attributedTitle = NSAttributedString(string: title)
        let url = NSItemProvider(item: page as NSURL, typeIdentifier: UTType.url.identifier)
        let text = NSItemProvider(item: passage as NSString, typeIdentifier: UTType.plainText.identifier)
        for attachments in [[text, url], [url, text]] {
            item.attachments = attachments
            let result = try await ShareImport.load([item])
            precondition(result == quote)
        }
        item.attachments = [text]
        let selection = try await ShareImport.load([item])
        precondition(selection.utf8.elementsEqual(passage.utf8))
        item.attachments = [url, NSItemProvider(item: NSURL(string: "https://example.org/other")!,
                                               typeIdentifier: UTType.url.identifier)]
        do {
            _ = try await ShareImport.load([item])
            preconditionFailure("Dropped a second source")
        } catch ShareImport.Failure.multiple {}
        checkMarkdownLayout()
        try await recognizeSample()
    }

    private static func checkMarkdownLayout() {
        func line(_ text: String, _ y: CGFloat, x: CGFloat = 0.1) -> ShareImport.Line {
            .init(text: text, box: CGRect(x: x, y: y, width: 0.76, height: 0.04))
        }
        let note = ShareImport.screenshotMarkdown([
            line("This sentence wraps neatly onto", 0.94),
            line("another line.", 0.89),
            line("Another paragraph.", 0.79),
            line("• Bread", 0.74),
            line("☐ Milk", 0.69),
            line("☑ Tea", 0.64),
            line("1. Call the bakery", 0.59),
            line("before noon", 0.54, x: 0.16),
            line("2. Check https://example.com today.", 0.49)
        ])
        precondition(note == """
        This sentence wraps neatly onto another line.

        Another paragraph.

        - Bread
        - [ ] Milk
        - [x] Tea
        1. Call the bakery before noon
        2. Check <https://example.com> today.
        """, note)
        for raw in ["<https://example.com>", "[Link](https://example.com)", "`https://example.com`",
                    "https://user:password@example.com", "test@example.com", "1.25 kg", "# Heading"] {
            precondition(ShareImport.screenshotMarkdown([line(raw, 0.9)]) == raw)
        }
        let links = ShareImport.screenshotMarkdown([line("🌎 https://example.com and www.example.com.", 0.8)])
        precondition(links == "🌎 <https://example.com> and [www.example.com](<https://www.example.com>).", links)
        let code = ["```", "• example", "https://example.com", "```"]
        let lines = code.enumerated().map { line($0.element, 0.9 - CGFloat($0.offset) * 0.05) }
        precondition(ShareImport.screenshotMarkdown(lines) == code.joined(separator: "\n"))
    }

    private static func recognizeSample() async throws {
        let context = CGContext(data: nil, width: 1800, height: 900, bitsPerComponent: 8,
                                bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: 1800, height: 900))
        let font = CTFontCreateWithName("Helvetica" as CFString, 54, nil)
        let rows: [(CGFloat, String)] = [
            (800, "This sentence wraps neatly onto"), (730, "another line."),
            (560, "Shopping list"), (490, "• Bread"), (420, "• Milk"),
            (250, "1. Visit https://example.com"), (180, "2. Read the guide")
        ]
        for (y, string) in rows {
            context.textPosition = CGPoint(x: 90, y: y)
            let sample = NSAttributedString(string: string, attributes: [
                NSAttributedString.Key(kCTFontAttributeName as String): font
            ])
            CTLineDraw(CTLineCreateWithAttributedString(sample), context)
        }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        defer { try? FileManager.default.removeItem(at: file) }
        let destination = CGImageDestinationCreateWithURL(file as CFURL, UTType.png.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(destination, context.makeImage()!, nil)
        precondition(CGImageDestinationFinalize(destination))
        let provider = NSItemProvider()
        provider.registerFileRepresentation(forTypeIdentifier: UTType.png.identifier, fileOptions: [],
                                            visibility: .all) { completion in
            completion(file, false, nil)
            return nil
        }
        let item = NSExtensionItem()
        item.attachments = [provider]
        let recognized = try await ShareImport.load([item])
        precondition(recognized.contains("onto another line."), recognized)
        precondition(recognized.lowercased().contains("shopping list"), recognized)
        precondition(recognized.contains("\n\n- Bread\n- Milk"), recognized)
        precondition(recognized.contains("\n\n1. Visit <https://example.com>\n2. Read the guide"), recognized)
    }
}
