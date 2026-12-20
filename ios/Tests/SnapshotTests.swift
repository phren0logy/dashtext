import Foundation

@main
struct SnapshotTests {
    static func main() throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: base) }
        let store = SnapshotStore(root: base)
        let source = base.appendingPathComponent("original.db")
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        _ = try Library.call(source.path, ["op":"save", "text":"Example"], as: Entry.self)
        let extras = BackupExtras(shares: ["1.txt": "Incoming"], shortcuts: [:], exports: [],
                                  punctuation: false, labels: [:])
        let bytes = try store.save(source: source) { extras }
        let copy = try store.preview(bytes)
        precondition(copy.description.contains("1 drafts"))
        precondition(copy.description.contains("1 shares"))
        let before = try store.list()
        precondition(before.count == 1)
        _ = try store.save(source: source, safety: true) { extras }
        let after = try store.list()
        precondition(after.count == 2 && after.first?.safety == true)
        let url = base.appendingPathComponent("legacy.db")
        _ = try Library.call(url.path, ["op": "migrate", "source": source.path], as: Acknowledged.self)
        let legacy = try store.preview(Data(contentsOf: url))
        precondition(legacy.description.contains("Library only"))
        var corrupt = bytes
        corrupt[0] ^= 1
        precondition((try? store.preview(corrupt)) == nil)
        let now = Date()
        let history = (0..<45).map { day in
            Snapshot(url: base.appendingPathComponent("\(day).snapshot"),
                     date: Calendar.current.date(byAdding: .day, value: -day, to: now)!)
        }
        let kept = SnapshotStore.retained(history)
        precondition(history.prefix(7).allSatisfy { kept.contains($0.url) })
        precondition(kept.count >= 9 && kept.count <= 10)
        print("Local snapshot, preview, corruption and retention passed")
    }
}
