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
        precondition(view.preview == kit && OKFInbox.hints(kit).isEmpty)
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
        precondition(body.isEmpty && review.cards["proposal.md"]?.statusLabel == "Draft · Pending review")
        precondition(indexed.cards["trial.md"]?.statusLabel == nil)
        precondition(indexed.cards["kit.md"]?.statusLabel == "Stable · Ready")
        try replacementChecks(folder: folder)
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

    private static func replacementChecks(folder: URL) throws {
        let old = folder.appendingPathComponent("old.md")
        let next = folder.appendingPathComponent("next.md")
        let unknown = folder.appendingPathComponent("unknown.md")
        let draft = "---\ntype: Note\nstatus: draft\ntags: [fresh]\n---\nPending text"
        try Data(draft.utf8).write(to: next)
        try Data("---\ntype: Note\nstatus: experimental\n---\n".utf8).write(to: unknown)
        func history(_ target: String) throws {
            let header = "---\ntype: Note\nstatus: deprecated\nstale_after: 2000-01-01\ntags: [retired]\nsuperseded_by: \(target)\n---\nHistory"
            try Data(header.utf8).write(to: old, options: .atomic)
        }
        try history("./next.md")
        let browse = try OKFInbox.read(folder, selected: "old.md", discover: true)
        precondition(browse.names.contains("old.md"))
        precondition(browse.cards["old.md"]?.statusLabel == "Deprecated · History")
        precondition(browse.cards["unknown.md"]?.statusLabel == "status: experimental")
        precondition(browse.replacement?.name == "next.md" && browse.replacement?.text == nil)
        precondition(browse.replacement?.statusLabel == "Draft · Pending review")
        let current = try Library.Filter(query: "#fresh", cards: browse.cards).results()
        precondition(current.names == ["next.md"])
        let retired = try Library.Filter(query: "old.md", cards: browse.cards).results()
        precondition(retired.names.isEmpty)
        let tags = try Library.Filter(query: "#ret", cards: browse.cards).results()
        precondition(tags.suggestions.isEmpty)
        let opened = try OKFInbox.read(folder, selected: "old.md", review: true, openReplacement: "next.md")
        precondition(opened.replacement?.text == draft && opened.preview?.hasSuffix("History") == true)
        precondition(opened.original == nil)
        for ref in ["link.md", "../private.md", "old.md", "index.md", "missing.md", "NEXT.md"] {
            try history(ref)
            let unsafe = try OKFInbox.read(folder, selected: "old.md", discover: true, openReplacement: ref)
            precondition(unsafe.replacement == nil)
        }
        try Data("---\nstatus: deprecated\n---".utf8).write(to: old)
        try Data("---\nstatus: draft\n---".utf8).write(to: unknown)
        let legacy = try OKFInbox.read(folder, selected: nil, discover: true)
        precondition(legacy.cards["old.md"]?.statusLabel == "Deprecated · History")
        precondition(legacy.cards["unknown.md"]?.statusLabel == "Draft · Pending review")
        let unchanged = try Data(contentsOf: next)
        precondition(unchanged == Data(draft.utf8))
        let cited = folder.appendingPathComponent("cited.md")
        try Data("caf\u{e9}".utf8).write(to: cited)
        let same = try OKFInbox.matches("cited.md", reviewed: "caf\u{e9}", in: folder)
        precondition(same)
        for body in ["cafe\u{301}", "edited"] {
            try Data(body.utf8).write(to: cited)
            let stale = try OKFInbox.matches("cited.md", reviewed: "caf\u{e9}", in: folder)
            precondition(!stale)
        }
    }
}
