import Foundation
import NetworkCoreBridge
import XCTest

final class TestEnvironmentsTests: XCTestCase {
    /// An environment with two redirects, not in use.
    private func one(direct: Bool = true) throws -> (environments: TestEnvironments, id: UUID) {
        let made = try TestEnvironments().creating(name: " 联调 ", direct: direct)
        let environments = try made.environments
            .adding(to: made.id, source: "203.0.113.10", ports: "", network: .any, target: "10.0.0.5")
            .adding(to: made.id, source: "login.example.com", ports: "", network: .any, target: "10.0.0.6")
        return (environments, made.id)
    }

    private func standalone() throws -> TrafficRedirects {
        try TrafficRedirects().adding(source: "192.0.2.4", ports: "", network: .any, target: "198.51.100.8")
    }

    func testActiveEnvironmentComesFirstWithItsSuffix() throws {
        let (environments, id) = try one()
        let own = try standalone()
        XCTAssertEqual(environments.environments[0].name, "联调")
        XCTAssertEqual(environments.lines(standalone: own), ["IP-CIDR,192.0.2.4/32,198.51.100.8"])

        let active = try environments.activating(id)
        let lines = [
            "IP-CIDR,203.0.113.10/32,10.0.0.5,direct",
            "DOMAIN-SUFFIX,login.example.com,10.0.0.6,direct",
            "IP-CIDR,192.0.2.4/32,198.51.100.8",
        ]
        XCTAssertEqual(active.lines(standalone: own), lines)
        // What the tunnel profile carries passes the extension's check of each line.
        let value = try XCTUnwrap(active.profileValue(standalone: own))
        XCTAssertEqual(TrafficRedirects.validLines(TrafficRedirects.lines(fromProfileValue: value)), lines)

        let ruled = try active.settingDirect(id, false)
        XCTAssertEqual(ruled.lines(standalone: TrafficRedirects()).first, "IP-CIDR,203.0.113.10/32,10.0.0.5")
        XCTAssertEqual(try active.deleting(id), TestEnvironments())
        XCTAssertNil(try TestEnvironments().profileValue(standalone: TrafficRedirects()))
        XCTAssertThrowsError(try environments.activating(UUID())) { error in
            XCTAssertEqual(error as? TestEnvironmentsError, .missing)
        }
        XCTAssertThrowsError(try environments.renaming(id, to: "  ")) { error in
            XCTAssertEqual(error as? TestEnvironmentsError, .invalidName)
        }
    }

    func testDirectSuffixIsAcceptedOnlyAfterAWholeLine() {
        XCTAssertTrue(TrafficRedirects.isValidLine("DST-PORT,9000,dev.example.com,direct"))
        XCTAssertTrue(TrafficRedirects.isValidLine("DST-PORT,9000,direct"))
        XCTAssertFalse(TrafficRedirects.isValidLine("DST-PORT,9000,dev.example.com,proxy"))
        XCTAssertFalse(TrafficRedirects.isValidLine("DST-PORT,9000,dev.example.com,direct,direct"))
    }

    func testCapCountsBothLists() throws {
        let (environments, id) = try one()
        let own = try standalone()
        let full = TrafficRedirects(entries: (1..<TrafficRedirects.maxEntries).map {
            TrafficRedirects.Entry(match: "DST-PORT,\($0)", target: "192.0.2.1")
        })
        XCTAssertNoThrow(try environments.checkRoom(standalone: full))
        let active = try environments.activating(id)
        XCTAssertThrowsError(try active.checkRoom(standalone: full)) { error in
            XCTAssertEqual(error as? TrafficRedirectsError, .tooMany)
        }
        XCTAssertNoThrow(try active.checkRoom(standalone: own))
    }

    func testStatusFollowsPositionsAndSkipsPluginLines() throws {
        let (saved, id) = try one()
        let environments = try saved.activating(id)
        let answer = Data("""
        {"redirects":[
          {"line":"a","hits":3,"failures":1,"last_error":"timeout","last_at_ms":7},
          {"line":"b","hits":0,"failures":0,"last_error":null,"last_at_ms":null},
          {"line":"c","hits":9,"failures":0},
          {"line":"d","plugin":"p","hits":1,"failures":0}
        ]}
        """.utf8)
        let counted = try XCTUnwrap(RuntimeControl.decode(RuntimeControl.RedirectCounts.self, from: answer)).redirects
        let entries = environments.environments[0].entries
        let status = environments.status(standalone: try standalone(), counted: counted)
        XCTAssertEqual(status.count, 2)
        XCTAssertEqual(status[entries[0].id]?.hits, 3)
        XCTAssertEqual(status[entries[0].id]?.lastError, "timeout")
        XCTAssertNil(status[entries[1].id]?.lastAtMs)
        // An engine running other lines says nothing about these.
        let off = try environments.setting(entries[0].id, enabled: false, in: id)
        XCTAssertTrue(off.status(standalone: try standalone(), counted: counted).isEmpty)
    }

    func testARemovedEntryCanBePutBack() throws {
        let (environments, id) = try one()
        let first = environments.environments[0].entries[0]
        let removed = try environments.removing(first.id, from: id)
        XCTAssertEqual(removed.environments[0].entries.count, 1)
        XCTAssertEqual(try removed.restoring(first, at: 0, in: id), environments)
        XCTAssertEqual(try environments.restoring(first, at: 5, in: id), environments)
    }

    func testAConnectionIsRedirectedInOneValue() throws {
        let (environments, id) = try one()
        let made = try environments.redirecting(
            into: nil, name: "联调二", source: "198.51.100.1", ports: "", network: .any, target: "10.0.0.9"
        )
        XCTAssertEqual(made.activeEnvironment?.name, "联调二")
        XCTAssertEqual(made.activeEnvironment?.entries.count, 1)
        let same = try environments.redirecting(
            into: id, name: "", source: "198.51.100.1", ports: "", network: .any, target: "10.0.0.9"
        )
        XCTAssertEqual(same.active, id)
        XCTAssertEqual(same.environments.count, 1)
        XCTAssertEqual(same.activeEnvironment?.entries.count, 3)
        XCTAssertThrowsError(try environments.redirecting(
            into: nil, name: "a", source: "198.51.100.1", ports: "", network: .any, target: "bad target"
        ))
    }

    func testMatchIsMadeFromAConnection() {
        let domain = ConnectionRedirectMatch(target: "Game.Example.com:7000", network: "udp")
        XCTAssertEqual(domain?.source, "game.example.com")
        XCTAssertEqual(domain?.ports, "7000")
        XCTAssertEqual(domain?.network, .udp)
        XCTAssertEqual(domain?.summary, "game.example.com:7000 UDP")
        let address = ConnectionRedirectMatch(target: "[2001:db8::1]:443", network: "tcp")
        XCTAssertEqual(address?.source, "2001:db8::1")
        XCTAssertEqual(address?.ports, "443")
        XCTAssertEqual(ConnectionRedirectMatch(target: "2001:db8::1", network: "")?.ports, "")
        for target in ["", "DOMAIN,a.com", "10.0.0.0/8", "bad host"] {
            XCTAssertNil(ConnectionRedirectMatch(target: target, network: "tcp"), target)
        }
    }

    func testProbeTargetIsToldByTheEntry() {
        func probe(_ match: String, _ target: String) -> RedirectProbeTarget? {
            TrafficRedirects.Entry(match: match, target: target).probeTarget
        }
        XCTAssertEqual(probe("IP-CIDR,203.0.113.11/32", ":7001"), RedirectProbeTarget(host: "203.0.113.11", port: 7001))
        XCTAssertEqual(
            probe("AND,((DOMAIN-SUFFIX,login.example.com),(DST-PORT,443))", "10.0.0.6"),
            RedirectProbeTarget(host: "10.0.0.6", port: 443)
        )
        XCTAssertNil(probe("IP-CIDR,203.0.113.12/32", "10.0.0.7"))
        XCTAssertNil(probe("AND,((IP-CIDR,203.0.113.10/32),(PROTOCOL,UDP))", "10.0.0.5:7001"))
        XCTAssertTrue(TrafficRedirects.Entry(match: "PROTOCOL,UDP", target: ":1").isUDPOnly)
    }

    func testProbeAndCountRequests() throws {
        let request = RuntimeControl.probeTarget(host: "192.0.2.1", port: 443, direct: true).request
        let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: request) as? [String: Any])
        XCTAssertEqual(object["cmd"] as? String, "probe_target")
        XCTAssertEqual(object["port"] as? Int, 443)
        XCTAssertEqual(object["direct"] as? Bool, true)
        XCTAssertTrue(RuntimeControl.waitsForNetwork(request))
        XCTAssertFalse(RuntimeControl.waitsForNetwork(RuntimeControl.redirects.request))
    }

    /// A file that cannot be read is an error, never an empty list that a change would overwrite.
    func testAFileThatCannotBeReadIsNotTakenAsEmpty() throws {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("environments-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer {
            try? FileManager.default.removeItem(at: directory)
        }
        let url = directory.appendingPathComponent("redirect-environments.json")
        XCTAssertEqual(try TestEnvironments.load(from: url), TestEnvironments())
        let saved = try one().environments
        try saved.save(to: url)
        XCTAssertEqual(try TestEnvironments.load(from: url), saved)
        try Data("{ not json".utf8).write(to: url)
        XCTAssertThrowsError(try TestEnvironments.load(from: url))
    }
}
