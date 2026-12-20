import Foundation
import UniformTypeIdentifiers

// Exercise the app and share extension boundary with an isolated library and
// a synthetic plain-text reply. No model, system share sheet or peers involved.
@main
struct HandoffTests {
    static func main() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let folder = root.appendingPathComponent("Cedar")
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let database = root.appendingPathComponent("test.db")
        func call<T: Decodable>(_ fields: [String: String], as: T.Type) throws -> T {
            let input = String(decoding: try JSONEncoder().encode(fields), as: UTF8.self)
            guard let reply = dashtext_request(database.path, input) else {
                fatalError("Missing library response")
            }
            defer { dashtext_free(reply) }
            return try JSONDecoder().decode(T.self, from: Data(bytes: reply, count: strlen(reply)))
        }

        let pending = "Private unfinished capture"
        _ = try call(["op": "stash", "text": pending], as: Acknowledged.self)
        let queue = OKFQueue(directory: root.appendingPathComponent("outbox"))
        let source = try queue.enqueue("Cedar test 417 — seed swap", for: folder)
        try OKFQueue.publish(source, in: folder)

        let reply = "Join us at the Cedar seed swap! 🌱  \r\n"
        let item = NSExtensionItem()
        item.attachments = [NSItemProvider(item: reply as NSString,
                                          typeIdentifier: UTType.plainText.identifier)]
        let shared = SharedInbox(directory: root.appendingPathComponent("incoming"))
        try shared.enqueue(try await ShareImport.load([item]))
        let incoming = try shared.pending()
        precondition(incoming.count == 1)
        let received = try String(contentsOf: incoming[0], encoding: .utf8)
        let saved = try call(["op": "save", "text": received], as: Entry.self)
        try fm.removeItem(at: incoming[0])
        let reopened = try call(["op": "open", "id": saved.id], as: Document.self)
        let inbox = try call(["op": "inbox"], as: Inbox.self)
        precondition(inbox.pending == pending && inbox.items.count == 1)
        precondition(reopened.text.utf8.elementsEqual(reply.utf8))

        let proposal = try queue.enqueue(reopened.text, for: folder, source: source.filename)
        try OKFQueue.publish(proposal, in: folder)
        try OKFQueue.publish(proposal, in: folder)
        let review = try OKFInbox.read(folder, selected: proposal.filename, review: true)
        precondition(review.names == [proposal.filename])
        precondition(review.original?.name == source.filename)
        precondition(review.original?.text == String(decoding: source.bytes, as: UTF8.self))
        precondition(review.preview == String(decoding: proposal.bytes, as: UTF8.self))
        let files = try fm.contentsOfDirectory(atPath: folder.path)
        precondition(files.count == 2)
        print("Synthetic share, separate save, original preservation and proposal review passed")
    }
}
