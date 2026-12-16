import SwiftUI
import UIKit

struct ShareDraftMenu: View {
    let selection: (() -> Void)?
    let share: (DraftExport.Format) -> Void

    var body: some View {
        Menu {
            if let selection {
                Button("Share Selection", systemImage: "text.cursor", action: selection)
            }
            Button("Share Text", systemImage: "text.alignleft") { share(.text) }
            Button("Share Markdown File", systemImage: "doc") { share(.markdown) }
            Button("Save OKF Note…", systemImage: "folder") { share(.okf) }
        } label: {
            Label("Share", systemImage: "square.and.arrow.up")
        }
    }
}

struct DraftShareSheet: View {
    let snapshot: DraftExport
    @Environment(\.dismiss) private var dismiss
    @State private var file: MarkdownAttachment?
    @State private var failed = false

    var body: some View {
        Group {
            if snapshot.format == .okf {
                OKFSheet(text: snapshot.text)
            } else if snapshot.format == .text {
                ActivitySheet(item: snapshot.text, attachment: nil)
            } else if let file {
                ActivitySheet(item: file.url, attachment: file)
            } else if failed {
                ContentUnavailableView {
                    Label("Couldn’t prepare Markdown", systemImage: "exclamationmark.triangle")
                } actions: {
                    Button("Close") { dismiss() }
                }
            } else {
                ProgressView("Preparing Markdown…")
                    .task { await prepare() }
            }
        }
    }

    private func prepare() async {
        do {
            let attachment = try await Task.detached(priority: .userInitiated) { [snapshot] in
                try MarkdownAttachment(snapshot)
            }.value
            if !Task.isCancelled { file = attachment }
        } catch {
            failed = true
        }
    }
}

private struct ActivitySheet: UIViewControllerRepresentable {
    let item: Any
    let attachment: MarkdownAttachment?

    func makeUIViewController(context: Context) -> UIActivityViewController {
        let controller = UIActivityViewController(activityItems: [item], applicationActivities: nil)
        controller.completionWithItemsHandler = { [attachment] _, _, _, _ in
            withExtendedLifetime(attachment) {}
        }
        return controller
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
