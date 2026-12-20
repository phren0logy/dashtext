import SwiftUI

struct SharedCaptureControls: View {
    let pending: String
    @Binding var loading: Bool
    let openDraft: (String) -> Void
    let review: (String) -> Void
    @Environment(\.scenePhase) private var phase
    @State private var shares: [URL] = []
    @State private var incoming: Incoming?
    @State private var problem: String?

    private struct Incoming {
        let text: String
        let file: URL?
    }

    var body: some View {
        HStack {
            if let first = shares.first {
                Button {
                    do {
                        receive(try String(contentsOf: first, encoding: .utf8), file: first)
                    } catch {
                        problem = "Couldn’t read the shared text."
                    }
                } label: {
                    Label("Review shared text (\(shares.count))", systemImage: "tray.and.arrow.down")
                }
                .badge(shares.count)
            }
            PasteButton(payloadType: String.self) { strings in
                receive(strings.joined(separator: "\n"), file: nil)
            }
        }
        .task(id: phase) {
            guard phase == .active else { return }
            do {
                shares = try SharedInbox.current?.pending() ?? []
            } catch {
                problem = "Couldn’t check for shared text."
            }
        }
        .confirmationDialog("Save separately or append to your unfinished capture?", isPresented: Binding(
            get: { incoming != nil }, set: { if !$0 { incoming = nil } }
        ), presenting: incoming) { item in
            Button("Save as Separate Draft") { saveSeparately(item) }
            Button("Append and Review") { importText(item) }
            Button("Cancel", role: .cancel) {}
        } message: { item in
            Text(verbatim: String(item.text.prefix(180)))
        }
        .alert("Quick Capture", isPresented: Binding(
            get: { problem != nil }, set: { if !$0 { problem = nil } }
        )) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(problem ?? "")
        }
    }

    private func receive(_ text: String, file: URL?) {
        guard !loading else { return }
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            problem = "No text to review."
            return
        }
        let item = Incoming(text: text, file: file)
        if pending.isEmpty {
            importText(item)
        } else {
            incoming = item
        }
    }

    private func importText(_ item: Incoming) {
        guard !loading else { return }
        let combined = SharedInbox.appending(item.text, to: pending)
        loading = true
        Library.request(["op": "stash", "text": combined], as: Acknowledged.self) { result in
            loading = false
            switch result {
            case .failure(let error):
                problem = error.localizedDescription
            case .success:
                clearDelivered(item)
                review(combined)
            }
        }
    }

    private func saveSeparately(_ item: Incoming) {
        guard !loading else { return }
        loading = true
        Library.request(["op": "save", "text": item.text], as: Entry.self) { result in
            loading = false
            switch result {
            case .failure(let error):
                problem = error.localizedDescription
            case .success(let entry):
                clearDelivered(item)
                openDraft(entry.id)
            }
        }
    }

    // Clear only this handoff, and only after the library acknowledges the write.
    private func clearDelivered(_ item: Incoming) {
        guard let file = item.file else { return }
        do {
            try FileManager.default.removeItem(at: file)
            shares.removeAll { $0 == file }
        } catch {
            problem = "The text was saved, but the shared copy could not be cleared."
        }
    }
}
