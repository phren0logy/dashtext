import Foundation

// Security-scoped bookmarks stay local to this device. Only the active folder
// is resolved, so an offline provider cannot block choosing another collection.
struct OKFFolders: Codable, Equatable {
    enum Label: String, Codable, CaseIterable {
        case none = "No label"
        case personal = "Personal"
        case project = "Project"
        case shared = "Shared"
    }

    struct Entry: Codable, Equatable, Identifiable {
        let bookmark: Data
        let path: String
        var label: Label = .none
        var id: Data { bookmark }
    }

    private(set) var entries: [Entry] = []
    var outgoing = Data()
    var current: Data { entries.first?.bookmark ?? Data() }

    init(legacy: Data) {
        if !legacy.isEmpty {
            entries = [Entry(bookmark: legacy, path: "Previous folder")]
            outgoing = legacy
        }
    }

    mutating func select(_ entry: Entry) {
        entries.removeAll { $0.bookmark == entry.bookmark }
        entries.insert(entry, at: 0)
    }

    mutating func remember(_ bookmark: Data, path: String) {
        let old = entries.first { $0.bookmark == bookmark || $0.path == path }
        entries.removeAll { $0.path == path }
        select(Entry(bookmark: bookmark, path: path, label: old?.label ?? .none))
    }

    mutating func label(_ value: Label) {
        guard !entries.isEmpty else { return }
        entries[0].label = value
    }

    // Restoring a label does not grant access or override a newer choice.
    mutating func fillLabels(_ labels: [String: Label]) {
        for index in entries.indices where entries[index].label == .none {
            entries[index].label = labels[entries[index].path] ?? .none
        }
    }

    mutating func forgetCurrent() {
        if !entries.isEmpty { entries.removeFirst() }
    }
}
