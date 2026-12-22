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
    var preview: String?
    struct Original: Equatable, Sendable {
        let name: String
        let text: String
    }
    var collisions: Set<String> = []
    var sourceUnavailable = false
    func ambiguous(_ name: String) -> Bool {
        collisions.contains(name.lowercased()) || name.contains(".sync-conflict-")
    }
    var original: Original?
    struct Replacement: Equatable, Sendable {
        let name: String
        let statusLabel: String?
        let text: String?
    }
    var replacement: Replacement?
    var cards: [String: Library.Card] = [:]

    // Only match references against enumerated files. Never open a path
    // constructed from note content or follow an external link.
    private static func sibling(_ text: String) -> String? {
        let lines = text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        guard lines.first == "---" else { return nil }
        let header = lines.dropFirst().prefix { $0 != "---" }
        guard let sources = header.firstIndex(of: "sources:"),
              let ref = header.dropFirst(sources - header.startIndex + 1).first,
              ref.hasPrefix("  - resource: ") else { return nil }
        var value = String(ref.dropFirst("  - resource: ".count)).trimmingCharacters(in: .whitespaces)
        if value.first == "\"" {
            guard let decoded = try? JSONDecoder().decode(String.self, from: Data(value.utf8)) else { return nil }
            value = decoded
        } else if value.first == "'", value.last == "'" {
            value = String(value.dropFirst().dropLast()).replacingOccurrences(of: "''", with: "'")
        }
        return value.hasPrefix("./") ? String(value.dropFirst(2)) : nil
    }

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

    static func read(_ folder: URL, selected: String?, review: Bool = false, discover: Bool = false, openReplacement: String? = nil) throws -> Self {
        let keys: Set<URLResourceKey> = [.isRegularFileKey, .isSymbolicLinkKey]
        let urls = try FileManager.default.contentsOfDirectory(at: folder,
            includingPropertiesForKeys: Array(keys), options: .skipsHiddenFiles)
        var names: [String] = []
        var preview: String?
        var cards: [String: Library.Card] = [:]
        var candidates: [String: URL] = [:]
        var seen = Set<String>()
        var collisions = Set<String>()
        for url in urls where url.pathExtension.lowercased() == "md" {
            let name = url.lastPathComponent
            guard !name.hasPrefix("."), name.rangeOfCharacter(from: .controlCharacters.union(.newlines)) == nil,
                  let values = try? url.resourceValues(forKeys: keys),
                  values.isRegularFile == true, values.isSymbolicLink != true else { continue }
            if !seen.insert(name.lowercased()).inserted { collisions.insert(name.lowercased()) }
            if !["index.md", "log.md"].contains(name) { candidates[name] = url }
        }
        for (name, url) in candidates {
            if discover || review {
                let prefix = (try? readText(url, headerOnly: true)) ?? ""
                var card = Library.discover(name, prefix)
                let fields = metadata(prefix, now: Date())
                // Untyped headers can identify a proposal or history, never readiness.
                if card.status.isEmpty, let status = fields?.status, status == "draft" || status == "deprecated" {
                    card.status = status
                }
                cards[name] = card
                if review && !name.contains(".sync-conflict-") && !collisions.contains(name.lowercased()) {
                    guard card.status == "draft" || fields?.overdue == true else { continue }
                }
            }
            names.append(name)
            if selected?.utf8.elementsEqual(name.utf8) == true { preview = try? readText(url) }
        }
        var result = Self(names: names.sorted(), preview: preview, cards: cards)
        result.collisions = collisions
        // Match the exact enumerated sibling again on each refresh. Never build
        // a URL from frontmatter or follow a chain of replacements.
        if let selected, names.contains(where: { $0.utf8.elementsEqual(selected.utf8) }),
           !result.ambiguous(selected), let card = cards[selected],
           card.status == "deprecated", let name = card.replacement,
           name != selected, !result.ambiguous(name), let url = candidates[name],
           url.lastPathComponent.utf8.elementsEqual(name.utf8), let target = cards[name] {
            let opened = openReplacement?.utf8.elementsEqual(name.utf8) == true
            result.replacement = Replacement(name: name, statusLabel: target.statusLabel,
                                             text: opened ? (try? readText(url)) : nil)
        }
        if review, let selected, !result.ambiguous(selected), let preview, let name = sibling(preview) {
            if name != selected, !result.ambiguous(name), let url = candidates[name],
               url.lastPathComponent.utf8.elementsEqual(name.utf8), let text = try? readText(url) {
                result.original = Original(name: name, text: text)
            } else {
                result.sourceUnavailable = true
            }
        }
        return result
    }

    // A proposal must cite the text the user reviewed, not a later refresh.
    // Compare bytes. Swift strings treat different Unicode spellings as equal.
    static func matches(_ name: String, reviewed: String, in folder: URL) throws -> Bool {
        let now = try read(folder, selected: name)
        guard !now.ambiguous(name), let text = now.preview else { return false }
        return text.utf8.elementsEqual(reviewed.utf8)
    }

    private static func readText(_ url: URL, headerOnly: Bool = false) throws -> String? {
        let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        guard fd >= 0 else { return nil }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? file.close() }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG else { return nil }
        if headerOnly {
            guard let data = try file.read(upToCount: 8192) else { return nil }
            return String(decoding: data, as: UTF8.self)
        }
        guard info.st_size <= 65536, let data = try file.read(upToCount: 65537),
              data.count == info.st_size else { return nil }
        return String(data: data, encoding: .utf8)
    }

    // Display only. Unknown fields and sections stay in the raw preview.
    static func hints(_ text: String, now: Date = Date()) -> String {
        guard let fields = metadata(text, now: now) else { return "" }
        var parts: [String] = []
        if !fields.status.isEmpty { parts.append("status: " + fields.status) }
        if fields.overdue { parts.append("⚠ stale_after") }
        return parts.joined(separator: " · ")
    }

    private static func metadata(_ text: String, now: Date) -> (status: String, overdue: Bool)? {
        let lines = text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        guard lines.first == "---" else { return nil }
        var status = ""
        var review = false
        for line in lines.dropFirst() {
            if line == "---" { return (status, review) }
            guard let colon = line.firstIndex(of: ":") else { continue }
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                .trimmingCharacters(in: CharacterSet(charactersIn: "'\""))
            switch line[..<colon] {
            case "status":
                status = value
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
        return nil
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
