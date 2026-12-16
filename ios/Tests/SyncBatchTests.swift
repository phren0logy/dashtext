// swiftc App/SyncBatch.swift Tests/SyncBatchTests.swift -o /tmp/check-sync-batch
import Foundation

@main
struct SyncBatchTests {
    static func main() {
        func peer(_ id: String, online: Bool = true) -> SyncReply.Peer {
            .init(id: id, name: "Same display name", online: online, last: nil)
        }
        var batch = SyncBatch([peer("a"), peer("offline", online: false), peer("b"), peer("c"), peer("d")])
        precondition(batch.next?.id == "a")
        batch.record(.synced, changed: true)
        precondition(batch.next?.id == "b")
        batch.record(.failed("Unreachable"), changed: false)
        precondition(batch.next?.id == "c")
        batch.record(.synced, changed: true)
        precondition(batch.next?.id == "d")
        batch.record(.pending, changed: true)
        precondition(batch.next?.id == "a")
        batch.record(.synced, changed: true)
        precondition(batch.next?.id == "c")
        batch.record(.synced, changed: true)
        precondition(batch.next == nil)
        precondition(batch.outcomes == ["a": .synced, "b": .failed("Unreachable"), "c": .synced, "d": .pending])
        precondition(SyncBatch([peer("off", online: false)]).next == nil)
        var idle = SyncBatch([peer("a"), peer("b")])
        idle.record(.synced, changed: false)
        idle.record(.synced, changed: false)
        precondition(idle.next == nil)
    }
}
