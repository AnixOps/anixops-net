import Foundation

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
    private static let requiresConnectKey = "settings.vpnConfigurationRequiresConnect"

    public static func requiresExplicitConnect(in defaults: UserDefaults = .standard) -> Bool {
        defaults.bool(forKey: requiresConnectKey)
    }

    public static func requireExplicitConnect(in defaults: UserDefaults = .standard) {
        defaults.set(true, forKey: requiresConnectKey)
    }

    /// Called when the queued connect is about to run, so a queued automatic connect cannot undo removal.
    public static func beginConnect(automatic: Bool, in defaults: UserDefaults = .standard) -> Bool {
        if automatic {
            return !requiresExplicitConnect(in: defaults)
        }
        defaults.removeObject(forKey: requiresConnectKey)
        return true
    }

    /// Attempts every removal even when an individual operation fails. The fresh list is authoritative:
    /// another process may already have removed a configuration, or the system may have refused a removal.
    @MainActor
    public static func removeAll<Configuration>(
        load: () async throws -> [Configuration],
        remove: (Configuration) async throws -> Void
    ) async throws -> [Configuration] {
        for configuration in try await load() {
            try? await remove(configuration)
        }
        return try await load()
    }
}
