import SwiftUI
import UIKit
import UniformTypeIdentifiers

// A Files provider can stall indefinitely. Keep Done available, serialize
// attempts across presentations, and leave the local outbox readable.
@MainActor
private final class OKFDelivery: ObservableObject {
    static let shared = OKFDelivery()
    @Published var working = false
    @Published var queueRevision = 0
}

struct OKFSheet: View {
    enum Mode: String {
        case save = "Save OKF Note"
        case collections = "Collections"
        case review = "Review"
    }

    var text = ""
    var mode: Mode = .save
    @Environment(\.dismiss) private var dismiss
    @State private var pending: [OKFQueue.Item]?
    @State private var queueFailed = false
    @State private var retry: UUID?
    @State private var choosing = false
    @ObservedObject private var delivery = OKFDelivery.shared
    @State private var notice: String?
    @State private var saved = false
    @Environment(\.scenePhase) private var phase
    @AppStorage("okf.browse.bookmark") private var legacyBookmark = Data()
    @AppStorage("okf.folders.v1") private var folderData = Data()

    private var folders: OKFFolders? {
        if folderData.isEmpty { return OKFFolders(legacy: legacyBookmark) }
        return try? JSONDecoder().decode(OKFFolders.self, from: folderData)
    }

    private var bookmark: Data {
        guard let folders else { return Data() }
        return mode == .save ? folders.outgoing : folders.current
    }
    @State private var browsing = false
    @State private var search = ""
    @State private var matches: [String] = []
    @State private var suggestions: [Library.Filter.Suggestion] = []
    @State private var failed = false
    @State private var filtering = false
    @State private var reviewEditor: Document?
    @State private var selected: String?
    @State private var openReplacement: String?
    @State private var snapshot: OKFInbox?
    // Originals as first shown or last confirmed. A background refresh must
    // never count as a review.
    @State private var reviewed: [URL: String] = [:]
    @State private var compared: [URL: [Data]] = [:]
    @State private var proposal: Proposal?
    @State private var destination: URL?
    @State private var folderError: String?

    private struct Proposal {
        let name: String
        /// The files listed when saving began.
        let listed: [String]
        /// The outcome, or nil while saving.
        var result: String?
        /// The saved file will join the list and move the result.
        var delivered = false
        /// The result has reached its final place. Later files must not
        /// scroll the list back to it.
        var placed = false
    }

    // Report a proposal beside its button. Adding a row at the top as well
    // would push that button and its result off the screen.
    private var proposalInView: Bool {
        guard let name = proposal?.name, name == selected, let snapshot else { return false }
        return snapshot.names.contains(name)
    }

    // The saved file joins the list, which moves the result down.
    private struct ResultPlace: Equatable {
        let result: String
        let names: [String]
    }

    private static let resultRow = "proposal-result"

    private var resultPlace: ResultPlace? {
        guard proposalInView, let result = proposal?.result else { return nil }
        return ResultPlace(result: result, names: snapshot?.names ?? [])
    }

    // The notice beside "Use the New Version" replaces this message.
    private func clearRefusal() {
        if proposal?.result == OKFQueue.Failure.changed.localizedDescription { proposal = nil }
    }

    @ViewBuilder
    private var proposalStatus: some View {
        if let proposal {
            if let result = proposal.result { Text(result) }
            else { ProgressView("Checking folder… You can close this sheet.") }
        }
    }

    private struct Query: Equatable {
        let bookmark: Data
        let selected: String?
        let replacement: String?
        let active: Bool
    }

    private var filter: Library.Filter {
        Library.Filter(query: search,
                       cards: snapshot?.cards ?? [:])
    }

    private func filtered(_ snapshot: OKFInbox) -> [String] {
        guard !filter.query.isEmpty else { return snapshot.names }
        let allowed = Set(matches)
        return snapshot.names.filter { allowed.contains($0) }
    }

    @ViewBuilder
    private func files(_ snapshot: OKFInbox, in destination: URL) -> some View {
        if mode == .collections {
            TextField("Filter by filename, title or #tag", text: $search)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
            if !suggestions.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(suggestions, id: \.tag) { choice in
                            Button {
                                search = choice.query
                            } label: {
                                Text(verbatim: "#\(choice.tag) · \(choice.count)")
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                }
            }
        }
        if let selected, !snapshot.names.contains(where: { $0.utf8.elementsEqual(selected.utf8) }) {
            Text("Selection no longer listed: \(selected)")
        }
        let names = filtered(snapshot)
        if filtering {
            ProgressView("Filtering…")
        } else if failed {
            Text("Couldn’t filter files. Clear the search to see all files.")
        } else if names.isEmpty && !snapshot.names.isEmpty {
            Text("No matching files")
        } else if snapshot.names.isEmpty {
            Text(mode == .review ? "No matching notes to review" : "No Markdown files")
        }
        ForEach(names, id: \.self) { name in
            Button {
                selectNote(name)
            } label: {
                VStack(alignment: .leading) {
                    Label(name, systemImage: snapshot.ambiguous(name)
                          ? "exclamationmark.triangle" : "doc.text")
                    if snapshot.collisions.contains(name.lowercased()) {
                        Text("Case collision").font(.caption)
                    }
                    if let card = snapshot.cards[name] {
                        if let label = card.statusLabel, !snapshot.ambiguous(name) {
                            Text(verbatim: label).font(.caption).lineLimit(2)
                        }
                        if !card.title.isEmpty { Text(verbatim: card.title).lineLimit(1) }
                        if !card.tags.isEmpty {
                            Text(verbatim: card.tags.map { "#" + $0 }.joined(separator: " "))
                                .font(.caption).lineLimit(2)
                        }
                    }
                }
            }
            if selected == name, snapshot.cards[name]?.status == "deprecated" {
                if let target = snapshot.replacement {
                    DisclosureGroup(isExpanded: Binding(
                        get: { openReplacement == target.name },
                        set: { openReplacement = $0 ? target.name : nil }
                    )) {
                        if let body = target.text {
                            Text(verbatim: body).textSelection(.enabled)
                        } else {
                            Text("Replacement preview unavailable")
                        }
                    } label: {
                        Text(verbatim: "View replacement · " + target.name
                             + (target.statusLabel.map { " · " + $0 } ?? ""))
                    }
                } else {
                    Text("No available replacement in this folder")
                }
            }
            if selected == name, let preview = snapshot.preview {
                let hints = OKFInbox.hints(preview)
                if !hints.isEmpty { Text(verbatim: hints).font(.caption) }
                if let original = snapshot.original {
                    DisclosureGroup("Source · \(original.name)") {
                        Text(verbatim: original.text).textSelection(.enabled)
                    }
                }
                if snapshot.sourceUnavailable { Text("Source unavailable or ambiguous") }
                Text(verbatim: preview).textSelection(.enabled)
                if snapshot.ambiguous(name) {
                    Button("Copy Markdown for Recovery") {
                        UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: preview]],
                                                      options: [.localOnly: true])
                        notice = "Copied on this device. Paste into a new draft to recover separately."
                    }.buttonStyle(.borderless)
                }
                if mode == .review, let original = snapshot.original {
                    let file = destination.appendingPathComponent(name)
                    let pair = [preview, original.name, original.text].map { Data($0.utf8) }
                    if (compared[file] ?? pair) == pair {
                        ReviewControls(folder: destination, name: name, text: preview,
                                       original: original, editor: $reviewEditor)
                            .id([destination.path, name].map { Data($0.utf8) } + pair)
                    } else {
                        Text("Comparison changed. Review again.").bold()
                        Button("Use the New Version") { compared[file] = pair }
                    }
                }
                if mode == .save && !snapshot.ambiguous(name) {
                    let original = destination.appendingPathComponent(name)
                    let shown = reviewed[original] ?? preview
                    if shown.utf8.elementsEqual(preview.utf8) {
                        Button("Save Current Draft as Separate Proposal") {
                            send(destination, fromBrowser: true, source: name, reviewed: shown)
                        }.disabled(saved)
                    } else {
                        Text("The original changed. Check the new version before saving.").bold()
                        Button("Use the New Version") {
                            reviewed[original] = preview
                            clearRefusal()
                        }
                    }
                }
            }
            if proposalInView && selected == name { proposalStatus.id(Self.resultRow) }
        }
    }

    private var queueStatus: some View {
        Section {
            if queueFailed {
                Text("Couldn’t check pending notes.")
                Button("Check Again") { delivery.queueRevision += 1 }
            } else if let pending {
                Text("Pending on this iPhone · \(pending.count)")
                    .accessibilityIdentifier("okf-pending-count")
                if !pending.isEmpty {
                    DisclosureGroup("Retry Pending Notes") {
                        Text("Choose the original folder for each note. Saving again creates another file.")
                        ForEach(pending) { item in
                            Button { choose(item.id) } label: {
                                VStack(alignment: .leading) {
                                    Text(item.text.prefix(80)).lineLimit(1)
                                    Text("Retry in \((item.folder as NSString).lastPathComponent)…")
                                        .font(.caption)
                                    Text(item.filename).font(.caption2).foregroundStyle(.secondary)
                                }
                            }
                            // A restored outbox may refer to a provider path on
                            // another phone. Keep the full note accessible offline.
                            DisclosureGroup("View Pending Markdown") {
                                Text(verbatim: String(decoding: item.bytes, as: UTF8.self))
                                    .textSelection(.enabled)
                            }
                        }
                    }
                }
            } else {
                ProgressView("Checking pending notes…")
            }
        } footer: {
            Text("Dashtext verifies files in the chosen folder. Delivery to other devices is unconfirmed.")
        }
    }

    var body: some View {
        NavigationStack {
            ScrollViewReader { rows in
            List {
                if let notice { Text(notice) }
                if proposal != nil {
                    if !proposalInView { proposalStatus }
                } else if mode == .save && delivery.working {
                    ProgressView("Checking folder… You can close this sheet.")
                }
                if mode == .save {
                    queueStatus
                    Section {
                        Button("Choose Inbox Folder…") { choose(nil) }.disabled(saved)
                    } footer: {
                        Text("Choose the existing Inbox folder inside your OKF root. Save a new Markdown note with the entire draft. Your draft stays here. A private copy stays pending until the file is verified.")
                    }
                }
                Section {
                    if mode == .review {
                        Text("Proposals, overdue notes and conflict copies in this collection.")
                    }
                    folderControls
                    if !bookmark.isEmpty {
                        if let folderError { Text(folderError) }
                        if let destination, let snapshot {
                            Text(destination.path).font(.caption)
                            if mode == .save {
                                Button("Save New Note Here") { send(destination, fromBrowser: true) }.disabled(saved)
                            }
                            files(snapshot, in: destination)
                        }
                    }
                } header: {
                    Text(mode == .save ? "Live Inbox" : "Collection folder")
                } footer: {
                    Text("Dashtext checks this folder while visible. Labels are local and do not change sharing. Saved destinations and pending notes stay separate. A warning marks a possible conflict. Only UTF-8 notes up to 64 KiB can be previewed.")
                }
            }
            .disabled(mode == .save && delivery.working)
            .onChange(of: resultPlace) {
                guard let resultPlace, let current = proposal, !current.placed else { return }
                rows.scrollTo(Self.resultRow)
                if !current.delivered || resultPlace.names != current.listed {
                    proposal?.placed = true
                }
            }
            }
            .navigationTitle(mode.rawValue)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if mode == .save { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            }

            .sheet(item: $reviewEditor) { Editor(document: $0) }
            .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
                switch result {
                case .success(let folder):
                    if browsing { remember(folder) } else { send(folder) }
                case .failure(let error): notice = error.localizedDescription
                }
            }
            .task(id: filter) {
                let request = filter
                matches = []
                suggestions = []
                failed = false
                filtering = !request.query.isEmpty
                guard mode == .collections, !request.cards.isEmpty else { filtering = false; return }
                defer { if !Task.isCancelled { filtering = false } }
                do {
                    if filtering { try await Task.sleep(for: .milliseconds(140)) }
                    let results = try await Task.detached(priority: .userInitiated) {
                        try request.results()
                    }.value
                    if !Task.isCancelled {
                        matches = results.names
                        suggestions = results.suggestions
                    }
                } catch {
                    if !Task.isCancelled { failed = true }
                }
            }
            .onChange(of: bookmark) {
                search = ""
                matches = []
                suggestions = []
                selected = nil
                openReplacement = nil
                snapshot = nil
                destination = nil
                folderError = nil
            }
            .task(id: Query(bookmark: bookmark, selected: selected, replacement: openReplacement, active: phase == .active)) {
                guard phase == .active, !bookmark.isEmpty else { return }
                await observe(bookmark, name: selected, replacement: openReplacement)
            }
            .task(id: delivery.queueRevision) { if mode == .save { await refresh() } }
        }

    }

    private func choose(_ id: UUID?) {
        browsing = false
        retry = id
        choosing = true
    }

    private func selectNote(_ name: String) {
        guard name != selected else { return }
        selected = name
        openReplacement = nil
        snapshot?.replacement = nil
        snapshot?.preview = nil
        snapshot?.original = nil
        snapshot?.sourceUnavailable = false
    }

    @ViewBuilder
    private var folderControls: some View {
        if let folders {
            if !folders.entries.isEmpty {
                Menu {
                    ForEach(folders.entries) { entry in
                        Button {
                            updateFolders {
                                if mode == .save { $0.outgoing = entry.bookmark }
                                else { $0.select(entry) }
                            }
                        } label: {
                            let title = entry.label.rawValue + " · " + entry.path
                            if entry.bookmark == bookmark { Label(title, systemImage: "checkmark") }
                            else { Text(verbatim: title) }
                        }
                    }
                } label: {
                    HStack {
                        Text(mode == .save ? "Choose Saved Destination" : "Switch Collection")
                        Spacer()
                        Image(systemName: "chevron.up.chevron.down").accessibilityHidden(true)
                    }
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .contentShape(Rectangle())
                }
            }
            Button(mode == .save ? "Choose Folder to Browse…" : "Add Folder…") {
                browsing = true
                choosing = true
            }
            if mode != .save, let current = folders.entries.first {
                Picker("Local label", selection: Binding(
                    get: { current.label },
                    set: { value in updateFolders { $0.label(value) } }
                )) {
                    ForEach(OKFFolders.Label.allCases, id: \.self) { label in
                        Text(label.rawValue).tag(label)
                    }
                }
                if destination == nil { Text(verbatim: current.path).font(.caption) }
                Button("Forget Collection") { updateFolders { $0.forgetCurrent() } }
            } else if mode == .save && !bookmark.isEmpty {
                Button("Forget Destination") { updateFolders { $0.outgoing = Data() } }
            }
        } else {
            Text("Couldn’t read saved folders.")
        }
    }

    private func updateFolders(_ edit: (inout OKFFolders) -> Void) {
        guard var updated = folders else { return }
        edit(&updated)
        do {
            folderData = try JSONEncoder().encode(updated)
            legacyBookmark = Data()
        } catch { notice = error.localizedDescription }
    }

    private func remember(_ folder: URL) {
        guard folder.startAccessingSecurityScopedResource() else {
            notice = OKFQueue.Failure.denied.localizedDescription
            return
        }
        defer { folder.stopAccessingSecurityScopedResource() }
        do {
            let data = try folder.bookmarkData(options: .minimalBookmark,
                includingResourceValuesForKeys: nil, relativeTo: nil)
            updateFolders {
                if mode == .save { $0.outgoing = data }
                else { $0.remember(data, path: folder.standardizedFileURL.path) }
            }
        } catch { notice = error.localizedDescription }
    }

    private func observe(_ data: Data, name: String?, replacement: String?) async {
        let discover = mode == .collections
        let review = mode == .review
        await OKFInbox.observe {
            var stale = false
            let url = try URL(resolvingBookmarkData: data, options: [],
                relativeTo: nil, bookmarkDataIsStale: &stale)
            guard !stale, url.startAccessingSecurityScopedResource() else {
                throw OKFQueue.Failure.denied
            }
            defer { url.stopAccessingSecurityScopedResource() }
            return (url, try OKFInbox.read(url, selected: name, review: review, discover: discover,
                                           openReplacement: replacement))
        } update: { result in
            guard data == bookmark, name == selected, replacement == openReplacement else { return }
            switch result {
            case .success(let (url, next)):
                if destination != url { destination = url }
                if mode == .save, let name, let text = next.preview {
                    let original = url.appendingPathComponent(name)
                    if let shown = reviewed[original] {
                        if !shown.utf8.elementsEqual(text.utf8) { clearRefusal() }
                    } else { reviewed[original] = text }
                }
                if mode == .review, let name, let text = next.preview, let source = next.original {
                    let file = url.appendingPathComponent(name)
                    if compared[file] == nil {
                        compared[file] = [text, source.name, source.text].map { Data($0.utf8) }
                    }
                }
                if snapshot != next { snapshot = next }
                if folderError != nil { folderError = nil }
            case .failure(let error):
                destination = nil
                snapshot = nil
                folderError = error.localizedDescription
            }
        }
    }

    private func send(_ folder: URL, fromBrowser: Bool = false, source: String? = nil, reviewed: String? = nil) {
        guard mode == .save, !delivery.working else { return }
        delivery.working = true
        notice = nil
        let listed = snapshot?.names ?? []
        proposal = source.map { Proposal(name: $0, listed: listed) }
        let report = { (message: String, delivered: Bool) in
            if let source {
                proposal = Proposal(name: source, listed: listed, result: message, delivered: delivered)
            } else { notice = message }
        }
        Task { @MainActor in
            defer {
                delivery.working = false
                delivery.queueRevision += 1
            }
            do {
                let itemID: UUID
                if let retry, !fromBrowser { itemID = retry }
                else {
                    itemID = try await Task.detached { [text] in
                        if let source, let reviewed {
                            guard folder.startAccessingSecurityScopedResource() else {
                                throw OKFQueue.Failure.denied
                            }
                            defer { folder.stopAccessingSecurityScopedResource() }
                            guard try OKFInbox.matches(source, reviewed: reviewed, in: folder) else {
                                throw OKFQueue.Failure.changed
                            }
                        }
                        return try OKFQueue.local().enqueue(text, for: folder, source: source).id
                    }.value
                    saved = true
                    delivery.queueRevision += 1
                }
                try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                    DispatchQueue.global(qos: .utility).async {
                        continuation.resume(with: Result { try OKFQueue.local().retry(itemID, in: folder) })
                    }
                }
                report("Saved and verified in the folder.", true)
            } catch {
                report((saved || (!fromBrowser && retry != nil) ? "Still pending. " : "") + error.localizedDescription, false)
            }
        }
    }

    private func refresh() async {
        queueFailed = false
        pending = nil
        do {
            let items = try await Task.detached { try OKFQueue.local().pending() }.value
            guard !Task.isCancelled else { return }
            pending = items
        } catch {
            if !Task.isCancelled { queueFailed = true }
        }
    }
}
