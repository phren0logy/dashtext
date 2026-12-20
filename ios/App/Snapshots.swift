import Foundation
import CryptoKit

struct Snapshot: Identifiable {
    let url: URL
    let date: Date
    var id: URL { url }
    var safety: Bool { url.pathExtension == "safety" }
}

struct BackupPreview: Identifiable {
    let id = UUID()
    let data: Data
    let description: String
}

struct SnapshotStore {
    private struct Package: Codable {
        let version: Int
        let created: Date
        let database: Data
        let extras: BackupExtras
    }
    private struct Report: Decodable { let report: String }
    private let fm = FileManager.default
    let root: URL

    static func local() throws -> Self {
        let support = try FileManager.default.url(for: .applicationSupportDirectory,
            in: .userDomainMask, appropriateFor: nil, create: true)
        return Self(root: support.appendingPathComponent("Recovery", isDirectory: true))
    }

    private func prepare() throws {
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        #if os(iOS)
        try fm.setAttributes([.protectionKey: FileProtectionType.complete], ofItemAtPath: root.path)
        var location = root
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try location.setResourceValues(values)
        #endif
    }

    func list() throws -> [Snapshot] {
        try prepare()
        return try fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil).compactMap { url in
            guard ["snapshot", "safety"].contains(url.pathExtension),
                  let stamp = Double(url.deletingPathExtension().lastPathComponent), stamp.isFinite
            else { return nil }
            return Snapshot(url: url, date: Date(timeIntervalSince1970: stamp))
        }.sorted { $0.date > $1.date }
    }

    // The newest copy represents each day/week. Safety copies have a separate
    // budget so a series of restores cannot evict the daily recovery points.
    static func retained(_ newestFirst: [Snapshot], calendar: Calendar = .current) -> Set<URL> {
        var days = Set<Date>(), weeks = Set<Date>()
        var keep = Set(newestFirst.filter(\.safety).prefix(3).map(\.url))
        for item in newestFirst where !item.safety {
            let day = calendar.startOfDay(for: item.date)
            if days.count < 7 && days.insert(day).inserted { keep.insert(item.url) }
            if weeks.count < 4, let week = calendar.dateInterval(of: .weekOfYear, for: day)?.start,
               weeks.insert(week).inserted { keep.insert(item.url) }
        }
        return keep
    }

    private func temporary<T>(_ body: (URL) throws -> T) throws -> T {
        try prepare()
        let directory = root.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? fm.removeItem(at: directory) }
        return try body(directory.appendingPathComponent("library.db"))
    }

    func save(source: URL, safety: Bool = false, capture: () throws -> BackupExtras = BackupExtras.capture) throws -> Data {
        let database = try temporary { url in
            _ = try Library.call(url.path, ["op": "migrate", "source": source.path], as: Acknowledged.self)
            return try Data(contentsOf: url)
        }
        let package = Package(version: 1, created: Date(), database: database, extras: try capture())
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let payload = try encoder.encode(package)
        let data = Data(SHA256.hash(data: payload)) + payload
        let url = root.appendingPathComponent(String(package.created.timeIntervalSince1970))
            .appendingPathExtension(safety ? "safety" : "snapshot")
        // Interrupted writes must never appear in the list of verified copies.
        try temporary { staged in
            try data.write(to: staged, options: .withoutOverwriting)
            let readback = try Data(contentsOf: staged)
            guard readback == data else { throw CocoaError(.fileReadCorruptFile) }
            _ = try preview(readback)
            try fm.moveItem(at: staged, to: url)
        }
        let items = try list()
        let keep = Self.retained(items)
        for item in items where !keep.contains(item.url) && item.url != url {
            try fm.removeItem(at: item.url)
        }
        return data
    }

    private func checked<T>(_ data: Data, body: (URL, BackupExtras?, String) throws -> T) throws -> T {
        let db: Data
        var extras: BackupExtras?
        var label = "Library only"
        if data.starts(with: Data("SQLite format 3\0".utf8)) {
            db = data
        } else {
            let payload = data.dropFirst(32)
            guard data.prefix(32).elementsEqual(SHA256.hash(data: payload)) else {
                throw CocoaError(.fileReadCorruptFile)
            }
            let package = try PropertyListDecoder().decode(Package.self, from: Data(payload))
            guard package.version == 1 else { throw CocoaError(.fileReadCorruptFile) }
            try package.extras.validate()
            db = package.database
            extras = package.extras
            label = package.created.formatted() + "\n" + package.extras.summary
        }
        return try temporary { url in
            try db.write(to: url)
            let result = try Library.call("", ["op": "verifyBackup", "source": url.path], as: Report.self)
            return try body(url, extras, label + "\n" + result.report)
        }
    }

    func preview(_ data: Data) throws -> BackupPreview {
        try checked(data) { _, _, description in BackupPreview(data: data, description: description) }
    }

    func restore(_ preview: BackupPreview) throws {
        try checked(preview.data) { url, extras, _ in
            try extras?.restore(into: .current(), preflight: true)
            try Library.recover(from: url) { source in _ = try save(source: source, safety: true) }
            do { try extras?.restore() } catch {
                throw NSError(domain: "Dashtext", code: 1, userInfo: [NSLocalizedDescriptionKey:
                    "Library restored. Some pending items or preferences could not be restored. Keep the backup and retry."])
            }
        }
    }
}
