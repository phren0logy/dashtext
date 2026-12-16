import Foundation

typealias ShareTarget = Entry

enum ShareLibrary {
    private static func send<T: Decodable>(_ fields: [String: String], as: T.Type) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            Library.request(fields, as: T.self) { continuation.resume(with: $0) }
        }
    }

    static func search(_ query: String) async throws -> [ShareTarget] {
        try await send(["op": "targets", "query": query], as: [ShareTarget].self)
    }

    static func save(_ text: String, tags: String, flagged: Bool) async throws {
        _ = try await send(["op": "save", "text": text, "tags": tags,
                            "flagged": flagged ? "1" : "0"], as: Entry.self)
    }

    static func append(_ text: String, to id: String) async throws {
        _ = try await send(["op": "append", "id": id, "text": text], as: Entry.self)
    }
}
