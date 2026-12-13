import Foundation
#if canImport(NetworkExtension)
import NetworkExtension
#endif

/// The app's VPN configuration in the system settings, as the disconnected status line explains it. The platform
/// decision (`IosPlatformBridgeMapper`) reports both "not saved" and "turned off" as one developer diagnostic in
/// English; the user sees what to do instead, and the diagnostic stays in developer mode.
public enum TunnelProfileState: Equatable, Sendable {
    /// No configuration yet (or it was removed in Settings): the first connect saves it, and the system asks to add it.
    case missing
    /// Saved but turned off, usually because another VPN app was turned on: a connect turns it on again.
    case disabled
    case ready

    public static func of(hasConfiguration: Bool, isEnabled: Bool) -> TunnelProfileState {
        guard hasConfiguration else {
            return .missing
        }
        return isEnabled ? .ready : .disabled
    }

    /// What the status line says while disconnected, instead of the platform diagnostic.
    public enum OffHint: Equatable, Sendable {
        /// Connecting the first time asks to add the VPN configuration.
        case firstConnect
        /// Connecting turns the configuration on again.
        case reenable
    }

    /// Nil when the configuration is ready, and the usual "tap to connect" applies.
    public var offHint: OffHint? {
        switch self {
        case .missing:
            return .firstConnect
        case .disabled:
            return .reenable
        case .ready:
            return nil
        }
    }
}

public enum VPNConfigurationRemoval {
    public static func requiresExplicitConnect(in defaults: UserDefaults = .standard) -> Bool {
        connectGate(in: defaults).requiresExplicitConnect()
    }

    /// Publish only when a read verifies that all of the app's old VPN configurations are gone.
    public static func publishPendingSystemConnect() {
        connectGate().publishPendingSystemConnect()
    }

    /// Called when the queued connect is about to run, so a queued automatic connect cannot undo removal.
    public static func beginConnect(automatic: Bool, in defaults: UserDefaults = .standard) -> Bool {
        connectGate(in: defaults).beginConnect(automatic: automatic)
    }

    /// Capture before reading VPN preferences so an older request cannot clear a later removal.
    public static func pendingSystemConnect() -> String? {
        connectGate().pendingSystemConnect()
    }

    public static func acceptSystemConnect(for removal: String) {
        connectGate().acceptSystemConnect(for: removal)
    }

    /// A fresh VPN profile can record the current removal so a later system start can satisfy the gate.
    public static func stampProfile(_ configuration: inout [String: Any], previous: [String: Any]?, creating: Bool) {
        connectGate().stampProfile(&configuration, previous: previous, creating: creating)
    }

    #if canImport(NetworkExtension)
    public static func observeConnection(in configuration: [String: Any]?, status: NEVPNStatus) {
        connectGate().observeConnection(in: configuration, status: status)
    }
    #endif

    private static func connectGate(in defaults: UserDefaults = .standard) -> ConnectGate {
        // A separate defaults suite keeps its gate local.
        guard defaults === UserDefaults.standard else { return ConnectGate(defaults: defaults) }
        #if os(iOS)
        // The app and widget share Keychain access, while their standard defaults belong to separate processes.
        return ConnectGate(
            defaults: defaults,
            read: { try? NodeSecretStore.value(account: $0) },
            write: { account, value in _ = try? NodeSecretStore.save(value, account: account) },
            remove: { _ = try? NodeSecretStore.delete(account: $0) }
        )
        #else
        return ConnectGate(defaults: defaults)
        #endif
    }

    struct ConnectGate {
        private static let defaultsKey = "settings.vpnConfigurationRequiresConnect"
        private static let pendingAccount = "vpn-configuration-removal"
        private static let profileKey = "networkcore.vpn-configuration-removal"
        var defaults: UserDefaults
        var read: (String) -> String? = { _ in nil }
        var write: (String, String) -> Void = { _, _ in }
        var remove: (String) -> Void = { _ in }

        private var currentRemoval: String? {
            defaults.object(forKey: Self.defaultsKey) as? String
        }

        @MainActor
        func removeAll<Configuration>(
            load: () async throws -> [Configuration],
            prepare: (Bool) async -> Void = { _ in },
            remove: (Configuration) async throws -> Void,
            failed: (Error) -> Void = { _ in }
        ) async throws -> [Configuration] {
            let initial = try await load()
            if !initial.isEmpty {
                requireExplicitConnect()
                await prepare(true)
            }
            for configuration in initial {
                do { try await remove(configuration) } catch { failed(error) }
            }
            let remaining = try await load()
            if initial.isEmpty, remaining.isEmpty {
                requireExplicitConnect()
                await prepare(false)
            }
            return remaining
        }

        func requireExplicitConnect() {
            defaults.set(UUID().uuidString, forKey: Self.defaultsKey)
            updatePendingSystemConnect(nil)
        }

        func publishPendingSystemConnect() {
            guard let currentRemoval else { return }
            updatePendingSystemConnect(currentRemoval)
        }

        func requiresExplicitConnect() -> Bool {
            guard let removal = currentRemoval else { return false }
            guard read(receiptAccount(for: removal)) == removal else { return true }
            clear(removal)
            return false
        }

        func beginConnect(automatic: Bool) -> Bool {
            if automatic {
                return !requiresExplicitConnect()
            }
            clear(currentRemoval)
            return true
        }

        func pendingSystemConnect() -> String? {
            guard let removal = read(Self.pendingAccount), read(receiptAccount(for: removal)) != removal else {
                return nil
            }
            return removal
        }

        func acceptSystemConnect(for removal: String) {
            guard read(Self.pendingAccount) == removal else { return }
            // A delayed start has an account of its own and cannot overwrite a newer receipt.
            let account = receiptAccount(for: removal)
            write(account, removal)
            if read(Self.pendingAccount) != removal {
                remove(account)
            }
        }

        func stampProfile(_ configuration: inout [String: Any], previous: [String: Any]?, creating: Bool) {
            let previousRemoval = previous?[Self.profileKey] as? String
            if let removal = currentRemoval, creating || previousRemoval == removal {
                configuration[Self.profileKey] = removal
            } else {
                configuration.removeValue(forKey: Self.profileKey)
            }
        }

        #if canImport(NetworkExtension)
        func observeConnection(in configuration: [String: Any]?, status: NEVPNStatus) {
            guard status == .connecting || status == .connected,
                  let removal = currentRemoval,
                  configuration?[Self.profileKey] as? String == removal
            else {
                return
            }
            clear(removal)
        }
        #endif

        private func clear(_ removal: String?) {
            defaults.removeObject(forKey: Self.defaultsKey)
            guard let removal else { return }
            if read(Self.pendingAccount) == removal {
                remove(Self.pendingAccount)
            }
            remove(receiptAccount(for: removal))
        }

        private func updatePendingSystemConnect(_ removal: String?) {
            let previous = read(Self.pendingAccount)
            if let removal {
                write(Self.pendingAccount, removal)
            } else if previous != nil {
                remove(Self.pendingAccount)
            }
            if let previous, previous != removal {
                remove(receiptAccount(for: previous))
            }
        }

        private func receiptAccount(for removal: String) -> String {
            "vpn-configuration-start.\(removal)"
        }
    }

    /// Requiring an explicit connect starts when removal can proceed or absence has been verified.
    /// The fresh list reports anything left after attempting every removal. The preparation argument says
    /// whether there were any configurations to remove.
    @MainActor
    public static func removeAll<Configuration>(
        load: () async throws -> [Configuration],
        prepare: (Bool) async -> Void,
        remove: (Configuration) async throws -> Void,
        failed: (Error) -> Void = { _ in }
    ) async throws -> [Configuration] {
        try await connectGate().removeAll(load: load, prepare: prepare, remove: remove, failed: failed)
    }
}
