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

/// Owns the app's single VPN configuration: imports a node (a share link of any protocol the engine runs, a
/// subscription text or a WireGuard config), saves it as the
/// tunnel profile, and starts or stops the packet tunnel. Node secrets go only into the Keychain; the saved
/// profile holds a persistent reference to them and a config without them.
///
/// The widget, Control Center, the Live Activity, Shortcuts and Settings change the same VPN configuration from
/// other processes. Every change the app makes to it, and to the node keys, therefore runs in `profileWrites`, one
/// at a time, and starts from the configuration as saved at that moment (`writing(_:)`, `writeProfile`): a change
/// sets only what it owns, so it never puts back an On Demand switch or a mode another process changed. The app
/// also reads the configuration again when it changes (`NEVPNConfigurationChange`) and when the app becomes active.
///
/// Observable (not ObservableObject): a view redraws only when a property it actually read changes, so the speed
/// and latency updates no longer redraw every screen that holds the controller.
@MainActor
@Observable
final class TunnelController {
    var coordinator: AppCoordinator
    var nodeName: String?
    var connection: NEVPNStatus = .invalid
    /// The VPN's own status. It is `connection` but while the tunnel runs for the mesh alone (`meshOnly`), when the
    /// proxy reads as disconnected and only the mesh uses the VPN (docs/mesh-ui.md, 入口与导航).
    var vpnConnection: NEVPNStatus = .invalid
    /// Whether the saved profile runs the tunnel for the mesh alone (`TunnelProfileKeys.meshOnly`).
    var meshOnly = false
    /// The VPN configuration as the disconnected status line explains it (`TunnelProfileState`). Stored, since
    /// `manager` is not observed.
    var profileState = TunnelProfileState.missing
    /// The Settings row's removal progress, set by `startVPNConfigurationRemoval`; it lives here so it survives the page being rebuilt.
    var vpnRemoval = VPNRemovalPhase.idle
    /// Set once `load()` has read the saved profile and node library, so first-run screens do not flash for a
    /// user who already has nodes.
    var loaded = false
    /// The notice the home screen shows: what happened, optional technical detail, and what the user can do.
    var notice: AppNotice?
    /// The notice's text. Setting it shows a plain notice with no actions.
    var message: String? {
        get { notice?.text }
        set {
            notice = newValue.map { AppNotice(text: $0) }
            if let newValue {
                logApp(newValue, level: .warning)
            }
        }
    }
    /// The app's own event log (`AppLogStore`), shown with the tunnel's in the log view.
    var appLog = AppLogStore()
    var runtimeStatus: String?
    /// Developer mode: the extension's diagnostics and the last stop error, kept after the message is replaced.
    var diagnostics: TunnelDiagnostics?
    var lastDisconnectError: String?
    /// When the current connection came up, for the elapsed time on the home screen.
    var connectedSince: Date?
    /// The engine's last connection list, kept after the tunnel stops so the request list still shows what went
    /// through it. In memory only: cleared when a new connection comes up or the app quits.
    var lastConnections: RuntimeControl.Connections?
    /// The library the tunnel runs: the active subscription group's nodes and rules, with the other groups its
    /// rules can use (`SubscriptionGroups.activeLibrary()`). Nil while a single pasted node is in use.
    var library: NodeLibrary?
    /// Every subscription group, from the Keychain.
    var subscriptions = SubscriptionGroups()
    /// Delay test results by `latencyKey(group:node:)`.
    var latencies: [String: NodeLatency] = [:]
    /// A pick of the fastest node is running (`pickFastest`), so the button does not start a second one.
    var pickingFastest = false
    /// Whether the app picks the fastest node of the active subscription by itself every 30 minutes
    /// (`FastestNode.AutoPick`).
    var autoFastest = UserDefaults.standard.bool(forKey: FastestNode.AutoPick.storageKey)
    /// When the last automatic pick ran; nil until one has, so turning the setting on picks at once.
    @ObservationIgnored var lastAutoFastest: Date?
    /// 自动更新订阅 (清单 S5): whether subscriptions update by their own interval without being asked. On until the
    /// user turns it off; "更新订阅" by hand works either way.
    var autoUpdateSubscriptions = AutomationSettings.autoUpdateSubscriptions
    /// 启动后自动连接 (S5): whether the app connects by itself once it has loaded, on a launch with a window.
    var autoConnect = AutomationSettings.autoConnect
    /// 内核意外退出时自动恢复 (S6, macOS): whether the tunnel is started again after it stopped by itself.
    var autoRecover = AutomationSettings.autoRecover
    /// Automatic recoveries since the tunnel last stayed up for `AutomationSettings.stableSeconds`.
    @ObservationIgnored var recoveryAttempts = 0
    /// When the current connection came up, kept after it ends to tell a tunnel that stayed up from one that fell over
    /// at once.
    @ObservationIgnored var upSince: Date?
    /// Whether the launch connection (`connectOnLaunchIfWanted`) was done in this run of the app.
    @ObservationIgnored var launchConnectDone = false
    /// Groups being downloaded now.
    var updatingGroups: Set<String> = []
    /// Set once `subscriptions` holds what the Keychain has (`readSavedSubscriptions()`). Before that, or when the
    /// Keychain could not be read (before the first unlock, for example in a background launch), an empty list says
    /// nothing about the groups: the background refresh is not withdrawn for it (`scheduleBackgroundRefresh`), the
    /// app reads them again when it comes to the front (`RootView`, `reloadNow`), and `store` refuses to replace the
    /// saved groups with a list built on the empty one. `loaded` alone does not say the groups were read. Observed, so
    /// the welcome screen waits for it (`RootView`).
    var subscriptionsRead = false
    /// Whether the last `importLink` reconnected a running tunnel on what it imported, for the import sheet.
    @ObservationIgnored var importReconnected = false
    /// The saved tunnel's mode: by rules, everything through the selected node, or everything direct.
    var mode = ProxyMode.global
    /// DNS servers, hosts and per-domain servers, from `dns-settings.json`; the saved profile carries a copy.
    var dns = DnsSettings()
    /// Destination rewrites, from `redirects.json`; the saved profile carries the enabled lines.
    var redirects = TrafficRedirects()
    /// Map Local and Map Remote entries, from `debug-mappings.json`; the saved profile carries their plugin.
    var debugMappings = DebugMappings()
    /// The rule mode of a node list without subscription rules and the user's own rules, from `local-rules.json`;
    /// the saved profile carries a copy.
    var localRules = LocalRules()
    /// Reconnecting by itself and the Wi-Fi rules (`OnDemandSettings`), from the app's defaults; the saved profile
    /// carries the rules.
    var onDemand = OnDemandSettings.load()
    /// Whether the tunnel refuses UDP to port 443 so apps fall back from QUIC to TCP, where HTTPS decryption and
    /// domain rules see them. Kept in the app's defaults; the saved profile carries a copy
    /// (`TunnelProfileKeys.blockQuic`). Off by default.
    var blockQuic = UserDefaults.standard.bool(forKey: TunnelController.blockQuicKey)
    /// How the tunnel takes over traffic: the tunnel interface, the system proxy, or both (`TrafficTakeover`). Kept
    /// in the app's defaults; the saved profile carries a copy (`TunnelProfileKeys.takeover`).
    var takeover = TunnelController.savedTakeover()
    /// What the system proxy leaves alone; the saved profile carries a copy (`TunnelProfileKeys.proxyExceptions`).
    var proxyExceptions = ProxyExceptions.fromProfileValue(
        UserDefaults.standard.data(forKey: ProxyExceptions.storageKey)
    )
    /// Whether the Mac forwards other devices' traffic into the tunnel (`GatewayMode`); macOS only, and only in a
    /// mode that routes traffic. The saved profile carries a copy (`TunnelProfileKeys.gateway`).
    var gateway = TunnelController.isMac && UserDefaults.standard.bool(forKey: GatewayMode.storageKey)
    /// When the running tunnel last took new local rules in place, without a restart.
    var lastRulesReload: Date?
    /// Proxy client or debugging tool (`AppMode`); nil until the user picks one on first launch. Read in `load()`.
    var appMode: AppMode?
    /// Where debug mode sends traffic: straight out, or through the selected node (`DebugExit`).
    private(set) var debugExit = DebugExit(rawValue: UserDefaults.standard.string(forKey: DebugExit.storageKey) ?? "") ?? .direct
    /// The saved profile is the node-less one debug mode uses (`TunnelProfile.direct`).
    var runsDirectProfile = false

    /// Set while an action waits for the HTTPS decryption confirmation (`requireDecryptionConsent()`). The root view
    /// shows the alert, or the editor sheet in front of it (`decryptionConsentAlert(_:inSheet:)`).
    var asksDecryptionConsent = false
    /// The editor sheets that can show the confirmation, in the order they appeared. The last one shows it while
    /// any is open, so the alert never tries to present behind a sheet; with none, the root view shows it.
    var decryptionConsentSheets: [UUID] = []
    /// The actions waiting for the answer; all of them get the same one.
    @ObservationIgnored var decryptionConsentWaiters: [CheckedContinuation<Bool, Never>] = []
    /// Set once this launch has asked about decryption saved before it was confirmed (`confirmSavedDecryption()`).
    @ObservationIgnored var askedSavedDecryption = false

    /// The link an `anixops://import` asked for, until the import sheet takes it (`takePendingImportLink()`).
    @ObservationIgnored var pendingImportLink: String?

    /// The VPN configuration as last read from or saved to the system settings. Only `writeProfile` and the reloads
    /// replace it; nothing changes it in place.
    @ObservationIgnored private(set) var manager: NETunnelProviderManager?
    @ObservationIgnored private var statusObserver: NSObjectProtocol?
    /// `NEVPNConfigurationChange`, and on macOS the app becoming active: both read the configuration again.
    @ObservationIgnored private var reloadObservers: [NSObjectProtocol] = []
    /// Every read-modify-write of the VPN configuration and the node keys, one at a time (`SerialAsyncQueue`).
    let profileWrites = SerialAsyncQueue()
    /// Node key versions written by saves that have not finished; the clean-up after a save never removes them.
    @ObservationIgnored var keyVersionsInFlight: Set<String> = []
    /// Set while a reload waits in `profileWrites`; the notifications that arrive meanwhile share it.
    @ObservationIgnored private var reloadQueued = false
    /// Nil during removal. A new value after removal invalidates connection requests already in flight.
    private(set) var vpnRemovalToken: UUID? = UUID()
    var requiresExplicitVPNConnect: Bool {
        vpnRemovalToken == nil || VPNConfigurationRemoval.requiresExplicitConnect()
    }
    /// Set when `restart()` stopped the tunnel; the tunnel starts again once it is down.
    @ObservationIgnored var restartAfterStop = false
    /// Set while the start after such a stop waits in `profileWrites`, so it starts on the profile the writes before
    /// it saved. The user's disconnect clears both.
    @ObservationIgnored var restartStartQueued = false
    /// macOS: the start secrets last handed to the running System Extension (`handOverStartSecrets()`), encoded; nil
    /// while the tunnel is not connected, so the next connect hands them over again.
    @ObservationIgnored var handedOverStartSecrets: Data?
    /// macOS: the profile (`TunnelStartSecrets.staleCopyProfileStamp`) the app last started again after a start
    /// failed on a stale copy of the start secrets (`startAfterStaleCopy`), so it tries once for each saved profile.
    /// Kept across launches: the system's record of the last stop outlives the app, and a retry already made for
    /// this profile is not made again at every launch.
    var staleCopyRetriedProfile: String? {
        get { UserDefaults.standard.string(forKey: Self.staleCopyRetriedKey) }
        set { UserDefaults.standard.set(newValue, forKey: Self.staleCopyRetriedKey) }
    }
    private static let staleCopyRetriedKey = "networkcore.stale-copy-retried-profile"
    /// Capture as the app last set it in the running engine (`set_capture`; `load_capture` turns it off).
    @ObservationIgnored var captureOn = false
    /// Set when the app restarts the tunnel itself (a new node, a decrypted domain) while capture is on: the new
    /// engine starts with capture off, so the app turns it back on once connected. A disconnect by the user, or by
    /// the system, ends capture with the tunnel.
    @ObservationIgnored var resumeCapture = false
    /// When the app last started the tunnel itself, so a stop that ended reconnecting and was read after it does not
    /// turn reconnecting off for the new connection (`turnOffReconnectAfterStop`).
    @ObservationIgnored var userStartedAt: Date?
    /// The saved capture session the request and connection lists show instead of the live capture, opened in the
    /// app's own capture viewer (`CaptureViewer`); nil shows the live capture of the running tunnel.
    var viewedCapture: PacketCapture.Session?
    /// The app opened `viewedCapture` itself when the tunnel went down; the lists go back to the live capture when
    /// it connects again.
    var viewedOnStop = false
    /// The running tunnel's session id for its live capture (`PacketCapture.Status.runSession`): the app's copy of
    /// it opens when the tunnel goes down.
    @ObservationIgnored var captureRun: String?
    /// What the live capture held at the app's last copy of it, so an unchanged capture is not copied again.
    @ObservationIgnored var copiedCapture: PacketCapture.Status?
    /// Copies the live capture into the app every few seconds while connected (`runCaptureMirror`).
    @ObservationIgnored var captureMirror: Task<Void, Never>?

    init() {
        coordinator = AppCoordinator(status: Self.platformStatus(saved: false))
        statusObserver = NotificationCenter.default.addObserver(
            forName: .NEVPNStatusDidChange,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.refresh()
            }
        }
        // Another process changed the configuration (or the app saved it): read it again once the writes already
        // queued are done.
        reloadObservers.append(NotificationCenter.default.addObserver(
            forName: .NEVPNConfigurationChange,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.scheduleReload()
            }
        })
        #if os(macOS)
        // System Settings may have changed it while the app was in the background; iOS reloads on the scene becoming
        // active (`NetworkCoreAppMain`).
        reloadObservers.append(NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.scheduleReload()
                self?.checkStaleStartSecrets()
            }
        })
        // A new or deleted MITM root goes to the running System Extension's copy of the start secrets.
        reloadObservers.append(NotificationCenter.default.addObserver(
            forName: MitmCertificateStore.didChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.handOverStartSecrets()
            }
        })
        #endif
    }

    deinit {
        if let statusObserver = statusObserver {
            NotificationCenter.default.removeObserver(statusObserver)
        }
        for observer in reloadObservers {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    var isConnected: Bool {
        connection == .connected || connection == .connecting || connection == .reasserting
    }

    func load() async {
        await profileWrites.run {
            await loadNow()
        }
        // Not awaited: the answer can take as long as the person likes, and nothing else has to wait for it.
        Task {
            await confirmSavedDecryption()
        }
    }

    private func loadNow() async {
        do {
            manager = try await NETunnelProviderManager.loadAllFromPreferences().first
            message = nil
        } catch {
            message = String(localized: "无法读取 VPN 配置")
        }
        if let saved = try? TrafficRedirects.load(from: TrafficRedirects.defaultURL) {
            redirects = saved
        }
        if let saved = try? DnsSettings.load(from: DnsSettings.defaultURL) {
            dns = saved
        }
        if let saved = try? DebugMappings.load(from: DebugMappings.defaultURL) {
            debugMappings = saved
        }
        if let saved = try? LocalRules.load(from: LocalRules.defaultURL) {
            localRules = saved
        }
        readSavedSubscriptions()
        // Shortcuts or Control Center may have switched the mode while the app was not running.
        followSavedMode()
        refresh()
        let stored = UserDefaults.standard.string(forKey: AppMode.storageKey)
        appMode = AppMode.resolve(
            stored: stored,
            hasNodes: !hasNoNodes,
            onboardingDone: UserDefaults.standard.bool(forKey: AppMode.onboardingDoneKey)
        )
        if stored == nil, let appMode {
            UserDefaults.standard.set(appMode.rawValue, forKey: AppMode.storageKey)
        }
        loaded = true
        await repairMissingNodeKey()
        #if os(macOS)
        // On Demand may have failed to start the tunnel while the app was not running (`startAfterStaleCopy`).
        if manager?.connection.status == .disconnected {
            _ = await startAfterStaleCopy(failure: await lastStopDescription(), requiresOnDemand: true)
        }
        #endif
    }

    /// Reads the subscription groups from the Keychain unless they were read already. Runs in `profileWrites`
    /// (`loadNow`, `reloadNow`), so no write is between building its groups and storing them while this replaces
    /// them. A Keychain that cannot be read now (before the first unlock) leaves `subscriptionsRead` false, and the
    /// next call tries again.
    private func readSavedSubscriptions() {
        guard !subscriptionsRead else {
            return
        }
        switch Result(catching: { try NodeSecretStore.value(account: SubscriptionGroups.keychainAccount) }) {
        case let .success(.some(value)):
            // Set before `store`, which refuses to write while the groups are unread.
            subscriptionsRead = true
            if let saved = try? SubscriptionGroups.fromKeychainValue(value) {
                // Saved again so the tunnel's library has what this version adds to it (the ANX license origin of
                // each node, anx spec §2.4.1) without waiting for a subscription update.
                store(saved)
            }
            // A value that does not decode will not decode on a later try either: the groups stay empty and the next
            // save replaces it, as before groups were guarded.
        case let .failure(error):
            if (error as? NodeSecretStore.Failure)?.isLockedUntilFirstUnlock == true {
                // Not readable before the first unlock: keep what is shown and read again later.
                break
            }
            // Any other failure repeats on every read; waiting for it would block every write for good. The groups
            // stay empty and the next save replaces the value, as before groups were guarded.
            subscriptionsRead = true
        case .success(.none):
            subscriptionsRead = true
            // A library saved before subscription groups existed becomes the first group.
            let previous = (try? NodeSecretStore.value(account: NodeLibrary.keychainAccount))
                .flatMap { $0 }
                .flatMap { try? NodeLibrary.fromKeychainValue($0) }
            store(SubscriptionGroups.migrating(previous, name: String(localized: "导入的节点")))
        }
    }

    /// Reads the VPN configuration again once the writes queued before are done: when the app comes back to the
    /// front, where Settings, the widget, Control Center, the Live Activity or Shortcuts may have changed it.
    func reloadProfile() async {
        await profileWrites.run {
            await reloadNow()
        }
    }

    /// `reloadProfile()` for a notification; the notifications that arrive while it waits share it.
    private func scheduleReload() {
        guard !reloadQueued else {
            return
        }
        reloadQueued = true
        Task {
            await profileWrites.run {
                reloadQueued = false
                await reloadNow()
            }
        }
    }

    /// Reads the VPN configuration as saved now; runs in `profileWrites`. A failed read keeps the copy shown.
    func reloadNow() async {
        #if DEBUG
        if Self.isDemo {
            // The screenshots' made-up state stays; the demo reads no configuration.
            return
        }
        #endif
        // A launch in the background before the first unlock could not read the groups; every write and every
        // return to the front reads them once the Keychain allows it, so no write starts from the empty list.
        readSavedSubscriptions()
        guard let managers = try? await NETunnelProviderManager.loadAllFromPreferences() else {
            return
        }
        manager = managers.first
        followSavedMode()
        refresh()
    }

    /// The active group's rules switch follows the mode the VPN configuration is saved in
    /// (`SubscriptionGroups.followingSavedMode`), so the next profile the app saves keeps a mode that Shortcuts or
    /// Control Center picked.
    func followSavedMode() {
        guard let configuration = (manager?.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration,
              let groups = subscriptions.followingSavedMode(ProxyMode.saved(in: configuration))
        else {
            return
        }
        store(groups)
    }

    /// Runs `operation` in `profileWrites` once the VPN configuration has been read again, so it starts from what
    /// is saved when its turn comes rather than from what the app read before.
    func writing<T>(_ operation: () async -> T) async -> T {
        await profileWrites.run { () async -> T in
            await reloadNow()
            return await operation()
        }
    }

    /// One read-modify-write of the VPN configuration (`ConfigurationWrite`); runs in `profileWrites`. `change` sets
    /// the fields its write owns on a copy read right before, and returns false when the copy has them already.
    /// `create` adds a configuration when there is none, which only an import or a connect does. `manager` becomes
    /// the configuration as saved afterwards, or as saved now when the write failed.
    @discardableResult
    func writeProfile(
        create: (() -> NETunnelProviderManager)? = nil,
        _ change: (NETunnelProviderManager) throws -> Bool
    ) async throws -> ConfigurationWrite.Outcome<NETunnelProviderManager> {
        do {
            let outcome = try await ConfigurationWrite.run(
                load: { try await NETunnelProviderManager.loadAllFromPreferences().first },
                create: create,
                save: { (target: NETunnelProviderManager) in
                    try await target.saveToPreferences()
                    // Reloaded so its connection object reflects the saved profile.
                    try await target.loadFromPreferences()
                },
                isStale: { Self.isStale($0) },
                change: change
            )
            manager = outcome.object
            if outcome.isSaved {
                // The System Extension's copy for starts without options follows the saved profile.
                handOverStartSecrets()
            }
            return outcome
        } catch {
            if let saved = try? await NETunnelProviderManager.loadAllFromPreferences() {
                manager = saved.first
            }
            throw error
        }
    }

    /// A save refused because another process saved the configuration after this copy was read.
    nonisolated private static func isStale(_ error: Error) -> Bool {
        (error as? NEVPNError)?.code == .configurationStale
    }

    /// A profile saved by 0.3.0-beta.11 or earlier may name a node key that another save removed while both ran, and
    /// the tunnel then stops at once with "node key is unavailable". Saving the profile again for the selected node
    /// writes the key anew. Only a key the Keychain reports missing counts (a Keychain that cannot be read yet, before
    /// the first unlock, is left alone), and only for the profile the system has turned on, so the save takes no other
    /// app's VPN configuration's place. A single pasted node lives only in the profile and has to be imported again.
    private func repairMissingNodeKey() async {
        guard let manager, manager.isEnabled,
              let configuration = (manager.protocolConfiguration as? NETunnelProviderProtocol)?.providerConfiguration,
              let version = configuration[TunnelProfileKeys.nodeKeyVersion] as? String,
              case .success(.none) = Result(catching: {
                  try NodeSecretStore.value(account: NodeSecretStore.versionedAccount(version))
              })
        else {
            return
        }
        if runsDirectProfile {
            _ = await saveDirectProfile()
        } else if subscriptions.activeID != nil, let groups = subscriptions.withSelectedNode(),
                  await saveActiveProfile(groups) {
            store(groups)
        }
    }

    /// Nothing imported yet: no node profile and no subscription groups. Debug mode's direct profile is no node.
    var hasNoNodes: Bool {
        (nodeName == nil || runsDirectProfile) && subscriptions.groups.isEmpty
    }

    /// Debug mode runs without a node: the tunnel goes straight out (`DebugExit.usesDirect`).
    var usesDirectExit: Bool {
        DebugExit.usesDirect(mode: appMode, exit: debugExit, hasNodes: !hasNoNodes)
    }

    /// Where debug mode's traffic goes out, for the connect switch's caption: direct, or the selected node. Exit
    /// "through a node" without any node runs direct for now (`DebugExit.usesDirect`).
    var debugExitSummary: String {
        if !usesDirectExit, !runsDirectProfile, let name = nodeName {
            return String(localized: "出口 · \(name)")
        }
        return String(localized: "出口 · 直连")
    }

    /// What the status line says while disconnected and the tunnel cannot start as saved: a sentence on what the
    /// connect does (`TunnelProfileState.offHint`), never the platform's developer diagnostic. Nil when the
    /// configuration is ready.
    var offHint: String? {
        guard case .blocked = coordinator.decision else {
            return nil
        }
        switch profileState.offHint {
        case .firstConnect?:
            #if os(macOS)
            return String(localized: "打开开关连接，首次需要允许添加 VPN 配置")
            #else
            return String(localized: "轻点连接，首次需要允许添加 VPN 配置")
            #endif
        case .reenable?:
            #if os(macOS)
            return String(localized: "已被其他 VPN 停用，打开开关重新启用")
            #else
            return String(localized: "已被其他 VPN 停用，轻点重新启用")
            #endif
        case nil:
            return String(localized: "无法启动隧道")
        }
    }

    /// The connect switch can start a tunnel: there is a node, or debug mode goes direct.
    var canConnect: Bool {
        !hasNoNodes || usesDirectExit
    }

    /// Switches between the proxy client and the debugging tool. The saved profile follows: debug mode with the
    /// direct exit runs the direct profile, the proxy client the selected node. A running tunnel reconnects.
    func setAppMode(_ next: AppMode) async {
        // Before `load()` a nil `appMode` only means the saved choice has not been read yet: writing one now would
        // replace it (a link that launched the app).
        guard loaded, next != appMode else {
            return
        }
        // A single pasted node lives only in the saved profile, so debug mode goes through it rather than
        // replacing it with the direct profile.
        if next == .debug, subscriptions.activeID == nil, nodeName != nil, !runsDirectProfile {
            setDebugExitValue(.node)
        }
        appMode = next
        UserDefaults.standard.set(next.rawValue, forKey: AppMode.storageKey)
        await applyExit()
    }

    /// Debug mode's exit: direct, or the selected node of the subscriptions. A running tunnel reconnects.
    func setDebugExit(_ next: DebugExit) async {
        guard next != debugExit else {
            return
        }
        setDebugExitValue(next)
        await applyExit()
    }

    func setDebugExitValue(_ next: DebugExit) {
        debugExit = next
        UserDefaults.standard.set(next.rawValue, forKey: DebugExit.storageKey)
    }

    /// Saves the profile the mode and exit call for, when it is not the saved one, and reconnects a running tunnel.
    private func applyExit() async {
        await writing {
            let saved: Bool
            if usesDirectExit {
                // Without a saved profile nothing is saved yet: the system asks to add the VPN configuration on the
                // first connect (`toggle()`), not when a mode is picked.
                guard manager != nil, !runsDirectProfile else {
                    return
                }
                saved = await saveDirectProfile()
            } else if runsDirectProfile, let groups = subscriptions.withSelectedNode() {
                saved = await saveActiveProfile(groups)
                if saved {
                    store(groups)
                }
            } else {
                return
            }
            if saved {
                restart()
            }
        }
    }

    /// Saves the direct profile (`TunnelProfile.direct`); runs in `profileWrites`.
    func saveDirectProfile() async -> Bool {
        await save(TunnelProfile.direct(profileID: Self.profileID, displayName: String(localized: "直连")))
    }

    /// Parses pasted text for the import preview without saving anything. A subscription link is downloaded only
    /// when it is imported.
    func preview(_ link: String) -> Result<ImportPreview, ImportFailure> {
        if SubscriptionLink.isPlainHTTP(link) {
            return .failure(ImportFailure(message: Self.plainHTTPSubscriptionText))
        }
        if let url = SubscriptionLink.url(from: link) {
            let host = url.host ?? url.absoluteString
            return .success(ImportPreview(
                name: host,
                outboundKind: ImportPreview.subscriptionKind,
                maskedServer: ImportPreview.mask(host)
            ))
        }
        do {
            let profile = try TunnelNodeImport.parse(link, profileID: Self.profileID, native: NativeNodeImporterFFI.importNodes)
            return .success(ImportPreview(
                name: profile.displayName,
                outboundKind: profile.config.outboundKind,
                maskedServer: ImportPreview.mask(profile.serverAddress)
            ))
        } catch let error as TunnelNodeImportError {
            return .failure(ImportFailure(message: Self.describe(error)))
        } catch {
            return .failure(ImportFailure(message: String(localized: "无法解析节点")))
        }
    }

    /// Shows a plain notice, for example after an `anixops://` link could not run.
    func show(_ text: String) {
        message = text
    }

    func clearMessage() {
        message = nil
    }

    /// Stops the whole VPN, including any mesh-only tunnel, and verifies removal in system preferences.
    func removeVPNConfiguration() async -> Bool {
        #if DEBUG
        if Self.isDemo { (profileState, connection, vpnConnection, meshOnly, connectedSince, runtimeStatus, nodeName) = (.missing, .invalid, .invalid, false, nil, nil, nil); return true }
        #endif
        guard vpnRemovalToken != nil else { return false }
        vpnRemovalToken = nil
        defer { vpnRemovalToken = UUID() }
        return await profileWrites.run {
            var prepared = false
            do {
                manager = try await Self.removeSavedVPNConfigurations(report: logRemovalFailure) { hasConfigurations in
                    prepared = true
                    restartAfterStop = false
                    restartStartQueued = false
                    resumeCapture = false
                    #if os(macOS)
                    afterSystemExtensionApproval = nil
                    #endif
                    UserDefaults.standard.removeObject(forKey: SubscriptionRefresh.pendingReconnectKey)
                    if hasConfigurations { await copyLiveCaptureBeforeStop() }
                }.first
                if manager == nil {
                    runtimeStatus = nil
                    diagnostics = nil
                    lastDisconnectError = nil
                    if notice?.origin == .tunnelStopped { notice = nil }
                }
                followSavedMode()
                refresh()
                Self.reloadWidgets()
                guard manager == nil else { return false }
                MeshNetworkLibrary.clearJoinedNetworks()
                removeCredentialsAfterRemoval()
                VPNConfigurationRemoval.publishPendingSystemConnect()
                return true
            } catch {
                if prepared { await reloadNow() }
                return false
            }
        }
    }

    /// Set once this run of the app has activated the tunnel System Extension.
    @ObservationIgnored var systemExtensionActive = false
    /// Set while an activation request waits for the user to allow the extension in System Settings.
    @ObservationIgnored var systemExtensionPending = false
    /// Runs once the waiting request is allowed; the last connect attempt sets it.
    @ObservationIgnored var afterSystemExtensionApproval: (() -> Void)?

    /// Nodes whose stop the user has already been told about; a node leaves the set once it dials again.
    @ObservationIgnored var announcedStops: Set<String> = []
    @ObservationIgnored var reporter: ClientReporter?
}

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
}
