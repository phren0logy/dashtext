import SwiftUI

@main
struct DashtextApp: App {
    var body: some Scene {
        WindowGroup { InboxView() }
    }
}

struct InboxView: View {
    @State private var inbox: Inbox?
    @State private var editor: Document?
    @State private var problem: String?
    @State private var loading = false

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
                    if inbox.items.isEmpty && inbox.pending.isEmpty {
                        ContentUnavailableView("Your Inbox is empty", systemImage: "tray",
                                               description: Text("Capture a thought or start a Markdown note."))
                    } else {
                        List {
                            if !inbox.pending.isEmpty {
                                Button { editor = .capture(inbox.pending) } label: {
                                    Label("Resume capture", systemImage: "pencil.line")
                                }
                            }
                            ForEach(inbox.items) { item in
                                Button { open(item.id) } label: {
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text(item.title).font(.headline).lineLimit(2)
                                        if !item.preview.isEmpty {
                                            Text(item.preview).lineLimit(2).foregroundStyle(.secondary)
                                        }
                                        Text(Date(timeIntervalSince1970: Double(item.modified) / 1000),
                                             style: .relative).font(.caption).foregroundStyle(.secondary)
                                    }
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .listStyle(.plain)
                    }
                } else {
                    ProgressView()
                }
            }
            .navigationTitle("Inbox")
            .safeAreaInset(edge: .bottom) {
                if let inbox, problem == nil {
                    Button { editor = .capture(inbox.pending) } label: {
                        Label(inbox.pending.isEmpty ? "Quick Capture" : "Continue Writing",
                              systemImage: "square.and.pencil")
                            .font(.headline).frame(maxWidth: .infinity).padding(.vertical, 6)
                    }
                    .keyboardShortcut("n").buttonStyle(.borderedProminent).padding()
                }
            }
            .disabled(loading)
            .onAppear(perform: reload)
            .sheet(item: $editor, onDismiss: reload) { Editor(document: $0) }
        }
    }

    private func reload() {
        loading = true
        problem = nil
        Library.request(["op": "inbox"], as: Inbox.self) { result in
            loading = false
            do { inbox = try result.get() } catch { problem = error.localizedDescription }
        }
    }

    private func open(_ id: String) {
        loading = true
        Library.request(["op": "open", "id": id], as: Document.self) { result in
            loading = false
            do { editor = try result.get() } catch { problem = error.localizedDescription }
        }
    }
}
