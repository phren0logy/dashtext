import Foundation

/// A frozen snapshot, never an export of the library record or its metadata.
struct DraftExport: Identifiable {
    enum Format { case text, markdown, okf }

    let id = UUID()
    let text: String
    let format: Format

    // Isolate simultaneous shares and avoid deriving a filename from private text.
    func writeMarkdown(in root: URL) throws -> URL {
        let directory = root.appendingPathComponent(id.uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        let file = directory.appendingPathComponent("Draft.md")
        // macOS runs the standalone export test without iOS Data Protection.
        #if os(macOS)
        let options: Data.WritingOptions = .atomic
        #else
        let options: Data.WritingOptions = [.atomic, .completeFileProtection]
        #endif
        do {
            try Data(text.utf8).write(to: file, options: options)
            return file
        } catch {
            try? FileManager.default.removeItem(at: directory)
            throw error
        }
    }
}

// A destination can temporarily cover the activity sheet before it reads the file.
// Keep the private copy until the sheet and the activity both release it.
final class MarkdownAttachment: Sendable {
    let url: URL

    init(_ snapshot: DraftExport, in root: URL = FileManager.default.temporaryDirectory) throws {
        url = try snapshot.writeMarkdown(in: root)
    }

    deinit {
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
}
