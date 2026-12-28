#if os(iOS)
import Foundation
import NetworkCoreBridge
import NetworkCorePhoneLink
import SwiftUI

/// Answers a paired computer (docs/mcp-mobile.md) from the app's own tunnel controller; actions run the same code as
/// the window's commands (`TunnelController+AgentActions.swift`).
extension TunnelController: PhoneLinkHost {
    var phoneLinkConnected: Bool {
        connection == .connected || connection == .reasserting
    }

    func phoneLinkStatus() -> PhoneLinkStatus {
        PhoneLinkStatus(
            connected: phoneLinkConnected,
            mode: mode,
            subscription: subscriptions.active?.name,
            node: runsDirectProfile ? nil : nodeName,
            takeover: takeover
        )
    }

    func phoneLinkNodes() -> [PhoneLinkNodeGroup] {
        PhoneLinkNodeGroup.list(subscriptions) { group, node in
            guard case let .millis(value)? = latencies[Self.latencyKey(group: group, node: node)] else {
                return nil
            }
            return value
        }
    }

    func phoneLinkLogs() async -> [AgentLogLine]? {
        await agentDiagnostics()?.events.map { AgentLogLine($0) }
    }

    func phoneLinkEngine(_ request: Data) async -> Data? {
        await agentControl(request)
    }

    func phoneLinkCheck(_ action: AgentAction) -> String? {
        switch action {
        case let .selectNode(node, group):
            if case let .failure(failure) = commandResolveNode(node, group: group) {
                return failure.agentSentence
            }
            return nil
        case .setCapture, .clearCapture, .closeConnection:
            // What needs the engine is refused before the user is asked about it; it is away while reconnecting.
            return connection == .connected ? nil : "not_connected"
        default:
            return nil
        }
    }

    func phoneLinkTake(_ action: AgentAction) async -> String? {
        await agentTake(action)?.agentSentence
    }
}

extension PhoneLinkPhase {
    init(_ phase: ScenePhase) {
        switch phase {
        case .active:
            self = .active
        case .background:
            self = .background
        default:
            self = .inactive
        }
    }
}
#endif
