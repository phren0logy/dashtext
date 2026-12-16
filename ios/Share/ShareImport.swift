import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
import Vision

enum ShareImport {
    enum Failure: LocalizedError {
        case unsupported, multiple, unsafeLink, unreadable, noWords

        var errorDescription: String? {
            switch self {
            case .unsupported: return String(localized: "Share text, a web link or a photo.")
            case .multiple: return String(localized: "Share one passage, web page or image at a time.")
            case .unsafeLink: return String(localized: "Choose an HTTP or HTTPS link without embedded credentials.")
            case .unreadable: return String(localized: "Couldn’t read the shared item. Try sharing it again.")
            case .noWords: return String(localized: "No text found. Try a clearer photo or crop the screenshot.")
            }
        }
    }

    // A single passage and its source can arrive as two attachments, or as
    // alternate representations of one attachment. Never fetch the page.
    static func load(_ items: [NSExtensionItem]) async throws -> String {
        var source: URL?
        var title: String?
        var passage: String?
        var image: NSItemProvider?
        for item in items {
            if title == nil { title = item.attributedTitle?.string }
            for provider in item.attachments ?? [] {
                try Task.checkCancellation()
                let web = provider.hasItemConformingToTypeIdentifier(UTType.url.identifier)
                    && !provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
                let plain = provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier)
                if web {
                    let value = try await read(provider, .url)
                    let url = (value as? URL) ?? (value as? Data).flatMap {
                        URL(dataRepresentation: $0, relativeTo: nil)
                    }
                    guard let url else { throw Failure.unsafeLink }
                    guard source == nil || source == url else { throw Failure.multiple }
                    source = url
                    if title == nil { title = provider.suggestedName }
                }
                if plain {
                    // A broken optional text fallback must not hide a valid link.
                    let value = try? await read(provider, .plainText)
                    let words = (value as? String) ?? (value as? Data).flatMap { String(data: $0, encoding: .utf8) }
                    if let words, words.trimmingCharacters(in: .whitespacesAndNewlines) != source?.absoluteString {
                        if let passage, passage != words { throw Failure.multiple }
                        passage = words
                    } else if words == nil && !web { throw Failure.unreadable }
                }
                if !web && !plain {
                    guard provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) else {
                        throw Failure.unsupported
                    }
                    guard image == nil else { throw Failure.multiple }
                    image = provider
                }
            }
        }
        try Task.checkCancellation()
        if let image {
            guard source == nil, passage == nil else { throw Failure.multiple }
            return try await recognize(image)
        }
        let text = passage ?? items.first?.attributedContentText?.string
        return try markdown(text: text, title: title, source: source)
    }

    private static func read(_ provider: NSItemProvider, _ type: UTType) async throws -> NSSecureCoding? {
        do { return try await provider.loadItem(forTypeIdentifier: type.identifier, options: nil) }
        catch { throw Failure.unreadable }
    }

    static func markdown(text: String?, title: String?, source: URL?) throws -> String {
        guard let source else {
            guard let text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                throw Failure.unsupported
            }
            return text
        }
        guard ["http", "https"].contains(source.scheme?.lowercased() ?? ""),
              let host = source.host, !host.isEmpty, source.user == nil, source.password == nil else {
            throw Failure.unsafeLink
        }
        let name = title?.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ") ?? ""
        let label = (name.isEmpty ? host : name).reduce(into: String()) { result, character in
            if "\\[]*_~`<>".contains(character) { result += "\\" }
            result.append(character)
        }
        let address = source.absoluteString.replacingOccurrences(of: "(", with: "%28")
            .replacingOccurrences(of: ")", with: "%29")
        let link = "[\(label)](\(address))"
        guard let text else { return link }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed != source.absoluteString, trimmed != name else { return link }
        let quote = text.split(omittingEmptySubsequences: false, whereSeparator: { $0.isNewline })
            .map { "> " + $0 }.joined(separator: "\n")
        return quote + "\n\n" + link
    }

    struct Line {
        let text: String
        let box: CGRect
    }

    // Use pixel rectangles with the origin at bottom left so both axes share units.
    // Keep reading order and use relative spacing so scaling an image doesn't
    // change the Markdown. Only join obvious soft wraps.
    static func screenshotMarkdown(_ lines: [Line]) -> String {
        var output = ""
        var previous: Line?
        var fence: String?
        var listIndent: CGFloat?
        for line in lines {
            let raw = line.text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !raw.isEmpty else { continue }
            let delimiter = ["```", "~~~"].first { raw.hasPrefix($0) }
            let literal = fence != nil || delimiter != nil
            let text = literal ? line.text : normalizeMarker(raw)
            let list = !literal && text.range(of: #"^(?:[-*+]|[0-9]{1,9}[.)])\s+"#,
                                               options: .regularExpression) != nil
            let block = literal || list || text.hasPrefix("#") || text.hasPrefix(">") || text.hasPrefix("|")
            var separator = ""
            if let prior = previous {
                let height = max(prior.box.height, line.box.height)
                let gap = prior.box.minY - line.box.maxY
                let aligned = abs(prior.box.minX - line.box.minX) < height * 0.7
                let newParagraph = height > 0 && gap > height * 0.85
                separator = newParagraph && fence == nil ? "\n\n" : "\n"
                if newParagraph { listIndent = nil }
                if list, listIndent == nil, !newParagraph { separator = "\n\n" }
                if !block, !newParagraph, height > 0, gap >= -0.2 * height,
                   prior.box.width > 12 * height, text.first?.isLowercase == true,
                   !prior.text.hasSuffix("-"), !prior.text.hasSuffix("  "),
                   !prior.text.hasPrefix("#"), !prior.text.hasPrefix(">"), !prior.text.hasPrefix("|"),
                   (listIndent.map { line.box.minX > $0 + height * 0.4 } ?? aligned) {
                    separator = " "
                }
            }
            if list { listIndent = line.box.minX }
            else if separator != " " { listIndent = nil }
            output += separator
            output += literal ? text : linkify(text)
            if let delimiter {
                if fence == nil { fence = delimiter }
                else if fence == delimiter { fence = nil }
            }
            previous = line
        }
        return output
    }

    private static func normalizeMarker(_ text: String) -> String {
        guard let first = text.first else { return text }
        let prefix: String
        switch first {
        case "•", "◦", "‣", "▪", "●": prefix = "- "
        case "☐", "□": prefix = "- [ ] "
        case "☑", "☒", "✓", "✔": prefix = "- [x] "
        default:
            if text.hasPrefix("[ ] ") || text.hasPrefix("[x] ") || text.hasPrefix("[X] ") {
                return "- " + text
            }
            return text
        }
        let rest = text.dropFirst().drop(while: { $0.isWhitespace })
        return rest.isEmpty ? text : prefix + rest
    }

    private static let links = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)

    private static func linkify(_ text: String) -> String {
        // Leave inline code and existing Markdown destinations alone.
        guard !text.contains("`"), !text.contains("]("), let links else { return text }
        let result = NSMutableString(string: text)
        for match in links.matches(in: text, range: NSRange(location: 0, length: result.length)).reversed() {
            guard let url = match.url, ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
                  url.host != nil, url.user == nil, url.password == nil else { continue }
            let start = match.range.location
            if start > 0, result.substring(with: NSRange(location: start - 1, length: 1)) == "<" { continue }
            let original = result.substring(with: match.range)
            let lower = original.lowercased()
            if lower.hasPrefix("https://") || lower.hasPrefix("http://") {
                result.replaceCharacters(in: match.range, with: "<" + original + ">")
            } else if lower.hasPrefix("www."), !original.contains("]") {
                result.replaceCharacters(in: match.range, with: "[" + original + "](<https://" + original + ">)")
            }
        }
        return result as String
    }

    private static func recognize(_ provider: NSItemProvider) async throws -> String {
        // Consume the temporary file inside the callback. Downsample before
        // decoding a full camera frame into the extension's limited memory.
        let type = provider.registeredTypeIdentifiers.first { UTType($0)?.conforms(to: .image) == true }
        let image: CGImage = try await withCheckedThrowingContinuation { continuation in
            provider.loadFileRepresentation(forTypeIdentifier: type ?? UTType.image.identifier) { url, _ in
                let options: [CFString: Any] = [
                    kCGImageSourceCreateThumbnailFromImageAlways: true,
                    kCGImageSourceCreateThumbnailWithTransform: true,
                    kCGImageSourceThumbnailMaxPixelSize: 2048
                ]
                guard let url, url.isFileURL,
                      let source = CGImageSourceCreateWithURL(url as CFURL, nil),
                      let frame = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
                else {
                    continuation.resume(throwing: Failure.unreadable)
                    return
                }
                continuation.resume(returning: frame)
            }
        }
        try Task.checkCancellation()
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.automaticallyDetectsLanguage = true
        do { try VNImageRequestHandler(cgImage: image, options: [:]).perform([request]) }
        catch { throw Failure.unreadable }
        try Task.checkCancellation()
        let lines = request.results?.compactMap { observation in
            observation.topCandidates(1).first.map {
                Line(text: $0.string, box: VNImageRectForNormalizedRect(observation.boundingBox, image.width, image.height))
            }
        } ?? []
        let text = screenshotMarkdown(lines)
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw Failure.noWords }
        return text
    }
}
