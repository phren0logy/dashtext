import Foundation
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

// Only inspect direct children of the chosen folder. No imports or outgoing
// writes on refresh, including when Syncthing creates a conflict copy.
struct OKFInbox: Equatable, Sendable {
    let names: [String]
    let preview: String?

    // The sheet cancels this task on backgrounding, folder changes and
    // dismissal. Ignore a slow provider that returns after cancellation.
    @MainActor
    static func observe(interval: Duration = .seconds(3),
                        load: @escaping @Sendable () throws -> (URL, Self),
                        update: (Result<(URL, Self), Error>) -> Void) async {
        while !Task.isCancelled {
            let result = await Task.detached(priority: .utility) { Result { try load() } }.value
            guard !Task.isCancelled else { return }
            update(result)
            do { try await Task.sleep(for: interval) } catch { return }
        }
    }

    static func read(_ folder: URL, selected: String?) throws -> Self {
        let keys: Set<URLResourceKey> = [.isRegularFileKey, .isSymbolicLinkKey]
        let urls = try FileManager.default.contentsOfDirectory(at: folder,
            includingPropertiesForKeys: Array(keys), options: .skipsHiddenFiles)
        var names: [String] = []
        var preview: String?
        for url in urls where url.pathExtension.lowercased() == "md" {
            let name = url.lastPathComponent
            guard !["index.md", "log.md"].contains(name.lowercased()), !name.hasPrefix("."), name.rangeOfCharacter(from: .controlCharacters.union(.newlines)) == nil,
                  let values = try? url.resourceValues(forKeys: keys),
                  values.isRegularFile == true, values.isSymbolicLink != true else { continue }
            names.append(name)
            if selected == name { preview = try? readText(url) }
        }
        return Self(names: names.sorted(), preview: preview)
    }

    private static func readText(_ url: URL) throws -> String? {
        let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        guard fd >= 0 else { return nil }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? file.close() }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
              info.st_size <= 65536, let data = try file.read(upToCount: 65537),
              data.count == info.st_size else { return nil }
        return String(data: data, encoding: .utf8)
    }

    // Display only. Unknown fields and sections stay in the raw preview.
    static func hints(_ text: String, now: Date = Date()) -> String {
        let lines = text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        guard lines.first == "---" else { return "" }
        var status = "stable"
        var review = false
        for line in lines.dropFirst() {
            if line == "---" { return "status: " + status + (review ? " · ⚠ stale_after" : "") }
            guard let colon = line.firstIndex(of: ":") else { continue }
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                .trimmingCharacters(in: CharacterSet(charactersIn: "'\""))
            switch line[..<colon] {
            case "status":
                status = ["stable", "draft", "deprecated"].contains(value) ? value : "?"
            case "stale_after":
                let iso = ISO8601DateFormatter()
                let day = value.count == 10
                if day { iso.formatOptions = [.withFullDate] }
                var deadline = iso.date(from: value)
                if deadline == nil && !day {
                    iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
                    deadline = iso.date(from: value)
                }
                review = deadline.map { $0.addingTimeInterval(day ? 86400 : 0) < now } ?? true
            default: break
            }
        }
        return ""
    }

    static func note(_ text: String, source: String?) -> Data {
        var header = "---\ntype: Note\n"
        if let source {
            // A single-quoted YAML scalar escapes apostrophes by doubling them.
            let escaped = source.replacingOccurrences(of: "'", with: "''")
            header += "status: draft\nsources:\n  - resource: './\(escaped)'\n"
        }
        return Data((header + "---\n" + text).utf8)
    }
}
