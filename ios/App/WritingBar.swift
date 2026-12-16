import SwiftUI

struct WritingBar: View {
    let session: WritingSession
    let dictate: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            tool("Heading", "textformat.size", .heading)
                .keyboardShortcut("h", modifiers: [.command, .option])
            tool("Bold", "bold", .bold).keyboardShortcut("b")
            tool("Italic", "italic", .italic).keyboardShortcut("i")
            tool("Toggle Task", "checklist", .task)
                .keyboardShortcut("x", modifiers: [.command, .shift])
            Spacer(minLength: 0)
            Button(action: dictate) {
                Image(systemName: "mic").frame(width: 44, height: 44)
            }
            .accessibilityLabel("Dictate")
            Button {
                session.view?.resignFirstResponder()
            } label: {
                Image(systemName: "keyboard.chevron.compact.down").frame(width: 44, height: 44)
            }
            .accessibilityLabel("Dismiss Keyboard")
        }
        .font(.body)
        .padding(.horizontal)
        .background(.bar)
    }

    private func tool(_ title: String, _ symbol: String, _ style: MarkdownStyle) -> some View {
        Button { session.apply(style) } label: {
            Image(systemName: symbol).frame(width: 44, height: 44)
        }
        .accessibilityLabel(title)
    }
}
