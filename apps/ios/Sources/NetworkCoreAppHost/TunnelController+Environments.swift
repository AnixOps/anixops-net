import Foundation
import NetworkCoreBridge
import NetworkExtension

/// The destination rewrites and the test environments: saving them and putting their lines in the tunnel profile.
extension TunnelController {
    /// The profile value of the redirect lines as saved now; throws when either file cannot be read.
    static func savedRedirectsValue() throws -> Data? {
        let environments = try TestEnvironments.load(from: TestEnvironments.defaultURL)
        let standalone = try TrafficRedirects.load(from: TrafficRedirects.defaultURL)
        return try environments.profileValue(standalone: standalone)
    }

    /// Saves the destination rewrites and puts the enabled ones in the saved profile. A running tunnel reconnects to
    /// use them. A saved list that cannot be read is left as it is. Returns whether they were saved.
    @discardableResult
    func applyRedirects(_ next: TrafficRedirects) async -> Bool {
        do {
            let environments = try TestEnvironments.load(from: TestEnvironments.defaultURL)
            _ = try TrafficRedirects.load(from: TrafficRedirects.defaultURL)
            try environments.checkRoom(standalone: next)
            try next.save(to: TrafficRedirects.defaultURL)
        } catch let error as TrafficRedirectsError {
            message = error.message
            return false
        } catch {
            message = String(localized: "无法保存重定向")
            return false
        }
        redirects = next
        return await profileWrites.run { () async -> Bool in
            await writeRedirects(reconnect: false)
        }
    }

    /// Applies `change` to the environments as saved now and saves the result with its lines in the profile. A
    /// running tunnel reconnects when the lines change, or with `reconnect` in any case, which drops the open
    /// connections. A refusal throws and leaves the environments as they were.
    func changeEnvironments(
        reconnect: Bool = false, _ change: (TestEnvironments) throws -> TestEnvironments
    ) async throws {
        try await profileWrites.run { () async throws -> Void in
            let saved = try TestEnvironments.load(from: TestEnvironments.defaultURL)
            let standalone = try TrafficRedirects.load(from: TrafficRedirects.defaultURL)
            let next = try change(saved)
            try next.checkRoom(standalone: standalone)
            try next.save(to: TestEnvironments.defaultURL)
            environments = next
            redirects = standalone
            guard await writeRedirects(reconnect: reconnect) else {
                // The profile was not saved: the file goes back to what it says.
                try saved.save(to: TestEnvironments.defaultURL)
                environments = saved
                throw TestEnvironmentsError.notApplied
            }
        }
    }

    /// Why a change to the redirects or the environments was refused, as the pages show it.
    static func redirectFailureText(_ error: Error) -> String {
        switch error {
        case let error as TrafficRedirectsError:
            return error.message
        case let error as TestEnvironmentsError:
            return error.message
        default:
            return String(localized: "无法保存测试环境")
        }
    }

    /// Puts the lines as saved now into the saved profile; runs in `profileWrites`. False when that failed, with the
    /// reason in `message`.
    private func writeRedirects(reconnect: Bool) async -> Bool {
        let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
        do {
            // Read when this write's turn comes, so the last of quick edits is the one saved.
            let value = try Self.savedRedirectsValue()
            outcome = try await writeProfile { target in
                // Without a profile the next import picks them up.
                guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                    return false
                }
                var configuration = tunnelProtocol.providerConfiguration ?? [:]
                guard configuration[TunnelProfileKeys.redirects] as? Data != value else {
                    return false
                }
                if let value {
                    configuration[TunnelProfileKeys.redirects] = value
                } else {
                    configuration.removeValue(forKey: TunnelProfileKeys.redirects)
                }
                tunnelProtocol.providerConfiguration = configuration
                target.protocolConfiguration = tunnelProtocol
                return true
            }
        } catch {
            message = String(localized: "保存重定向到 VPN 配置失败") + Self.errorCode(error)
            refresh()
            return false
        }
        refresh()
        if outcome.isSaved || reconnect {
            restart()
        }
        return true
    }
}
