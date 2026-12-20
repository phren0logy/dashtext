import Foundation

// Only allowlisted values cross devices. Folder paths identify pending items
// and labels, never confer access. Neither bookmarks nor sync state travel.
struct BackupExtras: Codable {
    let shares: [String: String]
    let shortcuts: [String: String]
    let exports: [OKFQueue.Item]
    let punctuation: Bool?
    let labels: [String: OKFFolders.Label]

    var summary: String {
        "\(shares.count) shares, \(shortcuts.count) shortcuts, \(exports.count) pending exports, \(labels.count) folder labels"
    }

    struct Storage {
        let shares: SharedInbox?
        let shortcuts: SharedInbox
        let queue: OKFQueue
        let defaults: UserDefaults

        static func current() throws -> Self {
            #if SHARED_LIBRARY
            guard let inbox = SharedInbox.current else { throw CocoaError(.fileReadNoPermission) }
            #else
            let inbox: SharedInbox? = nil
            #endif
            return try Self(shares: inbox, shortcuts: .shortcutQueue(), queue: .local(), defaults: .standard)
        }

        var folders: OKFFolders? {
            get throws {
                guard let data = defaults.data(forKey: "okf.folders.v1"), !data.isEmpty else { return nil }
                return try JSONDecoder().decode(OKFFolders.self, from: data)
            }
        }
    }

    static func capture() throws -> Self { try capture(from: .current()) }

    static func capture(from storage: Storage) throws -> Self {
        func contents(_ inbox: SharedInbox?) throws -> [String: String] {
            var records = [String: String]()
            for file in try inbox?.pending() ?? [] {
                records[file.lastPathComponent] = try String(contentsOf: file, encoding: .utf8)
            }
            return records
        }
        var labels = [String: OKFFolders.Label]()
        for entry in try storage.folders?.entries ?? [] where entry.label != .none {
            labels[entry.path] = entry.label
        }
        let result = try Self(shares: contents(storage.shares), shortcuts: contents(storage.shortcuts),
                              exports: storage.queue.pending(),
                              punctuation: storage.defaults.object(forKey: "dictationAutomaticPunctuation") as? Bool,
                              labels: labels)
        try result.validate()
        return result
    }

    func validate() throws {
        for names in [shares.keys, shortcuts.keys] {
            for name in names {
                guard name.utf8.count <= 255, name.first != ".", name.hasSuffix(".txt"),
                      name.utf8.allSatisfy({ byte in
                          (48...57).contains(byte) || (65...90).contains(byte) ||
                          (97...122).contains(byte) || byte == 45 || byte == 46
                      }) else { throw CocoaError(.fileReadCorruptFile) }
            }
        }
        guard Set(exports.map(\.id)).count == exports.count else { throw CocoaError(.fileReadCorruptFile) }
        for item in exports {
            guard item.folder.hasPrefix("/"), item.text.contains(where: { !$0.isWhitespace }) else {
                throw CocoaError(.fileReadCorruptFile)
            }
            if let source = item.source {
                guard source.lowercased().hasSuffix(".md"), !source.contains("/"),
                      source.rangeOfCharacter(from: .controlCharacters.union(.newlines)) == nil else {
                    throw CocoaError(.fileReadCorruptFile)
                }
            }
        }
    }

    func restore() throws { try restore(into: .current()) }

    func restore(into storage: Storage, preflight: Bool = false) throws {
        try validate()
        guard shares.isEmpty || storage.shares != nil else { throw CocoaError(.fileWriteNoPermission) }
        let folders = try storage.folders
        var writes = [(URL, Data)]()
        for (inbox, texts) in [(storage.shares, shares), (storage.shortcuts, shortcuts)] {
            guard let inbox else { continue }
            for (name, text) in texts {
                writes.append((inbox.directory.appendingPathComponent(name), Data(text.utf8)))
            }
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        for item in exports {
            let url = storage.queue.directory.appendingPathComponent(item.id.uuidString + ".pending")
            writes.append((url, try encoder.encode(item)))
        }

        // Preflight collisions before writing. Replaying a partial restore is
        // safe. Existing IDs must match byte-for-byte after JSON normalization.
        var missing = [(URL, Data)]()
        for (url, data) in writes {
            if FileManager.default.fileExists(atPath: url.path) {
                var existing = try Data(contentsOf: url)
                if url.pathExtension == "pending" {
                    existing = try encoder.encode(JSONDecoder().decode(OKFQueue.Item.self, from: existing))
                }
                guard existing == data else { throw CocoaError(.fileWriteFileExists) }
            } else {
                missing.append((url, data))
            }
        }
        if preflight { return }
        for (url, data) in missing {
            let folder = url.deletingLastPathComponent()
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let staging = folder.appendingPathComponent(".\(UUID()).part")
            defer { try? FileManager.default.removeItem(at: staging) }
            #if os(iOS)
            try data.write(to: staging, options: [.completeFileProtection, .withoutOverwriting])
            #else
            try data.write(to: staging, options: .withoutOverwriting)
            #endif
            try FileManager.default.moveItem(at: staging, to: url)
        }
        if let punctuation, storage.defaults.object(forKey: "dictationAutomaticPunctuation") == nil {
            storage.defaults.set(punctuation, forKey: "dictationAutomaticPunctuation")
        }
        if var updated = folders {
            updated.fillLabels(labels)
            if updated != folders {
                storage.defaults.set(try encoder.encode(updated), forKey: "okf.folders.v1")
            }
        }
    }
}
