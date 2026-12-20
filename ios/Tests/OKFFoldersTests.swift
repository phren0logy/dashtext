import Foundation

@main
struct OKFFoldersTests {
    static func main() throws {
        let legacy = Data([1])
        var folders = OKFFolders(legacy: legacy)
        precondition(folders.current == legacy && folders.outgoing == legacy)
        folders.remember(Data([2]), path: "/team/Inbox")
        folders.label(.project)
        folders.remember(Data([3]), path: "/home/Inbox")
        folders.remember(Data([4]), path: "/team/Inbox")
        precondition(folders.entries.count == 3 && folders.entries.first?.label == .project)
        precondition(folders.current == Data([4]) && folders.outgoing == legacy)
        folders.select(folders.entries[1])
        precondition(folders.current == Data([3]) && folders.outgoing == legacy)
        folders.forgetCurrent()
        precondition(folders.current == Data([4]))
        folders.outgoing = Data([5])
        folders.forgetCurrent()
        folders.forgetCurrent()
        let saved = try JSONEncoder().encode(folders)
        let restored = try JSONDecoder().decode(OKFFolders.self, from: saved)
        precondition(restored.current.isEmpty && restored.outgoing == Data([5]))
        print("Collection migration, labels, replacement, switching and outbound isolation passed")
    }
}
