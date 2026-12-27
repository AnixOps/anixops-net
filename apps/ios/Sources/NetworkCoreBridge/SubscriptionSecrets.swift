import Foundation

/// The two Keychain values the subscriptions live in: the groups the app reads at launch, and the active group's
/// library, which the tunnel extension reads at start. They are written together, so a write that fails leaves both
/// as they were rather than one new and one old.
public enum SubscriptionSecrets {
    /// Writes `groups` and their active library, removing the library when no group is active (an item that is not
    /// there is not a failure, `NodeSecretStore.delete(account:)`). On any failure the values read before are put
    /// back and the first error is thrown. Putting them back can fail too: the groups are the source of truth, and
    /// the next launch writes the library from them again.
    public static func write(
        _ groups: SubscriptionGroups,
        read: (String) throws -> String? = { try NodeSecretStore.value(account: $0) },
        save: (String, String) throws -> Void = { _ = try NodeSecretStore.save($0, account: $1) },
        delete: (String) throws -> Void = { try NodeSecretStore.delete(account: $0) }
    ) throws {
        let groupsValue = try groups.keychainValue()
        let libraryValue = try groups.activeLibrary()?.keychainValue()
        // An account that cannot be read is not put back: its old value is unknown.
        var previous: [(account: String, value: String?)] = []
        for account in [SubscriptionGroups.keychainAccount, NodeLibrary.keychainAccount] {
            do {
                let value = try read(account)
                previous.append((account: account, value: value))
            } catch {}
        }
        do {
            try save(groupsValue, SubscriptionGroups.keychainAccount)
            if let libraryValue {
                try save(libraryValue, NodeLibrary.keychainAccount)
            } else {
                try delete(NodeLibrary.keychainAccount)
            }
        } catch {
            for item in previous {
                if let value = item.value {
                    try? save(value, item.account)
                } else {
                    try? delete(item.account)
                }
            }
            throw error
        }
    }
}
