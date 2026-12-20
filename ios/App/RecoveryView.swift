import SwiftUI
import UniformTypeIdentifiers

private actor Recovery {
    static let shared = Recovery()

    func daily() {
        do {
            let store = try SnapshotStore.local()
            if let last = try store.list().first(where: { !$0.safety }),
               (0..<86400).contains(Date().timeIntervalSince(last.date)),
               Calendar.current.isDateInToday(last.date) { return }
            // A fresh install initializes SQLite on its first Inbox read.
            // Never create a missing library in the background.
            guard FileManager.default.fileExists(atPath: try Library.snapshotSource().path) else { return }
            let bytes = try save()
            // The encrypted destination reports its own status independently.
            try? EncryptedBackup.publishIfEnabled(bytes)
        } catch {
            UserDefaults.standard.set(error.localizedDescription, forKey: "snapshotFailure")
        }
    }

    func save() throws -> Data {
        let bytes = try SnapshotStore.local().save(source: Library.snapshotSource())
        UserDefaults.standard.removeObject(forKey: "snapshotFailure")
        return bytes
    }

    func list() throws -> [Snapshot] {
        var items = try SnapshotStore.local().list()
        let parent = try Library.recoveryDirectory()
        for url in try FileManager.default.contentsOfDirectory(at: parent,
                                                              includingPropertiesForKeys: [.creationDateKey])
            where url.lastPathComponent.hasPrefix("library-before-v") && url.pathExtension == "db" {
            if let date = try url.resourceValues(forKeys: [.creationDateKey]).creationDate {
                items.append(Snapshot(url: url, date: date))
            }
        }
        return items.sorted { $0.date > $1.date }
    }

    func preview(_ data: Data) throws -> BackupPreview {
        try SnapshotStore.local().preview(data)
    }

    func read(_ url: URL, external: Bool = false) throws -> BackupPreview {
        let scoped = external && url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        return try preview(Data(contentsOf: url))
    }

    func restore(_ item: BackupPreview) throws {
        try SnapshotStore.local().restore(item)
    }
}

struct DailySnapshots: ViewModifier {
    @Environment(\.scenePhase) private var phase

    func body(content: Content) -> some View {
        content.task(id: phase) {
            guard phase == .active else { return }
            while !Task.isCancelled {
                await Recovery.shared.daily()
                do { try await Task.sleep(for: .seconds(3600)) } catch { return }
            }
        }
    }
}

struct RecoveryView: View {
    @AppStorage("snapshotFailure") private var failure = ""
    @AppStorage("automaticDraftSync") private var automatic = false
    @State private var items = [Snapshot]()
    @State private var selected: BackupPreview?
    @State private var message: String?
    @State private var importing = false
    @State private var busy = false
    @State private var confirming = false
    private let recovery = Recovery.shared

    var body: some View {
        Form {
            Section {
                if busy { ProgressView() }
                if !failure.isEmpty { Text(failure).foregroundStyle(.red) }
                if let message { Text(message) }
                Button("Back Up Now") {
                    run {
                        _ = try await recovery.save()
                        message = "Local backup verified."
                    }
                }
                Button("Preview Library from Files…") { importing = true }
            } header: { Text("On this iPhone") } footer: {
                Text("Dashtext verifies a local copy each active day and keeps seven daily and four weekly copies. Deleting the app removes these backups. Only open trusted library files.")
            }

            EncryptedBackupSection(export: {
                let data = try await recovery.save()
                items = try await recovery.list()
                return data
            }, imported: { data in run { selected = try await recovery.preview(data) } })

            Section("Recovery points") {
                ForEach(items) { item in
                    Button {
                        run { selected = try await recovery.read(item.url) }
                    } label: {
                        VStack(alignment: .leading) {
                            Text(item.date.formatted(date: .abbreviated, time: .standard))
                            Text(item.safety ? "Before restore" :
                                    item.url.pathExtension == "db" ? "Before migration" : "Verified when saved")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        .disabled(busy)
        .interactiveDismissDisabled(busy)
        .navigationBarBackButtonHidden(busy)
        .navigationTitle("Backups & Recovery")
        .task { run {} }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.data]) { result in
            run { selected = try await recovery.read(result.get(), external: true) }
        }
        .sheet(item: $selected) { item in
            NavigationStack {
                Form {
                    Section("Verified backup") { Text(item.description) }
                    Section {
                        Button("Restore…", role: .destructive) { confirming = true }
                    } footer: {
                        Text("Replaces the library and unfinished capture after saving a safety copy of the current library. Pending items merge. Automatic sync stays off until you enable it again.")
                    }
                }
                .navigationTitle("Preview Backup")
                .toolbar { Button("Cancel") { selected = nil } }
                .confirmationDialog("Replace your library?", isPresented: $confirming, titleVisibility: .visible) {
                    Button("Replace Library", role: .destructive) {
                        selected = nil
                        automatic = false
                        run {
                            try await recovery.restore(item)
                            message = "Library restored. Automatic sync is off."
                        }
                    }
                }
            }
        }
    }

    private func run(_ action: @escaping @MainActor () async throws -> Void) {
        guard !busy else { return }
        busy = true
        message = nil
        Task { @MainActor in
            defer { busy = false }
            do { try await action() } catch { message = error.localizedDescription }
            do { items = try await recovery.list() } catch { message = error.localizedDescription }
        }
    }
}
