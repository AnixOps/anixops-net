import Foundation
import NetworkCoreBridge
import Observation

/// One JSON object of the mesh status or of a `MeshView` answer, read by key. Missing keys and `null` read as nil.
struct MeshObject {
    let raw: [String: Any]

    /// A list id for a row of the shared answers: a notice's `key`, a member's `id`, a subnet's `cidr`.
    var id: String {
        string("key") ?? string("id") ?? string("cidr") ?? ""
    }

    init(_ value: Any?) {
        raw = value as? [String: Any] ?? [:]
    }

    func string(_ key: String) -> String? {
        raw[key] as? String
    }

    func int(_ key: String) -> Int? {
        guard let number = raw[key] as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else {
            return nil
        }
        return number.intValue
    }

    func double(_ key: String) -> Double? {
        guard let number = raw[key] as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else {
            return nil
        }
        return number.doubleValue
    }

    func bool(_ key: String) -> Bool {
        (raw[key] as? Bool) ?? false
    }

    func object(_ key: String) -> MeshObject? {
        (raw[key] as? [String: Any]).map { MeshObject($0) }
    }

    func objects(_ key: String) -> [MeshObject] {
        (raw[key] as? [Any] ?? []).map { MeshObject($0) }
    }

    func strings(_ key: String) -> [String] {
        (raw[key] as? [Any] ?? []).compactMap { $0 as? String }
    }

    func values(_ key: String) -> [Any] {
        raw[key] as? [Any] ?? []
    }
}

/// The mesh (组网) status the overview entry and the mesh page show: the engine's `mesh_status` snapshot
/// (`docs/architecture/mesh-client.md`), read every 2 s while one of them is on screen. Nil while the tunnel is not
/// connected, and when the engine has no mesh module (it answers `unsupported`): the entry is then hidden.
@MainActor
@Observable
final class MeshModel {
    /// How often the snapshot is read while shown (R23: 2 s in the foreground).
    static let interval: Duration = .seconds(2)

    private var snapshot: (status: [String: Any], capabilities: TunnelMeshStatus.Capabilities?)?
    @ObservationIgnored private var refreshGeneration = 0
    @ObservationIgnored private var observers: [NSObjectProtocol] = []
    /// What the extension did with the joined networks at the start of the running session; nil while all went in, and
    /// with no tunnel (`TunnelMeshStatus.meshOutcome`).
    private var outcome: TunnelMeshOutcome?
    var status: [String: Any]? { snapshot?.status }
    let scan = MeshScanModel()
    /// Why the last join, leave or route change did not take effect; nil once it did.
    private(set) var refusal: RuntimeControl.Refusal?
    private(set) var busy = false
    /// How many requests hold `busy`: `sendRouting` holds it across its engine, store and tunnel steps, and each `send`
    /// inside it holds it too, so the controls stay off until the whole edit (and any undo) is over.
    private var busyDepth = 0
    private var editingNetwork = false
    private var managedEditNames: Set<String> = []
    /// The networks saved on this device (`MeshNetworkLibrary`).
    private(set) var saved = MeshNetworkLibrary.load()
    /// Counts the engine's answers to the capabilities probe (`MeshSupport.availabilityDidChange`): `shown` reads it, so
    /// the entry is read again once the first answer arrives, which `MeshSupport.available` itself cannot announce.
    private(set) var availabilityVersion = 0

    init() {
        observers.append(NotificationCenter.default.addObserver(
            forName: MeshSupport.availabilityDidChange, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.availabilityVersion += 1 }
        })
        observers.append(NotificationCenter.default.addObserver(
            forName: MeshNetworkLibrary.joinedNetworksDidClear, object: UserDefaults.standard, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.refreshGeneration += 1
                self.saved = MeshNetworkLibrary.load()
                self.lastStop = nil
                self.outcome = nil
                self.store(nil)
            }
        })
    }

    deinit {
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    /// The system's record of why the tunnel last stopped, while it is stopped (`noteStop`). With no engine behind the
    /// page, a stop the extension words as a refusal of the joined networks (`EmbeddedRuntimeConfig.isMeshRejected`) is
    /// why they do not join.
    private(set) var lastStop: String?

    /// Takes the last stop from the tunnel: only while it is stopped, so a record that is older than the tunnel now
    /// starting is not shown for it.
    func noteStop(_ tunnel: TunnelController) {
        let stop = tunnel.vpnConnection == .disconnected ? tunnel.lastDisconnectError : nil
        if lastStop != stop {
            lastStop = stop
        }
    }

    /// The snapshot the entry and page show: the engine's while it runs; otherwise, with an engine that runs mesh
    /// networks, one made from the saved networks (the joined one, else the first), without members. A joined network
    /// that cannot start says why, with the same failure codes the kernel's snapshot has: its saved configuration has
    /// no address (`address_missing`), or the engine refused it at start (`config_rejected`). It is never left at
    /// "joining". As client-core's `mesh::offline_status`.
    private var shown: [String: Any]? {
        let stopRejected = lastStop.map(EmbeddedRuntimeConfig.isMeshRejected) ?? false
        if let status {
            // The engine does not report a network it never took, or shows it joining: the saved network says why.
            return (outcome ?? TunnelMeshOutcome()).merged(into: status, saved: saved)
        }
        _ = availabilityVersion
        guard MeshSupport.available else {
            return nil
        }
        guard let network = saved.first(where: \.joined) ?? saved.first else {
            return [:]
        }
        // Joined while the engine is down: the VPN is on its way up for it, unless something is known to stop it.
        let code = (outcome ?? TunnelMeshOutcome()).failureCode(of: network, stopRejected: stopRejected)
        return ["network": TunnelMeshOutcome.entry(of: network, failure: code)]
    }

    var entry: MeshObject {
        MeshObject(MeshView.entry(status: shown))
    }

    var available: Bool {
        shown != nil && entry.bool("available")
    }

    var network: MeshObject? {
        shown.flatMap { MeshObject($0).object("network") }
    }

    var own: MeshObject? {
        status.flatMap { MeshObject($0).object("self") }
    }

    /// The page's notices; while the device waits for a virtual address (1.4.0) the wait comes first, with its reason
    /// (`MeshAddressPlan.acquiring`, the Swift side of `view.address_acquiring`).
    var notices: [MeshObject] {
        var all = MeshView.notices(status: shown).map { MeshObject($0) }
        if let acquiring = MeshAddressPlan.acquiring(status: shown) {
            all.insert(MeshObject([
                "id": "mesh.notice.acquiring", "key": "acquiring", "notify": false,
                "values": [acquiring.reasonID ?? ""], "action": acquiring.action ?? "",
            ] as [String: Any]), at: 0)
        }
        return all
    }

    /// The region panel's answer (`view.mesh_region`): region and basis, the change request, the suggestion, the
    /// targets, whether a request can be made or withdrawn, and the backbone. Empty while there is no snapshot.
    var region: MeshObject {
        MeshObject(MeshView.region(status: status, capabilities: snapshot?.capabilities, platform: MeshRelay.platform))
    }

    /// The bidirectional part of the path page and the waypoint setting (`MeshBidirectional.view`, `view.mesh_bidirectional`
    /// in the shared layer). Empty while there is no snapshot.
    var bidirectional: MeshObject {
        MeshObject(MeshBidirectional.view(status: status, capabilities: snapshot?.capabilities))
    }

    /// Reads the snapshot while the VPN runs, for the proxy or for the mesh alone.
    func poll(_ tunnel: TunnelController) async {
        saved = MeshNetworkLibrary.load()
        noteStop(tunnel)
        while !Task.isCancelled, tunnel.vpnConnection == .connected {
            await refresh(tunnel)
            scan.refresh(status: status, named: tunnel.localRules.devices)
            try? await Task.sleep(for: Self.interval)
        }
        if tunnel.vpnConnection != .connected {
            refreshGeneration += 1
            outcome = nil
            store(nil)
            scan.refresh(status: nil, named: tunnel.localRules.devices)
        }
    }

    /// Assigns the observed snapshot only when it differs from the current one: an `@Observable` property invalidates
    /// its observers on every assignment, even of an equal value, and the poll runs every 2 s. The status is a JSON
    /// tree (`JSONSerialization` output, then `markSaved` / `stripV04`: dictionaries, arrays, strings, numbers, bools,
    /// null), so `NSDictionary.isEqual` compares it by value, deeply and order-independently.
    private func store(_ new: (status: [String: Any], capabilities: TunnelMeshStatus.Capabilities?)?) {
        let live = MeshObject(new?.status["network"])
        var managed = managedEditNames
        if let id = live.string("id") {
            if live.bool("deviceManaged") || live.object("failure")?.string("code") == "managed_owner_conflict" {
                managed.insert(id)
            } else if live.raw["deviceManaged"] as? Bool == false,
                      ["joined", "partial"].contains(live.string("state") ?? "") {
                managed.remove(id)
            }
        }
        for (id, reason) in outcome?.refused ?? [:] where reason == "managed_owner_conflict" {
            managed.insert(id)
        }
        if managed != managedEditNames { managedEditNames = managed }
        switch (snapshot, new) {
        case (nil, nil):
            return
        case let (old?, new?):
            if old.capabilities == new.capabilities, (old.status as NSDictionary).isEqual(new.status as NSDictionary) {
                return
            }
        default:
            break
        }
        snapshot = new
    }

    func refresh(_ tunnel: TunnelController) async {
        refreshGeneration += 1
        let generation = refreshGeneration
        let showsV04 = MeshSupport.showsV04
        let answer: TunnelMeshStatus?
        if showsV04 {
            answer = await tunnel.meshStatusWithCapabilities()
        } else {
            let data = await tunnel.control(.meshStatus)
            answer = data.map { TunnelMeshStatus(status: $0) }
        }
        guard !Task.isCancelled, generation == refreshGeneration else { return }
        // Kept even when the engine has no status to give (it refused the networks): that is when it matters.
        outcome = tunnel.vpnConnection == .connected ? answer?.meshOutcome : nil
        guard tunnel.vpnConnection == .connected, let answer,
              RuntimeControl.Refusal.from(answer.status) == nil,
              let object = try? JSONSerialization.jsonObject(with: answer.status) as? [String: Any]
        else {
            store(nil)
            return
        }
        var savedNames = Set(saved.map(\.name))
        #if DEBUG
        // The demo's network (`-AnixOpsDemo YES`, screenshots) stands for one saved here, so its paths page stays
        // editable as on a real device; the demo has no saved file behind it.
        if TunnelController.isDemo, let id = (object["network"] as? [String: Any])?["id"] as? String {
            savedNames.insert(id)
        }
        #endif
        store((
            MeshWaypoint.marking(
                MeshView.markSaved(showsV04 ? object : MeshView.stripV04(object), savedNames: savedNames),
                saved: saved
            ),
            TunnelMeshStatus.Capabilities.decoded(from: answer.capabilities)
        ))
    }

    /// Joins or leaves the network the snapshot names. Joining and leaving do not touch the proxy (R23); the saved
    /// network and the profile follow once the engine took it.
    func setJoined(_ joined: Bool, tunnel: TunnelController) async {
        guard !editingNetwork, !joined || MeshSupport.enabled, let id = network?.string("id"),
              let removalToken = tunnel.vpnRemovalToken
        else {
            return
        }
        if status != nil {
            await send(joined ? .meshJoin(network: id) : .meshLeave(network: id), tunnel: tunnel)
            guard refusal == nil else {
                return
            }
        }
        guard removalToken == tunnel.vpnRemovalToken, MeshNetworkLibrary.load().contains(where: { $0.name == id }) else {
            return
        }
        MeshNetworkLibrary.setJoined(id, joined)
        saved = MeshNetworkLibrary.load()
        _ = await tunnel.applyMeshNetworks()
        guard removalToken == tunnel.vpnRemovalToken else { return }
        // The VPN is up while the proxy or the mesh is on.
        await tunnel.meshJoinedChanged(joining: joined ? (id, removalToken) : nil)
    }

    /// Saves a network from 添加网络 with its secret and joins it: in the running engine at once (`mesh_save_network`,
    /// then `mesh_join`, leaving the network joined before, since a phone joins one at a time), and in the profile
    /// for the next start. False when the secret could not be saved; the engine's refusal shows on the page.
    func addNetwork(_ added: MeshNetwork, secret: String, tunnel: TunnelController) async -> Bool {
        // The release gate holds here too, not only at the entry (`MeshSupport.enabled`).
        guard !editingNetwork, MeshSupport.enabled, let removalToken = tunnel.vpnRemovalToken else {
            return false
        }
        do {
            try MeshNetworkLibrary.save(added, secret: secret)
        } catch {
            return false
        }
        saved = MeshNetworkLibrary.load()
        // Once saved, keep the configuration even if removal interrupts the join.
        if tunnel.vpnConnection == .connected,
           let config = saved.first(where: { $0.name == added.name })?.runtimeConfigJSON(secret: secret)
        {
            if let current = network, let id = current.string("id"), id != added.name,
               ["joined", "joining", "partial"].contains(current.string("state") ?? "")
            {
                await send(.meshLeave(network: id), tunnel: tunnel)
            }
            guard removalToken == tunnel.vpnRemovalToken else { return true }
            await send(.meshSaveNetwork(configJSON: config), tunnel: tunnel)
            guard removalToken == tunnel.vpnRemovalToken else { return true }
            if refusal == nil {
                await send(.meshJoin(network: added.name), tunnel: tunnel)
            }
        }
        guard removalToken == tunnel.vpnRemovalToken else { return true }
        _ = await tunnel.applyMeshNetworks()
        guard removalToken == tunnel.vpnRemovalToken else { return true }
        await tunnel.meshJoinedChanged(joining: added.joined ? (added.name, removalToken) : nil)
        return true
    }

    var editableNetwork: MeshNetwork? {
        #if DEBUG
        if TunnelController.isDemo {
            return MeshNetwork(name: "office", config: """
                {"config_version":1,"network":{"name":"office","kind":"managed","secure_mode":true},
                 "node":{"address":"192.0.2.5/24","role":"access"},
                 "peers":[{"server":"192.0.2.10","transport":"udp"}]}
                """, joined: true)
        }
        #endif
        guard MeshSupport.enabled, let id = network?.string("id"), editAccessError(id) == nil,
              let target = saved.first(where: { $0.name == id }), target.editDraft != nil
        else { return nil }
        return target
    }

    private func editAccessError(_ id: String) -> String? {
        if managedEditNames.contains(id) { return editFailure("managed_owner_conflict") }
        let live = MeshObject(status?["network"])
        guard live.string("id") == id else { return nil }
        if live.raw["fieldEdits"] as? Bool == false { return editFailure("unsupported") }
        if live.string("security") == "none" { return editFailure("edit_unencrypted") }
        if !live.bool("savedHere") || live.raw["canEdit"] as? Bool == false {
            return editFailure("not_found")
        }
        return nil
    }

    /// Save only the draft's changes. Restore joined networks omitted from the running engine at startup.
    func editNetwork(_ original: MeshNetwork, draft: MeshNetworkDraft, tunnel: TunnelController) async -> String? {
        #if DEBUG
        if TunnelController.isDemo {
            return String(localized: "演示模式下无法更改。请连接核心服务后再试。")
        }
        #endif
        guard !busy else { return String(localized: "正在保存网络更改。请稍候。") }
        guard MeshSupport.enabled else { return editFailure("unsupported") }
        guard let removalToken = tunnel.vpnRemovalToken else { return editFailure("not_found") }
        let id = original.name
        guard network?.string("id") == id,
              let latest = MeshNetworkLibrary.load().first(where: { $0.name == id })
        else { return editFailure("not_found") }
        if let error = editAccessError(id) { return error }
        // A waypoint stays in secure mode: the setting goes off first.
        if let initial = original.editDraft, draft.switchesWaypointToStandard(of: latest, from: initial) {
            return editFailure("edit_waypoint_standard")
        }
        guard let initial = original.editDraft, let updated = draft.applying(to: latest, from: initial) else {
            return editFailure("config_rejected")
        }
        guard updated != latest || !draft.secret.isEmpty else { return nil }
        let connected = tunnel.vpnConnection == .connected
        guard connected ? status != nil : [.disconnected, .invalid].contains(tunnel.vpnConnection) else {
            return MeshText.failure("engine_unavailable")
        }
        let runtime = MeshEditTransaction.RuntimeState(
            connected: connected, liveNetwork: MeshObject(status?["network"]).string("id"), saved: latest
        )
        let account = MeshNetworkLibrary.secretAccount(id)
        let unreadable = String(localized: "无法读取网络密钥。请稍后重试。")
        let oldSecret: String?
        do {
            oldSecret = try NodeSecretStore.value(account: account)
        } catch {
            return unreadable
        }
        let newSecret = draft.secret.isEmpty ? oldSecret : draft.secret
        guard let newSecret, runtime != .present || oldSecret != nil else { return unreadable }

        editingNetwork = true
        busy = true
        defer {
            editingNetwork = false
            busy = false
        }
        let failure = await MeshEditTransaction.apply(
            network: updated, secret: newSecret, previous: latest, previousSecret: oldSecret, runtime: runtime,
            selectedNetwork: {
                removalToken == tunnel.vpnRemovalToken ? self.network?.string("id") : nil
            },
            control: { command in
                // The removal can invalidate this edit while an engine request is in flight.
                guard removalToken == tunnel.vpnRemovalToken else { return nil }
                let answer = await tunnel.control(command)
                if RuntimeControl.Refusal.from(answer)?.code == "managed_owner_conflict" {
                    self.managedEditNames.insert(id)
                }
                return answer
            },
            persist: {
                guard removalToken == tunnel.vpnRemovalToken else { return self.editFailure("not_found") }
                return await self.storeNetworkEdit(
                    latest, updated: updated, newSecret: draft.secret, oldSecret: oldSecret, tunnel: tunnel
                )
            }
        )
        switch failure {
        case nil:
            if removalToken == tunnel.vpnRemovalToken { await refresh(tunnel) }
            return nil
        case let .engine(code)?:
            return editFailure(code)
        case let .persistence(error)?:
            return error
        case .restorationFailed?:
            return editRestoreError
        }
    }

    private var editRestoreError: String {
        String(localized: "未能确认原设置已恢复。请重新启动组网并核对网络设置。")
    }

    private func editFailure(_ code: String) -> String {
        switch code {
        case "unsupported":
            return String(localized: "当前内核不支持编辑网络。请更新应用后再试。")
        case "managed_owner_conflict":
            return String(localized: "此网络由设备配置管理。请在管理端修改。")
        case "edit_unencrypted":
            return String(localized: "此网络未加密，无法在此表单中编辑。")
        case "not_found", "not_allowed":
            return String(localized: "网络设置已变更。请重新打开编辑窗口后再试。")
        case "invalid_argument", "config_rejected", "address_missing":
            return String(localized: "网络配置无效。请核对虚拟地址、对端和加密模式后再试。")
        case "address_in_use", "route_overlap", "secret_mismatch", "security_mismatch", "port_in_use", "tun_in_use",
             "edit_waypoint_standard":
            return MeshText.failure(code)
        default:
            return String(localized: "无法确认保存结果。请重新打开网络，核对设置后再试。")
        }
    }

    private func storeNetworkEdit(
        _ original: MeshNetwork, updated: MeshNetwork, newSecret: String, oldSecret: String?, tunnel: TunnelController
    ) async -> String? {
        guard network?.string("id") == original.name, MeshNetworkLibrary.load().contains(original) else {
            return editFailure("not_found")
        }
        if let error = editAccessError(original.name) { return error }
        let account = MeshNetworkLibrary.secretAccount(original.name)
        func restoreSecret() -> Bool {
            guard !newSecret.isEmpty else { return true }
            do {
                if let oldSecret { _ = try NodeSecretStore.save(oldSecret, account: account) }
                else { try NodeSecretStore.delete(account: account) }
                return true
            } catch {
                // A keychain update can succeed even if reading its persistent reference fails.
                return (try? NodeSecretStore.value(account: account)) == oldSecret && oldSecret != nil
            }
        }
        do {
            if !newSecret.isEmpty { _ = try NodeSecretStore.save(newSecret, account: account) }
        } catch {
            return restoreSecret()
                ? String(localized: "无法把网络密钥保存到钥匙串。请稍后重试。")
                : editRestoreError
        }
        if replaceSavedNetwork(original, with: updated), await tunnel.applyMeshNetworks() { return nil }

        let secretRestored = restoreSecret()
        let recordRestored = replaceSavedNetwork(updated, with: original) || MeshNetworkLibrary.load().contains(original)
        let profileRestored = await tunnel.applyMeshNetworks()
        if recordRestored, secretRestored, profileRestored {
            return String(localized: "未能保存，已恢复原设置并保留输入。请检查 VPN 配置权限后重试。")
        }
        return editRestoreError
    }

    private func replaceSavedNetwork(_ previous: MeshNetwork, with replacement: MeshNetwork) -> Bool {
        var records = MeshNetworkLibrary.load()
        guard let index = records.firstIndex(of: previous) else { return false }
        records[index] = replacement
        MeshNetworkLibrary.store(records)
        saved = MeshNetworkLibrary.load()
        return saved == records
    }

    /// Removes the network the snapshot names: from the running engine, the saved networks, the Keychain and the
    /// profile.
    func removeNetwork(tunnel: TunnelController) async {
        guard !editingNetwork, let id = network?.string("id") else {
            return
        }
        if status != nil {
            await send(.meshRemoveNetwork(network: id), tunnel: tunnel)
        }
        MeshNetworkLibrary.remove(id)
        managedEditNames.remove(id)
        saved = MeshNetworkLibrary.load()
        _ = await tunnel.applyMeshNetworks()
        await tunnel.meshJoinedChanged()
    }

    /// Whether a subnet that overlaps this device's network goes through the mesh (`mesh`) or stays local (`local`).
    func setRoute(_ route: String, cidr: String, tunnel: TunnelController) async {
        guard let id = network?.string("id") else {
            return
        }
        await send(.meshSetSubnetRoute(network: id, cidr: cidr, route: route), tunnel: tunnel)
    }

    /// The network's default path policy: `latency` or `hops` (kernel 0.5).
    func setPolicy(_ policy: String, tunnel: TunnelController) async {
        guard let id = network?.string("id") else {
            return
        }
        await sendRouting(network: id, policy: policy, tunnel: tunnel)
    }

    /// Asks for a move to another region (kernel 0.4); the reason is trimmed and cut at 500 characters. True when the
    /// engine took it.
    func requestRegion(_ region: String, reason: String, tunnel: TunnelController) async -> Bool {
        guard MeshSupport.v04Enabled, self.region.bool("canRequest"), let id = network?.string("id") else {
            return false
        }
        await send(.meshRequestRegion(network: id, region: region, reason: MeshRegionRequest.reason(reason)), tunnel: tunnel)
        return refusal == nil
    }

    /// Withdraws a pending request (T0, no confirmation). An `unsupported` or `not_found` answer stays in
    /// `refusal` and is not retried.
    func withdrawRegionRequest(tunnel: TunnelController) async {
        guard MeshSupport.v04Enabled, region.bool("canWithdraw"), let id = network?.string("id") else {
            return
        }
        await send(.meshWithdrawRegionRequest(network: id), tunnel: tunnel)
        // `not_found` here is the request, already decided or gone, not the network.
        if refusal?.code == "not_found" {
            refusal = RuntimeControl.Refusal(code: "region_request_not_found", detail: refusal?.detail)
        }
    }

    /// Relaying for other members on or off (a Mac's full node; `canSetRelay` is false elsewhere). The engine goes
    /// first and its refusal stays in `refusal` (the two reasons the user can act on get words of their own); then the
    /// choice is saved in the network, which every start hands to the engine, and the profile is applied. When the
    /// saved copy or the profile cannot take it, the old value is sent back and the failure shows in `refusal`.
    func setRelay(_ enabled: Bool, tunnel: TunnelController) async {
        guard MeshSupport.v04Enabled, region.bool("canSetRelay"), let id = network?.string("id"),
              let before = MeshNetworkLibrary.load().first(where: { $0.name == id })
        else {
            return
        }
        if !enabled, before.waypointRelay {
            refusal = RuntimeControl.Refusal(code: "relay_waypoint_on", detail: nil)
            return
        }
        await send(.meshSetRelay(network: id, enabled: enabled), tunnel: tunnel)
        if let failed = refusal {
            refusal = RuntimeControl.Refusal(
                code: MeshRelay.refusalCode(failed.code, detail: failed.detail),
                detail: failed.detail
            )
            return
        }
        let saves = MeshNetworkLibrary.setRelay(id, enabled)
        saved = MeshNetworkLibrary.load()
        if saves, await tunnel.applyMeshNetworks() {
            return
        }
        if saves {
            MeshNetworkLibrary.setRelay(id, before.relay)
            saved = MeshNetworkLibrary.load()
        }
        await send(.meshSetRelay(network: id, enabled: before.relay), tunnel: tunnel)
        refusal = refusal == nil
            ? RuntimeControl.Refusal(code: "relay_not_saved", detail: nil)
            : RuntimeControl.Refusal(code: "relay_not_restored", detail: nil)
    }

    func setHostMode(_ enabled: Bool, tunnel: TunnelController) async {
        guard MeshSupport.v04Enabled, let id = network?.string("id") else {
            return
        }
        await send(.meshSetHostMode(network: id, enabled: enabled), tunnel: tunnel)
    }

    /// Advertises a local subnet to the network (full nodes, kernel 0.4), or stops.
    func advertise(_ cidr: String, tunnel: TunnelController) async {
        guard MeshSupport.v04Enabled, let id = network?.string("id") else {
            return
        }
        await send(.meshAdvertise(network: id, cidr: cidr), tunnel: tunnel)
    }

    func withdraw(_ cidr: String, tunnel: TunnelController) async {
        guard MeshSupport.v04Enabled, let id = network?.string("id") else {
            return
        }
        await send(.meshWithdraw(network: id, cidr: cidr), tunnel: tunnel)
    }

    /// The custom paths before the last removal, for 撤销 (T0); nil when there is nothing to undo.
    private(set) var removedPaths: [MeshRoutingPath]?

    /// Removes a custom path, by id; the list before it can be put back with `undoPathRemoval`.
    func removePath(_ pathID: String, tunnel: TunnelController) async {
        guard let id = network?.string("id"),
              let before = MeshPaths.routing(status: status),
              let after = MeshPaths.routing(status: status, remove: pathID)
        else {
            return
        }
        await sendRouting(network: id, paths: after, tunnel: tunnel)
        removedPaths = refusal == nil ? before : nil
    }

    func undoPathRemoval(tunnel: TunnelController) async {
        guard let id = network?.string("id"), let paths = removedPaths else {
            return
        }
        removedPaths = nil
        await sendRouting(network: id, paths: paths, tunnel: tunnel)
    }

    /// Adds a custom path, replacing one to the same target. False when a member on it has no virtual address.
    func addPath(_ draft: MeshPaths.Draft, tunnel: TunnelController) async -> Bool {
        guard let id = network?.string("id"), let paths = MeshPaths.routing(status: status, add: draft) else {
            return false
        }
        removedPaths = nil
        await sendRouting(network: id, paths: paths, tunnel: tunnel)
        return true
    }

    /// Replaces the custom path `pathID` with `draft` (the Mac's 编辑); the target may change. False when a member on
    /// it has no virtual address.
    func editPath(_ pathID: String, with draft: MeshPaths.Draft, tunnel: TunnelController) async -> Bool {
        guard let id = network?.string("id"),
              let paths = MeshPaths.routing(status: status, remove: pathID, add: draft)
        else {
            return false
        }
        removedPaths = nil
        await sendRouting(network: id, paths: paths, tunnel: tunnel)
        return true
    }

    // MARK: Bidirectional waypoint (the Mac's 本机)

    /// The grant taken back last, with the place it had, for 撤销 (T0); nil when there is nothing to undo.
    private(set) var removedGrant: (place: Int, grant: MeshWaypointGrant, name: String)?

    /// The setting as the page shows it (`MeshBidirectional.view`, `waypoint`): nil where it is not offered.
    var waypoint: MeshObject? {
        bidirectional.object("waypoint")
    }

    /// Turns 「作为双向途经点」 on or off; the grants stay as they are.
    func setWaypoint(enabled: Bool, tunnel: TunnelController) async {
        var setting = MeshWaypointSetting(view: waypoint?.raw)
        setting.enabled = enabled
        removedGrant = nil
        _ = await saveWaypoint(setting, tunnel: tunnel)
    }

    /// Adds a grant (the member by its verified key). True when the engine and the saved network took it.
    func addGrant(_ grant: MeshWaypointGrant, tunnel: TunnelController) async -> Bool {
        var setting = MeshWaypointSetting(view: waypoint?.raw)
        if !setting.grants.contains(grant) {
            setting.grants.append(grant)
        }
        removedGrant = nil
        return await saveWaypoint(setting, tunnel: tunnel)
    }

    /// Takes the grant at `place` back, which 撤销 puts back; `name` is the member as the page showed it.
    func removeGrant(at place: Int, name: String, tunnel: TunnelController) async {
        var setting = MeshWaypointSetting(view: waypoint?.raw)
        guard setting.grants.indices.contains(place) else {
            return
        }
        let grant = setting.grants.remove(at: place)
        if await saveWaypoint(setting, tunnel: tunnel) {
            removedGrant = (place, grant, name)
        } else {
            removedGrant = nil
        }
    }

    func undoGrantRemoval(tunnel: TunnelController) async {
        guard let taken = removedGrant else {
            return
        }
        removedGrant = nil
        _ = await saveWaypoint(MeshWaypointSetting(view: waypoint?.raw).putting(taken.grant, at: taken.place), tunnel: tunnel)
    }

    func dismissGrantUndo() {
        removedGrant = nil
    }

    /// Sends the setting to the engine, then keeps it in the saved network, which every start hands to the engine, and
    /// applies the profile. The engine goes first and its refusal stays in `refusal`; when the saved copy or the profile
    /// cannot take it, the old setting is sent back and the failure shows in `refusal` (`waypoint_not_saved`, or
    /// `waypoint_not_restored` when the engine does not take the old one back). Nothing is sent for a network that is
    /// not saved here, a device-managed one, or an engine without the command (the page does not offer the controls).
    private func saveWaypoint(_ wanted: MeshWaypointSetting, tunnel: TunnelController) async -> Bool {
        guard MeshSupport.v04Enabled, waypoint?.bool("canEdit") == true, let id = network?.string("id"),
              let before = MeshNetworkLibrary.load().first(where: { $0.name == id })
        else {
            return false
        }
        let setting: MeshWaypointSetting
        switch MeshWaypoint.checked(wanted, in: before) {
        case let .success(checked):
            setting = checked
        case let .failure(failure):
            refusal = RuntimeControl.Refusal(code: failure.rawValue, detail: nil)
            return false
        }
        let old = before.waypointSetting
        busyDepth += 1
        busy = true
        defer {
            busyDepth -= 1
            busy = busyDepth > 0
        }
        await send(.meshSetBidirectionalWaypoint(network: id, setting: setting), tunnel: tunnel)
        guard refusal == nil else {
            return false
        }
        let saves = MeshNetworkLibrary.setWaypoint(id, setting)
        saved = MeshNetworkLibrary.load()
        if saves, await tunnel.applyMeshNetworks() {
            await refresh(tunnel)
            return true
        }
        if saves {
            MeshNetworkLibrary.setWaypoint(id, old)
            saved = MeshNetworkLibrary.load()
        }
        await send(.meshSetBidirectionalWaypoint(network: id, setting: old), tunnel: tunnel)
        refusal = refusal == nil
            ? RuntimeControl.Refusal(code: "waypoint_not_saved", detail: nil)
            : RuntimeControl.Refusal(code: "waypoint_not_restored", detail: nil)
        return false
    }

    func clearRefusal() {
        refusal = nil
    }

    /// Sets the network's custom paths and/or default policy in the running engine and in the saved network, so that
    /// the next start (which hands the saved configuration to the engine) keeps them: the engine alone holds an edit
    /// only until it stops. The engine goes first; its refusal stays in `refusal` and nothing is saved. When the
    /// saved copy or the tunnel profile cannot be written, the engine is sent what was saved and the failure shows
    /// in `refusal`, so the page and the saved network never disagree. A network that is not saved here (one the
    /// user's own profile names) is refused: its configuration is not ours to change.
    private func sendRouting(
        network id: String,
        paths: [MeshRoutingPath]? = nil,
        policy: String? = nil,
        tunnel: TunnelController
    ) async {
        guard !editingNetwork else { return }
        busyDepth += 1
        busy = true
        defer {
            busyDepth -= 1
            busy = busyDepth > 0
        }
        guard let before = MeshNetworkLibrary.load().first(where: { $0.name == id }), let old = before.routing else {
            refusal = RuntimeControl.Refusal(code: "routing_not_saved", detail: nil)
            return
        }
        // A list that asks for a bidirectional path, or a saved network that already holds one, goes only to an engine
        // that lists the feature; the list is never sent without the option instead (`client-core`'s `prepare_paths`).
        if let paths, MeshPaths.involvesBidirectional(paths) || MeshPaths.involvesBidirectional(old.paths),
           !bidirectional.bool("canEdit")
        {
            refusal = RuntimeControl.Refusal(code: "bidirectional_unsupported", detail: nil)
            return
        }
        func command(_ paths: [MeshRoutingPath]?, _ policy: String?) -> [RuntimeControl] {
            var commands: [RuntimeControl] = []
            if let paths {
                commands.append(.meshSetPaths(network: id, paths: paths))
            }
            if let policy {
                commands.append(.meshSetPolicy(network: id, policy: policy))
            }
            return commands
        }
        var taken: [RuntimeControl] = []
        for next in command(paths, policy) {
            await send(next, tunnel: tunnel)
            guard refusal == nil else {
                // What the engine already took goes back, so a half-applied edit is not left behind.
                await restoreRouting(network: id, old: old, paths: taken.isEmpty ? nil : paths, policy: nil, tunnel: tunnel)
                return
            }
            taken.append(next)
        }
        guard MeshNetworkLibrary.setRouting(id, paths: paths, policy: policy) else {
            await restoreRouting(network: id, old: old, paths: paths, policy: policy, tunnel: tunnel)
            return
        }
        saved = MeshNetworkLibrary.load()
        if !(await tunnel.applyMeshNetworks()) {
            // The profile did not take it: the saved network goes back too, for the fields this edit changed only.
            let storeBack = MeshNetworkLibrary.setRouting(
                id,
                paths: paths == nil ? nil : old.paths,
                policy: policy == nil ? nil : old.policy
            )
            saved = MeshNetworkLibrary.load()
            await restoreRouting(
                network: id, old: old, paths: paths, policy: policy, tunnel: tunnel, stored: storeBack
            )
        }
    }

    /// Sends the engine the saved `old` paths and policy for what an edit changed, then says the edit was not saved.
    /// When the engine does not take them back (or the saved copy could not be put back, `stored` false), the answer
    /// is `routing_not_restored`: the engine and the saved network disagree until the next start.
    private func restoreRouting(
        network id: String,
        old: (paths: [MeshRoutingPath], policy: String),
        paths: [MeshRoutingPath]?,
        policy: String?,
        tunnel: TunnelController,
        stored: Bool = true
    ) async {
        let failure = refusal
        var restored = stored
        if paths != nil {
            await send(.meshSetPaths(network: id, paths: old.paths), tunnel: tunnel)
            restored = restored && refusal == nil
        }
        if policy != nil {
            await send(.meshSetPolicy(network: id, policy: old.policy), tunnel: tunnel)
            restored = restored && refusal == nil
        }
        refusal = restored
            ? failure ?? RuntimeControl.Refusal(code: "routing_not_saved", detail: nil)
            : RuntimeControl.Refusal(code: "routing_not_restored", detail: nil)
    }

    private func send(_ command: RuntimeControl, tunnel: TunnelController) async {
        guard !editingNetwork else { return }
        busyDepth += 1
        busy = true
        defer {
            busyDepth -= 1
            busy = busyDepth > 0
        }
        let answer = await tunnel.control(command)
        refusal = answer == nil ? RuntimeControl.Refusal(code: "other", detail: nil) : RuntimeControl.Refusal.from(answer)
        await refresh(tunnel)
    }
}

/// The words for the mesh status values (`docs/mesh-ui.md`, 用词 and 状态).
enum MeshText {
    /// The name of a region as shown: the kernel sends no display name (`regions[].name` is empty), so the shared
    /// answers carry the code. The four default regions (docs/mesh-ui.md, 地区) are named in the window's language;
    /// another code, or a name the snapshot does give, shows as it is.
    static func region(_ name: String?) -> String {
        switch name {
        case "cn":
            return String(localized: "中国大陆")
        case "ap":
            return String(localized: "亚太")
        case "eu":
            return String(localized: "欧洲")
        case "na":
            return String(localized: "北美")
        default:
            return name ?? ""
        }
    }

    static func state(_ state: String?) -> String {
        switch state {
        case "joined":
            return String(localized: "已加入")
        case "joining":
            return String(localized: "正在加入")
        case "partial":
            return String(localized: "部分不可达")
        case "failed":
            return String(localized: "无法加入")
        default:
            return String(localized: "未加入")
        }
    }

    static func security(_ security: String?) -> String? {
        switch security {
        case "forward_secrecy":
            return String(localized: "前向保密")
        case "standard":
            return String(localized: "未启用前向保密")
        case "none":
            return String(localized: "未加密")
        default:
            return nil
        }
    }

    static func role(_ role: String?) -> String? {
        switch role {
        case "border":
            return String(localized: "边界")
        case "gateway":
            return String(localized: "网关")
        case "host":
            return String(localized: "宿主")
        case "server":
            // 主机 alone is a host name elsewhere; the role has its own key.
            return String(localized: "mesh.role.server")
        case "client":
            return String(localized: "接入端")
        default:
            return nil
        }
    }

    static func connection(_ connection: String?, hops: Int) -> String {
        switch connection {
        case "self":
            return String(localized: "本机")
        case "direct":
            // 直连 between members is Peer-to-peer; the rule policy 直连 (Direct) has its own key.
            return String(localized: "mesh.connection.direct")
        case "relay":
            return String(localized: "中转 \(hops) 跳")
        case "cross_region":
            return String(localized: "跨区 \(hops) 跳")
        case "via_host":
            return String(localized: "经宿主")
        case "via_gateway":
            return String(localized: "经网关")
        default:
            return String(localized: "不可达")
        }
    }

    /// The direct-connection state of a member in words (`members[].direct`).
    static func direct(_ word: MeshDirect.Word) -> String {
        switch word {
        case .connected:
            return String(localized: "mesh.direct.connected")
        case .connectedListener:
            return String(localized: "mesh.direct.connected_listener")
        case .connectedPunch:
            return String(localized: "mesh.direct.connected_punch")
        case .trying:
            return String(localized: "mesh.direct.trying")
        case .backoff(let failures):
            return String(localized: "mesh.direct.backoff \(failures)")
        case .backoffWait:
            return String(localized: "mesh.direct.backoff_wait")
        case .disabled:
            return String(localized: "mesh.direct.disabled")
        case .notAttempted:
            return String(localized: "mesh.direct.not_attempted")
        }
    }

    /// Why a member is not connected directly.
    static func directReason(_ reason: MeshDirect.Reason) -> String {
        switch reason {
        case .peerDisableP2p:
            return String(localized: "mesh.direct.reason.peer_disable_p2p")
        case .symmetricNat:
            return String(localized: "mesh.direct.reason.symmetric_nat")
        case .punchFailed:
            return String(localized: "mesh.direct.reason.punch_failed")
        case .noCandidates:
            return String(localized: "mesh.direct.reason.no_candidates")
        case .natUnknown:
            return String(localized: "mesh.direct.reason.nat_unknown")
        case .onDemandIdle:
            return String(localized: "mesh.direct.reason.on_demand_idle")
        }
    }

    /// This device's NAT type.
    static func nat(_ nat: MeshDirect.Nat) -> String {
        switch nat {
        case .open:
            return String(localized: "mesh.nat.open")
        case .cone:
            return String(localized: "mesh.nat.cone")
        case .symmetric:
            return String(localized: "mesh.nat.symmetric")
        case .unknown:
            return String(localized: "mesh.nat.unknown")
        }
    }

    /// Whether a member cannot be reached: its state or its connection says so. A relayed member is reachable; the
    /// kernel just does not measure its latency.
    static func unreachable(_ member: MeshObject) -> Bool {
        member.string("state") == "unreachable" || (member.string("connection") ?? "unreachable") == "unreachable"
    }

    /// 超时 only for a member, route or link that is unreachable; a value the kernel did not measure (a relayed
    /// member) is 「—」 (N13).
    static func latency(_ milliseconds: Int?, unreachable: Bool = false) -> String {
        guard let milliseconds else {
            return unreachable ? String(localized: "超时") : "—"
        }
        return "\(milliseconds) ms"
    }

    static func mark(_ mark: String) -> String? {
        switch mark {
        case "duplicate":
            return String(localized: "重名")
        case "unmanaged":
            return String(localized: "地址未受管")
        case "fallback":
            return String(localized: "已回落")
        case "first_hop_only":
            return String(localized: "仅保证第一跳")
        case "multi_source":
            return String(localized: "多源")
        case "overlap":
            return String(localized: "重叠")
        case "local_overlap":
            return String(localized: "与本机网络重叠")
        case "refused":
            return String(localized: "已拒绝")
        case "external_bridge":
            return String(localized: "外部网络桥接")
        default:
            return nil
        }
    }

    /// The tag of a subnet kind (`host_group`, `external`, `summary`); a LAN subnet has none.
    static func subnetKind(_ kind: String?) -> String? {
        switch kind {
        case "host_group":
            return String(localized: "宿主组")
        case "external":
            return String(localized: "外部网络")
        case "summary":
            return String(localized: "汇总")
        default:
            return nil
        }
    }

    /// The state of another region's summary row: `ok`, `detour` or `down`.
    static func regionLinkState(_ state: String?) -> String {
        switch state {
        case "detour":
            return String(localized: "已绕行")
        case "down":
            return String(localized: "中断")
        default:
            return String(localized: "可达")
        }
    }

    /// The state of the backbone (`self.backbone.state`).
    static func backbone(_ state: String?) -> String {
        switch state {
        case "ok":
            return String(localized: "正常")
        case "partial":
            return String(localized: "部分中断")
        case "down":
            return String(localized: "中断")
        default:
            return String(localized: "不可用")
        }
    }

    /// `self.ipForwarding`: `on`, `off` or `not_needed`; nil when the kernel does not say.
    static func ipForwarding(_ state: String?) -> String? {
        switch state {
        case "on":
            return String(localized: "已开启")
        case "off":
            return String(localized: "未开启")
        case "not_needed":
            return String(localized: "无需开启")
        default:
            return nil
        }
    }

    /// A loss ratio (0.012) as a percentage with at most one decimal: 1.2%.
    static func loss(_ ratio: Double) -> String {
        let percent = (ratio * 1000).rounded() / 10
        return "\(percent.formatted(.number.precision(.fractionLength(0 ... 1))))%"
    }

    static func pathState(_ state: String?) -> String {
        switch state {
        case "custom", "active":
            return String(localized: "自定义")
        case "fallback":
            return String(localized: "已回落")
        case "first_hop_only":
            return String(localized: "仅保证第一跳")
        default:
            return String(localized: "自动")
        }
    }

    static func policy(_ policy: String?) -> String {
        policy == "hops" ? String(localized: "跳数最低") : String(localized: "延迟最低")
    }

    static func joiningStage(_ stage: String?) -> String? {
        switch stage {
        case "connecting":
            return String(localized: "正在连接对端")
        case "assigning_address":
            return String(localized: "正在取得虚拟地址")
        case "measuring_regions":
            return String(localized: "正在测量延迟以确定地区")
        default:
            return nil
        }
    }

    /// A failure reason (`network.failure.code`, or the code of a refused command), in one sentence.
    /// The one sentence a read-only 路径 page shows: `managed` (device configuration owns the routing) or `not_saved`
    /// (the network runs from the user's own profile, so an edit would not last), as `view.mesh_paths` names it in
    /// `note`; nil when the page can be changed.
    static func pathsNote(_ note: String?) -> String? {
        switch note {
        case "managed":
            return String(localized: "此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。")
        case "not_saved":
            return String(localized: "此网络来自配置文件，选路策略与自定义路径需在配置文件中修改。")
        default:
            return nil
        }
    }

    static func failure(_ code: String?) -> String {
        switch code {
        case "unencrypted_refused":
            return String(localized: "已丢弃对端发来的未加密数据。")
        case "secret_mismatch":
            return String(localized: "加入失败：网络名称或网络密钥与对端不一致。")
        case "handshake_refused":
            return String(localized: "加入失败：握手未完成，对端关闭了连接或没有应答，常见原因是加密模式或网络密钥不一致。")
        case "security_mismatch":
            return String(localized: "加入失败：加密模式与网络不一致。")
        case "port_in_use":
            return String(localized: "无法启动组网：监听端口已被占用。")
        case "tun_in_use":
            return String(localized: "无法启动组网：虚拟网卡已被占用。")
        case "route_overlap":
            return String(localized: "无法启动组网：虚拟网段与现有路由重叠。")
        case "address_in_use":
            return String(localized: "无法加入：虚拟地址已被其他成员使用。")
        case "permission_denied":
            return String(localized: "无法启动组网：缺少系统权限。")
        case "identity_online":
            return String(localized: "无法加入：本机身份已在其他设备上线。")
        case "existing_program":
            return String(localized: "无法启动组网：本机正在运行现有组网程序。")
        case "unreachable_peers":
            return String(localized: "无法加入：对端均不可达。")
        case "peer_not_native":
            return String(localized: "已拒绝对端连接：对端非本系统节点。")
        case "native_keys_pending":
            return String(localized: "暂未加入：本机公钥尚未列入网络名单。")
        case "handshake_refused_secrecy":
            return String(localized: "加入失败：握手未完成。若对端为标准模式的网络，请移除此网络，重新添加并选择“标准”加密模式。")
        case "address_missing":
            return String(localized: "无法加入：未填写虚拟地址。请移除此网络，重新添加并填写虚拟地址。")
        case "config_rejected":
            return String(localized: "无法启动组网：网络配置被拒绝。请核对虚拟地址等设置，必要时移除后重新添加。")
        case "credentials_unavailable":
            return String(localized: "无法加入：本机未能读取此网络的密钥。请移除此网络后重新添加。")
        case "unsupported":
            return String(localized: "当前内核不支持此操作。")
        case "invalid_argument":
            return String(localized: "操作未完成：参数无效。")
        case "not_found":
            return String(localized: "操作未完成：网络不存在。")
        case "region_request_not_found":
            return String(localized: "操作未完成：没有可撤回的申请。")
        case "not_allowed":
            return String(localized: "操作未完成：网络不允许此操作。")
        case "managed_owner_conflict":
            return String(localized: "此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。")
        case "routing_not_restored":
            return String(localized: "选路设置未能保存，也未能恢复原设置；重新启动组网后将使用原设置。")
        case "routing_not_saved":
            return String(localized: "选路设置未能保存，已恢复原设置。")
        case "bidirectional_unsupported":
            return String(localized: "当前内核不支持双向路径，路径未保存。")
        case "bidirectional_invalid":
            return String(localized: "双向路径无效：须至少有一个途经点。")
        case "waypoint_invalid":
            return String(localized: "授权无效，请检查成员与目标范围。目标不能是本机地址，也不能与本网络网段重叠。")
        case "waypoint_not_full":
            return String(localized: "仅完整节点可作为双向途经点。")
        case "waypoint_not_secure":
            return String(localized: "双向途经点需要网络处于安全模式。")
        case "waypoint_relay_off":
            return String(localized: "请先开启「为其他成员转发」。")
        case "waypoint_forward_off":
            return String(localized: "请先在网络配置中开启途经点中转。")
        case "waypoint_unsupported":
            return String(localized: "当前内核不支持双向途经点，设置未保存。")
        case "edit_waypoint_standard":
            return String(localized: "此网络已开启「作为双向途经点」，无法切换为旧模式。请先在「本机」中关闭该设置。")
        case "waypoint_not_saved":
            return String(localized: "双向途经点设置未能保存，已恢复原设置。")
        case "waypoint_not_restored":
            return String(localized: "双向途经点设置未能保存，也未能恢复原设置；重新加入网络后将使用已保存的设置。")
        case "relay_waypoint_on":
            return String(localized: "无法关闭：网络配置已开启途经点中转，本机须继续为其他成员转发。请先在网络配置中关闭途经点中转。")
        case "relay_not_full":
            return String(localized: "操作未完成：本机是接入端，不能为其他成员转发。")
        case "relay_not_restored":
            return String(localized: "转发设置未能保存，也未能恢复原设置；重新加入网络后将使用已保存的设置。")
        case "relay_not_saved":
            return String(localized: "转发设置未能保存，已恢复原设置。")
        case "instance_id_changed":
            return String(localized: "无法加入：本机实例标识已变更，请重新加入。")
        case "engine_unavailable":
            return String(localized: "操作未完成：组网引擎未运行。")
        default:
            return String(localized: "操作未完成。")
        }
    }

    static func regionPending(_ name: String) -> String {
        let name = region(name)
        return String(localized: "已申请变更至\(name)，待管理者批准。")
    }

    /// 变更地区的申请已被拒绝。, then 原因：… when the administrator gave one.
    static func regionRejected(reason: String?) -> String {
        let line = String(localized: "变更地区的申请已被拒绝。")
        guard let reason else {
            return line
        }
        return line + String(localized: "原因：\(reason)")
    }

    static func regionSuggestion(_ name: String) -> String {
        let name = region(name)
        return String(localized: "至\(name)的延迟持续较低，可申请变更至\(name)。")
    }

    /// The text of a `view.mesh_notices` entry (`docs/mesh-ui.md`, 提示).
    static func notice(_ notice: MeshObject) -> String {
        let values = notice.values("values")
        func text(_ index: Int) -> String {
            guard index < values.count else {
                return ""
            }
            return values[index] as? String ?? "\(values[index])"
        }
        func number(_ index: Int) -> Int? {
            guard index < values.count, let value = values[index] as? NSNumber else {
                return nil
            }
            return value.intValue
        }
        // A region, in the notices that name one (detour 0–2, link_down 0).
        func region(_ index: Int) -> String {
            MeshText.region(text(index))
        }
        let id = notice.string("id") ?? ""
        switch id {
        case "mesh.notice.path_fallback":
            return String(localized: "自定义路径已回落：\(text(0)) 不可达。\(text(1)) 使用默认路径。")
        case "mesh.notice.path_unsupported":
            return String(localized: "自定义路径已回落：\(text(0)) 不支持按此路径转发。\(text(1)) 使用默认路径。")
        case "mesh.notice.path_pending_timeout":
            return String(localized: "自定义路径已回落：\(text(0)) 确认超时。\(text(1)) 使用默认路径。")
        case "mesh.notice.path_no_echo":
            return String(localized: "自定义路径已回落：\(text(0)) 探测无响应。\(text(1)) 使用默认路径。")
        case "mesh.notice.path_hop_limit":
            return String(localized: "自定义路径已回落：跳数超出上限。\(text(0)) 使用默认路径。")
        case "mesh.notice.detour_loss":
            let loss = number(3) ?? 0
            return String(localized: "\(region(0))至\(region(1))已改经\(region(2))：直连链路丢包 \(loss)%。")
        case "mesh.notice.detour_latency":
            if let latency = number(3) {
                return String(localized: "\(region(0))至\(region(1))已改经\(region(2))：直连链路延迟 \(latency) ms。")
            }
            return String(localized: "\(region(0))至\(region(1))已改经\(region(2))：直连链路延迟过高。")
        case "mesh.notice.partial":
            let names = (values.count > 1 ? values[1] as? [String] : nil) ?? []
            let list = names.formatted(.list(type: .and))
            return String(localized: "\(names.count) 台成员不可达：\(list)。")
        case "mesh.notice.region_rejected":
            // The reason, when the administrator gave one, follows on its own line (`regionRejected`).
            return regionRejected(reason: values.count > 1 ? text(1) : nil)
        case "mesh.notice.region_suggestion":
            return regionSuggestion(text(0))
        case "mesh.notice.link_down":
            let name = region(0)
            return String(localized: "至\(name)的跨区链路中断：\(name)的成员与子网暂不可达。")
        case "mesh.notice.acquiring":
            // The title, and the reason under it when the snapshot gives one.
            let title = String(localized: "正在取得虚拟地址")
            guard let reason = acquireReason(text(0)) else { return title }
            return title + "\n" + reason
        case "mesh.notice.address_unmanaged":
            return String(localized: "\(number(0) ?? 0) 台成员的地址未受管，地址可能变化。")
        case "mesh.notice.host_group_unreachable":
            if values.count > 1, values[1] is String {
                return String(localized: "宿主组 \(text(0)) 不可达：网关 \(text(1)) 不可达。")
            }
            return String(localized: "宿主组 \(text(0)) 不可达。")
        default:
            // `failure:<code>`, or `failure:<code>:<peer>` for a refused peer.
            let code = notice.string("key").flatMap {
                $0.hasPrefix("failure:") ? $0.dropFirst(8).split(separator: ":", maxSplits: 1).first.map(String.init) : nil
            }
            return failure(code)
        }
    }

    /// Why the address is not there yet (`self.addressAcquisition.reason`, as the catalogue id `MeshAddressPlan` names).
    static func acquireReason(_ id: String) -> String? {
        switch id {
        case "mesh.acquire.need_range": return String(localized: "尚无成员可用于推断网段，请在网络设置中指定网段。")
        case "mesh.acquire.ambiguous_range": return String(localized: "成员使用了多个网段，请在网络设置中指定网段。")
        case "mesh.acquire.exhausted": return String(localized: "网段内没有可用地址，请在网络设置中更换网段。")
        case "mesh.acquire.initial_sync": return String(localized: "正在同步成员信息。")
        case "mesh.acquire.conflict": return String(localized: "地址与其他成员冲突，正在重新选择。")
        case "mesh.acquire.save_failed": return String(localized: "无法保存选定的地址。")
        case "mesh.acquire.unavailable": return String(localized: "此设备或网络配置无法自动分配地址。")
        default: return nil
        }
    }

    /// The raw detail of a failure notice (the port, the overlapping network), shown under 技术详情.
    static func noticeDetail(_ notice: MeshObject) -> String? {
        guard notice.string("key")?.hasPrefix("failure:") == true, let value = notice.values("values").first else {
            return nil
        }
        return value as? String ?? "\(value)"
    }
}

#if DEBUG
/// The mesh status of the demo (`-AnixOpsDemo YES`, screenshots): a joined network with members in two regions and one monitor instance (监测节点).
enum MeshDemo {
    private static let snapshot = #"{"statusVersion":1,"available":true,"network":{"id":"office","name":"office","state":"joined","security":"forward_secrecy","failure":null,"joining":null,"routingPolicy":"latency","dnsSuffix":"mesh.internal","dnsEnabled":true},"self":{"id":"m-self","name":"par-phone","role":"client","address":"10.144.144.5/24","addressManaged":true,"domain":"par-phone.eu.mesh.internal","region":"eu","regionBasis":{"border":"fra-border","latencyMs":12},"regionState":"auto","regionSuggestion":{"region":"ap","currentMedianMs":120,"suggestedMedianMs":80},"relay":true,"hostMode":false,"listen":[{"transport":"tcp","port":11010},{"transport":"udp","port":11010}],"advertised":["192.168.50.0/24"],"suggestedSubnets":[{"cidr":"10.8.0.0/24","interface":"en0","public":false},{"cidr":"203.0.113.0/24","interface":"en1","public":true}],"ipForwarding":"on"},"regions":[{"code":"eu","name":"","local":true},{"code":"ap","name":"","local":false,"reachable":true},{"code":"cn","name":"","local":false,"reachable":false}],"members":[{"id":"m-1","name":"fra-border","role":"border","region":"eu","state":"online","address":"10.144.144.1/24","domain":"fra-border.eu.mesh.internal","addressManaged":true,"connection":"direct","hops":0,"transport":"udp","latencyMs":11,"path":["m-1"],"pathState":"auto","subnets":[],"vms":[],"duplicateOf":[]},{"id":"m-2","name":"ams-gw","role":"gateway","region":"eu","state":"online","address":"10.144.144.2/24","domain":"ams-gw.eu.mesh.internal","addressManaged":true,"connection":"relay","hops":1,"transport":"udp","latencyMs":24,"path":["m-1","m-2"],"pathState":"auto","subnets":["192.168.20.0/24"],"vms":[],"duplicateOf":[]},{"id":"m-3","name":"lon-host","role":"host","region":"eu","state":"online","address":"10.144.144.3/24","domain":"lon-host.eu.mesh.internal","addressManaged":true,"connection":"direct","hops":0,"transport":"tcp","latencyMs":9,"path":["m-3"],"pathState":"auto","subnets":[],"vms":[{"name":"build-1","cidr":"10.127.3.0/24","domain":"build-1.eu.mesh.internal","address":"10.127.3.2"},{"name":"db-1","cidr":"10.127.3.0/24","domain":"db-1.eu.mesh.internal","address":"10.127.3.3"}],"duplicateOf":[]},{"id":"m-5","name":"pve-home","role":"host","region":"eu","state":"online","address":"10.144.144.6/24","domain":"pve-home.eu.mesh.internal","addressManaged":true,"connection":"direct","hops":0,"transport":"udp","latencyMs":15,"path":["m-5"],"pathState":"auto","subnets":[],"vms":[],"duplicateOf":[],"bridgesExternal":true},{"id":"m-9","name":"HealthCheckNode","hostname":"HealthCheckNode","role":"client","region":"eu","state":"online","connection":"relay","hops":1,"transport":"tcp","path":[],"pathState":"auto","subnets":[],"vms":[],"duplicateOf":[]}],"subnets":[{"cidr":"192.168.20.0/24","region":"eu","advertisers":[{"member":"m-2","inUse":true}],"latencyMs":26,"path":["m-1","m-2"],"state":"ok","overlaps":[],"localOverlap":false,"route":"mesh"},{"cidr":"10.127.3.0/24","region":"eu","kind":"host_group","hostGroup":{"gateway":"dev-7f2a","backupGateway":"dev-91c4"},"advertisers":[{"member":"m-3","inUse":true}],"latencyMs":9,"path":["m-3"],"state":"ok","overlaps":[],"localOverlap":false,"route":"mesh"},{"cidr":"100.101.2.3/32","region":"eu","kind":"external","name":"nas","bridge":"dev-3b10","advertisers":[{"member":"m-5","inUse":true}],"latencyMs":15,"path":["m-5"],"state":"ok","overlaps":[],"localOverlap":false,"route":"mesh"},{"cidr":"10.151.0.0/16","region":"ap","kind":"summary","advertisers":[{"member":"m-1","inUse":true}],"latencyMs":231,"path":["m-1"],"state":"ok","overlaps":[],"localOverlap":false,"route":"mesh"},{"cidr":"10.152.0.0/16","region":"cn","kind":"summary","advertisers":[{"member":"m-1","inUse":true}],"latencyMs":null,"path":[],"state":"unreachable","overlaps":[],"localOverlap":false,"route":"mesh"}],"links":[],"refusedAdvertisements":0}"#

    /// The snapshot as the screenshots of every platform start from. The Mac's paths page lists the links between
    /// the regions and two custom paths (as the other desktops' demos do); the iOS screenshots keep the snapshot as
    /// it was.
    private static var base: String {
        #if os(macOS)
        let links = #"[{"from":"eu","to":"ap","via":null,"borders":["m-1"],"latencyMs":231,"loss":0.012,"state":"ok","reason":null},{"from":"eu","to":"cn","via":null,"borders":["m-1"],"latencyMs":null,"state":"down","reason":null}]"#
        let paths = #"[{"id":"p-1","target":{"peer":"m-3"},"via":["m-1"],"state":"active"},{"id":"p-2","target":{"subnet":"192.168.20.0/24"},"via":["m-1"],"state":"active"}]"#
        // This Mac is a full node, not a phone: a host-less personal computer, the role 主机, named like one.
        return snapshot
            .replacingOccurrences(of: "par-phone", with: "par-mac")
            .replacingOccurrences(of: #""role":"client""#, with: #""role":"server""#)
            .replacingOccurrences(of: #""links":[]"#, with: #""links":"# + links + #","paths":"# + paths)
        #else
        return snapshot
        #endif
    }

    /// The snapshot, or with `-AnixOpsMeshVariant pending` / `rejected` the one with a region change request made, or
    /// refused with the administrator's reason (screenshots of the region row and the request panel); `unmanaged` marks
    /// the gateway, and `unmanaged-client` marks an access endpoint in a managed network.
    static var status: String {
        guard let variant = UserDefaults.standard.string(forKey: "AnixOpsMeshVariant"),
              ["pending", "rejected", "unmanaged", "unmanaged-client", "paths", "acquiring"].contains(variant),
              var object = try? JSONSerialization.jsonObject(with: Data(base.utf8)) as? [String: Any],
              var own = object["self"] as? [String: Any]
        else {
            return base
        }
        if variant == "paths" {
            // The custom paths page of the phone: the links between the regions and two custom paths, as the Mac's demo has.
            object["links"] = [
                ["from": "eu", "to": "ap", "via": NSNull(), "borders": ["m-1"], "latencyMs": 231, "loss": 0.012, "state": "ok", "reason": NSNull()],
                ["from": "eu", "to": "cn", "via": NSNull(), "borders": ["m-1"], "latencyMs": NSNull(), "state": "down", "reason": NSNull()]
            ]
            object["paths"] = [
                ["id": "p-1", "target": ["peer": "m-3"], "via": ["m-1"], "state": "active"],
                ["id": "p-2", "target": ["subnet": "192.168.20.0/24"], "via": ["m-1"], "state": "active"]
            ]
            guard let data = try? JSONSerialization.data(withJSONObject: object), let text = String(data: data, encoding: .utf8) else {
                return base
            }
            return text
        }
        if variant == "acquiring" {
            // The device has no address yet: no member shows the range, so the user has to give one (1.4.0).
            own.removeValue(forKey: "address")
            own["addressAcquisition"] = ["state": "acquiring", "reason": "need_range"]
            object["self"] = own
            guard let data = try? JSONSerialization.data(withJSONObject: object), let text = String(data: data, encoding: .utf8) else {
                return base
            }
            return text
        }
        if variant == "unmanaged" || variant == "unmanaged-client" {
            if variant == "unmanaged-client" {
                var network = object["network"] as? [String: Any] ?? [:]
                network["kind"] = "managed"
                object["network"] = network
                var members = object["members"] as? [[String: Any]] ?? []
                for index in members.indices where members[index]["name"] as? String == "fra-border" {
                    members[index]["role"] = "client"
                    members[index]["addressManaged"] = false
                }
                object["members"] = members
            } else {
                var members = object["members"] as? [[String: Any]] ?? []
                for index in members.indices where members[index]["name"] as? String == "ams-gw" {
                    members[index]["addressManaged"] = false
                }
                object["members"] = members
            }
            guard let data = try? JSONSerialization.data(withJSONObject: object), let text = String(data: data, encoding: .utf8) else {
                return base
            }
            return text
        }
        own.removeValue(forKey: "regionSuggestion")
        var request: [String: Any] = ["id": "req-1", "region": "ap", "state": variant]
        if variant == "pending" {
            own["regionState"] = "pending"
        } else {
            request["rejectReason"] = String(localized: "亚太暂不接收新成员。")
        }
        own["regionRequest"] = request
        object["self"] = own
        guard let data = try? JSONSerialization.data(withJSONObject: object), let text = String(data: data, encoding: .utf8) else {
            return base
        }
        return text
    }
}
#endif

extension MeshSupport {
    /// Whether the page shows the kernel 0.4 parts: the release gate (`v04Enabled`), or the made-up demo snapshot of
    /// the screenshots (`-AnixOpsDemo YES`), which has no engine behind it and sends no 0.4 command.
    @MainActor static var showsV04: Bool {
        // The demo flag exists only in debug builds (`TunnelController.isDemo` is `#if DEBUG`), like the other demo
        // checks; a release archive sees the release gate alone.
        #if DEBUG
        // `||` takes its right side as a nonisolated autoclosure, so read the main-actor flag first.
        let demo = TunnelController.isDemo
        return v04Enabled || demo
        #else
        return v04Enabled
        #endif
    }
}
