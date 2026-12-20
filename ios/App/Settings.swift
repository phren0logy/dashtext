import AVFoundation
import Speech
import SwiftUI
import UIKit

enum DictationPreferences {
    static let punctuationKey = "dictationAutomaticPunctuation"

    static var automaticPunctuation: Bool {
        UserDefaults.standard.object(forKey: punctuationKey) as? Bool ?? true
    }
}

struct PhoneSettings: View {
    @Environment(\.dismiss) private var dismiss
    @AppStorage(DictationPreferences.punctuationKey) private var punctuation = true
    @AppStorage("hasConnectedToTailnet") private var connected = false
    @AppStorage("automaticDraftSync") private var automatic = false
    @State private var confirming = false
    @State private var syncing = false
    @State private var preparing = false
    @State private var backup: LibraryBackup?
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Dictation") {
                    Toggle("Automatic Punctuation", isOn: $punctuation)
                    NavigationLink("Microphone & Speech") { SpeechPermissions() }
                    NavigationLink("Set Up Wispr Flow") { WisprSetup() }
                }
                if dashtext_sync_available() {
                    Section {
                        Button("Draft Sync") { syncing = true }
                        Toggle("Automatic Sync", isOn: Binding(
                            get: { automatic && connected },
                            set: { enabled in
                                if enabled { confirming = true }
                                else { automatic = false }
                            }
                        ))
                        .disabled(!connected)
                    } footer: {
                        if connected {
                            Text("Sync when Dashtext opens, returns to the foreground or saves changes. Keep it open to finish.")
                        } else {
                            Text("Connect to Tailscale in Draft Sync before enabling automatic sync.")
                        }
                    }
                }
                Section {
                    NavigationLink("Backups & Recovery") { RecoveryView() }
                    if preparing {
                        ProgressView("Preparing backup…")
                    } else {
                        Button("Save Backup to Files…", action: prepareBackup)
                    }
                } footer: {
                    Text("This unencrypted copy includes your drafts, tags, history and unfinished capture. Choose a private location. Tailscale credentials stay on this device.")
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .sheet(isPresented: $syncing) { SyncView() }
            .sheet(item: $backup) { BackupPicker(backup: $0) }
            .confirmationDialog("Enable automatic sync?", isPresented: $confirming, titleVisibility: .visible) {
                Button("Enable Automatic Sync") { if connected { automatic = true } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("Exchange saved drafts, tags, history and deletions with all eligible online devices on your tailnet, including new ones. Other devices may relay copies.")
            }
            .alert("Couldn’t save backup", isPresented: Binding(
                get: { problem != nil }, set: { if !$0 { problem = nil } }
            )) {
                Button("OK") { problem = nil }
            } message: { Text(problem ?? "") }
        }
    }

    private func prepareBackup() {
        guard !preparing else { return }
        preparing = true
        do {
            let file = try LibraryBackup()
            Library.request(["op": "backup", "target": file.url.path], as: Acknowledged.self) { result in
                preparing = false
                switch result {
                case .success: backup = file
                case .failure(let error): problem = error.localizedDescription
                }
            }
        } catch {
            preparing = false
            problem = error.localizedDescription
        }
    }
}

// A new directory keeps the export isolated from the library and other exports.
// Retain it throughout the Files picker, including an interactive cancellation.
private final class LibraryBackup: Identifiable {
    let url: URL

    init() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(
            UUID().uuidString, isDirectory: true)
        url = directory.appendingPathComponent("Dashtext.db")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false,
            attributes: [.protectionKey: FileProtectionType.complete])
    }

    deinit {
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
}

private struct BackupPicker: UIViewControllerRepresentable {
    let backup: LibraryBackup

    func makeUIViewController(context: Context) -> UIDocumentPickerViewController {
        UIDocumentPickerViewController(forExporting: [backup.url], asCopy: true)
    }

    func updateUIViewController(_ controller: UIDocumentPickerViewController, context: Context) {}
}

private struct SpeechPermissions: View {
    @Environment(\.scenePhase) private var phase
    @Environment(\.openURL) private var openURL
    @State private var microphone = AVAudioApplication.shared.recordPermission
    @State private var speech = SFSpeechRecognizer.authorizationStatus()

    var body: some View {
        Form {
            Section {
                LabeledContent("Microphone", value: microphoneStatus)
                LabeledContent("Speech Recognition", value: speechStatus)
                if let settings = URL(string: UIApplication.openSettingsURLString) {
                    Button("Open iPhone Settings") { openURL(settings) }
                }
            } footer: {
                Text("Tap the microphone in a draft to request access. Dashtext uses Apple’s on-device recognition for your current language. It doesn’t save recordings.")
            }
        }
        .navigationTitle("Microphone & Speech")
        .onChange(of: phase) {
            if phase == .active {
                microphone = AVAudioApplication.shared.recordPermission
                speech = SFSpeechRecognizer.authorizationStatus()
            }
        }
    }

    private var microphoneStatus: String {
        switch microphone {
        case .granted: "Allowed"
        case .denied: "Denied"
        case .undetermined: "Not requested"
        @unknown default: "Unknown"
        }
    }

    private var speechStatus: String {
        switch speech {
        case .authorized: "Allowed"
        case .denied: "Denied"
        case .restricted: "Restricted"
        case .notDetermined: "Not requested"
        @unknown default: "Unknown"
        }
    }
}

private struct WisprSetup: View {
    var body: some View {
        List {
            Section {
                Text("Set up Wispr Flow and enable Live Activities. In Shortcuts, create a shortcut called Dictate to Dashtext.")
                Text("1. Add Wispr Flow’s Quick Dictation to Clipboard action.")
                Text("2. Add If and check whether the dictation result has any value.")
                Text("3. Inside If, add Review in Dashtext or Save to Dashtext. Pass the dictation result directly as Text.")
                Text("Run the shortcut outside a text field or assign it to the Action Button.")
            } footer: {
                Text("Avoid reading the clipboard. It can contain unrelated text if you cancel.")
            }
            Section {
                Link("Wispr Flow setup guide", destination: URL(string: "https://docs.wisprflow.ai/articles/1986921789-how-to-set-up-flow-shortcuts-for-iphone")!)
            } footer: {
                Text("Wispr handles audio under its own settings. Dashtext’s microphone still uses Apple dictation.")
            }
        }
        .navigationTitle("Wispr Flow")
    }
}
