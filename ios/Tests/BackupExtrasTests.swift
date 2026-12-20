import Foundation

@main
struct BackupExtrasTests {
    static func main() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let suite = UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer {
            try? fm.removeItem(at: root)
            defaults.removePersistentDomain(forName: suite)
        }
        func storage(_ name: String) -> BackupExtras.Storage {
            let base = root.appendingPathComponent(name)
            return .init(shares: SharedInbox(directory: base.appendingPathComponent("Shares")),
                         shortcuts: SharedInbox(directory: base.appendingPathComponent("Shortcuts")),
                         queue: OKFQueue(directory: base.appendingPathComponent("Pending")),
                         defaults: defaults)
        }
        let first = storage("old")
        let second = storage("new")
        let target = root.appendingPathComponent("Offline")
        let body = "β\r\ncafe\u{301}  "
        try first.shares?.enqueue(body)
        try first.shortcuts.enqueue("shortcut")
        let note = try first.queue.enqueue(body, for: target, source: "Source.md")
        defaults.set(false, forKey: "dictationAutomaticPunctuation")
        defaults.set(true, forKey: "automaticDraftSync")
        var folders = OKFFolders(legacy: Data())
        folders.remember(Data("private".utf8), path: target.path)
        folders.label(.shared)
        defaults.set(try JSONEncoder().encode(folders), forKey: "okf.folders.v1")
        let data = try JSONEncoder().encode(BackupExtras.capture(from: first))
        let json = String(decoding: data, as: UTF8.self)
        precondition(!json.contains("automaticDraftSync") && !json.contains("bookmark"))
        let copy = try JSONDecoder().decode(BackupExtras.self, from: data)
        defaults.removePersistentDomain(forName: suite)
        var local = OKFFolders(legacy: Data())
        local.remember(Data([2]), path: target.path)
        defaults.set(try JSONEncoder().encode(local), forKey: "okf.folders.v1")
        try second.shortcuts.enqueue("newer")
        try copy.restore(into: second, preflight: true)
        let untouched = try BackupExtras.capture(from: second)
        precondition(untouched.exports.isEmpty && untouched.shares.isEmpty && untouched.shortcuts.count == 1)
        try copy.restore(into: second)
        let restored = try BackupExtras.capture(from: second)
        precondition(restored.punctuation == false && restored.labels == copy.labels)
        defaults.set(true, forKey: "dictationAutomaticPunctuation")
        try copy.restore(into: second)
        let again = try BackupExtras.capture(from: second)
        let selected = try second.folders?.current
        precondition(selected == Data([2]) && again.punctuation == true)
        precondition(again.shares == copy.shares && again.shortcuts.count == 2)
        precondition(again.exports.count == 1 && again.exports.first?.id == note.id)
        precondition(again.exports.first?.source == note.source && !fm.fileExists(atPath: target.path))
        let invalid = BackupExtras(shares: ["../escape.txt": "bad"], shortcuts: [:], exports: [],
                                   punctuation: nil, labels: [:])
        do {
            try invalid.restore(into: second)
            fatalError("accepted a relative path")
        } catch let error as CocoaError where error.code == .fileReadCorruptFile {}
        let conflict = BackupExtras(shares: [copy.shares.keys.first!: "changed"], shortcuts: [:],
                                    exports: [], punctuation: nil, labels: [:])
        do {
            try conflict.restore(into: second)
            fatalError("replaced a different share")
        } catch let error as CocoaError where error.code == .fileWriteFileExists {}
        let final = try BackupExtras.capture(from: second)
        precondition(final.shares == copy.shares)
        print("Share, shortcut, pending export, labels, preference and safe merge checks passed")
    }
}
