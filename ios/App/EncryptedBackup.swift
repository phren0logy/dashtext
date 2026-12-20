import CryptoKit
import Foundation
#if os(iOS)
import Security
import SwiftUI
import UniformTypeIdentifiers
#endif

enum EncryptedBackup {
    // One random 256-bit key per setup. The header identifies and authenticates
    // the envelope version. CryptoKit generates a new nonce for every snapshot.
    private static let header = Data("Dashtext encrypted backup v1\n".utf8)

    enum Failure: LocalizedError {
        case key, invalid, access, storage, verify
        var errorDescription: String? {
            switch self {
            case .key: return "Enter the complete Dashtext recovery key."
            case .invalid: return "Check the recovery key and file. This backup could not be authenticated."
            case .access: return "Choose the backup folder again in Files."
            case .storage: return "The recovery key is unavailable. Unlock the phone and try again."
            case .verify: return "Couldn’t verify the encrypted file. Check the destination and try again."
            }
        }
    }

    static func generate() -> Data {
        SymmetricKey(size: .bits256).withUnsafeBytes { Data($0) }
    }

    static func seal(_ data: Data, key: Data) throws -> Data {
        guard key.count == 32 else { throw Failure.key }
        let box = try AES.GCM.seal(data, using: SymmetricKey(data: key), authenticating: header)
        guard let combined = box.combined else { throw Failure.verify }
        return header + combined
    }

    static func open(_ file: Data, recoveryKey: String) throws -> Data {
        let text = recoveryKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let key = Data(base64Encoded: text), key.count == 32 else { throw Failure.key }
        guard file.starts(with: header) else { throw Failure.invalid }
        do {
            let box = try AES.GCM.SealedBox(combined: Data(file.dropFirst(header.count)))
            return try AES.GCM.open(box, using: SymmetricKey(data: key), authenticating: header)
        } catch { throw Failure.invalid }
    }

    static func write(_ data: Data, key: Data, folder: URL) throws {
        let file = folder.appendingPathComponent("Dashtext-\(UUID().uuidString).dashbackup")
        let encrypted = try seal(data, key: key)
        try encrypted.write(to: file, options: .withoutOverwriting)
        guard try Data(contentsOf: file) == encrypted else { throw Failure.verify }
    }

    #if os(iOS)
    static let folderName = "backup.encrypted.name"
    static let destination = "backup.encrypted.folder"
    static let lastWrite = "backup.encrypted.written"
    static let problem = "backup.encrypted.error"

    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "io.github.phren0logy.Dashtext.phone.backups",
         kSecAttrAccount as String: "recovery-v1"]
    }

    private static func key() throws -> Data {
        var request = query
        request[kSecReturnData as String] = true
        var value: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &value) == errSecSuccess,
              let bytes = value as? Data, bytes.count == 32 else { throw Failure.storage }
        return bytes
    }

    static func configure(_ folder: URL, newKey: Data?) throws {
        guard folder.startAccessingSecurityScopedResource() else { throw Failure.access }
        defer { folder.stopAccessingSecurityScopedResource() }
        let bookmark = try folder.bookmarkData(options: .minimalBookmark,
            includingResourceValuesForKeys: nil, relativeTo: nil)
        if let newKey {
            var request = query
            request[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            request[kSecValueData as String] = newKey
            let status = SecItemAdd(request as CFDictionary, nil)
            // A device-only key can outlive a deleted app. Replace only when
            // explicitly setting up a new destination with a confirmed key.
            if status == errSecDuplicateItem {
                guard SecItemUpdate(query as CFDictionary,
                    [kSecValueData as String: newKey] as CFDictionary) == errSecSuccess
                else { throw Failure.storage }
            } else if status != errSecSuccess { throw Failure.storage }
        }
        _ = try key()
        UserDefaults.standard.removeObject(forKey: lastWrite)
        UserDefaults.standard.set(folder.lastPathComponent, forKey: folderName)
        UserDefaults.standard.set(bookmark, forKey: destination)
    }

    static func disable() throws {
        UserDefaults.standard.removeObject(forKey: destination)
        UserDefaults.standard.removeObject(forKey: folderName)
        UserDefaults.standard.removeObject(forKey: lastWrite)
        UserDefaults.standard.removeObject(forKey: problem)
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw Failure.storage }
    }

    static func publishIfEnabled(_ data: Data) throws {
        let defaults = UserDefaults.standard
        guard let bookmark = defaults.data(forKey: destination), !bookmark.isEmpty else { return }
        do {
            var stale = false
            let folder = try URL(resolvingBookmarkData: bookmark, options: [],
                relativeTo: nil, bookmarkDataIsStale: &stale)
            guard !stale, folder.startAccessingSecurityScopedResource() else { throw Failure.access }
            defer { folder.stopAccessingSecurityScopedResource() }
            let secret = try key()
            guard defaults.data(forKey: destination) == bookmark else { return }
            try write(data, key: secret, folder: folder)
            if defaults.data(forKey: destination) == bookmark {
                defaults.set(Date().timeIntervalSince1970, forKey: lastWrite)
                defaults.removeObject(forKey: problem)
            }
        } catch {
            if defaults.data(forKey: destination) == bookmark {
                defaults.set(error.localizedDescription, forKey: problem)
            }
            throw error
        }
    }
    #endif
}

#if os(iOS)
struct EncryptedBackupSection: View {
    let export: () async throws -> Data
    let imported: (Data) -> Void

    init(export: @escaping () async throws -> Data, imported: @escaping (Data) -> Void) {
        self.export = export
        self.imported = imported
    }

    @AppStorage(EncryptedBackup.folderName) private var folderName = ""
    @AppStorage(EncryptedBackup.destination) private var bookmark = Data()
    @AppStorage(EncryptedBackup.lastWrite) private var written = 0.0
    @AppStorage(EncryptedBackup.problem) private var problem = ""
    @State private var newKey: Data?
    @State private var confirmation = ""
    @State private var recovery = ""
    @State private var picking = false
    @State private var restoring = false
    @State private var disabling = false
    @State private var busy = false
    @State private var failure: String?

    var body: some View {
        Section {
            if !bookmark.isEmpty {
                LabeledContent("Folder", value: folderName)
                if written > 0 {
                    Text("Verified in Files \(Date(timeIntervalSince1970: written).formatted())")
                } else {
                    Text("No verified copy in this folder yet.")
                }
                if !problem.isEmpty { Text(problem).foregroundStyle(.red) }
                Button("Back Up to Files Now") { send() }
                Button("Change Backup Folder…") { chooseFolder() }
                Button("Turn Off Encrypted Backups", role: .destructive) { disabling = true }
            } else if let newKey {
                Text("Save this recovery key in a password manager, separate from your backups. Losing it can make your files unreadable.")
                Text(newKey.base64EncodedString()).font(.body.monospaced())
                    .textSelection(.enabled).privacySensitive()
                keyField("Re-enter saved key", text: $confirmation)
                Button("Choose Backup Folder…") { chooseFolder() }
                    .disabled(confirmation.trimmingCharacters(in: .whitespacesAndNewlines) != newKey.base64EncodedString())
                Button("Cancel Setup") { reset() }
            } else {
                Button("Set Up Encrypted Backups") { newKey = EncryptedBackup.generate() }
            }
            keyField("Recovery key for import", text: $recovery)
            Button("Preview Encrypted Backup…") {
                restoring = true
                picking = true
            }.disabled(recovery.isEmpty)
            if busy { ProgressView() }
        } header: { Text("Encrypted Backups") } footer: {
            Text("Choose a synced or network folder in Files for an off-device copy. Each backup adds a file. Verify delivery and manage old copies in Files. The folder provider controls syncing.")
        }
        .disabled(busy)
        .fileImporter(isPresented: $picking, allowedContentTypes: restoring ? [.data] : [.folder]) { result in
            do {
                let url = try result.get()
                if restoring { preview(url) }
                else {
                    try EncryptedBackup.configure(url, newKey: newKey)
                    reset()
                    send()
                }
            } catch { failure = error.localizedDescription }
        }
        .confirmationDialog("Forget this device’s key? Keep your saved key to open previous files.",
                            isPresented: $disabling, titleVisibility: .visible) {
            Button("Turn Off and Forget Key", role: .destructive) {
                do { try EncryptedBackup.disable() }
                catch { failure = error.localizedDescription }
            }
        }
        .alert("Encrypted Backup", isPresented: Binding(get: { failure != nil },
                                                        set: { if !$0 { failure = nil } })) {
            Button("OK") { failure = nil }
        } message: { Text(failure ?? "") }
    }

    private func keyField(_ label: String, text: Binding<String>) -> some View {
        SecureField(label, text: text).textInputAutocapitalization(.never).autocorrectionDisabled()
    }

    private func reset() {
        newKey = nil
        confirmation = ""
    }

    private func chooseFolder() {
        restoring = false
        picking = true
    }

    private func send() {
        busy = true
        Task { @MainActor in
            defer { busy = false }
            do {
                let data = try await export()
                try await Task.detached { try EncryptedBackup.publishIfEnabled(data) }.value
            } catch { failure = error.localizedDescription }
        }
    }

    private func preview(_ url: URL) {
        busy = true
        let secret = recovery
        recovery = ""
        Task { @MainActor in
            defer { busy = false }
            do {
                let data = try await Task.detached {
                    guard url.startAccessingSecurityScopedResource() else { throw EncryptedBackup.Failure.access }
                    defer { url.stopAccessingSecurityScopedResource() }
                    return try EncryptedBackup.open(Data(contentsOf: url), recoveryKey: secret)
                }.value
                imported(data)
            } catch { failure = error.localizedDescription }
        }
    }
}
#endif
