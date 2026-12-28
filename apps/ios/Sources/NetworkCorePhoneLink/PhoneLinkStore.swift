import Foundation
import Security

/// Where the phone's identity (certificate and private key) is kept.
public protocol PhoneLinkSecretStore: Sendable {
    /// The identity JSON saved before, or nil.
    func identity() throws -> String?
    func saveIdentity(_ identity: String) throws
}

/// The Keychain of the app alone: this device only, never synced or restored to another one. The items are in the
/// app's own access group (its application identifier), not in the group the extensions share. A build without a
/// signing team (CI) has no prefix and uses the default group.
public struct PhoneLinkKeychain: PhoneLinkSecretStore {
    /// Info.plist key holding `$(AppIdentifierPrefix)` in the app target.
    public static let prefixInfoKey = "AnixOpsAppKeychainPrefix"
    static let service = "networkcore.phone-link"
    static let account = "identity"

    private let accessGroup: String?

    public init(bundle: Bundle = .main) {
        let prefix = bundle.object(forInfoDictionaryKey: Self.prefixInfoKey) as? String ?? ""
        if prefix.isEmpty {
            accessGroup = nil
        } else {
            accessGroup = bundle.bundleIdentifier.map { prefix + $0 }
        }
    }

    private var item: [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: Self.account,
        ]
        if let accessGroup {
            query[kSecAttrAccessGroup as String] = accessGroup
        }
        return query
    }

    public func identity() throws -> String? {
        var query = item
        query[kSecReturnData as String] = true
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess, let data = result as? Data, let value = String(data: data, encoding: .utf8)
        else {
            throw PhoneLinkError.keychain(status)
        }
        return value
    }

    public func saveIdentity(_ identity: String) throws {
        SecItemDelete(item as CFDictionary)
        var attributes = item
        attributes[kSecValueData as String] = Data(identity.utf8)
        attributes[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = SecItemAdd(attributes as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw PhoneLinkError.keychain(status)
        }
    }
}

/// The switch, the paired computers and the port, in the app's preferences.
struct PhoneLinkSettings {
    static let enabledKey = "phoneLink.enabled"
    static let portKey = "phoneLink.port"
    static let computersKey = "phoneLink.computers"

    let defaults: UserDefaults

    var enabled: Bool {
        get { defaults.bool(forKey: Self.enabledKey) }
        nonmutating set { defaults.set(newValue, forKey: Self.enabledKey) }
    }

    /// Where the phone listens: chosen at the first pairing and told to each computer then. 0: none yet.
    var port: UInt16 {
        get { UInt16(exactly: defaults.integer(forKey: Self.portKey)) ?? 0 }
        nonmutating set { defaults.set(Int(newValue), forKey: Self.portKey) }
    }

    var computers: [PhoneLinkComputer] {
        get {
            defaults.data(forKey: Self.computersKey)
                .flatMap { try? JSONDecoder().decode([PhoneLinkComputer].self, from: $0) } ?? []
        }
        nonmutating set {
            if let data = try? JSONEncoder().encode(newValue) {
                defaults.set(data, forKey: Self.computersKey)
            }
        }
    }
}
