import Foundation

@main
struct OKFInboxTests {
    @MainActor
    static func main() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let folder = root.appendingPathComponent("Inbox")
        let source = folder.appendingPathComponent("trial.md")
        let conflict = folder.appendingPathComponent("trial.sync-conflict-20261219-ABC.md")
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let privateURL = root.appendingPathComponent("private.md")
        try Data("private".utf8).write(to: privateURL)
        let load: @Sendable () throws -> (URL, OKFInbox) = {
            (folder, try OKFInbox.read(folder, selected: "trial.md"))
        }
        var updates = 0
        var last: OKFInbox?
        let watch = Task {
            await OKFInbox.observe(interval: .milliseconds(20), load: load) { result in
                updates += 1
                last = try? result.get().1
            }
        }
        func wait(_ condition: () -> Bool) async throws {
            for _ in 0..<200 {
                if condition() { return }
                try await Task.sleep(for: .milliseconds(10))
            }
            fatalError("Inbox did not refresh")
        }
        try await wait { updates > 0 && last == nil }
        try fm.createDirectory(at: folder, withIntermediateDirectories: false)
        try fm.createSymbolicLink(at: folder.appendingPathComponent("link.md"), withDestinationURL: privateURL)
        try Data().write(to: folder.appendingPathComponent(".hidden.md"))
        try Data("---\nokf_version: \"0.3\"\n---".utf8).write(to: folder.appendingPathComponent("index.md"))
        try Data("log".utf8).write(to: folder.appendingPathComponent("log.md"))
        try Data("first".utf8).write(to: source)
        try await wait { last?.names == ["trial.md"] && last?.preview == "first" }
        try Data("second".utf8).write(to: source, options: .atomic)
        try Data("other".utf8).write(to: conflict)
        try await wait { last?.preview == "second" && last?.names.count == 2 }
        watch.cancel()
        await watch.value
        let paused = updates
        try Data("after resume".utf8).write(to: source)
        try await Task.sleep(for: .milliseconds(60))
        precondition(updates == paused && last?.preview == "second")
        let resumed = Task {
            await OKFInbox.observe(load: load) { result in last = try? result.get().1 }
        }
        try await wait { last?.preview == "after resume" }
        resumed.cancel()
        await resumed.value
        let proposal = OKFInbox.note("reply", source: "trial.md")
        precondition(proposal == Data("---\ntype: Note\nstatus: draft\nsources:\n  - resource: './trial.md'\n---\nreply".utf8))
        let files = try fm.contentsOfDirectory(atPath: folder.path)
        precondition(files.count == 6)
        let kit = "---\nstandard: PortableAI\ndocument_type: persona\nspec_version: \"0.3\"\ndocument_name: Kit\ntype: Persona\ntitle: Kit\nx-extra: keep\n---\n# Notes\nPrivate purple umbrella"
        let kitURL = folder.appendingPathComponent("kit.md")
        try Data(kit.utf8).write(to: kitURL)
        let view = try OKFInbox.read(folder, selected: "kit.md")
        precondition(view.preview == kit && OKFInbox.hints(kit) == "status: stable")
        let old = "---\ntype: Note\nstatus: deprecated\nsuperseded_by: orchard.md\n---"
        let trial = "---\ntype: Note\nstatus: draft\nstale_after: \"2026-12-18T00:00:00Z\"\n---"
        let now = ISO8601DateFormatter().date(from: "2026-12-19T00:00:00Z")!
        precondition(OKFInbox.hints(old) == "status: deprecated")
        precondition(OKFInbox.hints(trial, now: now) == "status: draft · ⚠ stale_after")
        let handoff = OKFInbox.note("Save locally. Tap Send explicitly.", source: nil)
        precondition(handoff == Data("---\ntype: Note\n---\nSave locally. Tap Send explicitly.".utf8))
        let preserved = try Data(contentsOf: kitURL)
        precondition(preserved == Data(kit.utf8))
        let proposalURL = folder.appendingPathComponent("proposal.md")
        try proposal.write(to: proposalURL)
        try Data("---\nstale_after: 2000-01-01\n---\nold".utf8).write(to: folder.appendingPathComponent("late.md"))
        let review = try OKFInbox.read(folder, selected: "proposal.md", review: true)
        precondition(review.names == ["late.md", "proposal.md", conflict.lastPathComponent])
        precondition(review.original?.text == "after resume")
        for ref in ["./link.md", "./../private.md", "./proposal.md"] {
            try Data("---\nstatus: draft\nsources:\n  - resource: \(ref)\n---\nreply".utf8).write(to: proposalURL)
            let unsafe = try OKFInbox.read(folder, selected: "proposal.md", review: true)
            precondition(unsafe.original == nil)
        }
        precondition(review.preview == String(decoding: proposal, as: UTF8.self))
        try Data("status: draft".utf8).write(to: proposalURL)
        let changed = try OKFInbox.read(folder, selected: "proposal.md", review: true)
        precondition(changed.preview == nil && !changed.names.contains("proposal.md"))
        let concept = folder.appendingPathComponent("concept.md")
        try Data("---\ntype: Note\ntitle: Straße\ntags: [Work/Plan, Team, 1.10, 1.1]\n---\nsecret".utf8).write(to: concept)
        let indexed = try OKFInbox.read(folder, selected: nil, discover: true)
        precondition(indexed.cards["concept.md"]?.tags == ["Work/Plan", "Team", "1.10", "1.1"])
        let hits = try Library.Filter(query: "STRASSE #work #team #1.10", cards: indexed.cards).results().names
        precondition(hits == ["concept.md"])
        let options = try Library.Filter(query: "STRASSE #team #wo", cards: indexed.cards).results()
        precondition(options.suggestions.first?.tag == "Work/Plan")
        precondition(options.suggestions.first?.count == 1)
        let pinned = try Library.Filter(query: options.suggestions[0].query, cards: indexed.cards).results()
        precondition(pinned.names == ["concept.md"])
        precondition(!pinned.suggestions.contains { $0.tag == "Team" })
        let plain = try Library.Filter(query: "trial.md", cards: indexed.cards).results().names
        precondition(plain == ["trial.md"])
        let body = try Library.Filter(query: "secret", cards: indexed.cards).results().names
        precondition(body.isEmpty && review.cards.isEmpty)
        try proposal.write(to: proposalURL)
        try proposal.write(to: conflict)
        let conflictView = try OKFInbox.read(folder, selected: conflict.lastPathComponent, review: true)
        precondition(conflictView.original == nil && conflictView.ambiguous(conflict.lastPathComponent))
        let upper = folder.appendingPathComponent("TRIAL.md")
        if !fm.fileExists(atPath: upper.path) {
            try Data("alternate".utf8).write(to: upper, options: .withoutOverwriting)
            let collision = try OKFInbox.read(folder, selected: "proposal.md", review: true)
            precondition(collision.names.contains("TRIAL.md") && collision.names.contains("trial.md"))
            precondition(collision.ambiguous("trial.md") && collision.original == nil && collision.sourceUnavailable)
            try fm.removeItem(at: upper)
        }
        try fm.moveItem(at: source, to: folder.appendingPathComponent("renamed.md"))
        let missing = try OKFInbox.read(folder, selected: "trial.md", discover: true)
        precondition(!missing.names.contains("trial.md") && missing.preview == nil)
        let orphan = try OKFInbox.read(folder, selected: conflict.lastPathComponent, review: true)
        precondition(orphan.preview == String(decoding: proposal, as: UTF8.self) && orphan.original == nil)
        let unpaired = try OKFInbox.read(folder, selected: "proposal.md", review: true)
        precondition(unpaired.sourceUnavailable && unpaired.original == nil)
        precondition(!fm.fileExists(atPath: source.path))
        print("Inbox recovery, foreground changes, pause/resume, isolation and proposal passed")
    }
}
