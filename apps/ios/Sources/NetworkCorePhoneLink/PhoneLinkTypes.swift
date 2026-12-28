import Foundation
import NetworkCoreBridge

// What passes between a paired computer and the app (docs/mcp-mobile.md). The answers are the types of
// `crates/client-mcp/src/backend.rs` as JSON; `crates/client-mcp/tests/fixtures/phone_answers.json` is read by the
// Rust tests and by `PhoneLinkTypesTests`, so the two sides cannot drift apart. The log's lines are `AgentLogLine`.

/// A paired computer. Its id is the base64url SHA-256 of its certificate.
public struct PhoneLinkComputer: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String

    public init(id: String, name: String) {
        self.id = id
        self.name = name
    }
}

/// `agent.status`: `client_mcp::Status`.
public struct PhoneLinkStatus: Codable, Equatable, Sendable {
    public enum Connection: String, Codable, Sendable {
        case disconnected
        case connecting
        case connected
        case disconnecting
    }

    public var connection: Connection
    public var mode: String?
    public var subscription: String?
    public var node: String?
    public var takeover: String?

    public init(
        connection: Connection,
        mode: String? = nil,
        subscription: String? = nil,
        node: String? = nil,
        takeover: String? = nil
    ) {
        self.connection = connection
        self.mode = mode
        self.subscription = subscription
        self.node = node
        self.takeover = takeover
    }

    /// The app's state as the core of the other platforms reports it (`agent_status`): a subscription named like a
    /// location (a link or a path) is left out.
    public init(connected: Bool, mode: ProxyMode, subscription: String?, node: String?, takeover: TrafficTakeover) {
        self.init(
            connection: connected ? .connected : .disconnected,
            mode: mode.rawValue,
            subscription: subscription.flatMap { $0.contains("/") || $0.contains("\\") ? nil : $0 },
            node: node,
            takeover: connected ? (takeover.routesTraffic ? "tun" : "system_proxy") : nil
        )
    }

    enum CodingKeys: String, CodingKey {
        case connection
        case mode
        case subscription
        case node
        case takeover
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(connection, forKey: .connection)
        // `null` rather than no field, as the core writes it.
        try container.encode(mode, forKey: .mode)
        try container.encode(subscription, forKey: .subscription)
        try container.encode(node, forKey: .node)
        try container.encode(takeover, forKey: .takeover)
    }
}

/// One node of `agent.nodes`: `client_mcp::Node`. No address and no credential.
public struct PhoneLinkNode: Codable, Equatable, Sendable {
    public var name: String
    public var `protocol`: String
    public var latencyMs: UInt32?
    public var selected: Bool

    public init(name: String, protocol: String, latencyMs: UInt32? = nil, selected: Bool) {
        self.name = name
        self.protocol = `protocol`
        self.latencyMs = latencyMs
        self.selected = selected
    }

    enum CodingKeys: String, CodingKey {
        case name
        case `protocol`
        case latencyMs = "latency_ms"
        case selected
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(name, forKey: .name)
        try container.encode(`protocol`, forKey: .protocol)
        try container.encode(latencyMs, forKey: .latencyMs)
        try container.encode(selected, forKey: .selected)
    }
}

/// One subscription of `agent.nodes`: `client_mcp::NodeGroup`.
public struct PhoneLinkNodeGroup: Codable, Equatable, Sendable {
    public var name: String
    public var current: Bool
    public var nodes: [PhoneLinkNode]

    public init(name: String, current: Bool, nodes: [PhoneLinkNode]) {
        self.name = name
        self.current = current
        self.nodes = nodes
    }

    /// Every subscription with nodes, the one in use first. `latency` is the last delay test's milliseconds of a
    /// node, by group id and node id.
    public static func list(
        _ subscriptions: SubscriptionGroups,
        latency: (String, String) -> Int?
    ) -> [PhoneLinkNodeGroup] {
        let active = subscriptions.activeID
        let ordered = subscriptions.groups.filter { $0.id == active }
            + subscriptions.groups.filter { $0.id != active }
        return ordered.filter { !$0.library.nodes.isEmpty }.map { group in
            let current = group.id == active
            return PhoneLinkNodeGroup(
                name: group.name,
                current: current,
                nodes: group.library.nodes.map { node in
                    PhoneLinkNode(
                        name: node.name,
                        protocol: node.protocol,
                        latencyMs: latency(group.id, node.id).flatMap { UInt32(exactly: $0) },
                        selected: current && group.library.selectedID == node.id
                    )
                }
            )
        }
    }
}
