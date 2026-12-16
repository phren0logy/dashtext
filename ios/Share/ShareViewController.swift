import SwiftUI

final class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        let items = extensionContext?.inputItems as? [NSExtensionItem] ?? []
        let form = ShareForm(items: items) { [weak self] saved in
            if saved {
                self?.extensionContext?.completeRequest(returningItems: nil)
            } else {
                self?.extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
            }
        }
        let host = UIHostingController(rootView: form)
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
    }
}

private enum Destination {
    case inbox, append(ShareTarget), review

    var label: String {
        switch self {
        case .inbox: return "New Inbox draft"
        case .append(let draft): return "Append to \(draft.title)"
        case .review: return "Review later"
        }
    }

    var action: String {
        switch self {
        case .inbox: return "Save"
        case .append: return "Append"
        case .review: return "Queue"
        }
    }
}

private struct ShareForm: View {
    let items: [NSExtensionItem]
    let finish: (Bool) -> Void
    @State private var destination: Destination = .inbox
    @State private var choosing = false
    @State private var text = ""
    @State private var tags = ""
    @State private var flagged = false
    @State private var loading = true
    @State private var saving = false
    @State private var loadFailure: String?
    @State private var saveFailure: String?

    var body: some View {
        NavigationStack {
            Form {
                if loading {
                    ProgressView("Preparing shared text…")
                } else if let loadFailure {
                    Label(loadFailure, systemImage: "exclamationmark.triangle")
                } else {
                    TextEditor(text: $text)
                        .accessibilityLabel("Shared text")
                        .frame(minHeight: 120, maxHeight: 240)
                    Section {
                        destinationMenu
                        if case .inbox = destination {
                            TextField("Tags, separated by commas", text: $tags)
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled()
                            Toggle(isOn: $flagged) { Label("Flag", systemImage: "flag") }
                        }
                    } footer: {
                        if case .review = destination {
                            Text("Open Dashtext and tap the incoming tray to review this text in Quick Capture.")
                        }
                    }
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle("Dashtext")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { finish(false) }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if saving {
                        ProgressView("Saving…").labelsHidden()
                    } else {
                        Button(destination.action, action: submit)
                            .disabled(loading || loadFailure != nil || !text.contains { !$0.isWhitespace })
                    }
                }
            }
            .disabled(saving)
            .task { if loading { await load() } }
            .sheet(isPresented: $choosing) {
                DraftPicker { draft in
                    destination = .append(draft)
                    choosing = false
                }
            }
            .alert("Couldn’t save", isPresented: Binding(
                get: { saveFailure != nil }, set: { if !$0 { saveFailure = nil } }
            )) { Button("OK", role: .cancel) {} } message: { Text(saveFailure ?? "") }
        }
        .interactiveDismissDisabled(saving)
    }

    private var destinationMenu: some View {
        Menu {
            Button { destination = .inbox } label: { Label("New Inbox draft", systemImage: "tray") }
            Button { choosing = true } label: { Label("Append to draft…", systemImage: "doc.badge.plus") }
            Button { destination = .review } label: { Label("Review later", systemImage: "clock") }
        } label: {
            LabeledContent("Destination") {
                HStack {
                    Text(destination.label).lineLimit(2)
                    Image(systemName: "chevron.up.chevron.down").font(.caption)
                }
            }
        }
    }

    @MainActor private func load() async {
        defer { loading = false }
        guard SharedInbox.current != nil else {
            loadFailure = "Dashtext’s shared storage is unavailable."
            return
        }
        do {
            text = try await ShareImport.load(items)
        } catch {
            loadFailure = error.localizedDescription
        }
    }

    private func submit() {
        guard !saving else { return }
        saving = true
        Task { @MainActor in
            do {
                switch destination {
                case .inbox:
                    try await ShareLibrary.save(text, tags: tags, flagged: flagged)
                case .append(let draft):
                    try await ShareLibrary.append(text, to: draft.id)
                case .review:
                    guard let inbox = SharedInbox.current else {
                        saveFailure = "Dashtext’s shared storage is unavailable."
                        saving = false
                        return
                    }
                    try inbox.enqueue(text)
                }
                finish(true)
            } catch {
                saving = false
                saveFailure = error.localizedDescription
            }
        }
    }
}

private struct DraftPicker: View {
    let choose: (ShareTarget) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var loadedQuery: String?
    @State private var drafts: [ShareTarget] = []
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            List {
                if loadedQuery != query {
                    ProgressView("Finding drafts…")
                } else if let problem {
                    Label(problem, systemImage: "exclamationmark.triangle")
                } else if drafts.isEmpty {
                    Text(query.isEmpty ? "No drafts yet." : "No matching drafts.")
                } else {
                    Section(query.isEmpty ? "Recent" : "Results") {
                        ForEach(drafts, id: \.id) { draft in
                            Button { choose(draft) } label: {
                                VStack(alignment: .leading) {
                                    Text(draft.title).font(.headline).lineLimit(2)
                                    if !draft.preview.isEmpty {
                                        Text(draft.preview).lineLimit(2).foregroundStyle(.secondary)
                                    }
                                    Text(String(draft.id.suffix(8))).font(.caption.monospaced())
                                        .foregroundStyle(.secondary)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            .navigationTitle("Append to Draft")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
            .searchable(text: $query, prompt: "Search drafts")
            .task(id: query) { await search(query) }
        }
    }

    @MainActor private func search(_ term: String) async {
        do {
            if !term.isEmpty { try await Task.sleep(for: .milliseconds(180)) }
            let results = try await ShareLibrary.search(term)
            guard !Task.isCancelled && query == term else { return }
            drafts = results
            problem = nil
        } catch {
            guard !Task.isCancelled && query == term else { return }
            problem = error.localizedDescription
        }
        loadedQuery = term
    }
}
