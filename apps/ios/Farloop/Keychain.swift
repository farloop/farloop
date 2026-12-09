import Foundation
import Security

/// The engine's saved state, kept as one Keychain item.
///
/// It holds this phone's private key and its pairings, so it is readable only while the
/// phone is unlocked and never leaves this device (no iCloud Keychain, no backup to
/// another phone).
enum Keychain {
    enum Loaded {
        case value(String)
        /// Nothing was ever stored: this is a new phone.
        case nothing
        /// The Keychain refused. Starting as a new phone here would overwrite the pairings.
        case failed(OSStatus)
    }

    private static let item: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "dev.farloop.ios",
        kSecAttrAccount as String: "phone",
    ]

    static func load() -> Loaded {
        var query = item
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        switch status {
        case errSecSuccess:
            guard let data = found as? Data, let text = String(data: data, encoding: .utf8) else { return .failed(errSecDecode) }
            return .value(text)
        case errSecItemNotFound:
            return .nothing
        default:
            return .failed(status)
        }
    }

    @discardableResult
    static func store(_ text: String) -> OSStatus {
        let data = Data(text.utf8)
        let protection = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let update: [String: Any] = [kSecValueData as String: data, kSecAttrAccessible as String: protection]
        let status = SecItemUpdate(item as CFDictionary, update as CFDictionary)
        guard status == errSecItemNotFound else { return status }
        var add = item
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = protection
        return SecItemAdd(add as CFDictionary, nil)
    }
}
