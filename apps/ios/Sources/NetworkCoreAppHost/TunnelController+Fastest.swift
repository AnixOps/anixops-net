import Foundation
import NetworkCoreBridge

/// What `TunnelController.pickFastest` did.
enum FastestPickOutcome: Equatable {
    /// The node was made the current one.
    case picked(name: String, millis: Int)
    /// The fastest node already is the current one.
    case alreadyCurrent(name: String, millis: Int)
    /// No node answered the delay test.
    case noneReachable
    /// The subscription's rules choose the nodes, or it does not exist, so there is no node to pick.
    case notApplicable
    /// The node was made the current one, but the Keychain did not take it; the text says so.
    case notSaved(String)
    /// Another pick is running.
    case busy
}

extension TunnelController {
    /// Tests the nodes of a group (`among`, or all of them), then makes the fastest one the current node (清单 P5).
    /// `automatic` is the 30-minute pick: it switches only for a clearly better node (`FastestNode.isWorthSwitching`).
    @discardableResult
    func pickFastest(inGroup groupID: String, among ids: Set<String>? = nil, automatic: Bool = false) async -> FastestPickOutcome {
        guard !pickingFastest else {
            return .busy
        }
        guard !automatic || mayRun(.autoFastest),
              let group = subscriptions.group(id: groupID), !group.library.routesByRules else {
            return .notApplicable
        }
        pickingFastest = true
        defer { pickingFastest = false }
        await testLatency(groupID: groupID, nodeIDs: ids)
        func millis(_ node: NativeImportReport.Node) -> Int? {
            if case let .millis(value)? = latencies[Self.latencyKey(group: groupID, node: node.id)] {
                return value
            }
            return nil
        }
        let candidates = group.library.nodes.filter { ids?.contains($0.id) ?? true }
        guard let best = FastestNode.pick(from: candidates, latency: millis), let bestMillis = millis(best) else {
            return .noneReachable
        }
        let isCurrent = subscriptions.activeID == groupID && group.library.selectedID == best.id
        if isCurrent {
            return .alreadyCurrent(name: best.displayName, millis: bestMillis)
        }
        if automatic {
            let current = group.library.selectedID.flatMap { id in group.library.node(id: id) }
            let currentMillis = subscriptions.activeID == groupID ? current.flatMap(millis) : nil
            guard FastestNode.isWorthSwitching(currentMillis: currentMillis, bestMillis: bestMillis) else {
                return .alreadyCurrent(name: current?.displayName ?? best.displayName, millis: currentMillis ?? bestMillis)
            }
        }
        await selectNode(best.id, inGroup: groupID, automatic: automatic)
        if subscriptionsUnsaved {
            return .notSaved(Self.subscriptionsNotSavedText)
        }
        return .picked(name: best.displayName, millis: bestMillis)
    }

    func setAutoFastest(_ on: Bool) {
        guard on != autoFastest else {
            return
        }
        autoFastest = on
        UserDefaults.standard.set(on, forKey: FastestNode.AutoPick.storageKey)
        lastAutoFastest = nil
        if on {
            Task { await runAutoFastestIfDue() }
        }
    }

    /// The 30-minute pick for the active subscription, when the setting is on and one is due. Called by a loop that
    /// looks once a minute; a subscription whose rules choose the nodes has nothing to pick.
    func runAutoFastestIfDue(now: Date = Date()) async {
        guard autoFastest, loaded, !pickingFastest, mayRun(.autoFastest),
              FastestNode.AutoPick.isDue(last: lastAutoFastest, now: now),
              let activeID = subscriptions.activeID
        else {
            return
        }
        lastAutoFastest = now
        await pickFastest(inGroup: activeID, automatic: true)
    }
}

extension FastestPickOutcome {
    /// What the user is told; nil when nothing happened worth telling.
    var message: String? {
        switch self {
        case let .picked(name, millis):
            return String(localized: "已切换到最快节点“\(name)”，\(millis) 毫秒。")
        case let .alreadyCurrent(name, millis):
            return String(localized: "当前节点“\(name)”已是最快，\(millis) 毫秒。")
        case .noneReachable:
            return String(localized: "没有节点测速成功，请检查网络后重试。")
        case .notApplicable:
            return String(localized: "这个订阅按规则分流，节点由策略组决定，不能选择最快节点。")
        case let .notSaved(text):
            return text
        case .busy:
            return nil
        }
    }
}
