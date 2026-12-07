import Foundation

/// The protocols a node list holds, for the protocol filter of the node list (`NodeFilter.protocols`).
public enum NodeProtocols {
    /// How a node's protocol is written in a filter: its outbound `type`, lowercased.
    public static func key(of node: NativeImportReport.Node) -> String {
        node.protocol.lowercased()
    }

    /// The protocols present in `nodes`, each once, in the order they first appear.
    public static func available(in nodes: [NativeImportReport.Node]) -> [String] {
        var seen = Set<String>()
        var result: [String] = []
        for node in nodes {
            let key = key(of: node)
            if !key.isEmpty, seen.insert(key).inserted {
                result.append(key)
            }
        }
        return result
    }

    /// `selected` without the protocols `nodes` no longer holds, so a filter left over from another subscription
    /// does not hide every node.
    public static func normalized(_ selected: Set<String>, in nodes: [NativeImportReport.Node]) -> Set<String> {
        selected.intersection(available(in: nodes))
    }
}

/// Picking the fastest node (清单 P5) and doing it on its own every 30 minutes (S6).
public enum FastestNode {
    /// The node with the lowest measured delay; the earlier one when two tie. Nil when no node has a delay: untested,
    /// timed out and failed nodes are never picked. `latency` gives a node's delay in milliseconds, nil when unknown.
    public static func pick(
        from nodes: [NativeImportReport.Node],
        latency: (NativeImportReport.Node) -> Int?
    ) -> NativeImportReport.Node? {
        guard let first = NodeSort.latency.sorted(nodes, latency: latency).first, latency(first) != nil else {
            return nil
        }
        return first
    }

    /// Whether the automatic pick moves off the current node: when its delay is unknown (it failed or timed out), or
    /// the best node is faster by at least a fifth of it and 20 ms. A small difference would restart a running
    /// tunnel for nothing. The button always picks the fastest.
    public static func isWorthSwitching(currentMillis: Int?, bestMillis: Int) -> Bool {
        guard let currentMillis else {
            return true
        }
        return currentMillis - bestMillis >= max(20, currentMillis / 5)
    }

    /// The automatic pick: the delay test and, when it finds a better node, the switch.
    public enum AutoPick {
        /// Seconds between two automatic picks.
        public static let interval: TimeInterval = 30 * 60
        /// The setting, in the app's defaults.
        public static let storageKey = "proxies.autoFastest"

        /// Whether a pick is due: none has run yet, or the last one was `interval` ago or longer.
        public static func isDue(last: Date?, now: Date) -> Bool {
            guard let last else {
                return true
            }
            return now.timeIntervalSince(last) >= interval
        }
    }
}
