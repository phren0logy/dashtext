import AppIntents
import Foundation

extension Notification.Name {
    static let shortcutFinished = Notification.Name("Dashtext.shortcutFinished")
}

extension SharedInbox {
    static func shortcutQueue() throws -> SharedInbox {
        let root = try FileManager.default.url(for: .applicationSupportDirectory,
            in: .userDomainMask, appropriateFor: nil, create: true)
        return SharedInbox(directory: root.appendingPathComponent("ShortcutReviews", isDirectory: true))
    }
}

private func performRequest<T: Decodable>(_ fields: [String: String], as: T.Type) async throws -> T {
    try await withCheckedThrowingContinuation { continuation in
        Library.request(fields, as: T.self) { continuation.resume(with: $0) }
    }
}

struct ShortcutDraft: AppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Draft"
    static let defaultQuery = DraftQuery()
    let id: String
    let title: String
    init(_ entry: Entry) {
        id = entry.id
        title = entry.title
    }
    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(title)", subtitle: "\(String(id.suffix(8)))")
    }
}

struct DraftQuery: EntityStringQuery {
    func entities(for identifiers: [String]) async throws -> [ShortcutDraft] {
        let drafts = try await entities(matching: "")
        let byID = Dictionary(uniqueKeysWithValues: drafts.map { ($0.id, $0) })
        return identifiers.compactMap { byID[$0] }
    }

    func suggestedEntities() async throws -> [ShortcutDraft] {
        let drafts = try await entities(matching: "")
        return Array(drafts.prefix(20))
    }

    func entities(matching string: String) async throws -> [ShortcutDraft] {
        let inbox = try await performRequest(["op": "inbox", "scope": "all", "query": string], as: Inbox.self)
        return inbox.items.map(ShortcutDraft.init)
    }
}

private func writeDraft(_ fields: [String: String]) async throws -> ShortcutDraft {
    let entry = try await performRequest(fields, as: Entry.self)
    await MainActor.run { NotificationCenter.default.post(name: .shortcutFinished, object: nil) }
    return ShortcutDraft(entry)
}

struct SaveToDashtext: AppIntent {
    static let title: LocalizedStringResource = "Save to Dashtext"
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication
    @Parameter(title: "Text") var text: String

    func perform() async throws -> some IntentResult & ReturnsValue<ShortcutDraft> {
        let draft = try await writeDraft(["op": "save", "text": text])
        return .result(value: draft)
    }
}

struct AppendToDraft: AppIntent {
    static let title: LocalizedStringResource = "Append to Draft"
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication
    @Parameter(title: "Text") var text: String
    @Parameter(title: "Draft") var draft: ShortcutDraft

    func perform() async throws -> some IntentResult & ReturnsValue<ShortcutDraft> {
        let updated = try await writeDraft(["op": "append", "id": draft.id, "text": text])
        return .result(value: updated)
    }
}

struct ReviewInDashtext: AppIntent {
    static let title: LocalizedStringResource = "Review in Dashtext"
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication
    static let openAppWhenRun = true
    @Parameter(title: "Text") var text: String

    func perform() async throws -> some IntentResult {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw $text.needsValueError("Enter some text to review.")
        }
        try SharedInbox.shortcutQueue().enqueue(text)
        await MainActor.run { NotificationCenter.default.post(name: .shortcutFinished, object: nil) }
        return .result()
    }
}
