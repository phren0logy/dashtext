import Foundation

struct Entry: Decodable, Identifiable {
    let id: String
    let title: String
    let preview: String
    let modified: Int64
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
        let path = folder.appendingPathComponent("library.db").path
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
