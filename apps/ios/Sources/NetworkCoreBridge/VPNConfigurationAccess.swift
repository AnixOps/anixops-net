import Foundation

/// Which paths may create or start the app's VPN configuration while a removal is pending (after "移除 VPN 配置"
/// and until the user connects again). Every path that can write or start the tunnel asks here, so the rule is one
/// table that the tests cover row by row instead of a guard repeated at each call site.
public enum VPNConfigurationEntry: CaseIterable, Sendable {
    /// The user turns the connection on (the switch, Retry, `anixops://connect`, the agent's `connect`).
    case manualConnect
    /// The user joins a mesh network by hand while the VPN is off.
    case explicitMeshJoin
    /// The user imports one node: it lives only in the VPN configuration, so the import saves it.
    case singleNodeImport
    /// The user imports a subscription: the groups are kept, the configuration only follows when one exists.
    case subscriptionImport
    /// A subscription refresh saves the selected node into the configuration.
    case subscriptionRefresh
    /// 启动后自动连接.
    case launchAutoConnect
    /// 内核意外退出时自动恢复.
    case crashRecovery
    /// An automatic connect that has no more specific entry (`toggle(automatic: true)`).
    case automaticConnect
    /// The 30-minute fastest-node pick.
    case autoFastest
    /// A node switch the app makes by itself.
    case autoNodeSelect
    /// A mesh join the saved networks ask for, without the user pressing join.
    case automaticMeshJoin
    /// The restart after a stale copy of the configuration in the extension.
    case staleCopyRestart
    /// The macOS start after the user allowed the System Extension.
    case systemExtensionApproval
    /// A start from the widget or Control Center on iOS: its receipt satisfies the gate.
    case widgetStart
    /// A start from System Settings on macOS: seeing the stamped profile connect satisfies the gate.
    case systemSettingsStart

    /// Started by the app without the user's direct request.
    public var isAutomatic: Bool {
        switch self {
        case .launchAutoConnect, .crashRecovery, .automaticConnect, .autoFastest, .autoNodeSelect, .automaticMeshJoin,
             .staleCopyRestart, .systemExtensionApproval, .subscriptionRefresh:
            return true
        case .manualConnect, .explicitMeshJoin, .singleNodeImport, .subscriptionImport, .widgetStart, .systemSettingsStart:
            return false
        }
    }
}

public enum VPNConfigurationAccess {
    /// Whether the path may start the tunnel (or save the profile it starts) now.
    public static func mayStart(_ entry: VPNConfigurationEntry, removalPending: Bool) -> Bool {
        switch entry {
        case .manualConnect, .explicitMeshJoin, .widgetStart, .systemSettingsStart:
            // The user's own start. It never needs the gate open: it opens it (see `clearsRemoval`).
            return true
        case .singleNodeImport, .subscriptionImport, .subscriptionRefresh:
            // These save a profile but never start the tunnel by themselves.
            return false
        default:
            return !removalPending
        }
    }

    /// Whether the path may add a new VPN configuration to the system when none exists.
    public static func mayCreateProfile(_ entry: VPNConfigurationEntry, removalPending: Bool) -> Bool {
        switch entry {
        case .singleNodeImport:
            // The node exists only in the configuration, so an explicit import saves it even before Connect.
            return true
        case .manualConnect, .explicitMeshJoin:
            // The connect clears the removal before it saves, so the profile it needs may be created.
            return true
        case .widgetStart, .systemSettingsStart:
            // Those start a configuration that exists; they never create one.
            return false
        default:
            return !removalPending
        }
    }

    /// Whether the path may write to a configuration that exists (the node, the mode, the keys).
    public static func maySaveProfile(_ entry: VPNConfigurationEntry, removalPending: Bool, hasConfiguration: Bool) -> Bool {
        mayCreateProfile(entry, removalPending: removalPending) || hasConfiguration
    }

    /// Whether the path ends the pending removal at once, as the connect that the user asked for.
    public static func clearsRemoval(_ entry: VPNConfigurationEntry) -> Bool {
        switch entry {
        case .manualConnect, .explicitMeshJoin:
            return true
        default:
            return false
        }
    }
}
