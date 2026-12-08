@testable import NetworkCoreBridge
import XCTest

final class ConfigCheckTests: XCTestCase {
    private func library(_ ids: [String], selected: String?) -> NodeLibrary {
        let nodes = ids.map { id -> NativeImportReport.Node in
            let json = """
            {"id":"\(id)","name":"\(id)","protocol":"trojan","server":"s.example","port":443,
             "outbound":{"type":"trojan","server":"s.example","port":443,"password":"p"}}
            """
            return try! JSONDecoder().decode(NativeImportReport.Node.self, from: Data(json.utf8))
        }
        return NodeLibrary(subscriptionURL: nil, nodes: nodes, selectedID: selected, updatedAt: Date(timeIntervalSince1970: 0))
    }

    private func severity(_ check: ConfigCheck, _ id: String) -> ConfigCheck.Severity? {
        check.items.first { $0.id == id }?.severity
    }

    func testCleanConfigurationReportsNoProblems() {
        let check = ConfigCheck.run(library: library(["a", "b"], selected: "a"), localRules: LocalRules(), dns: DnsSettings())
        XCTAssertEqual(check.worst, .ok)
        XCTAssertEqual(severity(check, "nodes"), .ok)
        XCTAssertEqual(severity(check, "summary"), .ok)
    }

    func testMissingNodesFailUnlessTheExitIsDirect() {
        XCTAssertEqual(severity(ConfigCheck.run(library: nil, localRules: LocalRules(), dns: DnsSettings()), "nodes"), .failure)
        XCTAssertEqual(
            severity(ConfigCheck.run(library: library(["a"], selected: nil), localRules: LocalRules(), dns: DnsSettings()), "nodes"),
            .failure
        )
        let direct = ConfigCheck.run(library: nil, localRules: LocalRules(), dns: DnsSettings(), needsNode: false)
        XCTAssertNil(severity(direct, "nodes"))
        XCTAssertEqual(direct.worst, .ok)
    }

    func testInvalidLocalRuleAndDnsServerFail() {
        let rules = LocalRules(rules: [
            LocalRules.Rule(kind: "DOMAIN", value: "example.com", policy: .proxy),
            LocalRules.Rule(kind: "NOT-A-KIND", value: "x", policy: .proxy),
        ])
        var dns = DnsSettings()
        dns.servers = [DnsSettings.Server(name: "bad name!", url: "not a url")]
        let check = ConfigCheck.run(library: library(["a"], selected: "a"), localRules: rules, dns: dns)
        XCTAssertEqual(severity(check, "rules"), .failure)
        XCTAssertEqual(severity(check, "dns"), .failure)
        XCTAssertEqual(check.worst, .failure)
        XCTAssertNil(severity(check, "summary"))
    }

    func testDisabledInvalidRulesAreIgnored() {
        let rules = LocalRules(rules: [LocalRules.Rule(kind: "NOT-A-KIND", value: "x", policy: .proxy, enabled: false)])
        let check = ConfigCheck.run(library: library(["a"], selected: "a"), localRules: rules, dns: DnsSettings())
        XCTAssertEqual(check.worst, .ok)
    }
}
