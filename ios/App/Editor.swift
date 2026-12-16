import SwiftUI

struct Editor: View {
    let document: Document
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @FocusState private var focused: Bool
    @State private var text: String
    @State private var busy = false
    @State private var problem: String?
    @State private var confirming = false
    @State private var recovery: Task<Void, Never>?

    init(document: Document) {
        self.document = document
        _text = State(initialValue: document.text)
    }

    private var capturing: Bool { document.id.isEmpty }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading) {
                if let problem {
                    Label(problem, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.red).padding(.horizontal)
                }
                TextEditor(text: $text)
                    .font(.body)
                    .accessibilityLabel("Markdown text")
                    .focused($focused)
                    .padding(.horizontal)
                    .scrollDismissesKeyboard(.interactively)
                    .onAppear { focused = true }
                    .onChange(of: text) { scheduleRecovery() }
                    .onChange(of: phase) {
                        if phase != .active && capturing && !busy {
                            recovery?.cancel()
                            stash()
                        }
                    }
            }
            .navigationTitle(capturing ? "Quick Capture" : "Edit Draft")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(capturing ? "Close" : "Cancel") {
                        if capturing {
                            finish(["op": "stash", "text": text], as: Acknowledged.self)
                        } else if text.utf8.elementsEqual(document.text.utf8) {
                            dismiss()
                        } else {
                            confirming = true
                        }
                    }
                    .confirmationDialog("Discard changes?", isPresented: $confirming) {
                        Button("Discard Changes", role: .destructive) { dismiss() }
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        let fields = capturing ? ["op": "capture", "text": text] :
                            ["op": "edit", "id": document.id, "hash": document.hash, "text": text]
                        finish(fields, as: Document.self)
                    }
                    .keyboardShortcut("s")
                    .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .disabled(busy)
        }
        .interactiveDismissDisabled()
    }

    private func scheduleRecovery() {
        guard capturing && !busy else { return }
        recovery?.cancel()
        recovery = Task { @MainActor in
            do { try await Task.sleep(for: .milliseconds(350)) } catch { return }
            guard !busy && !Task.isCancelled else { return }
            stash()
        }
    }

    private func stash() {
        Library.request(["op": "stash", "text": text], as: Acknowledged.self) { result in
            if case .failure(let error) = result { problem = error.localizedDescription }
        }
    }

    private func finish<T: Decodable>(_ fields: [String: String], as: T.Type) {
        guard !busy else { return }
        recovery?.cancel()
        busy = true
        Library.request(fields, as: T.self) { result in
            switch result {
            case .success: dismiss()
            case .failure(let error):
                busy = false
                problem = error.localizedDescription
                focused = true
            }
        }
    }
}
