import Foundation

// Review Later and shortcut handoffs each get their own atomic file.
struct SharedInbox {
    let directory: URL

    static var current: SharedInbox? {
        let group = "group.io.github.phren0logy.Dashtext.phone"
        guard let root = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: group
        ) else { return nil }
        return SharedInbox(directory: root.appendingPathComponent("Shares", isDirectory: true))
    }

    func enqueue(_ text: String) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let filename = "\(Date().timeIntervalSince1970)-\(UUID()).txt"
        // macOS runs the standalone handoff tests without iOS Data Protection.
        #if os(macOS)
        let options: Data.WritingOptions = .atomic
        #else
        let options: Data.WritingOptions = [.atomic, .completeFileProtection]
        #endif
        try Data(text.utf8).write(to: directory.appendingPathComponent(filename),
                                  options: options)
    }

    func pending() throws -> [URL] {
        do {
            return try FileManager.default.contentsOfDirectory(
                at: directory, includingPropertiesForKeys: nil, options: .skipsHiddenFiles
            ).filter { $0.pathExtension == "txt" }
                .sorted { $0.lastPathComponent < $1.lastPathComponent }
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
            return []
        }
    }

    static func appending(_ text: String, to existing: String) -> String {
        existing.isEmpty ? text : existing + (existing.hasSuffix("\n") ? "" : "\n") + text
    }
}

extension SharedInbox {
    static func shortcutQueue() throws -> SharedInbox {
        let root = try FileManager.default.url(for: .applicationSupportDirectory,
            in: .userDomainMask, appropriateFor: nil, create: true)
        return SharedInbox(directory: root.appendingPathComponent("ShortcutReviews", isDirectory: true))
    }
}
