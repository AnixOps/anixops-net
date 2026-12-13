import Foundation

/// Monitor instances in the member list (监测节点): the Swift side of `client-view`'s `mesh::monitor`.
///
/// The online monitoring service joins a network with short-lived instances. They are not devices of the
/// user, so the member list gathers them in one collapsed group and every count leaves them out. A member
/// is a monitor instance only when its host name is exactly `HealthCheckNode`, it has no virtual address
/// and it is reachable only through a relay. The host name alone never decides.
extension MeshView {
    /// The host name the monitoring service's instances carry. Compared exactly, case included.
    static let monitorHostname = "HealthCheckNode"

    /// Whether `member` is a monitor instance: host name (`hostname`, else `name`) is exactly
    /// `monitorHostname`, no virtual address, `connection` is `relay`. This device never is one.
    static func isMonitor(_ member: Any?) -> Bool {
        let hostname = optText(member, "hostname") ?? optText(member, "name")
        return hostname == monitorHostname
            && optText(member, "address") == nil
            && optText(member, "connection") == "relay"
            && bool(member, "self") != true
    }

    /// The `monitors` group of the member list: `{ count, matched, open, rows }`, or nil when the snapshot
    /// has no monitor instance, or a filter or query is in force and none matches. Not counted in the
    /// list's `total` or `matched`.
    static func monitorGroup(
        status: Any?, filter: String, sort: String, narrowed: Bool,
        row: ([String: Any]) -> [String: Any]?
    ) -> [String: Any]? {
        let found = stableSorted(
            list(status, "members")
                .map { ($0 as? [String: Any]) ?? [:] }
                .filter { isMonitor($0) }
                .map { annotated(status, $0) }
        ) { ascending($0, $1, sort: sort) }
        guard !found.isEmpty else { return nil }
        let rows = found.filter { passes($0, filter: filter) }.compactMap(row)
        if narrowed && rows.isEmpty { return nil }
        return ["count": found.count, "matched": rows.count, "open": narrowed, "rows": rows]
    }
}
