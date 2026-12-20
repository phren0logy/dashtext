import SwiftUI
import UniformTypeIdentifiers

// A Files provider can stall indefinitely. Keep Done available, serialize
// attempts across presentations, and leave the local outbox readable.
@MainActor
private final class OKFDelivery: ObservableObject {
    static let shared = OKFDelivery()
    @Published var working = false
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
    @State private var pending: [OKFQueue.Item] = []
    @State private var retry: UUID?
    @State private var choosing = false
    @ObservedObject private var delivery = OKFDelivery.shared
    @State private var notice: String?
    @State private var saved = false
    @Environment(\.scenePhase) private var phase
    @AppStorage("okf.browse.bookmark") private var bookmark = Data()
    @State private var browsing = false
    @State private var selected: String?
    @State private var snapshot: OKFInbox?
    @State private var destination: URL?
    @State private var folderError: String?

    private struct Query: Equatable {
        let bookmark: Data
        let selected: String?
        let active: Bool
    }

    var body: some View {
        NavigationStack {
            List {
                if let notice { Text(notice) }
                if mode == .save && delivery.working { ProgressView("Checking folder… You can close this sheet.") }
                if mode == .save {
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
                    Button("Choose Folder to Browse…") {
                        browsing = true
                        choosing = true
                    }
                    if !bookmark.isEmpty {
                        Button("Forget Folder") { resetFolder() }
                        if let folderError { Text(folderError) }
                        if let destination, let snapshot {
                            Text(destination.path).font(.caption)
                            if mode == .save {
                                Button("Save New Note Here") { send(destination, fromBrowser: true) }.disabled(saved)
                            }
                            if snapshot.names.isEmpty {
                                Text(mode == .review ? "No matching notes to review" : "No Markdown files")
                            }
                            ForEach(snapshot.names, id: \.self) { name in
                                Button {
                                    selectNote(name)
                                } label: {
                                    Label(name, systemImage: name.contains(".sync-conflict-")
                                          ? "exclamationmark.triangle" : "doc.text")
                                }
                                if selected == name, let preview = snapshot.preview {
                                    Text(verbatim: OKFInbox.hints(preview)).font(.caption)
                                    if let original = snapshot.original {
                                        DisclosureGroup("Source · \(original.name)") {
                                            Text(verbatim: original.text).textSelection(.enabled)
                                        }
                                    }
                                    Text(verbatim: preview).textSelection(.enabled)
                                    if mode == .save {
                                        Button("Save Current Draft as Separate Proposal") {
                                            send(destination, fromBrowser: true, source: name)
                                        }.disabled(saved)
                                    }
                                }
                            }
                        }
                    }
                } header: {
                    Text(mode == .save ? "Live Inbox" : "Collection folder")
                } footer: {
                    Text("Choose a local folder such as SyncUp’s Inbox. Dashtext remembers it and checks for changes while this sheet is active. A warning marks a possible conflict. Only UTF-8 notes up to 64 KiB can be previewed.")
                }
                if mode == .save && !pending.isEmpty {
                    Section("Pending notes") {
                        ForEach(pending) { item in
                            Button { choose(item.id) } label: {
                                VStack(alignment: .leading) {
                                    Text(item.text.prefix(80)).lineLimit(1)
                                    Text("Retry in \((item.folder as NSString).lastPathComponent)…")
                                        .font(.caption)
                                    Text(item.filename).font(.caption2).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
            }
            .disabled(mode == .save && delivery.working)
            .navigationTitle(mode.rawValue)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if mode == .save { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            }

            .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
                switch result {
                case .success(let folder):
                    if browsing { remember(folder) } else { send(folder) }
                case .failure(let error): notice = error.localizedDescription
                }
            }
            .onChange(of: bookmark) {
                selected = nil
                snapshot = nil
                destination = nil
                folderError = nil
            }
            .task(id: Query(bookmark: bookmark, selected: selected, active: phase == .active)) {
                guard phase == .active, !bookmark.isEmpty else { return }
                await observe(bookmark, name: selected)
            }
            .task(id: delivery.working) { if mode == .save && !delivery.working { await refresh() } }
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
        if let old = snapshot { snapshot = OKFInbox(names: old.names, preview: nil) }
    }

    private func resetFolder() {
        bookmark = Data()
        destination = nil
        selected = nil
        snapshot = nil
        folderError = nil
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
            resetFolder()
            bookmark = data
        } catch { notice = error.localizedDescription }
    }

    private func observe(_ data: Data, name: String?) async {
        let review = mode == .review
        await OKFInbox.observe {
            var stale = false
            let url = try URL(resolvingBookmarkData: data, options: [],
                relativeTo: nil, bookmarkDataIsStale: &stale)
            guard !stale, url.startAccessingSecurityScopedResource() else {
                throw OKFQueue.Failure.denied
            }
            defer { url.stopAccessingSecurityScopedResource() }
            return (url, try OKFInbox.read(url, selected: name, review: review))
        } update: { result in
            switch result {
            case .success(let (url, next)):
                if destination != url { destination = url }
                if snapshot != next { snapshot = next }
                if folderError != nil { folderError = nil }
            case .failure(let error):
                destination = nil
                snapshot = nil
                folderError = error.localizedDescription
            }
        }
    }

    private func send(_ folder: URL, fromBrowser: Bool = false, source: String? = nil) {
        guard mode == .save, !delivery.working else { return }
        delivery.working = true
        notice = nil
        Task { @MainActor in
            defer { delivery.working = false }
            do {
                let itemID: UUID
                if let retry, !fromBrowser { itemID = retry }
                else {
                    itemID = try await Task.detached { [text] in
                        try OKFQueue.local().enqueue(text, for: folder, source: source).id
                    }.value
                    saved = true
                }
                try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                    DispatchQueue.global(qos: .utility).async {
                        continuation.resume(with: Result { try OKFQueue.local().retry(itemID, in: folder) })
                    }
                }
                notice = "Saved and verified in the folder. Peer delivery is unconfirmed."
            } catch {
                notice = (saved || (!fromBrowser && retry != nil) ? "Still pending. " : "") + error.localizedDescription
            }
        }
    }

    private func refresh() async {
        do { pending = try await Task.detached { try OKFQueue.local().pending() }.value }
        catch { notice = error.localizedDescription }
    }
}
