import SwiftUI

struct Editor: View {
    let document: Document
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @StateObject private var mic = Dictation()
    @StateObject private var session = WritingSession()
    @State private var export: DraftExport?
    @State private var restoreKeyboard = false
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
            VStack(alignment: .leading, spacing: 0) {
                if let problem {
                    Label(problem, systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.red).padding(.horizontal)
                }
                MarkdownInput(text: $text, session: session)
                    .allowsHitTesting(mic.stage == .idle)
                    .padding(.horizontal)
                    .onChange(of: text) { scheduleRecovery() }
                    .onChange(of: phase) {
                        if phase != .active && capturing && !busy {
                            recovery?.cancel()
                            stash()
                        }
                    }
                if mic.stage == .idle {
                    WritingBar(session: session) { mic.start(session) }
                } else {
                    HStack {
                        Button("Cancel") { mic.cancel() }
                        Spacer()
                        Text(mic.transcript.isEmpty ? micLabel : mic.transcript)
                            .lineLimit(3).accessibilityLabel(micLabel)
                        Spacer()
                        Button("Done") { mic.finish() }.disabled(mic.stage != .recording)
                    }
                    .padding().background(.bar)
                }
            }
            .navigationTitle(capturing ? "Quick Capture" : "Edit Draft")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if mic.stage == .idle {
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
                ToolbarItem(placement: .topBarTrailing) {
                    ShareDraftMenu(selection: session.hasSelection ? shareSelection : nil) { format in
                        guard let view = session.view, view.markedTextRange == nil else { return }
                        share(view.text, as: format)
                    }
                    .disabled(text.isEmpty)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        let fields = capturing ? ["op": "capture", "text": text] :
                            ["op": "edit", "id": document.id, "hash": document.hash, "text": text]
                        finish(fields, as: Document.self)
                    }
                    .keyboardShortcut("s")
                    .disabled(text.first(where: { !$0.isWhitespace }) == nil)
                }
                }
            }
            .disabled(busy)
        }
        .sheet(item: $export, onDismiss: {
            if restoreKeyboard { session.view?.becomeFirstResponder() }
        }) { DraftShareSheet(snapshot: $0) }
        .interactiveDismissDisabled()
        .onDisappear { recovery?.cancel(); mic.cancel() }
        .onChange(of: phase) {
            if phase == .background || (phase == .inactive && mic.stage != .requesting) { mic.cancel() }
        }
        .alert("Dictation", isPresented: Binding(
            get: { mic.error != nil }, set: { if !$0 { mic.error = nil } }
        )) { Button("OK", role: .cancel) {} } message: { Text(mic.error ?? "") }
    }

    private func shareSelection() {
        // A vanished selection must never fall back to sending the entire draft.
        guard let view = session.view, view.markedTextRange == nil,
              let range = view.selectedTextRange, !range.isEmpty,
              let selected = view.text(in: range) else { return }
        share(selected, as: .text)
    }

    private func share(_ value: String, as format: DraftExport.Format) {
        guard !value.isEmpty else { return }
        restoreKeyboard = session.view?.isFirstResponder == true
        export = DraftExport(text: value, format: format)
    }

    private var micLabel: String {
        switch mic.stage {
        case .requesting: return "Preparing…"
        case .recording: return "Listening…"
        case .finishing: return "Finishing…"
        case .idle: return ""
        }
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
                session.view?.becomeFirstResponder()
            }
        }
    }
}
