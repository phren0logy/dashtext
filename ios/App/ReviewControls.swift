import SwiftUI

// Keep the status and the action bound to the exact comparison that was shown.
// Re-read both files through the same scoped folder before committing anything.
struct ReviewControls: View {
    let folder: URL
    let name: String
    let text: String
    let original: OKFInbox.Original
    @Binding var editor: Document?

    private struct Receipt: Decodable {
        let eligible: Bool
        let choice: String?
        let copy: Document?
    }

    @State private var receipt: Receipt?
    @State private var action: String?
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if receipt == nil && problem == nil { ProgressView("Checking review…") }
            if let problem { Text(problem) }
            if let receipt, receipt.eligible {
                if let choice = receipt.choice {
                    switch choice {
                    case "accept": Text("Accepted into Inbox on this device")
                    case "revise": Text("Flagged Inbox copy made for revision")
                    default: Text("Rejected on this device")
                    }
                    Button("Reopen review") { action = "reopen" }
                } else {
                    Text("Copies keep the original Markdown. Both files stay unchanged.")
                        .font(.caption)
                    Button("Accept into Inbox") { action = "accept" }
                    Button("Revise flagged copy") { action = "revise" }
                    Button("Reject locally") { action = "reject" }
                }
            }
        }
        .buttonStyle(.borderless)
        .disabled(action != nil)
        .task(id: action) { await request(action) }
    }

    @MainActor
    private func request(_ choice: String?) async {
        var fields = ["op": "review", "folder": folder.path, "name": name, "text": text,
                      "source": original.name, "original": original.text]
        if let choice {
            problem = nil
            let folder = folder
            let name = name
            let current = await Task.detached(priority: .userInitiated) { () -> OKFInbox? in
                guard folder.startAccessingSecurityScopedResource() else { return nil }
                defer { folder.stopAccessingSecurityScopedResource() }
                return try? OKFInbox.read(folder, selected: name, review: true)
            }.value
            guard !Task.isCancelled else { return }
            guard let current, let preview = current.preview, let source = current.original,
                  preview.utf8.elementsEqual(text.utf8),
                  source.name.utf8.elementsEqual(original.name.utf8),
                  source.text.utf8.elementsEqual(original.text.utf8) else {
                problem = "Comparison changed. Review again."
                action = nil
                return
            }
            fields["choice"] = choice
        }
        guard !Task.isCancelled else { return }
        let response: Result<Receipt, Error> = await withCheckedContinuation { continuation in
            Library.request(fields, as: Receipt.self) { continuation.resume(returning: $0) }
        }
        guard !Task.isCancelled else { return }
        do {
            let resolved = try response.get()
            receipt = resolved
            if let copy = resolved.copy { editor = copy }
        } catch { problem = error.localizedDescription }
        action = nil
    }
}
