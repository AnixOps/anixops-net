import Foundation

/// 检查配置 (清单 P11, S8): what the app can say about the saved configuration without starting the tunnel. It checks
/// the nodes, the user's rules, the DNS servers and the rule sets the engine takes, with the same checks the
/// editors use, and reports each on its own line. The engine itself validates the whole profile when the tunnel
/// starts; this finds the usual mistakes first and names them.
public struct ConfigCheck: Equatable {
    public enum Severity: Int, Equatable, Comparable, Sendable {
        case ok
        case warning
        case failure

        public static func < (lhs: Severity, rhs: Severity) -> Bool {
            lhs.rawValue < rhs.rawValue
        }
    }

    public struct Item: Equatable, Identifiable {
        public let id: String
        public let severity: Severity
        public let message: String
    }

    public let items: [Item]

    /// The worst severity of the items; `ok` when all are.
    public var worst: Severity {
        items.map(\.severity).max() ?? .ok
    }

    /// Checks the given configuration. `needsNode` is false where traffic goes out directly (debug mode without an
    /// exit node), which needs no node.
    public static func run(
        library: NodeLibrary?,
        localRules: LocalRules,
        dns: DnsSettings,
        needsNode: Bool = true
    ) -> ConfigCheck {
        var items: [Item] = []
        if needsNode {
            if let library, !library.nodes.isEmpty {
                if let selected = library.selected {
                    items.append(Item(
                        id: "nodes", severity: .ok,
                        message: String(localized: "共 \(library.nodes.count) 个节点，当前节点“\(selected.displayName)”。")
                    ))
                } else {
                    items.append(Item(id: "nodes", severity: .failure, message: String(localized: "没有选中的节点，请在“代理”中选择一个节点。")))
                }
            } else {
                items.append(Item(id: "nodes", severity: .failure, message: String(localized: "没有可用节点，请先导入节点。")))
            }
        }

        let enabled = localRules.rules.filter(\.enabled)
        let invalid = enabled.filter { (try? LocalRules.rule(from: $0.text)) == nil }
        if !invalid.isEmpty {
            items.append(Item(
                id: "rules", severity: .failure,
                message: String(localized: "有 \(invalid.count) 条本地规则无效，请在“我的规则”中修改或删除。")
            ))
        } else if !enabled.isEmpty {
            items.append(Item(id: "rules", severity: .ok, message: String(localized: "\(enabled.count) 条本地规则均有效。")))
        }

        let badServers = dns.servers.filter { (try? DnsSettings.check($0)) == nil }
        if !badServers.isEmpty {
            let names = badServers.map(\.name).formatted(.list(type: .and))
            items.append(Item(
                id: "dns", severity: .failure,
                message: String(localized: "DNS 服务器“\(names)”的地址无效，请在“DNS”中修改或删除。")
            ))
        } else if !dns.servers.isEmpty {
            items.append(Item(id: "dns", severity: .ok, message: String(localized: "\(dns.servers.count) 个 DNS 服务器均有效。")))
        }

        if let library, let build = library.routingBuild(localRules: localRules, dnsRuleSets: dns.ruleSetNames),
           !build.droppedRuleSets.isEmpty {
            items.append(Item(
                id: "rule-sets", severity: .warning,
                message: String(localized: "有 \(build.droppedRuleSets.count) 个规则集超出引擎上限，不会生效。")
            ))
        }

        if items.allSatisfy({ $0.severity == .ok }) {
            items.append(Item(id: "summary", severity: .ok, message: String(localized: "没有发现问题。")))
        }
        return ConfigCheck(items: items)
    }
}
