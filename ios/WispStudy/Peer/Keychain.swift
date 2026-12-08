import Foundation
import Security

/// The pairing as the phone keeps it: in the Keychain, readable after the first unlock and on this
/// device only (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`), never in a backup.
struct Pairing: Codable, Equatable, Sendable {
    var relay: URL
    /// The 32 bytes of the secret, base64url as the link carried them.
    var secret: String
    /// The computer's name, from the link and then from its `hello`.
    var name: String
    var pairedAt: Date
    /// The computer's own relay on the local network (step 5), from the link and then from its `hello`; nil when
    /// it runs none. A pairing kept by an earlier build has none.
    var near: URL? = nil

    var secretBytes: Data? { Base64URL.decode(secret) }
}

enum Keychain {
    private static let service = "com.wisp.study.ios"

    static func read(_ account: String) -> Data? {
        let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account, kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne]
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess else { return nil }
        return item as? Data
    }

    @discardableResult
    static func write(_ account: String, _ data: Data) -> Bool {
        let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account]
        let update: [CFString: Any] = [kSecValueData: data, kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]
        if SecItemUpdate(query as CFDictionary, update as CFDictionary) == errSecSuccess { return true }
        var add = query
        add.merge(update) { $1 }
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    static func delete(_ account: String) {
        let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account]
        SecItemDelete(query as CFDictionary)
    }

    static var pairing: Pairing? {
        get { read("pairing").flatMap { try? JSONDecoder().decode(Pairing.self, from: $0) } }
        set {
            if let newValue, let data = try? JSONEncoder().encode(newValue) { write("pairing", data) } else { delete("pairing") }
        }
    }

    /// This phone's id, made once: the computer answers only the device that said `hello` first.
    static var deviceId: String {
        if let data = read("device"), let id = String(data: data, encoding: .utf8), id.count == 32 { return id }
        let id = randomHex()
        write("device", Data(id.utf8))
        return id
    }
}
