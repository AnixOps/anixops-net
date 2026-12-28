import Foundation
import NetworkCoreBridge
import NetworkExtension

// The commands another program asks of the app, on the window's own code: the Mac's `anixops` command-line tool and
// MCP program (`MacControlService`) and a paired computer of the iPhone (`PhoneLinkHostAdapter`). Each answers why it
// did not happen as an `AppCommandFailure`; the callers word it for their own readers.

/// Why a command did not happen.
enum AppCommandFailure: Error, Equatable {
    /// Nothing is imported yet.
    case nothingImported
    /// Rule mode without a node list.
    case needsRules
    case groupNotFound
    case nodeNotFound
    /// Several subscriptions have the node and none of them is in use.
    case ambiguousNode
    case connectFailed
    case connectTimeout
    case disconnectTimeout
    case modeFailed
    case selectFailed
    /// The subscription groups could not be saved.
    case notSaved
    case notConnected
    case engineFailed

    /// The sentence an AI tool is given.
    var agentSentence: String {
        switch self {
        case .groupNotFound, .nodeNotFound:
            return "No subscription or node has that name."
        case .needsRules, .ambiguousNode:
            return "The action is not possible now: several subscriptions have that node, or the mode needs rules this subscription does not have."
        case .nothingImported:
            return "The action is not possible now: nothing is imported yet."
        case .connectTimeout, .disconnectTimeout:
            return "AnixOps Net did not finish the action in time."
        case .notConnected:
            return "AnixOps Net is not connected."
        case .connectFailed, .modeFailed, .selectFailed, .notSaved, .engineFailed:
            return "AnixOps Net could not take the action."
        }
    }
}

extension TunnelController {
    /// Connects and waits until the tunnel is up.
    func commandConnect() async -> AppCommandFailure? {
        if connection == .connected {
            return nil
        }
        if !canConnect, connection == .disconnected || connection == .invalid {
            return .nothingImported
        }
        if !isConnected {
            toggle()
        }
        let started = Date()
        while Date().timeIntervalSince(started) < 40 {
            try? await Task.sleep(for: .milliseconds(250))
            switch connection {
            case .connected:
                return nil
            case .disconnected, .invalid:
                // Saving the profile or activating the system extension comes first; give it a moment.
                if Date().timeIntervalSince(started) > 5 {
                    return .connectFailed
                }
            default:
                break
            }
        }
        return .connectTimeout
    }

    /// Disconnects and waits until the tunnel is down.
    func commandDisconnect() async -> AppCommandFailure? {
        if isConnected {
            toggle()
        }
        let started = Date()
        while connection != .disconnected, connection != .invalid {
            guard Date().timeIntervalSince(started) < 20 else {
                return .disconnectTimeout
            }
            try? await Task.sleep(for: .milliseconds(250))
        }
        return nil
    }

    func commandSetMode(_ next: ProxyMode) async -> AppCommandFailure? {
        if !canConnect, connection == .disconnected || connection == .invalid {
            return .nothingImported
        }
        if next == .rule, library == nil {
            return .needsRules
        }
        await setMode(next)
        return mode == next ? nil : .modeFailed
    }

    /// A group by id, then by exact name, then by name ignoring case when only one matches.
    func commandFindGroup(_ query: String) -> SubscriptionGroup? {
        let groups = subscriptions.groups
        if let group = groups.first(where: { $0.id == query }) ?? groups.first(where: { $0.name == query }) {
            return group
        }
        let folded = groups.filter { $0.name.caseInsensitiveCompare(query) == .orderedSame }
        return folded.count == 1 ? folded[0] : nil
    }

    /// A node by id, then by exact name, then by name ignoring case when only one matches.
    static func commandFindNode(_ query: String, in nodes: [NativeImportReport.Node]) -> NativeImportReport.Node? {
        if let node = nodes.first(where: { $0.id == query }) ?? nodes.first(where: { $0.name == query }) {
            return node
        }
        let folded = nodes.filter { $0.name.caseInsensitiveCompare(query) == .orderedSame }
        return folded.count == 1 ? folded[0] : nil
    }

    /// The node `query` names, in the subscription `filter` names when given; of several with that name, the one in the
    /// subscription in use.
    func commandResolveNode(
        _ query: String,
        group filter: String?
    ) -> Result<(group: SubscriptionGroup, node: NativeImportReport.Node), AppCommandFailure> {
        let candidates: [SubscriptionGroup]
        if let filter {
            guard let group = commandFindGroup(filter) else {
                return .failure(.groupNotFound)
            }
            candidates = [group]
        } else {
            candidates = subscriptions.groups
        }
        var matches: [(group: SubscriptionGroup, node: NativeImportReport.Node)] = []
        for group in candidates {
            if let node = Self.commandFindNode(query, in: group.library.nodes) {
                matches.append((group: group, node: node))
            }
        }
        if matches.count > 1, let active = matches.first(where: { $0.group.id == subscriptions.activeID }) {
            matches = [active]
        }
        guard let match = matches.first else {
            return .failure(.nodeNotFound)
        }
        return matches.count == 1 ? .success(match) : .failure(.ambiguousNode)
    }

    /// Selects the node and answers its name.
    func commandSelect(node query: String, group filter: String?) async -> Result<String, AppCommandFailure> {
        let match: (group: SubscriptionGroup, node: NativeImportReport.Node)
        switch commandResolveNode(query, group: filter) {
        case let .success(found):
            match = found
        case let .failure(failure):
            return .failure(failure)
        }
        await selectNode(match.node.id, inGroup: match.group.id)
        guard !subscriptionsUnsaved else {
            return .failure(.notSaved)
        }
        let current = subscriptions
        guard current.activeID == match.group.id,
              current.group(id: match.group.id)?.library.selectedID == match.node.id
        else {
            return .failure(.selectFailed)
        }
        return .success(match.node.name)
    }

    /// Takes an action of an AI tool that the user confirmed; nil once it is done.
    func agentTake(_ action: AgentAction) async -> AppCommandFailure? {
        switch action {
        case .connect:
            return await commandConnect()
        case .disconnect:
            return await commandDisconnect()
        case let .setMode(mode):
            return await commandSetMode(mode)
        case let .selectNode(node, group):
            if case let .failure(failure) = await commandSelect(node: node, group: group) {
                return failure
            }
            return nil
        case .testNodeDelays:
            await testLatency()
            return nil
        case let .setCapture(on):
            return await agentEngineAction(.setCapture(on))
        case .clearCapture:
            return await agentEngineAction(.clearCapture)
        case let .closeConnection(id):
            return await agentEngineAction(.closeConnection(id))
        }
    }

    /// An engine request of an action, sent as the window sends it, so the app's own view of capture stays right.
    private func agentEngineAction(_ command: RuntimeControl) async -> AppCommandFailure? {
        guard connection == .connected else {
            return .notConnected
        }
        guard await tunnelControl(command) != nil else {
            return .engineFailed
        }
        return nil
    }
}
