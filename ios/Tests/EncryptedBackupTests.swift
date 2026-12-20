import Foundation

@main
struct EncryptedBackupTests {
    static func main() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }

        let original = Data("Separate draft, tags and unfinished work".utf8)
        let key = EncryptedBackup.generate()
        precondition(key.count == 32)
        let saved = key.base64EncodedString()
        for _ in 0..<2 { try EncryptedBackup.write(original, key: key, folder: folder) }
        let files = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
        precondition(files.count == 2)
        let first = try Data(contentsOf: files[0])
        let second = try Data(contentsOf: files[1])
        precondition(first != second && first.range(of: original) == nil)
        let recovered = try EncryptedBackup.open(first, recoveryKey: saved + "\n")
        precondition(recovered == original)

        let wrong = EncryptedBackup.generate().base64EncodedString()
        precondition((try? EncryptedBackup.open(first, recoveryKey: wrong)) == nil)
        precondition((try? EncryptedBackup.open(first, recoveryKey: "invalid")) == nil)
        precondition((try? EncryptedBackup.open(first.dropLast(), recoveryKey: saved)) == nil)
        for index in [0, first.count / 2, first.count - 1] {
            var changed = first
            changed[index] ^= 1
            precondition((try? EncryptedBackup.open(changed, recoveryKey: saved)) == nil)
        }
        print("Verified encrypted snapshots, key recovery, wrong key and corruption handling")
    }
}
