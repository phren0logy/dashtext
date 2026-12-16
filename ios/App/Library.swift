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

    static func request<T: Decodable>(_ fields: [String: String], as: T.Type,
                                      completion: @escaping (Result<T, Error>) -> Void) {
        queue.async {
            let result = Result { try perform(fields, as: T.self) }
            DispatchQueue.main.async { completion(result) }
        }
    }

    private static func perform<T: Decodable>(_ fields: [String: String], as: T.Type) throws -> T {
        let folder = try FileManager.default.url(for: .applicationSupportDirectory,
            in: .userDomainMask, appropriateFor: nil, create: true)
        if fields["op"] == "sync" {
            var state = folder.appendingPathComponent("PhoneSync", isDirectory: true)
            try FileManager.default.createDirectory(at: state, withIntermediateDirectories: true)
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try state.setResourceValues(values)
        }
        var input = fields
        if fields["op"] == "sync" { input["private"] = folder.path }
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
        if !FileManager.default.fileExists(atPath: database.path) {
            guard !FileManager.default.fileExists(atPath: marker.path) else {
                throw LibraryError(error: "The shared library is missing. Restore it before continuing.")
            }
            if FileManager.default.fileExists(atPath: local.path) {
                _ = try call(database.path, ["op": "migrate", "source": local.path], as: Acknowledged.self)
            }
        }
        #endif
        let result = try call(database.path, input, as: T.self)
        #if SHARED_LIBRARY
        if !FileManager.default.fileExists(atPath: marker.path) {
            try? Data().write(to: marker, options: .atomic)
        }
        #endif
        return result
        #else
        return try call(local.path, input, as: T.self)
        #endif
    }

    private static func call<T: Decodable>(_ path: String, _ fields: [String: String], as: T.Type) throws -> T {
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
