import SwiftUI
import UIKit

// iOS 17 TextEditor does not expose its selection. Keep the native selection,
// marked text, autocorrection, paste menu and undo manager in one UITextView.
struct MarkdownInput: UIViewRepresentable {
    @Binding var text: String
    let session: WritingSession
    @Environment(\.isEnabled) private var enabled

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.keyboardDismissMode = .interactive
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.accessibilityLabel = "Markdown text"
        view.text = text
        view.selectedRange = NSRange(location: text.utf16.count, length: 0)
        session.view = view
        session.text = $text
        view.delegate = session
        DispatchQueue.main.async { [weak view] in view?.becomeFirstResponder() }
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        // Never reset text during a SwiftUI redraw. That loses IME composition.
        if view.isEditable != enabled { view.isEditable = enabled }
    }
}

@MainActor
final class WritingSession: NSObject, UITextViewDelegate, ObservableObject {
    @Published private(set) var hasSelection = false

    func textViewDidChangeSelection(_ textView: UITextView) {
        let selected = textView.selectedRange.length > 0
        if hasSelection != selected { hasSelection = selected }
    }

    weak var view: UITextView?
    var text: Binding<String>?

    func textViewDidChange(_ textView: UITextView) {
        text?.wrappedValue = textView.text
    }

    func apply(_ style: MarkdownStyle) {
        guard let view, view.isEditable, view.markedTextRange == nil else { return }
        let edit = style.edit(view.text as NSString, selection: view.selectedRange)
        guard let start = view.position(from: view.beginningOfDocument, offset: edit.range.location),
              let end = view.position(from: start, offset: edit.range.length),
              let range = view.textRange(from: start, to: end) else { return }
        view.becomeFirstResponder()
        view.replace(range, withText: edit.text)
        view.selectedRange = edit.selection
        view.scrollRangeToVisible(edit.selection)
        text?.wrappedValue = view.text
    }
}

enum MarkdownStyle {
    case bold, italic, heading, task

    // UIKit selections use UTF-16 offsets, including for composed characters.
    func edit(_ source: NSString, selection: NSRange) -> (range: NSRange, text: String, selection: NSRange) {
        switch self {
        case .bold, .italic:
            let marker = self == .bold ? "**" : "_"
            let width = marker.utf16.count
            let text = source.substring(with: selection)
            let before = selection.location - width
            let after = NSMaxRange(selection)
            if before >= 0, after + width <= source.length,
               source.substring(with: NSRange(location: before, length: width)) == marker,
               source.substring(with: NSRange(location: after, length: width)) == marker {
                return (NSRange(location: before, length: selection.length + 2 * width),
                        text, NSRange(location: before, length: selection.length))
            }
            if selection.length >= 2 * width, text.hasPrefix(marker), text.hasSuffix(marker) {
                let inner = NSRange(location: selection.location + width, length: selection.length - 2 * width)
                return (selection, source.substring(with: inner),
                        NSRange(location: selection.location, length: inner.length))
            }
            return (selection, marker + text + marker,
                    NSRange(location: selection.location + width, length: selection.length))
        case .heading, .task:
            var start = 0
            var end = 0
            source.getLineStart(&start, end: nil, contentsEnd: &end, for: selection)
            let range = NSRange(location: start, length: end - start)
            let lines = source.substring(with: range)
            var result = ""
            var lineStart = lines.startIndex
            for index in lines.indices where lines[index].isNewline {
                result += format(lines[lineStart..<index]) + String(lines[index])
                lineStart = lines.index(after: index)
            }
            result += format(lines[lineStart...])
            let length = result.utf16.count
            let cursor = max(start, selection.location + length - range.length)
            return (range, result, selection.length == 0
                    ? NSRange(location: cursor, length: 0)
                    : NSRange(location: start, length: length))
        }
    }

    private func format(_ line: Substring) -> String {
        let indent = line.prefix { $0 == " " || $0 == "\t" || $0 == ">" }
        let body = String(line.dropFirst(indent.count))
        if self == .heading {
            let marks = body.prefix { $0 == "#" }
            let title = body.dropFirst(marks.count)
            if (1...6).contains(marks.count), title.first == " " {
                return String(indent) + String(title.dropFirst())
            }
            return String(indent) + "# " + body
        }
        guard let marker = body.range(of: #"^([-+*]|[0-9]{1,9}[.)])[ \t]+"#, options: .regularExpression) else {
            return String(indent) + "- [ ] " + body
        }
        let prefix = String(indent) + String(body[marker])
        let rest = body[marker.upperBound...]
        if rest.count == 3 || rest.dropFirst(3).first?.isWhitespace == true {
            if rest.hasPrefix("[ ]") { return prefix + "[x]" + String(rest.dropFirst(3)) }
            if rest.hasPrefix("[x]") || rest.hasPrefix("[X]") { return prefix + "[ ]" + String(rest.dropFirst(3)) }
        }
        return prefix + "[ ] " + String(rest)
    }
}
