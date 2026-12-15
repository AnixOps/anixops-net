import Foundation
import NetworkCoreBridge
import NetworkExtension
import UserNotifications
import os
import Security

extension PacketTunnelProvider {
    /// Resets the engine's connections whenever the network under the tunnel changes (another Wi-Fi, Wi-Fi to
    /// cellular, back online), so the next flows dial on the new path instead of stalling on the old one.
    func watchPhysicalNetwork(_ session: EmbeddedRuntimeSession) {
        var recovery = NetworkRecovery()
        var reported: NetworkFacts??
        physicalNetwork.start { [weak self, weak session] key, facts in
            DispatchQueue.main.async { [weak self, weak session] in
                guard let self, let session, self.session === session else { return }
                // Report the first path too, before resetting connections so they use the updated network.
                if reported != .some(facts), facts != nil || reported != nil {
                    reported = .some(facts)
                    self.reportNetwork(facts, session: session)
                }
                guard let request = recovery.pathChanged(to: key) else { return }
                self.resetEngine(request, reason: "network change", session: session)
            }
        }
    }

    /// Asks the engine for the process, the source and the decision trace of each new connection, once after the start.
    /// They only live in memory and leave with a list or inspector request; an engine without the command answers
    /// `unsupported` and the pages simply show less.
    func enableConnectionDetails(_ session: EmbeddedRuntimeSession) {
        _ = session.control(RuntimeControl.setConnectionDetails(process: true, routeTrace: true).request)
    }

    /// Tells the engine the network under the tunnel for its `subnet` policy groups. Only the type is logged: the
    /// router and addresses identify the place.
    private func reportNetwork(_ facts: NetworkFacts?, session: EmbeddedRuntimeSession) {
        let answer = RuntimeControl.decode(
            RuntimeControl.NetworkSet.self, from: session.control(RuntimeControl.setNetwork(facts).request)
        )
        if let answer, answer.changed {
            events.record("network for subnet groups: \(facts?.kind ?? "unknown")")
        }
    }

    func resetEngine(_ request: RuntimeControl, reason: String, session: EmbeddedRuntimeSession) {
        let began = Date()
        let answer = RuntimeControl.decode(RuntimeControl.NetworkReset.self, from: session.control(request.request))
        let millis = Int(Date().timeIntervalSince(began) * 1000)
        if let answer {
            events.record("\(reason): reset \(answer.reset) sessions, closed \(answer.closed) connections in \(millis) ms")
        } else {
            events.record("\(reason): engine has no network reset")
        }
    }

    /// Lets the engine seal saved capture sessions: a folder in this extension's container and a key that never
    /// leaves this device (`CaptureSessionStorage.key()`: the Keychain on iOS, a root-only file on macOS, where the
    /// System Extension cannot use the data protection keychain). Without either the tunnel saves nothing on stop; the
    /// app's own copies of the live capture (`copy_capture`) need no storage here. Only fixed reasons and codes are
    /// logged, never the key.
    func setUpCaptureStorage(_ session: EmbeddedRuntimeSession) {
        do {
            if session.control(try CaptureSessionStorage.setupRequest().request) == nil {
                events.record("capture storage refused")
            }
        } catch let failure as NodeSecretStore.Failure {
            events.record("capture storage unavailable (keychain status \(failure.status))")
        } catch let failure as CaptureSessionKeyFile.Failure {
            switch failure {
            case .unreadable:
                events.record("capture storage unavailable: key file unreadable")
            case let .malformed(length):
                events.record("capture storage unavailable: key file holds \(length) bytes")
            case let .notWritten(code):
                events.record("capture storage unavailable: key file not written (errno \(code))")
            }
        } catch {
            events.record("capture storage unavailable")
        }
    }

    /// Capture lives in the engine's memory and ends with the tunnel. When it holds something, it is sealed into this
    /// run's session first (`save_capture` with `run`, 7 days), so disconnecting stops capture without losing what it
    /// caught. The app keeps copies of the run under the same session id while connected (`copyLiveCapture`); this
    /// seal is the complete one, and the app copies it at the next connect.
    func saveCaptureOnStop(_ session: EmbeddedRuntimeSession) {
        guard let status = RuntimeControl.decode(PacketCapture.Status.self, from: session.control(RuntimeControl.captureStatus.request)),
              status.connections > 0
        else {
            return
        }
        let answer = RuntimeControl.decode(
            PacketCapture.SavedAnswer.self,
            from: session.control(RuntimeControl.saveCapture(name: String(localized: "断开时自动保存"), run: true).request)
        )
        events.record(answer != nil ? "capture saved on stop, \(status.connections) connections" : "capture not saved on stop")
    }

    /// Tells the engine when the network under the tunnel changes (Wi-Fi to cellular, another Wi-Fi), for the
    /// plugins' `network-changed` scripts. The first path seen is the one the tunnel started on.
    func watchNetworkPath(_ session: EmbeddedRuntimeSession) {
        pathObservation?.invalidate()
        pathObservation = observe(\.defaultPath, options: [.initial, .new]) { [weak self, weak session] provider, _ in
            guard let path = provider.defaultPath, path.status == .satisfied else {
                return
            }
            DispatchQueue.main.async { [weak self, weak session] in
                guard let self, let session, self.session === session else { return }
                defer { self.lastPath = path }
                guard let last = self.lastPath, !path.isEqual(to: last) else {
                    return
                }
                self.events.record("network changed")
                self.scriptEvents.networkChanged()
            }
        }
    }

    func applyNotificationSettings(_ settings: NotificationSettings) {
        notificationSettings = settings
        scriptEvents.setPostsNotifications(settings.scripts)
        events.record("notifications scripts \(settings.scripts) connection \(settings.connection)")
    }

    /// Tells the user the tunnel stopped on its own (`NotificationSettings.notifiesStop`). Only on iOS: the macOS
    /// System Extension runs as root and cannot post, so the macOS app posts this from the stop error instead.
    func postStopNotification(_ reason: NEProviderStopReason) {
        #if os(iOS)
        guard notificationSettings.connection, startedAt != nil,
              NotificationSettings.notifiesStop(reasonCode: reason.rawValue)
        else {
            return
        }
        let content = UNMutableNotificationContent()
        content.title = String(localized: "AnixOps Net 已断开")
        content.body = String(localized: "节点无响应、被干扰，或网络已切换。请打开 App 重试或更换节点。")
        content.threadIdentifier = "connection"
        UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: "connection-stopped", content: content, trigger: nil)
        )
        #endif
    }
}
