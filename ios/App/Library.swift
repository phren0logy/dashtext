import Foundation

struct Entry: Decodable, Identifiable {
    let id: String
    let title: String
    let preview: String
    let modified: Int64
    let archived: Bool
    let flagged: Bool
    let tags: [String]
}

struct Inbox: Decodable {
    let items: [Entry]
    let pending: String
}

struct Document: Decodable, Identifiable {
    let id: String
    let text: String
    let hash: String

    static func capture(_ text: String) -> Self {
        Self(id: "", text: text, hash: "")
    }
}

struct Acknowledged: Decodable {}

private struct LibraryError: Decodable, LocalizedError {
    let error: String
    var errorDescription: String? { error }
}

enum Library {
    // Enqueue synchronously so a delayed recovery write cannot overtake Save.
    private static let queue = DispatchQueue(label: "Dashtext.library", qos: .userInitiated)

    private static let syncQueue = DispatchQueue(label: "Dashtext.sync", qos: .utility)

    static func request<T: Decodable>(_ fields: [String: String], as: T.Type,
                                      completion: @escaping (Result<T, Error>) -> Void) {
        queue.async {
            // Resolve storage on the library queue before handing the potentially
            // slow network request to its own worker. Never queue typing behind a dial.
            if fields["op"] == "sync" {
                do {
                    let path = try prepareSync()
                    syncQueue.async {
                        let result = Result { try call(path.database, fields.merging(["private": path.folder]) { _, new in new }, as: T.self) }
                        DispatchQueue.main.async { completion(result) }
                    }
                } catch {
                    DispatchQueue.main.async { completion(.failure(error)) }
                }
                return
            }
            let result = Result { try perform(fields, as: T.self) }
            DispatchQueue.main.async {
                completion(result)
                if case .success = result,
                   ["save", "append", "capture", "edit", "organize", "retag"].contains(fields["op"] ?? "")
                   || (fields["op"] == "review" && ["accept", "revise"].contains(fields["choice"] ?? "")) {
                    NotificationCenter.default.post(name: Notification.Name("Dashtext.savedDraft"), object: nil)
                }
            }
        }
    }

    private static func prepareSync() throws -> (database: String, folder: String) {
        let folder = try supportFolder()
        var state = folder.appendingPathComponent("PhoneSync", isDirectory: true)
        try FileManager.default.createDirectory(at: state, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try state.setResourceValues(values)
        let database = try databaseURL(in: folder)
        return (database.path, folder.path)
    }

    private static func supportFolder() throws -> URL {
        try FileManager.default.url(for: .applicationSupportDirectory,
            in: .userDomainMask, appropriateFor: nil, create: true)
    }

    private static func databaseURL(in folder: URL, recovering: Bool = false) throws -> URL {
        let local = folder.appendingPathComponent("library.db")
        #if SHARED_LIBRARY || SHARE_EXTENSION
        guard let root = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: "group.io.github.phren0logy.Dashtext.phone"
        ) else { throw LibraryError(error: "Dashtext’s shared storage is unavailable.") }
        let database = root.appendingPathComponent("library.db")
        #if SHARE_EXTENSION
        guard FileManager.default.fileExists(atPath: database.path) else {
            throw LibraryError(error: "Open Dashtext once to set up sharing, or choose Review later.")
        }
        #else
        // Only the host may initialize the group database. Preserve the original
        // for rollback. Never silently import a stale snapshot over a live library.
        let marker = folder.appendingPathComponent("shared-library-initialized")
        if !recovering && !FileManager.default.fileExists(atPath: database.path) {
            guard !FileManager.default.fileExists(atPath: marker.path) else {
                throw LibraryError(error: "The shared library is missing. Restore it before continuing.")
            }
            if FileManager.default.fileExists(atPath: local.path) {
                _ = try call(database.path, ["op": "migrate", "source": local.path], as: Acknowledged.self)
            }
        }
        #endif
        return database
        #else
        return local
        #endif
    }

    private static func perform<T: Decodable>(_ fields: [String: String], as: T.Type) throws -> T {
        let folder = try supportFolder()
        let database = try databaseURL(in: folder)
        #if SHARE_EXTENSION
        // Do not let a share write land between the safety snapshot and replacement.
        let result = try withRecoveryLock(database, exclusive: false) {
            try call(database.path, fields, as: T.self)
        }
        #else
        let result = try call(database.path, fields, as: T.self)
        #endif
        #if SHARED_LIBRARY
        let marker = folder.appendingPathComponent("shared-library-initialized")
        if !FileManager.default.fileExists(atPath: marker.path) {
            try? Data().write(to: marker, options: .atomic)
        }
        #endif
        return result
    }

    #if os(iOS)
    private static func withRecoveryLock<T>(_ database: URL, exclusive: Bool,
                                            _ body: () throws -> T) throws -> T {
        let path = database.deletingLastPathComponent().appendingPathComponent("restore.lock").path
        let fd = Darwin.open(path, O_CREAT | O_RDWR, 0o600)
        guard fd >= 0 else { throw LibraryError(error: "Cannot lock shared storage.") }
        defer { Darwin.close(fd) }
        guard flock(fd, (exclusive ? LOCK_EX : LOCK_SH) | LOCK_NB) == 0 else {
            throw LibraryError(error: "Shared library is busy. Try again shortly.")
        }
        return try body()
    }
    #endif

    static func recoveryDirectory() throws -> URL {
        try databaseURL(in: supportFolder(), recovering: true).deletingLastPathComponent()
    }

    static func snapshotSource() throws -> URL {
        try queue.sync { try databaseURL(in: supportFolder()) }
    }

    // Only explicit recovery blocks the writer. Wait for outstanding network
    // work without letting a new sync or an editor save overtake the restore.
    static func recover(from source: URL, safety: (URL) throws -> Void) throws {
        try queue.sync {
            try syncQueue.sync {
                let folder = try supportFolder()
                let database = try databaseURL(in: folder, recovering: true)
                func replace() throws {
                    if FileManager.default.fileExists(atPath: database.path) {
                        try safety(database)
                    }
                    _ = try call(database.path, ["op": "restoreBackup", "source": source.path],
                                 as: Acknowledged.self)
                }
                #if os(iOS)
                try withRecoveryLock(database, exclusive: true, replace)
                #else
                try replace()
                #endif
            }
        }
    }

    static func call<T: Decodable>(_ path: String, _ fields: [String: String], as: T.Type) throws -> T {
        if fields["op"] == "backup", let target = fields["target"] {
            return try call(target, ["op": "migrate", "source": path], as: T.self)
        }
        return try bridge(path, fields, as: T.self)
    }

    // These operations return before Rust opens a database. They run on the
    // collection worker, independently of the private draft queue.
    struct Card: Codable, Equatable, Sendable {
        let title: String
        let tags: [String]
        var status: String
        let replacement: String?

        var statusLabel: String? {
            switch status {
            case "": nil
            case "stable": "Stable · Ready"
            case "draft": "Draft · Pending review"
            case "deprecated": "Deprecated · History"
            default: "status: " + String(status.prefix(40))
            }
        }
    }

    static func discover(_ name: String, _ prefix: String) -> Card {
        (try? bridge("", ["op": "discover", "name": name, "prefix": prefix], as: Card.self))
            ?? Card(title: "", tags: [], status: "", replacement: nil)
    }

    struct Filter: Encodable, Equatable, Sendable {
        let op = "filter"
        let query: String
        let cards: [String: Card]

        struct Suggestion: Decodable, Sendable {
            let tag: String
            let count: Int
            let query: String
        }

        struct Results: Decodable, Sendable {
            let names: [String]
            let suggestions: [Suggestion]
        }

        func results() throws -> Results {
            try Library.bridge("", self, as: Results.self)
        }
    }

    private static func bridge<T: Decodable>(_ path: String, _ fields: some Encodable, as: T.Type) throws -> T {
        let input = String(decoding: try JSONEncoder().encode(fields), as: UTF8.self)
        guard let reply = dashtext_request(path, input) else {
            throw LibraryError(error: "Could not read the library response.")
        }
        defer { dashtext_free(reply) }
        let data = Data(bytes: reply, count: strlen(reply))
        let decoder = JSONDecoder()
        if let failure = try? decoder.decode(LibraryError.self, from: data) { throw failure }
        return try decoder.decode(T.self, from: data)
    }
}
