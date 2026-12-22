import Darwin
import Foundation

// A local outbox, separate from the shared library and from any sync service.
// A saved path identifies a destination but never grants access to it.
struct OKFQueue {
    struct Item: Codable, Identifiable, Sendable {
        let id: UUID
        let folder: String
        let text: String
        let source: String?

        var filename: String { id.uuidString.lowercased() + ".md" }
        var bytes: Data { OKFInbox.note(text, source: source) }
    }

    enum Failure: LocalizedError {
        case empty, wrongFolder, mismatch, unavailable, denied, collision, changed
        var errorDescription: String? {
            switch self {
            case .changed: "The original changed. Check the new version before saving."
            case .collision: "Filename case collision. Check the folder before retrying."
            case .empty: "Enter some text first."
            case .wrongFolder: "Choose the original folder to retry."
            case .mismatch: "The destination differs. No file was replaced."
            case .unavailable: "This folder could not safely create the note. Check that it is online and supports hard links."
            case .denied: "Access denied. Choose the folder again."
            }
        }
    }

    let directory: URL

    static func local() throws -> Self {
        let root = try FileManager.default.url(for: .applicationSupportDirectory,
            in: .userDomainMask, appropriateFor: nil, create: true)
        return Self(directory: root.appendingPathComponent("OKF-Pending", isDirectory: true))
    }

    private func path(_ id: UUID) -> URL {
        directory.appendingPathComponent(id.uuidString + ".pending")
    }

    private func read(_ id: UUID) throws -> Item {
        let item = try JSONDecoder().decode(Item.self, from: Data(contentsOf: path(id)))
        guard item.id == id else { throw Failure.mismatch }
        return item
    }

    func pending() throws -> [Item] {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return try FileManager.default.contentsOfDirectory(at: directory,
            includingPropertiesForKeys: nil, options: .skipsHiddenFiles)
            .filter { $0.pathExtension == "pending" }
            .compactMap { UUID(uuidString: $0.deletingPathExtension().lastPathComponent) }
            .map { try read($0) }
    }

    func enqueue(_ text: String, for folder: URL, source: String? = nil) throws -> Item {
        guard text.contains(where: { !$0.isWhitespace }) else { throw Failure.empty }
        let item = Item(id: UUID(), folder: folder.path, text: text, source: source)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        // macOS runs the standalone handoff tests without iOS Data Protection.
        #if os(macOS)
        let options: Data.WritingOptions = .atomic
        #else
        let options: Data.WritingOptions = [.atomic, .completeFileProtection]
        #endif
        try JSONEncoder().encode(item).write(to: path(item.id), options: options)
        return item
    }

    func retry(_ id: UUID, in folder: URL) throws {
        let item = try read(id)
        guard folder.path.utf8.elementsEqual(item.folder.utf8) else { throw Failure.wrongFolder }
        guard folder.startAccessingSecurityScopedResource() else { throw Failure.denied }
        defer { folder.stopAccessingSecurityScopedResource() }
        var coordinationError: NSError?
        var result: Result<Void, Error> = .failure(Failure.unavailable)
        NSFileCoordinator().coordinate(writingItemAt: folder, options: [],
                                        error: &coordinationError) { destination in
            result = Result { try Self.publish(item, in: destination) }
        }
        if let coordinationError { throw coordinationError }
        try result.get()
        try FileManager.default.removeItem(at: path(id))
    }

    // Use only with a coordinated URL or an isolated local test folder.
    static func publish(_ item: Item, in folder: URL) throws {
        func checkSpelling() throws {
            let names = try FileManager.default.contentsOfDirectory(atPath: folder.path)
            if names.contains(where: { $0 != item.filename && $0.lowercased() == item.filename }) {
                throw Failure.collision
            }
        }
        try checkSpelling()
        let target = folder.appendingPathComponent(item.filename)
        let bytes = item.bytes
        if try matches(target, bytes) { return } // previous publish, lost acknowledgment
        let staging = folder.appendingPathComponent(".\(UUID().uuidString).part")
        try bytes.write(to: staging, options: .withoutOverwriting)
        defer { try? FileManager.default.removeItem(at: staging) }
        guard try matches(staging, bytes) else { throw Failure.unavailable }
        // Never fall back to a direct write or a replacement move.
        if Darwin.link(staging.path, target.path) != 0 && errno != EEXIST {
            throw Failure.unavailable
        }
        try checkSpelling()
        guard try matches(target, bytes) else { throw Failure.unavailable }
    }

    private static func matches(_ url: URL, _ bytes: Data) throws -> Bool {
        let fd = Darwin.open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        if fd < 0 {
            if errno == ENOENT { return false }
            throw Failure.unavailable
        }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? file.close() }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
              info.st_size == bytes.count, try file.readToEnd() == bytes else {
            throw Failure.mismatch
        }
        return true
    }
}
