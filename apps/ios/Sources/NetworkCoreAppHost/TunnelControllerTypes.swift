import Foundation
import NetworkCoreBridge

/// A delay test result for one node.
enum NodeLatency: Equatable, Sendable {
    case measuring
    case millis(Int)
    /// No HTTP answer within `NodeDelayFFI.timeoutMillis`.
    case timeout
    /// The node refused, the handshake failed or the answer was not HTTP.
    case failed
    /// The outbound cannot carry one HTTP request, for example WireGuard.
    case unsupported
}

/// What the import sheet shows before saving: no password, key or full server address.
struct ImportPreview: Equatable {
    /// `outboundKind` of a subscription link, which is only downloaded on import.
    static let subscriptionKind = "subscription"

    let name: String
    let outboundKind: String
    let maskedServer: String

    /// Keeps the first two and last four characters of a host so the user can recognize it in a screenshot-safe way.
    static func mask(_ host: String) -> String {
        guard host.count > 8 else {
            return "••••"
        }
        return "\(host.prefix(2))••••\(host.suffix(4))"
    }
}

struct ImportFailure: Error, Equatable {
    let message: String
}

/// Who started a subscription update, which decides what it may show and do to a running tunnel.
enum SubscriptionUpdateTrigger: Equatable {
    /// The user: an import, "Update now", pull to refresh, a notice's button, the command line. A failure shows a
    /// notice; a running tunnel reconnects when what it runs changed.
    case user
    /// The automatic update while the app runs (in front on iOS, any time on macOS). A failure only marks the group;
    /// a running tunnel reconnects when what it runs changed.
    case automatic
    /// The automatic update in the system's background refresh on iOS. A failure only marks the group; the app may be
    /// suspended right after, so a running tunnel is not stopped here but reconnects when the app is next in front
    /// (`TunnelController.reconnectIfPending()`).
    case background
}

/// A notice on the home screen: one plain sentence on what happened and what it means, the raw error behind it
/// for the curious (shown folded), and the actions that fix it.
struct AppNotice: Equatable {
    enum Action: Equatable, Hashable {
        /// Start the tunnel again.
        case retry
        /// Open the node picker.
        case chooseNode
        /// Download this subscription group again.
        case refreshSubscription(String)
        /// Open the import sheet.
        case importNode
        /// Let an engine node that stopped after repeated rejections dial again.
        case resumeNode(String)
    }

    var text: String
    var detail: String?
    var actions: [Action] = []
    /// What made it, so a status change can drop it once it no longer applies (`NoticeOrigin`).
    var origin: NoticeOrigin = .other
    var retryMeshStart = false

    static func meshSyncFailure(beforeStart: Bool) -> Self {
        if beforeStart {
            return Self(text: String(localized: "组网设置同步失败，连接未启动。请检查 VPN 配置后重试。"), origin: .tunnelStopped, retryMeshStart: true)
        }
        return Self(text: String(localized: "组网设置未能写入 VPN 配置。请在下次连接前检查 VPN 配置。"))
    }
}
