import Foundation
import NetworkCoreBridge
import NetworkExtension
import UserNotifications
import os
import Security

extension PacketTunnelProvider {
    /// The engine config of a start: the subscription and local rules (`withRouting` already applied by
    /// `withSubscriptionRules`), then the mode, DNS, destination rewrites, QUIC blocking and the rule set cache.
    static func assemble(_ base: ReloadBase, routing config: EmbeddedRuntimeConfig) -> EmbeddedRuntimeConfig {
        let assembled = config.withMode(base.mode).withDns(base.dns).withRedirects(base.redirects)
            .withBlockQuic(base.blockQuic).withRuleSetCache(ruleSetCachePath())
        return base.anxLicense.map { assembled.withAnxLicense($0) } ?? assembled
    }

    /// Where the engine keeps the remote rule sets' last good downloads between starts: a folder in the
    /// extension's own Application Support, as for the script store. Only the extension reads it, and on macOS the
    /// tunnel may run as a root System Extension that has no access to the user's app group container. The lists
    /// are downloaded again when lost, so the folder is left out of backups. Nil (no cache) when it cannot be made.
    private static func ruleSetCachePath() -> String? {
        guard var url = try? FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("rule-sets", isDirectory: true)
        else {
            return nil
        }
        do {
            try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        } catch {
            return nil
        }
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)
        return url.path
    }

    /// Where a mesh network that picks its own address keeps it between starts: a folder in the extension's own
    /// Application Support (only the extension runs the engine), closed to everyone else (mode 0700, which the engine
    /// requires) and left out of backups, so a restored device does not reuse an address a peer now holds. Nil when it
    /// cannot be made: the network then has no address of its own.
    static func meshStatePath() -> String? {
        guard var url = try? FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("mesh-state", isDirectory: true)
        else {
            return nil
        }
        do {
            try FileManager.default.createDirectory(
                at: url, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700]
            )
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: url.path)
        } catch {
            return nil
        }
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)
        return url.path
    }

    /// Builds the config a start with `value` (new local rules) would run. When only its rule lines differ from the
    /// running config, swaps them into the engine in place (`reload_rules`, a double-buffered swap that keeps every
    /// open connection); otherwise, or when the engine refuses them, answers `restart` so the app restarts the
    /// tunnel as before.
    func reloadLocalRules(_ value: Data) -> Data? {
        func answer(_ reply: RuntimeControl.ReloadAnswer) -> Data? {
            try? JSONEncoder().encode(reply)
        }
        guard let session, let base = reloadBase, let running = runningConfig else {
            return answer(.init(reloaded: false, restart: true))
        }
        // On the node library this start read (`ReloadBase.nodeLibrary`): new nodes or picks saved since are not
        // what the engine runs, and a pick made since is kept by the engine across the swap.
        let next = Self.assemble(
            base,
            routing: withSubscriptionRules(
                base.config, localRules: LocalRules.fromProfileValue(value), dns: base.dns, library: base.nodeLibrary
            )
        )
        guard let rules = running.reloadableRules(to: next) else {
            events.record("local rules changed beyond the rule lines: restart")
            return answer(.init(reloaded: false, restart: true))
        }
        // The same size check as at start: a swap is refused by nothing, so a config the engine could not have
        // started with restarts instead, and the start says what it left out.
        if (try? EngineBudget.encoded(next.withoutMitm())) == nil {
            events.record("local rules over the config budget: restart")
            return answer(.init(reloaded: false, restart: true))
        }
        if rules == running.routing?.rules {
            runningConfig = next
            routingState.droppedRuleSets = droppedRuleSets
            return answer(.init(reloaded: true, rules: rules.count))
        }
        let reply = session.control(RuntimeControl.reloadRules(rules, dryRun: false).request)
        guard let done = RuntimeControl.decode(RuntimeControl.ReloadAnswer.self, from: reply), done.reloaded else {
            let code = RuntimeControl.decode(RuntimeControl.ReloadAnswer.self, from: reply)?.error?.code ?? "unavailable"
            events.record("rules reload refused (\(code)): restart")
            return answer(.init(reloaded: false, error: RuntimeControl.decode(RuntimeControl.ReloadAnswer.self, from: reply)?.error, restart: true))
        }
        runningConfig = next
        routingState.droppedRuleSets = droppedRuleSets
        events.record("rules reloaded in place, \(rules.count) rules, generation \(done.generation ?? 0)")
        return reply
    }

    /// Adds the subscription's rules and groups from `library` (the node library the start read from the Keychain or
    /// the start secrets), with the user's local rules in front; a node list without subscription rules gets the
    /// local rules, then everything else through the selected node. They are an extra like HTTPS decryption: without
    /// a readable library the selected node carries all traffic, and the reason goes to the diagnostics.
    func withSubscriptionRules(
        _ config: EmbeddedRuntimeConfig,
        localRules: LocalRules,
        dns: DnsSettings?,
        library: Result<String?, Error>
    ) -> EmbeddedRuntimeConfig {
        droppedRuleSets = []
        do {
            guard let value = try library.get(),
                  let build = try NodeLibrary.fromKeychainValue(value).routingBuild(
                      localRules: localRules, dnsRuleSets: dns?.ruleSetNames ?? []
                  )
            else {
                events.record("subscription rules off: no node list")
                return config
            }
            let routing = build.routing
            droppedRuleSets = build.droppedRuleSets
            events.record("subscription rules on, \(routing.outbounds.count) nodes, \(routing.rules.count) rules, \(routing.groups.count) groups")
            if !build.droppedRuleSets.isEmpty {
                events.record("rule sets over the engine's \(NodeLibrary.maxRuleSets): \(build.droppedRuleSets.count) left out")
            }
            return config.withRouting(routing)
        } catch let failure as NodeSecretStore.Failure {
            events.record("subscription rules off: node list unavailable (keychain status \(failure.status))")
        } catch {
            events.record("subscription rules off: node list is malformed")
        }
        return config
    }

    /// Gives each ANX outbound the key and license of its node's subscription origin (anx spec §2.4.1), once some
    /// subscription offered ANX licensing. Each origin's license goes to its own file in the extension's container,
    /// which the outbound reads at each connection. Without a license state there is nothing and the config stays
    /// unchanged; a node without an origin, or whose origin offers no license, gets nothing, never another origin's.
    func anxLicenseFields(library snapshot: Result<String?, Error>) -> OutboundLicenses? {
        guard let value = startSecrets?.anxLicense ?? (try? NodeSecretStore.value(account: AnxLicense.keychainAccount)),
              let state = try? AnxLicense.fromKeychainValue(value),
              state.offered,
              let directory = try? FileManager.default
                  .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        else {
            return nil
        }
        let licenses = state.writeLicenseFiles(in: directory)
        if licenses.failures > 0 {
            events.record("anx license not written")
        }
        let fieldsByOrigin = licenses.fieldsByOrigin
        let written = licenses.written
        // The single license file of versions before 2026-11-19.
        try? FileManager.default.removeItem(at: directory.appendingPathComponent("anx-license.cert"))
        // The same copy of the library the routing is built from.
        let library = (try? snapshot.get()).flatMap { try? NodeLibrary.fromKeychainValue($0) }
        events.record("anx licenses \(written) of \(fieldsByOrigin.count) origins")
        return OutboundLicenses(fieldsByOrigin: fieldsByOrigin, nodes: library?.nodes ?? [])
    }
}
