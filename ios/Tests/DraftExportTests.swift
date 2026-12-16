import Foundation

@main
struct DraftExportTests {
    static func main() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        let text = "# ../🧑🏽‍💻  \r\n\r\n\t- cafe\u{301}  \n"
        let one = DraftExport(text: text, format: .markdown)
        let two = DraftExport(text: "other", format: .markdown)
        var attachment: MarkdownAttachment? = try MarkdownAttachment(one, in: root)
        let first = attachment!.url
        let second = try two.writeMarkdown(in: root)
        precondition(first != second && first.lastPathComponent == "Draft.md")
        let bytes = try Data(contentsOf: first)
        precondition(bytes == Data(text.utf8))
        attachment = nil
        precondition(!FileManager.default.fileExists(atPath: first.path))
        let other = try Data(contentsOf: second)
        precondition(other == Data("other".utf8))
    }
}
