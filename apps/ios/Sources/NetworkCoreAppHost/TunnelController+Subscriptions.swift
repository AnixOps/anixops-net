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
    /// Saves the node as the tunnel profile. A subscription link is downloaded into its own subscription group (an
    /// existing group for that link is updated instead), and pasted multi-node text becomes a group too; either
    /// group becomes active. Returns whether it was saved; on failure `message` says why.
    @discardableResult
    func importLink(_ link: String) async -> Bool {
        importReconnected = false
        // ATS refuses plain HTTP downloads, so such a link would always fail as "the link may have expired".
        if SubscriptionLink.isPlainHTTP(link) {
            message = Self.plainHTTPSubscriptionText
            return false
        }
        // Importing in debug mode means going through what was imported.
        if appMode == .debug {
            setDebugExitValue(.node)
        }
        if let url = SubscriptionLink.url(from: link) {
            return await updateSubscription(
                url, groupID: subscriptions.group(url: url.absoluteString)?.id, activate: true, trigger: .user
            )
        }
        let imported: TunnelImport
        do {
            imported = try TunnelNodeImport.parseImport(
                link,
                profileID: Self.profileID,
                native: NativeNodeImporterFFI.importNodes
            )
        } catch let error as TunnelNodeImportError {
            message = Self.describe(error)
            return false
        } catch {
            message = String(localized: "无法解析节点")
            return false
        }
        return await writing { () async -> Bool in
            // Before the groups are read, a new group would replace every saved one.
            guard subscriptionsRead else {
                message = Self.subscriptionsUnreadText
                return false
            }
            var groups = subscriptions
            if let report = imported.report {
                var group = SubscriptionGroup(
                    name: String(localized: "导入的节点"),
                    library: NodeLibrary(report: report, subscriptionURL: nil, keeping: nil),
                    updateIntervalHours: 0
                )
                // Trying an unsaved paste again saves the group it already added rather than a second copy.
                if subscriptionsUnsaved,
                   let added = groups.groups.first(where: { $0.url == nil && $0.library.nodes == group.library.nodes }) {
                    group = added
                }
                groups.upsert(group)
                groups.activeID = group.id
            } else {
                // A single node runs on its own; the subscription groups stay for switching back.
                groups.activeID = nil
            }
            let singleNode = imported.report == nil
            // A single node lives only in the profile, so an explicit re-import may save it before Connect.
            if canSaveProfile(singleNode ? .singleNodeImport : .subscriptionImport) {
                guard await save(
                    imported.profile, routed: groups.activeLibrary()?.routesByRules == true, importingSingleNode: singleNode
                ) else {
                    return false
                }
            }
            guard store(groups) else {
                return false
            }
            // The extension reads the node and its library only at start: a running tunnel reconnects on what was
            // imported, after `store` put the library where the start reads it, so the home screen, the widget and
            // the Live Activity name the node the traffic really goes through.
            applyToRunningTunnel(.user)
            return true
        }
    }

    /// Downloads one subscription group again. The selected node, the rules switch and the group picks carry
    /// over where they still apply.
    @discardableResult
    func refreshSubscription(_ groupID: String, trigger: SubscriptionUpdateTrigger = .user) async -> Bool {
        guard let group = subscriptions.group(id: groupID), let link = group.url, let url = URL(string: link) else {
            return false
        }
        return await updateSubscription(url, groupID: groupID, activate: false, trigger: trigger)
    }

    /// Downloads every group that has a link, one after another.
    func refreshAllSubscriptions() async {
        for group in subscriptions.groups where group.isUpdatable {
            await refreshSubscription(group.id)
        }
    }

    /// Automatic update: downloads the groups whose interval has passed. Failures only mark the group, so a
    /// background run never leaves a message on screen. `trigger` is `.automatic` while the app runs and
    /// `.background` in the system's background refresh (`refreshInBackground()`).
    func refreshDueSubscriptions(at date: Date = LiveClock.now, trigger: SubscriptionUpdateTrigger = .automatic) async {
        #if DEBUG
        // The demo's subscription is not real: no download, so no failure stamped with the real time.
        if Self.isDemo {
            return
        }
        #endif
        guard autoUpdateSubscriptions else {
            return
        }
        // A group already downloading (the user pulled to refresh, or a background run that is still going) is not
        // started twice, which would count as a failure.
        let due = subscriptions.due(at: date).filter { !updatingGroups.contains($0.id) }
        var failed: [String] = []
        if !due.isEmpty {
            // The whole notice, with its detail and buttons: `message` would keep only the text. Nothing is touched
            // when no group is due, which is every time the app comes back to the front in between.
            let shown = notice
            for group in due {
                let updated = await refreshSubscription(group.id, trigger: trigger)
                if Task.isCancelled {
                    // The system ended the background time: not a failure of the subscription.
                    break
                }
                if !updated {
                    failed.append(group.name)
                }
            }
            // A stop notice that the tunnel has left behind meanwhile does not come back.
            notice = shown.flatMap { $0.origin.applies(whileConnected: isConnected) ? $0 : nil }
            // Unless the changes are still unsaved, or were saved by this run.
            if subscriptionsUnsaved {
                showUnsavedNotice()
            } else if notice?.origin == .unsavedSubscriptions {
                notice = nil
            }
        }
        if !failed.isEmpty, AppNotifications.settings.subscriptions {
            // The locale's list format ("A and B", "A、B", "A 和 B"), not a Chinese separator in every language.
            let names = failed.formatted(.list(type: .and))
            AppNotifications.post(
                title: String(localized: "订阅更新失败"),
                body: String(localized: "\(names) 没有更新成功，仍在使用上次的节点。"),
                thread: "subscriptions",
                id: "subscriptions-failed"
            )
        }
        scheduleBackgroundRefresh()
    }

    /// The system's background app refresh. It can launch the app without a window, where `RootView`'s `.task`
    /// never runs, so the saved profile and the groups are read here first; without them nothing would be due and
    /// the next background run would not be asked for. It uses `RootView`'s condition: a run before the first unlock
    /// leaves `loaded` true with the groups unread (`subscriptionsRead`), and a later run in the same, only
    /// suspended process (the scheduled `.retry`) loads again. It calls `load()` rather than `reloadProfile()`, so
    /// the files `loadNow()` reads (local rules, DNS, redirects, debug mappings) and `appMode`, which were also read
    /// while protected data was unavailable, are read again too.
    func refreshInBackground() async {
        if !loaded || !subscriptionsRead {
            await load()
        }
        await refreshDueSubscriptions(trigger: .background)
    }

    /// A background update saved new nodes or rules while the tunnel kept running the old ones
    /// (`SubscriptionUpdateTrigger.background`): reconnects it now that the app is in front, unless the tunnel has
    /// come up again since, which already runs the saved profile (`SubscriptionRefresh.pendingReconnectApplies`).
    func reconnectIfPending() {
        let defaults = UserDefaults.standard
        guard let stamp = defaults.object(forKey: SubscriptionRefresh.pendingReconnectKey) as? Double else {
            return
        }
        defaults.removeObject(forKey: SubscriptionRefresh.pendingReconnectKey)
        if SubscriptionRefresh.pendingReconnectApplies(
            marked: Date(timeIntervalSince1970: stamp), connectedSince: connectedSince
        ) {
            restart()
        }
    }

    /// After a write changed what the running tunnel would run (nodes, rules, the active group): the extension reads
    /// them only at start, so a running tunnel reconnects. A background run does not stop the tunnel, as the app may
    /// be suspended before it could start it again; it marks the connection for `reconnectIfPending()` instead.
    private func applyToRunningTunnel(_ trigger: SubscriptionUpdateTrigger) {
        guard isConnected else {
            return
        }
        switch trigger {
        case .user, .automatic:
            if trigger == .user {
                importReconnected = true
            }
            restart()
        case .background:
            if let connectedSince {
                UserDefaults.standard.set(
                    connectedSince.timeIntervalSince1970, forKey: SubscriptionRefresh.pendingReconnectKey
                )
            }
        }
    }

    func renameSubscription(_ groupID: String, to name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard var group = subscriptions.group(id: groupID), !trimmed.isEmpty else {
            return
        }
        group.name = String(trimmed.prefix(SubscriptionGroup.maxNameLength))
        var groups = subscriptions
        groups.upsert(group)
        store(groups)
    }

    /// `hours` 0 updates by hand only.
    func setUpdateInterval(_ groupID: String, hours: Int) {
        guard let group = subscriptions.group(id: groupID) else {
            return
        }
        var groups = subscriptions
        groups.upsert(SubscriptionGroup(
            id: group.id,
            name: group.name,
            library: group.library,
            userInfo: group.userInfo,
            updateIntervalHours: hours,
            lastFailureAt: group.lastFailureAt
        ))
        store(groups)
        scheduleBackgroundRefresh()
    }

    /// Deletes a group. When it was active, the next group takes over and a running tunnel restarts on it.
    func deleteSubscription(_ groupID: String) async {
        await writing {
            var groups = subscriptions
            let wasActive = groups.activeID == groupID
            groups.remove(id: groupID)
            if wasActive, groups.active != nil {
                guard await saveActiveProfile(groups) else {
                    return
                }
            }
            let stored = store(groups)
            latencies = latencies.filter { !$0.key.hasPrefix(Self.latencyKey(group: groupID, node: "")) }
            if stored, wasActive, groups.active != nil {
                restart()
            }
        }
    }

    /// Saves an edited node into its group. A running tunnel that may use the node, because its group is active or
    /// the active rules reach other groups, restarts on the edit.
    func updateNode(_ node: NativeImportReport.Node, inGroup groupID: String) async -> Bool {
        await writing { () async -> Bool in
            guard var group = subscriptions.group(id: groupID), let old = group.library.node(id: node.id) else {
                return false
            }
            // The same node again after a failed save writes it once more.
            guard old != node || subscriptionsUnsaved else {
                return true
            }
            group.library = group.library.replacing(node)
            return await changeGroup(group)
        }
    }

    /// Deletes a node the group's rules do not name, with the nodes that connect through it (`via`), which the user
    /// confirmed first (`NodeLibrary.removal(of:)`, `PendingNodeDeletion`).
    func deleteNode(_ nodeID: String, inGroup groupID: String) async {
        await writing {
            guard var group = subscriptions.group(id: groupID), let dependents = group.library.removal(of: nodeID) else {
                return
            }
            group.library = group.library.removingWithDependents(nodeID)
            for id in [nodeID] + dependents.map(\.id) {
                latencies.removeValue(forKey: Self.latencyKey(group: groupID, node: id))
            }
            _ = await changeGroup(group)
        }
    }

    /// Stores a changed group, saving the profile first when the tunnel may use it; runs in `profileWrites`.
    private func changeGroup(_ group: SubscriptionGroup) async -> Bool {
        var groups = subscriptions
        groups.upsert(group)
        let affectsTunnel = groups.activeID == group.id || library?.routesByRules == true
        if affectsTunnel, groups.active != nil {
            guard await saveActiveProfile(groups) else {
                return false
            }
        }
        guard store(groups) else {
            return false
        }
        if affectsTunnel {
            restart()
        }
        return true
    }

    /// Switches between the active group's rules and groups and its selected node alone. A running tunnel
    /// restarts on the new setting.
    func setFollowsRules(_ on: Bool) async {
        await setMode(on ? .rule : .global)
    }

    /// Switches between the rule, global and direct modes. A running engine switches in place and drops its open
    /// connections so they reconnect in the new mode; an older engine restarts the tunnel instead.
    func setMode(_ next: ProxyMode) async {
        let saved = await writing { () async -> Bool in
            guard next != mode, manager != nil else {
                return false
            }
            if next == .rule, library == nil {
                message = String(localized: "单个节点没有节点列表，无法按规则分流。导入订阅或多个节点后可用")
                return false
            }
            let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
            do {
                outcome = try await writeProfile { target in
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    configuration[TunnelProfileKeys.mode] = next.rawValue
                    if next == .rule {
                        configuration[TunnelProfileKeys.routing] = true
                    } else if next == .global {
                        configuration.removeValue(forKey: TunnelProfileKeys.routing)
                    }
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                message = String(localized: "保存模式到 VPN 配置失败") + Self.errorCode(error)
                refresh()
                return false
            }
            // The rule and global modes are also the active subscription's rules switch.
            followSavedMode()
            refresh()
            return outcome.isSaved
        }
        guard saved, isConnected else {
            return
        }
        let answer = RuntimeControl.decode(RuntimeControl.ModeAnswer.self, from: await control(.setMode(next)))
        if answer?.mode == next {
            _ = await control(.closeAll)
        } else {
            restart()
        }
    }

    /// The app's defaults key of `blockQuic`.
    static let blockQuicKey = "networkcore.block-quic"

    static var isMac: Bool {
        #if os(macOS)
        true
        #else
        false
        #endif
    }

    static func savedTakeover() -> TrafficTakeover {
        let raw = UserDefaults.standard.string(forKey: TrafficTakeover.storageKey) ?? ""
        return (TrafficTakeover(rawValue: raw) ?? .default).supported(macOS: isMac)
    }

    /// Switches between the tunnel interface, the system proxy, or both. The interface settings change with it, so
    /// a running tunnel restarts.
    func setTakeover(_ next: TrafficTakeover) async {
        let next = next.supported(macOS: Self.isMac)
        guard next != takeover else {
            return
        }
        takeover = next
        UserDefaults.standard.set(next.rawValue, forKey: TrafficTakeover.storageKey)
        await saveTakeoverSettings(failure: String(localized: "保存接管方式到 VPN 配置失败"))
    }

    /// Turns the gateway mode on or off (macOS). A running tunnel restarts so the extension turns IPv4 forwarding
    /// on or back off.
    func setGateway(_ on: Bool) async {
        let on = on && Self.isMac
        guard on != gateway else {
            return
        }
        gateway = on
        UserDefaults.standard.set(on, forKey: GatewayMode.storageKey)
        await saveTakeoverSettings(
            failure: String(localized: "保存网关模式到 VPN 配置失败"), restarts: takeover.routesTraffic
        )
    }

    /// Replaces what the system proxy leaves alone. A running tunnel that uses the proxy restarts on it.
    func setProxyExceptions(_ exceptions: ProxyExceptions) async {
        guard exceptions != proxyExceptions else {
            return
        }
        proxyExceptions = exceptions
        UserDefaults.standard.set(exceptions.profileValue, forKey: ProxyExceptions.storageKey)
        await saveTakeoverSettings(
            failure: String(localized: "保存跳过代理的地址到 VPN 配置失败"), restarts: takeover.usesSystemProxy
        )
    }

    /// Writes `takeover`, `proxyExceptions` and `gateway` into the saved profile and restarts a running tunnel on
    /// them.
    private func saveTakeoverSettings(failure: String, restarts: Bool = true) async {
        await profileWrites.run {
            let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
            do {
                outcome = try await writeProfile { target in
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    Self.applyTakeover(takeover, exceptions: proxyExceptions, gateway: gateway, to: &configuration)
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                message = failure + Self.errorCode(error)
                refresh()
                return
            }
            refresh()
            if restarts, outcome.isSaved {
                restart()
            }
        }
    }

    /// The profile entries for `takeover`, `exceptions` and `gateway`; the defaults are left out.
    static func applyTakeover(
        _ takeover: TrafficTakeover,
        exceptions: ProxyExceptions,
        gateway: Bool,
        to configuration: inout [String: Any]
    ) {
        configuration[TunnelProfileKeys.takeover] = takeover.rawValue
        if gateway {
            configuration[TunnelProfileKeys.gateway] = true
        } else {
            configuration.removeValue(forKey: TunnelProfileKeys.gateway)
        }
        if exceptions.isDefault {
            configuration.removeValue(forKey: TunnelProfileKeys.proxyExceptions)
        } else {
            configuration[TunnelProfileKeys.proxyExceptions] = exceptions.profileValue
        }
    }

    /// Turns QUIC blocking on or off. A running engine switches in place and closes its open UDP flows to port 443,
    /// so apps already on QUIC fall back to TCP at once; an older engine restarts the tunnel instead.
    func setBlockQuic(_ on: Bool) async {
        guard on != blockQuic else {
            return
        }
        blockQuic = on
        UserDefaults.standard.set(on, forKey: Self.blockQuicKey)
        let saved = await profileWrites.run { () async -> Bool in
            let outcome: ConfigurationWrite.Outcome<NETunnelProviderManager>
            do {
                outcome = try await writeProfile { target in
                    guard let tunnelProtocol = target.protocolConfiguration as? NETunnelProviderProtocol else {
                        return false
                    }
                    var configuration = tunnelProtocol.providerConfiguration ?? [:]
                    if on {
                        configuration[TunnelProfileKeys.blockQuic] = true
                    } else {
                        configuration.removeValue(forKey: TunnelProfileKeys.blockQuic)
                    }
                    tunnelProtocol.providerConfiguration = configuration
                    target.protocolConfiguration = tunnelProtocol
                    return true
                }
            } catch {
                message = String(localized: "保存 QUIC 设置到 VPN 配置失败") + Self.errorCode(error)
                refresh()
                return false
            }
            refresh()
            return outcome.isSaved
        }
        guard saved, isConnected else {
            return
        }
        let answer = RuntimeControl.decode(RuntimeControl.BlockQuicAnswer.self, from: await control(.setBlockQuic(on)))
        guard answer?.blockQuic == on else {
            restart()
            return
        }
        if on, let list = RuntimeControl.decode(RuntimeControl.Connections.self, from: await liveControl(.connections)) {
            for flow in list.active where flow.network == "udp" && flow.destination.hasSuffix(":443") {
                _ = await control(.closeConnection(flow.id))
            }
        }
    }

    /// Picks the member a `select` group uses. In the policy group of another subscription group this picks that
    /// group's selected node. A tunnel running by the rules restarts on it.
    func selectMember(_ member: String, inGroup groupID: String) async {
        // In `profileWrites`, so the pick does not go between another write's copy of the groups and that write
        // storing them.
        let picked = await profileWrites.run { () -> Bool in
            guard let current = library,
                  let group = current.routing?.groups.first(where: { $0.id == groupID }),
                  group.isSelectable, group.members.contains(member), current.selection(in: group) != member
            else {
                return false
            }
            var groups = subscriptions
            if let link = groups.linkedGroups().first(where: { $0.policyID == groupID }),
               var linked = groups.group(id: link.groupID), member.hasPrefix(link.prefix) {
                linked.library.selectedID = String(member.dropFirst(link.prefix.count))
                groups.upsert(linked)
            } else if var active = groups.active {
                active.library.groupSelections[groupID] = member
                groups.upsert(active)
            } else {
                return false
            }
            guard store(groups) else {
                return false
            }
            return current.routesByRules
        }
        if picked, isConnected {
            // The engine switches select groups in place; an older one restarts on the new pick.
            let answer = RuntimeControl.decode(RuntimeControl.SelectAnswer.self, from: await control(.select(group: groupID, member: member)))
            if answer?.now != member {
                restart()
            }
        }
    }

    /// Makes a node of any group the tunnel's node; its group becomes active. A running tunnel restarts on it
    /// unless that group's rules pick the nodes. Another tap on the same node while its save waits or runs waits for
    /// that save instead of saving again (`SerialAsyncQueue.run(unlessRepeating:_:)`).
    func selectNode(_ nodeID: String, inGroup groupID: String, automatic: Bool = false) async {
        await profileWrites.run(unlessRepeating: Self.latencyKey(group: groupID, node: nodeID)) {
            await selectNodeNow(nodeID, inGroup: groupID, automatic: automatic)
        }
    }

    /// `selectNode` in `profileWrites`, on the configuration as saved when its turn comes.
    private func selectNodeNow(_ nodeID: String, inGroup groupID: String, automatic: Bool) async {
        await reloadNow()
        guard !automatic || mayRun(.autoNodeSelect),
              var group = subscriptions.group(id: groupID), group.library.node(id: nodeID) != nil else {
            return
        }
        let sameGroup = subscriptions.activeID == groupID
        if sameGroup, group.library.selectedID == nodeID, !subscriptionsUnsaved {
            return
        }
        group.library.selectedID = nodeID
        var groups = subscriptions
        groups.upsert(group)
        groups.activeID = groupID
        guard await saveActiveProfile(groups), store(groups) else {
            return
        }
        if !(sameGroup && group.library.routesByRules) {
            restart()
        }
    }

    /// 使用 (清单 P14): makes a subscription group the one the tunnel uses, on the node it had selected, or its first
    /// node. A running tunnel restarts on it. Nothing happens for the group already in use or one without nodes.
    func useSubscription(_ groupID: String) async {
        await profileWrites.run(unlessRepeating: "use\u{1F}" + groupID) {
            await useSubscriptionNow(groupID)
        }
    }

    /// `useSubscription` in `profileWrites`, on the configuration as saved when its turn comes.
    private func useSubscriptionNow(_ groupID: String) async {
        await reloadNow()
        guard subscriptions.activeID != groupID, var group = subscriptions.group(id: groupID) else {
            return
        }
        if group.library.selectedID.flatMap({ group.library.node(id: $0) }) == nil {
            group.library.selectedID = group.library.nodes.first?.id
        }
        guard group.library.selectedID != nil else {
            return
        }
        var groups = subscriptions
        groups.upsert(group)
        groups.activeID = groupID
        guard await saveActiveProfile(groups), store(groups) else {
            return
        }
        restart()
    }

    /// Stops a running tunnel and starts it again once it is down, so the extension reads the new profile and node
    /// list. Called after the profile is saved; a tunnel that is not running, or already stopping, is left alone.
    func restart() {
        switch manager?.connection.status ?? .invalid {
        case .connected, .connecting, .reasserting:
            restartAfterStop = true
            // A second restart before the tunnel came back finds capture already off: keep the first one's wish.
            resumeCapture = resumeCapture || captureOn
            manager?.connection.stopVPNTunnel()
        default:
            break
        }
    }

    /// The `latencies` key of a node in a group; node ids repeat across subscriptions.
    static func latencyKey(group: String, node: String) -> String {
        "\(group)\u{1F}\(node)"
    }

    /// HTTP delay test of every node of every group through its own protocol, a few at a time (`NodeDelayFFI`).
    /// `groupID` and `nodeIDs` narrow the test to one group and to some of its nodes (picking the fastest node).
    func testLatency(groupID: String? = nil, nodeIDs: Set<String>? = nil) async {
        // Read once for the whole test: ANX nodes that need a license fail without it.
        let licenses = Self.delayTestLicenses()
        let nodes = subscriptions.groups.filter { groupID == nil || $0.id == groupID }
            .flatMap { group -> [(String, NativeImportReport.Node)] in
            let origin = AnxLicense.origin(ofSubscription: group.library.subscriptionURL)
            return group.library.nodes.filter { nodeIDs?.contains($0.id) ?? true }.map { node in
                (
                    Self.latencyKey(group: group.id, node: node.id),
                    node.standalone(among: group.library.nodes).licensed(by: licenses, origin: origin)
                )
            }
        }
        guard !nodes.isEmpty else {
            return
        }
        for (key, _) in nodes {
            latencies[key] = .measuring
        }
        let profileID = Self.profileID
        let batch = 8
        for start in stride(from: 0, to: nodes.count, by: batch) {
            let slice = nodes[start..<min(start + batch, nodes.count)]
            let results = await withTaskGroup(of: (String, NodeLatency).self, returning: [(String, NodeLatency)].self) { group in
                for (key, node) in slice {
                    group.addTask {
                        (key, await NodeDelayFFI.measureOffPool(node, profileID: profileID))
                    }
                }
                var results: [(String, NodeLatency)] = []
                for await result in group {
                    results.append(result)
                }
                return results
            }
            for (key, result) in results {
                latencies[key] = result
            }
        }
    }

    /// The delay of `url` through the node in use, by the node's own protocol, as the delay test does (清单 H8). Nil
    /// when no node is in use (a single pasted node, or the direct exit), since there is nothing to time through.
    func siteDelay(_ url: String) async -> NodeLatency? {
        guard let group = subscriptions.active, let id = group.library.selectedID,
              let node = group.library.node(id: id)
        else {
            return nil
        }
        let licensed = node.standalone(among: group.library.nodes).licensed(
            by: Self.delayTestLicenses(),
            origin: AnxLicense.origin(ofSubscription: group.library.subscriptionURL)
        )
        return await NodeDelayFFI.measureOffPool(licensed, profileID: Self.profileID, url: url)
    }

    /// 节点体检 of one node of a group through its own protocol (`NodeCheckupFFI`); runs only when the user starts it.
    func checkup(
        _ nodeID: String,
        inGroup groupID: String,
        throughput: Bool
    ) async -> Result<NodeCheckupReport, NodeCheckupFailure> {
        guard let group = subscriptions.groups.first(where: { $0.id == groupID }),
              let node = group.library.nodes.first(where: { $0.id == nodeID })
        else {
            return .failure(.failed)
        }
        return await NodeCheckupFFI.runOffPool(
            node.standalone(among: group.library.nodes).licensed(
                by: Self.delayTestLicenses(),
                origin: AnxLicense.origin(ofSubscription: group.library.subscriptionURL)
            ),
            profileID: Self.profileID,
            throughput: throughput
        )
    }

    /// The ANX license fields for the app's own delay tests and checkups, which run outside the tunnel and so do not
    /// get the fields the tunnel adds at start: each subscription origin's license written to the app's own
    /// Application Support (the app cannot read the tunnel's container), with the device key from the Keychain. Nil
    /// before any subscription offered ANX licensing. The fields go only into the request sent at once
    /// (`NativeImportReport.Node.licensed`), never into the saved nodes.
    private static func delayTestLicenses() -> OutboundLicenses? {
        guard let value = try? NodeSecretStore.value(account: AnxLicense.keychainAccount),
              let state = try? AnxLicense.fromKeychainValue(value),
              state.offered,
              let support = try? FileManager.default
                  .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        else {
            return nil
        }
        let directory = support.appendingPathComponent("anx-licenses", isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return OutboundLicenses(fieldsByOrigin: state.writeLicenseFiles(in: directory).fieldsByOrigin)
    }

    /// Downloads a subscription into the group `groupID`, or a new group when nil. `activate` makes the group the
    /// tunnel's; a refresh of the active group saves the profile only when its node or rules switch changed.
    private func updateSubscription(
        _ url: URL,
        groupID: String?,
        activate: Bool,
        trigger: SubscriptionUpdateTrigger
    ) async -> Bool {
        if let groupID {
            guard !updatingGroups.contains(groupID) else {
                return false
            }
            updatingGroups.insert(groupID)
        }
        defer {
            if let groupID {
                updatingGroups.remove(groupID)
            }
        }
        let text: String
        let response: SubscriptionResponseInfo
        do {
            let downloaded = try await Self.download(url)
            text = downloaded.0
            response = downloaded.1
            // The download may have saved a new ANX license.
            handOverStartSecrets()
        } catch {
            if Task.isCancelled || (error as? URLError)?.code == .cancelled {
                // The background time ran out, or the download was cancelled: the subscription did not fail.
                return false
            }
            await markFailure(groupID)
            if trigger == .user {
                notice = AppNotice(
                    text: Self.isPlainHTTPRefused(error)
                        ? Self.plainHTTPSubscriptionText
                        : String(localized: "订阅下载失败：链接可能已失效，或当前网络无法访问订阅服务器。现有节点仍可使用。"),
                    detail: error.localizedDescription,
                    actions: groupID.map { [.refreshSubscription($0)] } ?? []
                )
            }
            return false
        }
        let report: NativeImportReport
        do {
            report = try NativeImportReport.decoded(from: NativeNodeImporterFFI.importNodes(text))
        } catch let failure as NativeImportFailure {
            await markFailure(groupID)
            if trigger == .user {
                message = Self.describe(.native(failure))
            }
            return false
        } catch {
            await markFailure(groupID)
            if trigger == .user {
                message = Self.describe(.native(.unavailable))
            }
            return false
        }
        return await writing { () async -> Bool in
            await merge(report, response: response, url: url, groupID: groupID, activate: activate, trigger: trigger)
        }
    }

    /// Puts a downloaded subscription into its group and saves the profile when the tunnel's node or rules switch
    /// changed; runs in `profileWrites`.
    private func merge(
        _ report: NativeImportReport,
        response: SubscriptionResponseInfo,
        url: URL,
        groupID: String?,
        activate: Bool,
        trigger: SubscriptionUpdateTrigger
    ) async -> Bool {
        // Before the groups are read, the downloaded group would replace every saved one.
        guard subscriptionsRead else {
            if trigger == .user {
                message = Self.subscriptionsUnreadText
            }
            return false
        }
        // A group deleted while it downloaded stays deleted: the result is dropped instead of coming back as a new
        // group (third-party review F08).
        if let groupID, subscriptions.group(id: groupID) == nil {
            return false
        }
        var groups = subscriptions
        let previous = groups.activeLibrary()
        let previousActiveID = groups.activeID
        let group = groupID.flatMap { groups.group(id: $0) }?.refreshed(with: report, response: response)
            ?? SubscriptionGroup(report: report, url: url.absoluteString, response: response)
        guard group.library.selected != nil else {
            failed(groupID)
            if trigger == .user {
                message = Self.describe(.native(.noSupportedNode(
                    protocols: report.unsupported.map(\.protocol),
                    reasons: []
                )))
            }
            return false
        }
        groups.upsert(group)
        if activate {
            groups.activeID = group.id
        }
        if groups.activeID == group.id {
            // A refresh that keeps the same node and rules switch leaves the saved profile and the running tunnel
            // alone.
            let next = groups.activeLibrary()
            let unchanged = previousActiveID == group.id
                && previous?.selected == next?.selected
                && previous?.routesByRules == next?.routesByRules
            // Without a saved profile an automatic update only keeps the nodes: the connect saves the profile
            // (`connectNow`), and no update in the background asks to add a VPN configuration.
            if !unchanged, manager != nil || trigger == .user {
                guard await saveActiveProfile(groups) else {
                    return false
                }
            }
        }
        // Other groups may have changed while this one downloaded or its profile was saved; one deleted meanwhile
        // stays deleted.
        var latest = subscriptions
        if let groupID, latest.group(id: groupID) == nil {
            return false
        }
        latest.upsert(group)
        latest.activeID = groups.activeID
        let stored = store(latest)
        latencies = latencies.filter { !$0.key.hasPrefix(Self.latencyKey(group: group.id, node: "")) }
        guard stored else {
            return false
        }
        // The running tunnel took its node and library at start; one that would now run something else (another
        // node, changed nodes or rules, a new active group) reconnects, after `store` saved what the start reads.
        if SubscriptionRefresh.changesRunningTunnel(
            previous: previous,
            next: latest.activeLibrary(),
            previousActiveID: previousActiveID,
            nextActiveID: latest.activeID
        ) {
            applyToRunningTunnel(trigger)
        }
        return true
    }

    /// Marks a group whose update failed, in `profileWrites` so it does not go between another write's copy of the
    /// groups and that write storing them.
    private func markFailure(_ groupID: String?) async {
        await profileWrites.run {
            failed(groupID)
        }
    }

    /// `markFailure` for code already running in `profileWrites`.
    func failed(_ groupID: String?) {
        guard let groupID, var group = subscriptions.group(id: groupID) else {
            return
        }
        group.lastFailureAt = LiveClock.now
        var groups = subscriptions
        groups.upsert(group)
        // Only the failure's time: losing it loses nothing the user did.
        store(groups, reportingFailure: false)
    }

    /// Saves the profile for the active group's selected node, routed when that group follows its rules.
    func saveActiveProfile(_ groups: SubscriptionGroups) async -> Bool {
        guard let library = groups.activeLibrary(), let selected = library.selected else {
            message = String(localized: "没有可用的节点")
            return false
        }
        // Until Connect, changes to saved groups can be kept without installing a system configuration.
        if !canSaveProfile(.subscriptionRefresh) {
            return true
        }
        let profile: TunnelProfile
        do {
            profile = try TunnelProfile(node: selected.standalone(among: library.nodes), profileID: Self.profileID)
        } catch {
            message = String(localized: "无法生成隧道配置")
            return false
        }
        return await save(profile, routed: library.routesByRules)
    }

    /// Subscription bodies are text; the importer refuses anything larger than this.
    private static let maxSubscriptionBytes = 4 * 1024 * 1024

    /// A subscription body and its headers. A panel that licenses ANX (anx spec §2.4.1) gets this device's key and
    /// answers with its license (`AnxLicense`); the first time it says so, the request goes once more. A license
    /// problem never fails the subscription.
    static func download(_ url: URL) async throws -> (String, SubscriptionResponseInfo) {
        let stored = (try? NodeSecretStore.value(account: AnxLicense.keychainAccount)).flatMap { try? AnxLicense.fromKeychainValue($0) }
        var license = stored
        var (data, http) = try await fetch(url, device: license?.requestHeader(for: url))
        if recordAnxLicense(&license, url: url, http: http),
           let retried = try? await fetch(url, device: license?.requestHeader(for: url))
        {
            (data, http) = retried
            _ = recordAnxLicense(&license, url: url, http: http)
        }
        if license != stored, let value = try? license?.keychainValue() {
            _ = try? NodeSecretStore.save(value, account: AnxLicense.keychainAccount)
        }
        let response = http
        return (String(decoding: data, as: UTF8.self), SubscriptionResponseInfo(header: { response.value(forHTTPHeaderField: $0) }))
    }

    private static func fetch(_ url: URL, device: String?) async throws -> (Data, HTTPURLResponse) {
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 30)
        request.setValue("AnixOpsNet/1.0", forHTTPHeaderField: "User-Agent")
        if let device {
            request.setValue(device, forHTTPHeaderField: AnxLicense.headerDevice)
        }
        // Read as it arrives and never past the limit (audit 2026-11-25 NET-02): an answer over it fails the
        // download, and the last good subscription stays.
        let (bytes, response) = try await URLSession.shared.bytes(for: request)
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
            bytes.task.cancel()
            throw URLError(.badServerResponse)
        }
        do {
            let data = try await BoundedBody.collect(bytes, expectedLength: http.expectedContentLength, limit: maxSubscriptionBytes)
            return (data, http)
        } catch is BoundedBody.TooLarge {
            bytes.task.cancel()
            throw URLError(.dataLengthExceedsMaximum)
        }
    }

    /// Takes in the license headers; the device key is made the first time a server offers licensing. True when
    /// this origin offered it for the first time.
    private static func recordAnxLicense(_ license: inout AnxLicense?, url: URL, http: HTTPURLResponse) -> Bool {
        let header = { (name: String) in http.value(forHTTPHeaderField: name) }
        if license == nil {
            guard let ca = header(AnxLicense.headerCA), !ca.trimmingCharacters(in: .whitespaces).isEmpty else {
                return false
            }
            license = AnxLicense()
        }
        return license?.record(url: url, header: header) ?? false
    }

    /// Saves the groups and the library the extension reads, both to the Keychain (`SubscriptionSecrets.write`).
    /// Refused while the saved groups are unread (`subscriptionsRead`): `groups` was then built on an empty list and
    /// would overwrite them.
    ///
    /// Returns whether they are saved. When the Keychain refuses the write, the change stays in memory, the notice
    /// says it is not saved, and the caller must neither report success nor restart the tunnel, which would read the
    /// old values. The next save that succeeds writes everything. `reportingFailure` false is for writes that only
    /// repeat what is saved elsewhere (the saved groups at launch, the saved profile's mode).
    @discardableResult
    func store(_ groups: SubscriptionGroups, reportingFailure: Bool = true) -> Bool {
        guard subscriptionsRead else {
            message = Self.subscriptionsUnreadText
            return false
        }
        let next = groups.activeLibrary()
        subscriptions = groups
        library = next
        #if DEBUG
        // The screenshots' made-up groups are not written to the Keychain.
        if Self.isDemo {
            return true
        }
        #endif
        defer { handOverStartSecrets() }
        do {
            try SubscriptionSecrets.write(groups)
        } catch {
            if reportingFailure {
                subscriptionsUnsaved = true
                showUnsavedNotice()
                logApp(Self.subscriptionsNotSavedText + Self.errorCode(error), level: .warning)
            }
            return false
        }
        subscriptionsUnsaved = false
        if notice?.origin == .unsavedSubscriptions {
            notice = nil
        }
        return true
    }

    /// The notice for subscription changes the Keychain did not take (`store`).
    func showUnsavedNotice() {
        notice = AppNotice(
            text: isConnected ? Self.subscriptionsNotSavedConnectedText : Self.subscriptionsNotSavedText,
            origin: .unsavedSubscriptions
        )
    }

    /// Clears the notice after a start, unless subscription changes are still unsaved.
    func clearNoticeKeepingUnsaved() {
        if subscriptionsUnsaved {
            showUnsavedNotice()
        } else {
            message = nil
        }
    }

    /// iOS runs `refreshDueSubscriptions` in the background around the next group's update time
    /// (`NetworkCoreAppMain`). Nothing to schedule when every group updates by hand.
    func scheduleBackgroundRefresh() {
        #if os(iOS)
        let begin: Date
        switch SubscriptionRefresh.backgroundPlan(
            groupsRead: subscriptionsRead, nextUpdate: subscriptions.nextUpdate, now: LiveClock.now
        ) {
        case .cancel:
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.backgroundRefreshID)
            return
        case let .retry(date), let .submit(date):
            begin = date
        }
        // A new request replaces the one already submitted under the same identifier.
        let request = BGAppRefreshTaskRequest(identifier: Self.backgroundRefreshID)
        request.earliestBeginDate = begin
        try? BGTaskScheduler.shared.submit(request)
        #endif
    }

    /// Listed under `BGTaskSchedulerPermittedIdentifiers` in project.yml.
    static let backgroundRefreshID = "net.anixops.subscriptions.refresh"
}
