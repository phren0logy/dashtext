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
    let text: String
    @Environment(\.dismiss) private var dismiss
    @State private var pending: [OKFQueue.Item] = []
    @State private var retry: UUID?
    @State private var choosing = false
    @ObservedObject private var delivery = OKFDelivery.shared
    @State private var notice: String?
    @State private var saved = false

    var body: some View {
        NavigationStack {
            List {
                if let notice { Text(notice) }
                if delivery.working { ProgressView("Checking folder… You can close this sheet.") }
                Section {
                    Button("Choose Inbox Folder…") { choose(nil) }.disabled(saved)
                } footer: {
                    Text("Choose the existing Inbox folder inside your OKF root. Save a new Markdown note with the entire draft. Your draft stays here. A private copy stays pending until the file is verified.")
                }
                if !pending.isEmpty {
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
            .disabled(delivery.working)
            .navigationTitle("Save OKF Note")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("Done") { dismiss() } }

            .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
                switch result {
                case .success(let folder): send(folder)
                case .failure(let error): notice = error.localizedDescription
                }
            }
            .task(id: delivery.working) { if !delivery.working { await refresh() } }
        }

    }

    private func choose(_ id: UUID?) {
        retry = id
        choosing = true
    }

    private func send(_ folder: URL) {
        guard !delivery.working else { return }
        delivery.working = true
        notice = nil
        Task { @MainActor in
            defer { delivery.working = false }
            do {
                let itemID: UUID
                if let retry { itemID = retry }
                else {
                    itemID = try await Task.detached { [text] in
                        try OKFQueue.local().enqueue(text, for: folder).id
                    }.value
                    saved = true
                }
                try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                    DispatchQueue.global(qos: .utility).async {
                        continuation.resume(with: Result { try OKFQueue.local().retry(itemID, in: folder) })
                    }
                }
                notice = "Note saved and verified."
            } catch {
                notice = (saved || retry != nil ? "Still pending. " : "") + error.localizedDescription
            }
        }
    }

    private func refresh() async {
        do { pending = try await Task.detached { try OKFQueue.local().pending() }.value }
        catch { notice = error.localizedDescription }
    }
}
