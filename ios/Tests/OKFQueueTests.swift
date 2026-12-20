import Foundation

@main
struct OKFQueueTests {
    static func main() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let inbox = root.appendingPathComponent("Inbox")
        let queue = OKFQueue(directory: root.appendingPathComponent("private"))
        defer { try? fm.removeItem(at: root) }
        let body = "# β  \r\n\r\n\t- cafe\u{301}  \n"
        let item = try queue.enqueue(body, for: inbox)
        precondition(!fm.fileExists(atPath: inbox.path))
        let resumed = try OKFQueue(directory: queue.directory).pending()
        precondition(resumed.count == 1 && resumed[0].id == item.id)
        do {
            try queue.retry(item.id, in: root)
            fatalError("wrong folder accepted")
        } catch OKFQueue.Failure.wrongFolder {}
        try fm.createDirectory(at: inbox, withIntermediateDirectories: false)
        let target = inbox.appendingPathComponent(item.filename)
        let variant = inbox.appendingPathComponent(item.filename.uppercased())
        try item.bytes.write(to: variant)
        do {
            try OKFQueue.publish(item, in: inbox)
            fatalError("case variant acknowledged")
        } catch OKFQueue.Failure.collision {}
        try fm.removeItem(at: variant)
        try OKFQueue.publish(item, in: inbox)
        try OKFQueue.publish(resumed[0], in: inbox)
        let bytes = try Data(contentsOf: target)
        precondition(bytes == Data(("---\ntype: Note\n---\n" + body).utf8))
        let old = Data("---\ntype: Note\nunknown: [x]\n---\nChanged".utf8)
        try old.write(to: target)
        do {
            try OKFQueue.publish(item, in: inbox)
            fatalError("existing file replaced")
        } catch OKFQueue.Failure.mismatch {}
        let after = try Data(contentsOf: target)
        precondition(after == old)
        let files = try fm.contentsOfDirectory(atPath: inbox.path)
        precondition(files == [item.filename])
        let stillPending = try queue.pending()
        precondition(stillPending.count == 1)
        let proposal = try queue.enqueue("revision", for: inbox, source: item.filename)
        let restored = try OKFQueue(directory: queue.directory).pending()
        guard let copy = restored.first(where: { $0.id == proposal.id }) else {
            fatalError("proposal lost on restart")
        }
        precondition(copy.source == item.filename)
        try OKFQueue.publish(copy, in: inbox)
        try OKFQueue.publish(copy, in: inbox)
        let finalSource = try Data(contentsOf: target)
        let finalProposal = try Data(contentsOf: inbox.appendingPathComponent(copy.filename))
        precondition(finalSource == old && finalProposal == copy.bytes)
        precondition(String(decoding: finalProposal, as: UTF8.self).contains("status: draft"))
        let finalFiles = try fm.contentsOfDirectory(atPath: inbox.path)
        precondition(finalFiles.count == 2)
    }
}
