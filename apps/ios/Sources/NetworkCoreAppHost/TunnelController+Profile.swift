import Foundation
import NetworkCoreBridge
import NetworkExtension
import Observation
#if os(iOS)
import BackgroundTasks
import WidgetKit
#elseif os(macOS)
import AppKit
#endif

extension TunnelController {
    /// Saves `profile` as the tunnel profile; `routed` makes the extension follow the node library's rules. Runs in
    /// `profileWrites`.
    func save(
        _ requested: TunnelProfile, routed requestedRouted: Bool = false, importingSingleNode: Bool = false
    ) async -> Bool {
        let profileID = Self.profileID
        // Debug mode with the direct exit keeps the direct profile whichever node is picked or refreshed; the
        // picks are kept in the subscription groups for when the exit goes through a node. (Not `usesDirectExit`:
        // the first import is saved before its group is stored, while there are no nodes yet.)
        let direct = appMode == .debug && debugExit == .direct
        let profile = direct && !requested.isDirect
            ? TunnelProfile.direct(profileID: profileID, displayName: String(localized: "直连"))
            : requested
        let routed = requestedRouted && !profile.isDirect
        guard let providerBundleIdentifier = Self.tunnelBundleIdentifier() else {
            message = String(localized: "找不到隧道扩展")
            return false
        }

        let config: Data
        let interface: Data
        let keyReference: Data
        do {
            config = try profile.config.withoutSecret().encoded()
            interface = try profile.interface.encoded()
        } catch {
            message = String(localized: "无法生成隧道配置")
            return false
        }
        // Each save writes the key under a version of its own and the profile names that version
        // (`TunnelProfileKeys.nodeKeyVersion`). The profile in the system settings keeps reading its own key whatever
        // happens before the new profile is saved: a failure, or the app being stopped in between
        // (third-party review F05). Older versions are removed only once the new profile is saved.
        let keyValue: String
        let keyVersion = UUID().uuidString
        do {
            keyValue = try profile.config.secret.keychainValue()
            keyReference = try NodeSecretStore.save(keyValue, account: NodeSecretStore.versionedAccount(keyVersion))
        } catch {
            message = String(localized: "无法把节点密钥保存到钥匙串")
            return false
        }
        keyVersionsInFlight.insert(keyVersion)
        defer {
            keyVersionsInFlight.remove(keyVersion)
        }

        var providerConfiguration: [String: Any] = [
            TunnelProfileKeys.runtimeConfig: config,
            TunnelProfileKeys.tunnelInterface: interface,
            TunnelProfileKeys.nodeName: profile.displayName,
            TunnelProfileKeys.nodeKeyVersion: keyVersion,
        ]
        if routed {
            providerConfiguration[TunnelProfileKeys.routing] = true
        }
        if let value = try? dns.profileValue() {
            providerConfiguration[TunnelProfileKeys.dns] = value
        }
        if let value = try? redirects.profileValue() {
            providerConfiguration[TunnelProfileKeys.redirects] = value
        }
        if let value = Self.savedPluginRedirects() {
            providerConfiguration[TunnelProfileKeys.pluginRedirects] = value
        }
        if blockQuic {
            providerConfiguration[TunnelProfileKeys.blockQuic] = true
        }
        if MeshSupport.enabled, let names = MeshNetworkLibrary.savedNamesValue(MeshNetworkLibrary.load()) {
            providerConfiguration[TunnelProfileKeys.meshSavedNames] = names
        }
        if let value = MeshNetworkLibrary.gatedProfileValue(MeshNetworkLibrary.load()) {
            providerConfiguration[TunnelProfileKeys.meshNetworks] = value
            // A tunnel running for the mesh alone keeps doing so with the new node, until the user connects.
            if meshOnly {
                providerConfiguration[TunnelProfileKeys.meshOnly] = true
            }
        }
        Self.applyTakeover(takeover, exceptions: proxyExceptions, gateway: gateway, to: &providerConfiguration)
        if let value = try? localRules.profileValue() {
            providerConfiguration[TunnelProfileKeys.localRules] = value
        }
        providerConfiguration[TunnelProfileKeys.notifications] = AppNotifications.settings.profileValue
        Self.applyMitmRootFingerprint(Self.currentMitmRootFingerprint(), to: &providerConfiguration)
        do {
            try Self.savedMitmBundle(mappings: debugMappings).apply(to: &providerConfiguration)
        } catch {
            message = String(localized: "保存插件到 VPN 配置失败") + Self.errorCode(error)
            return false
        }

        // Saving the profile does not need the extension to be running, only connecting does. While macOS waits for
        // the user to allow it, the import goes on and the notice says what to do.
        guard await activateSystemExtension(allowPending: true) else {
            return false
        }
        // A node list without subscription rules keeps the rule mode of its local rules (`ProxyMode.forNewProfile`).
        let localRuleList = library != nil && library?.routing == nil
        // A stale save can replay on an existing profile. Only the factory's new manager receives a new marker.
        var created: NETunnelProviderManager?
        let create: (() -> NETunnelProviderManager)? = VPNConfigurationAccess.mayCreateProfile(
            importingSingleNode ? .singleNodeImport : .subscriptionRefresh, removalPending: requiresExplicitVPNConnect
        ) ? {
            let target = NETunnelProviderManager()
            created = target
            return target
        } : nil
        let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
        do {
            outcome = try await writeProfile(create: create) { target in
                // The mode and On Demand stay as saved now, whoever set them: the app, Shortcuts, Control Center,
                // the widget, the Live Activity or Settings.
                let previous = (target.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration
                var configuration = providerConfiguration
                configuration[TunnelProfileKeys.mode] = ProxyMode.forNewProfile(
                    current: ProxyMode.saved(in: previous),
                    routed: routed,
                    direct: profile.isDirect,
                    localRuleList: localRuleList
                ).rawValue
                VPNConfigurationRemoval.stampProfile(&configuration, previous: previous, creating: target === created)
                let tunnelProtocol = NETunnelProviderProtocol()
                tunnelProtocol.providerBundleIdentifier = providerBundleIdentifier
                tunnelProtocol.serverAddress = profile.serverAddress
                tunnelProtocol.passwordReference = keyReference
                tunnelProtocol.providerConfiguration = configuration
                target.protocolConfiguration = tunnelProtocol
                target.localizedDescription = "AnixOps Net"
                target.isEnabled = true
                // A saved profile keeps running On Demand while it is on; a new one starts it with the first connect.
                onDemand.apply(to: target, active: target.isOnDemandEnabled)
                return true
            }
        } catch {
            message = String(localized: "保存 VPN 配置失败或未获授权") + Self.errorCode(error)
            refresh()
            return false
        }
        guard outcome.object != nil else {
            try? NodeSecretStore.delete(account: NodeSecretStore.versionedAccount(keyVersion))
            refresh()
            return false
        }
        // The version the saved profile names, read back from the system settings.
        let savedVersion = (outcome.object?.protocolConfiguration as? NETunnelProviderProtocol)?
            .providerConfiguration?[TunnelProfileKeys.nodeKeyVersion] as? String
        if savedVersion == keyVersion {
            // The fixed account follows the saved profile for readers from before key versions.
            _ = try? NodeSecretStore.save(keyValue, account: profileID)
        }
        // Keys no saved profile names any more go: all but the saved profile's and those of saves still on their way.
        // A tunnel that is starting may still be reading the key of the profile it started with, so while it is,
        // they wait for the next save.
        if manager?.connection.status != .connecting {
            var kept = keyVersionsInFlight
            if let savedVersion {
                kept.insert(savedVersion)
            }
            NodeSecretStore.removeNodeKeys(keeping: kept)
        }
        // Keep the hint to allow the extension: the profile is saved, but connecting still needs it.
        message = systemExtensionPending ? Self.systemExtensionApprovalText : nil
        refresh()
        return true
    }

    /// The system error's domain and code after a failed save, so a screenshot of the notice says why
    /// (for example `NEVPNErrorDomain 5` is a read/write failure or a refused permission).
    static func errorCode(_ error: Error) -> String {
        let error = error as NSError
        return " (\(error.domain) \(error.code))"
    }

    /// Puts the enabled HTTPS decryption plugins and the scripts the user allowed in them into the saved profile.
    /// Without a profile there is nothing to update: the next import picks them up. The extension reads them only
    /// at start, so a running tunnel restarts on them. Returns whether the profile changed.
    @discardableResult
    func applyMitmPlugins(
        _ texts: [String],
        scripts: [String: String] = [:],
        resources: [String: Data] = [:]
    ) async -> Bool {
        // The Map Local / Map Remote entries ride along as one more plugin (`DebugMappings.pluginText`), once
        // decryption has been confirmed when that plugin decrypts anything (`DecryptionConsent.profilePlugin`).
        let plugins = texts + [Self.mappingsPlugin(debugMappings)].compactMap { $0 }
        let next = MitmProfileBundle(plugins: plugins, scripts: scripts, resources: resources)
        // Apart from the bundle: the allowed rules apply with HTTPS decryption off too. The plugins page saves the
        // library before it calls this.
        let redirects = Self.savedPluginRedirects()
        return await profileWrites.run { () async -> Bool in
            let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
            do {
                outcome = try await writeProfile { target in
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    let carriesOldKeys = configuration[TunnelProfileKeys.mitmPlugins] != nil
                        || configuration[TunnelProfileKeys.mitmScripts] != nil
                        || configuration[TunnelProfileKeys.mitmResources] != nil
                    let redirected = configuration[TunnelProfileKeys.pluginRedirects] as? Data
                    guard carriesOldKeys || redirected != redirects
                        || MitmProfileBundle.fromProfile(configuration) != next
                    else {
                        return false
                    }
                    try next.apply(to: &configuration)
                    if let redirects {
                        configuration[TunnelProfileKeys.pluginRedirects] = redirects
                    } else {
                        configuration.removeValue(forKey: TunnelProfileKeys.pluginRedirects)
                    }
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                message = String(localized: "保存插件到 VPN 配置失败") + Self.errorCode(error)
                refresh()
                return false
            }
            refresh()
            guard outcome.isSaved else {
                return false
            }
            restart()
            return true
        }
    }

    /// The allowed `[Redirect]` rules of the saved, enabled plugins, as the profile carries them.
    private static func savedPluginRedirects() -> Data? {
        let library = (try? MitmPluginLibrary.load(from: MitmPluginLibrary.defaultURL)) ?? MitmPluginLibrary()
        return PluginRedirectEntry.profileValue(library.pluginRedirectEntries)
    }

    /// The plugins, allowed scripts and downloaded bodies saved on the device, with the debug mappings' plugin
    /// after the imported ones: what the tunnel profile carries.
    private static func savedMitmBundle(mappings: DebugMappings) -> MitmProfileBundle {
        let library = (try? MitmPluginLibrary.load(from: MitmPluginLibrary.defaultURL)) ?? MitmPluginLibrary()
        var bundle = MitmProfileBundle()
        if !library.activeTexts.isEmpty {
            let scripts = (try? MitmScriptLibrary.load(from: MitmScriptLibrary.defaultURL)) ?? MitmScriptLibrary()
            let resources = (try? MitmResourceLibrary.load(from: MitmResourceLibrary.defaultURL)) ?? MitmResourceLibrary()
            bundle = MitmProfileBundle(
                plugins: library.activeTexts,
                scripts: (try? scripts.sources(for: library.activeScriptReferences)) ?? [:],
                resources: resources.data(for: library.activeDataReferences.map(\.path))
            )
        }
        if let text = mappingsPlugin(mappings) {
            bundle.plugins.append(text)
        }
        return bundle
    }

    /// Whether HTTPS decryption as it is set up now (`library`'s enabled plugins under its switch, with the debug
    /// mappings' plugin as the profile carries it) is too large for the engine config of this version, so the
    /// tunnel will leave decryption out when it connects (`EngineBudget.decryptionExceedsConfig`). The plugins and
    /// mappings pages warn with it before connecting rather than only after.
    func decryptionExceedsConfig(with library: MitmPluginLibrary) -> Bool {
        let texts = library.activeTexts + [Self.mappingsPlugin(debugMappings)].compactMap { $0 }
        return EngineBudget.decryptionExceedsConfig(texts)
    }

    /// The plugins and mappings pages' warning for `decryptionExceedsConfig(with:)`.
    static var decryptionExceedsConfigWarning: String {
        String(localized: "已启用的插件和调试映射合计超过 64 KB，超出隧道配置上限：连接时 HTTPS 解密将关闭，插件和映射均不生效。请停用部分插件或减小映射响应体。")
    }

    /// The debug mappings' plugin as the profile may carry it: one that decrypts a domain only after the HTTPS
    /// decryption confirmation (`DecryptionConsent.profilePlugin`).
    private static func mappingsPlugin(_ mappings: DebugMappings) -> String? {
        DecryptionConsent.profilePlugin(
            for: mappings,
            accepted: UserDefaults.standard.string(forKey: DecryptionConsent.storageKey)
        )
    }

    // MARK: - MITM root changes

    /// The fingerprint of the MITM root in the Keychain now, or nil without a readable one.
    static func currentMitmRootFingerprint() -> String? {
        (try? MitmCertificateStore.load())?.sha256Fingerprint
    }

    /// Writes `fingerprint` as the profile's `TunnelProfileKeys.mitmRootFingerprint`, or removes it without a root.
    private static func applyMitmRootFingerprint(_ fingerprint: String?, to configuration: inout [String: Any]) {
        if let fingerprint {
            configuration[TunnelProfileKeys.mitmRootFingerprint] = fingerprint
        } else {
            configuration.removeValue(forKey: TunnelProfileKeys.mitmRootFingerprint)
        }
    }

    /// The MITM root was generated or replaced. The extension reads the root only at start, so a running tunnel
    /// would keep issuing certificates from the old one, which the person is about to stop trusting. This records
    /// the new root's fingerprint in the profile (a macOS start without the app's values then fails on an older kept
    /// copy, `TunnelStartSecrets.mitmRootFailureReason`, and the app starts it again with options), hands a running
    /// macOS extension the new values for the starts the system makes itself, and reconnects a running tunnel that
    /// decrypts anything. Call it after the new root is saved and before the old one's trust is taken back.
    func rootCertificateChanged() async {
        let fingerprint = Self.currentMitmRootFingerprint()
        let decrypts: Bool = await writing { () async -> Bool in
            do {
                // A saved write hands the new values over (`writeProfile`).
                try await writeProfile { target in
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    guard configuration[TunnelProfileKeys.mitmRootFingerprint] as? String != fingerprint else {
                        return false
                    }
                    Self.applyMitmRootFingerprint(fingerprint, to: &configuration)
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                // Not fatal: the restart below still hands a running macOS tunnel the new root; only a later start
                // without the app's values could not tell its kept copy is older.
                message = String(localized: "无法把新根证书记录到 VPN 配置") + Self.errorCode(error)
            }
            refresh()
            let configuration = (manager?.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration
            return MitmProfileBundle.referencesPayload(configuration)
                || configuration?[TunnelProfileKeys.mitmPlugins] != nil
        }
        guard isConnected, decrypts else {
            return
        }
        #if os(macOS)
        await handOverStartSecretsBeforeRestart()
        #endif
        restart()
    }

    #if os(macOS)
    /// `handOverStartSecrets()`, waiting for the extension's answer, so that a start the system makes without the
    /// app's values right after `restart()` (On Demand winning the race against the app's own start) finds the new
    /// copy rather than failing on the old one and waiting for `startAfterStaleCopy`.
    private func handOverStartSecretsBeforeRestart() async {
        #if DEBUG
        if Self.isDemo {
            return
        }
        #endif
        guard let manager, let session = manager.connection as? NETunnelProviderSession, isConnected,
              let data = TunnelStartSecrets.fromKeychain(nodeKeyVersion: Self.nodeKeyVersion(of: manager)).encoded()
        else {
            return
        }
        let answer: Data? = await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(TunnelAppMessage.startSecrets(data).encoded) { answer in
                    continuation.resume(returning: answer)
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
        handedOverStartSecrets = TunnelStartSecrets.handOverAccepted(answer) ? data : nil
    }
    #endif

    // MARK: - HTTPS decryption confirmation

    /// Whether the HTTPS decryption terms were confirmed on this installation (`DecryptionConsent`).
    var decryptionConfirmed: Bool {
        !DecryptionConsent.needsConsent(accepted: UserDefaults.standard.string(forKey: DecryptionConsent.storageKey))
    }

    /// True at once when the HTTPS decryption terms were confirmed before; otherwise shows the confirmation (TERMS.md
    /// section 4) and returns the person's answer. Every way of starting decryption asks here first: the plugins'
    /// master switch, and the debug mappings through `allowsDecryption(of:)`.
    func requireDecryptionConsent() async -> Bool {
        if decryptionConfirmed {
            return true
        }
        return await withCheckedContinuation { continuation in
            decryptionConsentWaiters.append(continuation)
            asksDecryptionConsent = true
        }
    }

    /// The person's answer to the confirmation. Confirming stores the terms version in force and lets every waiting
    /// action go ahead; cancelling stops them all. Only the first answer counts.
    func answerDecryptionConsent(_ confirmed: Bool) {
        guard asksDecryptionConsent else {
            return
        }
        if confirmed {
            UserDefaults.standard.set(TermsConsent.version, forKey: DecryptionConsent.storageKey)
        }
        asksDecryptionConsent = false
        let waiters = decryptionConsentWaiters
        decryptionConsentWaiters = []
        for waiter in waiters {
            waiter.resume(returning: confirmed)
        }
    }

    /// Whether `next` may replace the saved debug mappings: asks for the confirmation when it decrypts a domain they
    /// do not and it was never given (`DecryptionConsent.isRequired`). An editor sheet calls it before it closes, so
    /// the alert shows over the sheet; `applyDebugMappings` calls it for every other change.
    func allowsDecryption(of next: DebugMappings) async -> Bool {
        guard DecryptionConsent.isRequired(
            from: debugMappings,
            to: next,
            accepted: UserDefaults.standard.string(forKey: DecryptionConsent.storageKey)
        ) else {
            return true
        }
        return await requireDecryptionConsent()
    }

    /// An editor sheet that can show the confirmation appeared (`decryptionConsentAlert(_:inSheet:)`).
    func addDecryptionConsentSheet(_ id: UUID) {
        if !decryptionConsentSheets.contains(id) {
            decryptionConsentSheets.append(id)
        }
    }

    /// That sheet went away.
    func removeDecryptionConsentSheet(_ id: UUID) {
        decryptionConsentSheets.removeAll { $0 == id }
    }

    /// Mappings saved by a build that did not ask (or before the confirmation was added) can name domains to
    /// decrypt while it was never given. Asks once per launch; confirming puts their plugin in the profile, and
    /// cancelling takes it out of a profile that still carries it, so nothing is decrypted without the confirmation.
    func confirmSavedDecryption() async {
        guard !askedSavedDecryption, !decryptionConfirmed, !debugMappings.decryptedPatterns.isEmpty else {
            return
        }
        askedSavedDecryption = true
        // The user agreement comes first; until it is accepted the profile just drops the plugin.
        let termsAccepted = !TermsConsent.needsConsent(
            accepted: UserDefaults.standard.string(forKey: TermsConsent.storageKey)
        )
        if termsAccepted, await requireDecryptionConsent() {
            await applyDebugMappings(debugMappings)
            return
        }
        await reapplyMitmBundle()
    }

    /// Writes the plugins saved on the device and the mappings' plugin into the profile again.
    private func reapplyMitmBundle() async {
        // `applyMitmPlugins` adds the mappings' plugin itself.
        let imported = Self.savedMitmBundle(mappings: DebugMappings())
        await applyMitmPlugins(imported.plugins, scripts: imported.scripts, resources: imported.resources)
    }

    /// Throws a `DebugMappingsError` when `next`, replacing the saved mappings, makes their plugin larger and over
    /// its own limit or, with the enabled plugins, over the engine's decryption budget. An editor sheet calls it
    /// before it closes, so the reason shows in the sheet.
    func checkDebugMappingsBudget(_ next: DebugMappings) throws {
        // Only the plugins handed over now: with the switch off, turning it on checks the mappings in turn
        // (`PluginsModel.setMasterEnabled`).
        let library = (try? MitmPluginLibrary.load(from: MitmPluginLibrary.defaultURL)) ?? MitmPluginLibrary()
        try next.checkBudget(replacing: debugMappings, importedBytes: EngineBudget.decryptionBytes(library.activeTexts))
    }

    /// Saves the Map Local / Map Remote entries and puts their plugin in the saved profile; a running tunnel
    /// reconnects to use them. A change that decrypts a new domain first needs the HTTPS decryption confirmation
    /// (`allowsDecryption(of:)`); without it nothing is saved. Returns whether they were saved.
    @discardableResult
    func applyDebugMappings(_ next: DebugMappings) async -> Bool {
        // The mappings' plugin shares the engine's decryption budget with the enabled plugins; every change that
        // makes it larger is checked here, whichever view made it (toggles and moves included).
        do {
            try checkDebugMappingsBudget(next)
        } catch {
            message = (error as? DebugMappingsError)?.message ?? String(localized: "无法保存映射")
            return false
        }
        guard await allowsDecryption(of: next) else {
            return false
        }
        do {
            try next.save(to: DebugMappings.defaultURL)
        } catch {
            message = String(localized: "无法保存映射")
            return false
        }
        debugMappings = next
        await reapplyMitmBundle()
        return true
    }

    /// Saves the local rules now, so quick edits build on each other, then puts them in the saved profile. A running
    /// tunnel takes them in place when only rule lines changed (see `applyLocalRulesToProfile`), else reconnects.
    func updateLocalRules(_ next: LocalRules) {
        do {
            try next.save(to: LocalRules.defaultURL)
        } catch {
            message = String(localized: "无法保存本地规则")
            return
        }
        localRules = next
        Task {
            await applyLocalRulesToProfile()
        }
    }

    /// The name of a machine behind an advertised mesh subnet, removed when `name` is empty. It is saved with the
    /// other device names and in the profile; a running tunnel is not reloaded or reconnected, which would drop the
    /// mesh, so `DEVICE-NAME` rules read it from the next start. False for a name that cannot be saved.
    func nameSubnetDevice(_ address: String, name: String) async -> Bool {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let next: LocalRules
        if name.isEmpty {
            next = localRules.removing(device: address)
        } else if let saved = try? localRules.saving(device: address, name: name) {
            next = saved
        } else {
            return false
        }
        do {
            try next.save(to: LocalRules.defaultURL)
        } catch {
            message = String(localized: "无法保存本地规则")
            return true
        }
        localRules = next
        _ = await saveLocalRulesToProfile()
        return true
    }

    /// Puts the current local rules in the saved profile and reconnects a running tunnel when they changed.
    private func applyLocalRulesToProfile() async {
        guard let saved = await saveLocalRulesToProfile(), isConnected else {
            return
        }
        // Rule lines alone swap into the running engine without dropping a connection; anything more (a new rule
        // list URL, an older extension, a refused line) restarts the tunnel as before.
        if let answer = await reloadLocalRules(saved), answer.reloaded {
            lastRulesReload = Date()
        } else {
            restart()
        }
    }

    /// The local rules as written to the saved profile; nil when nothing changed there or the write failed.
    private func saveLocalRulesToProfile() async -> Data? {
        // The rules as they are when this write's turn comes, so the last of quick edits is the one saved.
        let saved = await profileWrites.run { () async -> Data? in
            guard let value = try? localRules.profileValue() else {
                return nil
            }
            let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
            do {
                outcome = try await writeProfile { target in
                    // Without a profile the next import picks them up.
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    guard configuration[TunnelProfileKeys.localRules] as? Data != value else {
                        return false
                    }
                    configuration[TunnelProfileKeys.localRules] = value
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                message = String(localized: "保存本地规则到 VPN 配置失败") + Self.errorCode(error)
                refresh()
                return nil
            }
            refresh()
            return outcome.isSaved ? value : nil
        }
        return saved
    }

    /// The running tunnel's session, for messages that need no answer.
    var tunnelSession: NETunnelProviderSession? {
        manager?.connection as? NETunnelProviderSession
    }

    /// Puts the notification settings in the saved profile for the next start. No restart: a running extension
    /// gets them as a message (`applyNotificationSettings`).
    func saveNotificationSettingsToProfile(_ next: NotificationSettings) async {
        await profileWrites.run {
            _ = try? await writeProfile { target in
                guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                    return false
                }
                var configuration = tunnelProtocol.providerConfiguration ?? [:]
                guard configuration[TunnelProfileKeys.notifications] as? Data != next.profileValue else {
                    return false
                }
                configuration[TunnelProfileKeys.notifications] = next.profileValue
                tunnelProtocol.providerConfiguration = configuration
                target.protocolConfiguration = tunnelProtocol
                return true
            }
            refresh()
        }
    }

    /// Hands new local rules to the running extension (`TunnelAppMessage.reloadLocalRules`). Nil when the tunnel is
    /// not connected or the extension does not answer.
    private func reloadLocalRules(_ value: Data) async -> RuntimeControl.ReloadAnswer? {
        guard let session = manager?.connection as? NETunnelProviderSession, connection == .connected else {
            return nil
        }
        let data: Data? = await withCheckedContinuation { continuation in
            do {
                try session.sendProviderMessage(TunnelAppMessage.reloadLocalRules(value).encoded) { data in
                    continuation.resume(returning: data)
                }
            } catch {
                continuation.resume(returning: nil)
            }
        }
        return RuntimeControl.decode(RuntimeControl.ReloadAnswer.self, from: data)
    }

    /// Saves the DNS settings and puts them in the saved profile. A running tunnel reconnects to use them.
    /// Returns whether they were saved.
    @discardableResult
    func applyDns(_ next: DnsSettings) async -> Bool {
        #if DEBUG
        if Self.isDemo {
            // The demo saves nothing and has no tunnel to reconnect.
            dns = next
            return true
        }
        #endif
        do {
            try next.save(to: DnsSettings.defaultURL)
        } catch {
            message = String(localized: "无法保存 DNS 设置")
            return false
        }
        dns = next
        return await profileWrites.run { () async -> Bool in
            // The settings as they are when this write's turn comes, so the last of quick edits is the one saved.
            let value = try? dns.profileValue()
            let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
            do {
                outcome = try await writeProfile { target in
                    // Without a profile the next import picks them up.
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    guard configuration[TunnelProfileKeys.dns] as? Data != value else {
                        return false
                    }
                    if let value {
                        configuration[TunnelProfileKeys.dns] = value
                    } else {
                        configuration.removeValue(forKey: TunnelProfileKeys.dns)
                    }
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                message = String(localized: "保存 DNS 设置到 VPN 配置失败") + Self.errorCode(error)
                refresh()
                return false
            }
            refresh()
            if outcome.isSaved {
                restart()
            }
            return true
        }
    }

    /// Saves the destination rewrites and puts the enabled ones in the saved profile. A running tunnel reconnects to
    /// use them. Returns whether they were saved.
    @discardableResult
    func applyRedirects(_ next: TrafficRedirects) async -> Bool {
        do {
            try next.save(to: TrafficRedirects.defaultURL)
        } catch {
            message = String(localized: "无法保存重定向")
            return false
        }
        redirects = next
        return await profileWrites.run { () async -> Bool in
            // The rewrites as they are when this write's turn comes, so the last of quick edits is the one saved.
            let value = try? redirects.profileValue()
            let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
            do {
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
            if outcome.isSaved {
                restart()
            }
            return true
        }
    }
}
