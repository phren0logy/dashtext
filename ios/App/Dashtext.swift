import SwiftUI

@main
struct DashtextApp: App {
    var body: some Scene {
        WindowGroup {
            TabView {
                InboxView().tabItem { Label("Inbox", systemImage: "tray") }
                OKFSheet(mode: .collections).tabItem { Label("Collections", systemImage: "folder") }
                OKFSheet(mode: .review).tabItem { Label("Review", systemImage: "eye") }
            }
            .modifier(DailySnapshots())
        }
    }
}

private enum FolderView: String, CaseIterable {
    case inbox, flagged, archive, all

    var title: String { self == .all ? "All Drafts" : rawValue.capitalized }
    var icon: String {
        switch self {
        case .inbox: "tray"
        case .flagged: "flag"
        case .archive: "archivebox"
        case .all: "doc.on.doc"
        }
    }
}

struct InboxView: View {
    @Environment(\.scenePhase) private var phase
    @State private var syncing = false
    @State private var settings = false
    @State private var inbox: Inbox?
    @State private var editor: Document?
    @State private var export: DraftExport?
    @State private var problem: String?
    @State private var loading = false
    @State private var tagging: Entry?
    @State private var scope = FolderView.inbox
    @State private var query = ""
    @State private var latest = UUID()

    var body: some View {
        NavigationStack {
            Group {
                if let problem {
                    ContentUnavailableView {
                        Label("Couldn’t load drafts", systemImage: "exclamationmark.triangle")
                    } description: {
                        Text(problem)
                    } actions: {
                        Button("Try Again", action: reload)
                    }
                } else if let inbox {
                    results(inbox)
                } else {
                    ProgressView()
                }
            }
            .navigationTitle(scope.title)
            .sheet(isPresented: $syncing, onDismiss: reload) { SyncView() }
            .sheet(isPresented: $settings, onDismiss: reload) { PhoneSettings() }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { settings = true } label: {
                        Label("Settings", systemImage: "gearshape")
                    }
                }
                if dashtext_sync_available() {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { syncing = true } label: {
                            Label("Draft Sync", systemImage: "arrow.triangle.2.circlepath")
                        }
                    }
                }
                ToolbarItem(placement: .topBarLeading) {
                    Menu {
                        Picker("Show drafts", selection: $scope) {
                            ForEach(FolderView.allCases, id: \.self) { folder in
                                Label(folder.title, systemImage: folder.icon).tag(folder)
                            }
                        }
                    } label: {
                        Label("Show drafts", systemImage: "folder")
                    }
                }
            }
            .searchable(text: $query, prompt: "Search text or tag:work")
            .task(id: query) {
                if !query.isEmpty {
                    do { try await Task.sleep(for: .milliseconds(180)) } catch { return }
                }
                reload()
            }
            .onReceive(NotificationCenter.default.publisher(for: .shortcutFinished)) { _ in reload() }
            .onChange(of: phase) { if phase == .active { reload() } }
            .onChange(of: scope) { reload() }
            .safeAreaInset(edge: .bottom) {
                if let inbox, problem == nil {
                    HStack {
                        SharedCaptureControls(pending: inbox.pending, loading: $loading,
                                              openDraft: { open($0) }) {
                            editor = .capture($0)
                        }
                        .labelStyle(.iconOnly)
                        Button { editor = .capture(inbox.pending) } label: {
                            Label(inbox.pending.isEmpty ? "Quick Capture" : "Continue Writing",
                                  systemImage: "square.and.pencil")
                                .font(.headline).frame(maxWidth: .infinity).padding(.vertical, 6)
                        }
                        .keyboardShortcut("n").buttonStyle(.borderedProminent)
                    }
                    .padding()
                    .disabled(loading)
                }
            }
            .confirmationDialog("Append shortcut text to your unfinished capture?", isPresented: Binding(
                get: { shortcutFile != nil }, set: { if !$0 { shortcutFile = nil } }
            ), presenting: shortcutFile) { file in
                Button("Append and Review") {
                    do {
                        let input = try String(contentsOf: file, encoding: .utf8)
                        acceptShortcut(file, SharedInbox.appending(input, to: inbox?.pending ?? ""))
                    } catch { problem = error.localizedDescription }
                }
                Button("Discard Shortcut Text", role: .destructive) {
                    do { try FileManager.default.removeItem(at: file) }
                    catch { problem = error.localizedDescription }
                }
                Button("Later", role: .cancel) {}
            }
            .sheet(item: $editor, onDismiss: reload) { Editor(document: $0) }
            .sheet(item: $export, onDismiss: reload) { DraftShareSheet(snapshot: $0) }
            .sheet(item: $tagging, onDismiss: reload) { TagSheet(item: $0) }
        }
        .automaticDraftSync(editing: editor != nil || tagging != nil || settings, onChange: reload)
    }

    @ViewBuilder
    private func results(_ inbox: Inbox) -> some View {
        let resume = !inbox.pending.isEmpty && query.isEmpty && scope == .inbox
        if inbox.items.isEmpty && !resume {
            if !query.isEmpty {
                ContentUnavailableView.search(text: query)
            } else if scope == .inbox {
                ContentUnavailableView("Your Inbox is empty", systemImage: "tray",
                                       description: Text("Capture a thought or start a Markdown note."))
            } else {
                ContentUnavailableView("No drafts here", systemImage: scope.icon)
            }
        } else {
            List {
                if resume {
                    Button { editor = .capture(inbox.pending) } label: {
                        Label("Resume capture", systemImage: "pencil.line")
                    }
                }
                ForEach(inbox.items) { item in
                    Button { open(item.id) } label: { DraftRow(item: item) }
                        .buttonStyle(.plain)
                        .contextMenu {
                            ShareDraftMenu(selection: nil) { format in
                                open(item.id, sharing: format)
                            }
                            flagButton(item)
                            tagButton(item)
                            moveButton(item)
                        }
                        .swipeActions(edge: .leading) { flagButton(item).tint(.orange) }
                        .swipeActions(edge: .trailing) {
                            moveButton(item).tint(.indigo)
                            tagButton(item).tint(.teal)
                        }
                }
            }
            .listStyle(.plain)
            .disabled(loading)
        }
    }

    private func flagButton(_ item: Entry) -> some View {
        Button { organize(item, action: item.flagged ? "unflag" : "flag") } label: {
            Label(item.flagged ? "Unflag" : "Flag", systemImage: item.flagged ? "flag.slash" : "flag")
        }
    }

    private func tagButton(_ item: Entry) -> some View {
        Button { tagging = item } label: { Label("Tags…", systemImage: "tag") }
    }

    private func moveButton(_ item: Entry) -> some View {
        Button { organize(item, action: item.archived ? "unarchive" : "archive") } label: {
            Label(item.archived ? "Move to Inbox" : "Archive", systemImage: item.archived ? "tray" : "archivebox")
        }
    }

    private func organize(_ item: Entry, action: String) {
        loading = true
        Library.request(["op": "organize", "action": action, "id": item.id], as: Acknowledged.self) { result in
            loading = false
            switch result {
            case .success: reload()
            case .failure(let error): problem = error.localizedDescription
            }
        }
    }

    private func reload() {
        let token = UUID()
        latest = token
        problem = nil
        Library.request(["op": "inbox", "scope": scope.rawValue, "query": query], as: Inbox.self) { result in
            guard latest == token else { return }
            do {
                let updated = try result.get()
                inbox = updated
                if phase == .active && editor == nil && export == nil && tagging == nil && !syncing && !settings && !loading {
                    try reviewShortcut(updated)
                }
            } catch { problem = error.localizedDescription }
        }
    }

    private func reviewShortcut(_ current: Inbox) throws {
        guard let file = try SharedInbox.shortcutQueue().pending().first else { return }
        let text = try String(contentsOf: file, encoding: .utf8)
        guard current.pending.isEmpty else {
            shortcutFile = file
            return
        }
        acceptShortcut(file, text)
    }

    @State private var shortcutFile: URL?

    private func acceptShortcut(_ file: URL, _ text: String) {
        loading = true
        Library.request(["op": "stash", "text": text], as: Acknowledged.self) { result in
            loading = false
            do {
                _ = try result.get()
                try FileManager.default.removeItem(at: file)
                editor = .capture(text)
            } catch { problem = error.localizedDescription }
        }
    }

    private func open(_ id: String, sharing format: DraftExport.Format? = nil) {
        loading = true
        Library.request(["op": "open", "id": id], as: Document.self) { result in
            loading = false
            do {
                let document = try result.get()
                if let format { export = DraftExport(text: document.text, format: format) }
                else { editor = document }
            } catch { problem = error.localizedDescription }
        }
    }
}

private struct DraftRow: View {
    let item: Entry

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(item.title).font(.headline).lineLimit(2)
                if item.flagged {
                    Image(systemName: "flag.fill").foregroundStyle(.orange).accessibilityLabel("Flagged")
                }
                if item.archived {
                    Image(systemName: "archivebox").foregroundStyle(.secondary).accessibilityLabel("Archived")
                }
            }
            if !item.preview.isEmpty {
                Text(item.preview).lineLimit(2).foregroundStyle(.secondary)
            }
            if !item.tags.isEmpty {
                Text(item.tags.map { "#" + $0 }.joined(separator: "  ")).font(.caption).lineLimit(2)
            }
            Text(Date(timeIntervalSince1970: Double(item.modified) / 1000),
                 style: .relative).font(.caption).foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

private struct TagSheet: View {
    let item: Entry
    @Environment(\.dismiss) private var dismiss
    @State private var tags: String
    @State private var known: [String] = []
    @State private var saving = false
    @State private var problem: String?

    init(item: Entry) {
        self.item = item
        _tags = State(initialValue: item.tags.joined(separator: ", "))
    }

    var body: some View {
        NavigationStack {
            Form {
                Section("Separate tags with commas") {
                    TextField("work, travel", text: $tags, axis: .vertical)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .accessibilityIdentifier("draft-tags")
                }
                if let problem { Text(problem).foregroundStyle(.red) }
                if !known.isEmpty {
                    Section("Existing tags") {
                        let parts = tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
                        ForEach(known, id: \.self) { tag in
                            let selected = parts.contains { $0.lowercased() == tag }
                            Button {
                                let changed = selected ? parts.filter { $0.lowercased() != tag } : parts + [tag]
                                tags = changed.joined(separator: ", ")
                            } label: {
                                Label(tag, systemImage: selected ? "checkmark.circle.fill" : "circle")
                            }
                            .accessibilityValue(selected ? "Selected" : "Not selected")
                        }
                    }
                }
            }
            .navigationTitle("Tags")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", action: save).keyboardShortcut("s")
                }
            }
            .disabled(saving)
            .onAppear {
                Library.request(["op": "tags"], as: [String].self) { result in
                    do { known = try result.get() } catch { problem = error.localizedDescription }
                }
            }
        }
        .interactiveDismissDisabled(saving)
    }

    private func save() {
        guard !saving else { return }
        saving = true
        Library.request(["op": "retag", "id": item.id, "original": item.tags.joined(separator: ","),
                         "tags": tags], as: Acknowledged.self) { result in
            switch result {
            case .success: dismiss()
            case .failure(let error):
                saving = false
                problem = error.localizedDescription
            }
        }
    }
}
