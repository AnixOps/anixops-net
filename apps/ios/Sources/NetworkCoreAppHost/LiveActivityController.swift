import ActivityKit
import Foundation
import NetworkExtension

/// Keeps one Live Activity in step with the tunnel: started when the tunnel comes up while the app is open,
/// updated when the node or phase changes, ended when the app sees it go down or the user turns the setting off.
/// The activity's own disconnect button ends it at once (`StopTunnelActivityIntent`, in the app's process).
///
/// iOS only starts an activity from the foreground app, so a connection made from a widget or Control Center gets
/// its activity the next time the app opens. A stop the app does not see while suspended (Settings, Control Center,
/// the tunnel failing) ends the activity the next time the app runs: in front, or in a background refresh
/// (`sync(tunnel:)`). iOS ends an activity after 8 hours on its own; the next foreground launch starts a fresh one.
@MainActor
enum LiveActivityController {
    static let storageKey = "live-activity"

    /// The state the activity should be in, as the latest `sync` asked for it (nil: no activity). Only the newest ask is
    /// kept, so calls that arrive while the daemon is busy coalesce into one and run in order.
    private static var pending: TunnelActivityAttributes.ContentState??
    private static var worker: Task<Void, Never>?

    /// Asks for the activity to match the tunnel. Returns at once: the ActivityKit calls (`Activity.activities`,
    /// `ActivityAuthorizationInfo`, `Activity.request`) are synchronous requests to the Live Activity daemon, which a
    /// cold device or simulator starts on first use, so they never run on the main thread (a launch that was already
    /// connected used to wait for them before the first accessibility snapshot could be answered).
    static func sync(enabled: Bool, connection: NEVPNStatus, nodeName: String?, outboundKind: String?, connectedSince: Date?) {
        #if DEBUG
        // The demo's "connected" is made up and must not start a real system activity. One that outlives the process
        // makes liveactivitiesd reopen the app by itself, without launch arguments (run 46522064970: the UI test's
        // launch then adopted that argument-less process and found the user-agreement screen instead of the tab bar).
        if TunnelController.isDemo {
            return
        }
        #endif
        let state = enabled ? contentState(connection: connection, nodeName: nodeName, outboundKind: outboundKind, connectedSince: connectedSince) : nil
        pending = .some(state)
        guard worker == nil else {
            return
        }
        worker = Task { @MainActor in
            while let next = pending {
                pending = nil
                await Task.detached(priority: .utility) { await apply(next) }.value
            }
            worker = nil
        }
    }

    /// The background refresh's check (`NetworkCoreAppMain`): the app may run there without a window, so the setting
    /// is read from the defaults, and an activity the tunnel has left behind is ended before the app is suspended.
    /// Returns once the activity matches, so the system does not suspend the app halfway.
    static func sync(tunnel: TunnelController) async {
        let enabled = UserDefaults.standard.object(forKey: storageKey) as? Bool ?? true
        sync(
            enabled: enabled && tunnel.isConnected,
            connection: tunnel.connection,
            nodeName: tunnel.nodeName,
            outboundKind: tunnel.outboundKind,
            connectedSince: tunnel.connectedSince
        )
        await worker?.value
    }

    /// Brings the running activities to `state`; runs off the main thread, one at a time.
    private nonisolated static func apply(_ state: TunnelActivityAttributes.ContentState?) async {
        let running = Activity<TunnelActivityAttributes>.activities
        guard let state else {
            if !running.isEmpty {
                await TunnelActivities.endAll()
            }
            return
        }
        let content = ActivityContent(state: state, staleDate: nil)
        if let current = running.first {
            // Leftovers from an earlier launch, if any, would show twice.
            for extra in running.dropFirst() {
                await extra.end(nil, dismissalPolicy: .immediate)
            }
            if current.content.state != state {
                await current.update(content)
            }
            return
        }
        guard ActivityAuthorizationInfo().areActivitiesEnabled else {
            return
        }
        _ = try? Activity.request(attributes: TunnelActivityAttributes(), content: content, pushType: nil)
    }

    /// Nil while the tunnel is down or stopping, which ends the activity.
    private static func contentState(
        connection: NEVPNStatus,
        nodeName: String?,
        outboundKind: String?,
        connectedSince: Date?
    ) -> TunnelActivityAttributes.ContentState? {
        let phase: TunnelActivityAttributes.ContentState.Phase
        switch connection {
        case .connected:
            phase = .connected
        case .connecting:
            phase = .connecting
        case .reasserting:
            phase = .reasserting
        default:
            return nil
        }
        return TunnelActivityAttributes.ContentState(
            phase: phase,
            nodeName: nodeName,
            outboundKind: outboundKind,
            connectedSince: phase == .connected ? connectedSince : nil
        )
    }
}
