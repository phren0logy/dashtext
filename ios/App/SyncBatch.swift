import Foundation

struct SyncReply: Decodable {
    struct Peer: Decodable, Identifiable {
        let id: String
        let name: String
        let online: Bool
        let last: TimeInterval?
    }
    let state: String
    let url: URL?
    let peers: [Peer]?
    let changed: Bool?
}

// Freeze the confirmed device list. A device that appears mid-run must wait
// for the next confirmation. The Rust transport rechecks eligibility on dial.
struct SyncBatch {
    enum Outcome: Equatable {
        case synced, pending, failed(String)
    }

    private var remaining: [SyncReply.Peer]
    private var completed: [SyncReply.Peer] = []
    private var revisit: [SyncReply.Peer] = []
    private(set) var outcomes: [String: Outcome] = [:]

    init(_ peers: [SyncReply.Peer]) {
        remaining = peers.filter(\.online)
    }

    var next: SyncReply.Peer? { remaining.first ?? revisit.first }

    mutating func record(_ outcome: Outcome, changed: Bool) {
        guard let peer = next else { return }
        outcomes[peer.id] = outcome
        if remaining.isEmpty {
            // Bound propagation to one return pass even if peers keep editing.
            revisit.removeFirst()
            return
        }
        remaining.removeFirst()
        if changed { revisit = completed }
        if outcome == .synced { completed.append(peer) }
    }
}

// A single pending bit coalesces foreground and save events, including edits
// made while a previous exchange is finishing. Never queue unfinished text.
struct SyncSchedule {
    struct Conditions: Equatable {
        let active: Bool
        let enabled: Bool
        let editing: Bool
    }

    private(set) var conditions = Conditions(active: false, enabled: false, editing: false)
    private(set) var pending = false

    mutating func update(_ next: Conditions) {
        if !next.enabled || !next.active { pending = false }
        else if !conditions.enabled || !conditions.active { pending = true }
        conditions = next
    }

    mutating func enqueue() {
        if conditions.enabled && conditions.active { pending = true }
    }

    mutating func clear() { pending = false }

    var ready: Bool {
        pending && conditions.enabled && conditions.active && !conditions.editing
    }
}
