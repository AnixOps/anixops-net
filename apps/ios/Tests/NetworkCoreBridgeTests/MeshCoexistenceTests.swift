@testable import NetworkCoreBridge
import XCTest

/// The mesh beside the macOS system proxy (docs/architecture/mesh-client.md「桌面代理与组网共存」): the ledger of
/// confirmed settings, the extension's answers and the inbound guard. Addresses are from documentation ranges.
final class MeshCoexistenceTests: XCTestCase {
    private func tunnel(_ routes: [String], version: Int = 1, dns: [String] = [], domains: [String] = []) -> MeshTunnel {
        MeshTunnel(routes: routes, routesVersion: version, dnsServers: dns, matchDomains: domains)
    }

    // MARK: Ledger

    func testTheFirstRefusalFailsTheAdapterAndFallsBackToTheProxyAlone() {
        var ledger = MeshAdapterLedger()
        let first = tunnel(["192.0.2.0/24"])
        ledger.begin(first)
        XCTAssertEqual(ledger.state, .starting)
        XCTAssertEqual(ledger.refused(.routeFailed), .proxyOnly)
        XCTAssertEqual(ledger.state, .failed(.routeFailed))
        XCTAssertNil(ledger.confirmed)
        XCTAssertEqual(ledger.reportedFault, .routeFailed)

        // A retry that works makes it ready and forgets the failures.
        ledger.begin(first)
        ledger.applied(first)
        XCTAssertEqual(ledger.state, .ready)
        XCTAssertEqual(ledger.failures, 0)
        XCTAssertNil(ledger.reportedFault)
    }

    func testALaterRefusalKeepsTheConfirmedScopeAndReportsTheCandidate() {
        var ledger = MeshAdapterLedger()
        let first = tunnel(["192.0.2.0/24"], dns: ["198.18.0.2"], domains: ["office.internal"])
        ledger.begin(first)
        ledger.applied(first)
        let wider = tunnel(["192.0.2.0/24", "198.51.100.0/24"], version: 2, dns: ["198.18.0.2"], domains: ["office.internal"])
        ledger.begin(wider)
        XCTAssertEqual(ledger.state, .ready)
        XCTAssertEqual(ledger.refused(.routeFailed), .confirmed)
        XCTAssertEqual(ledger.state, .ready)
        XCTAssertEqual(ledger.confirmed, first)
        XCTAssertEqual(ledger.reportedFault, .routeFailed)

        // Putting the confirmed settings back failing leaves nothing safe.
        ledger.rollbackFailed(.routeFailed)
        XCTAssertEqual(ledger.state, .failed(.routeFailed))
        XCTAssertNil(ledger.confirmed)
    }

    func testAnOldCandidateIsNotConfirmed() {
        var ledger = MeshAdapterLedger()
        let old = tunnel(["192.0.2.0/24"])
        ledger.begin(old)
        ledger.begin(tunnel(["198.51.100.0/24"], version: 2))
        ledger.applied(old)
        XCTAssertNil(ledger.confirmed)
        XCTAssertEqual(ledger.state, .starting)
    }

    func testRetriesBackOffAndStopAtAMinute() {
        var ledger = MeshAdapterLedger()
        var delays: [TimeInterval] = []
        for _ in 0 ..< 7 {
            ledger.begin(tunnel(["192.0.2.0/24"]))
            _ = ledger.refused(.dnsFailed)
            delays.append(ledger.retryDelay)
        }
        XCTAssertEqual(delays, [5, 10, 20, 40, 60, 60, 60])
    }

    func testTheFaultOfARefusedWriteNamesWhatChanged() {
        let confirmed = tunnel(["192.0.2.0/24"], dns: ["198.18.0.2"], domains: ["a.internal"])
        let dnsOnly = tunnel(["192.0.2.0/24"], version: 2, dns: ["198.18.0.2"], domains: ["a.internal", "b.internal"])
        let more = tunnel(["192.0.2.0/24", "198.51.100.0/24"], version: 2, dns: ["198.18.0.2"], domains: ["a.internal"])
        XCTAssertEqual(MeshAdapterFault.settingsRefused(candidate: dnsOnly, confirmed: confirmed), .dnsFailed)
        XCTAssertEqual(MeshAdapterFault.settingsRefused(candidate: more, confirmed: confirmed), .routeFailed)
        XCTAssertEqual(MeshAdapterFault.settingsRefused(candidate: dnsOnly, confirmed: nil), .routeFailed)
    }

    // MARK: Answers

    private let engineCapabilities = Data(
        #"{"capabilities":{"mesh":true,"mesh_features":["mesh_region_requests"],"mesh_commands":["mesh_status","mesh_leave"]}}"#.utf8
    )

    private func object(_ data: Data?) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(data)) as? [String: Any])
    }

    func testAnIdleAdapterLeavesTheEngineAnswersAlone() {
        let ledger = MeshAdapterLedger()
        XCTAssertEqual(MeshProxyCoexistence.capabilities(engineCapabilities, ledger: ledger), engineCapabilities)
        let status = Data(#"{"network":{"id":"office"}}"#.utf8)
        XCTAssertEqual(MeshProxyCoexistence.status(status, ledger: ledger), status)
    }

    func testAReadyAdapterReportsTheLocalProxyCapabilityAndKeepsTheCommands() throws {
        var ledger = MeshAdapterLedger()
        let scope = tunnel(["192.0.2.0/24"])
        ledger.begin(scope)
        ledger.applied(scope)
        let caps = try object(MeshProxyCoexistence.capabilities(engineCapabilities, ledger: ledger))["capabilities"] as? [String: Any]
        XCTAssertEqual(caps?["mesh"] as? Bool, true)
        XCTAssertEqual(caps?["mesh_local_proxy"] as? Bool, true)
        XCTAssertEqual(caps?["mesh_features"] as? [String], ["mesh_region_requests", "mesh_local_proxy"])
        XCTAssertEqual(caps?["mesh_commands"] as? [String], ["mesh_status", "mesh_leave"])
        XCTAssertEqual((caps?["mesh_adapter"] as? [String: Any])?["state"] as? String, "ready")
        XCTAssertNil((caps?["mesh_adapter"] as? [String: Any])?["error_code"])
        let decoded = TunnelMeshStatus.Capabilities.decoded(from: MeshProxyCoexistence.capabilities(engineCapabilities, ledger: ledger))
        XCTAssertNotNil(decoded)

        let status = try object(MeshProxyCoexistence.status(Data(#"{"network":{"id":"office"}}"#.utf8), ledger: ledger))
        XCTAssertEqual((status["meshAdapter"] as? [String: Any])?["state"] as? String, "ready")
        XCTAssertEqual(MeshView.adapter(status: status)?["state"] as? String, "ready")
    }

    func testAFailedAdapterHasNoCommandsAndAFixedCode() throws {
        var ledger = MeshAdapterLedger()
        ledger.failedToStart(.firewallFailed)
        let caps = try object(MeshProxyCoexistence.capabilities(engineCapabilities, ledger: ledger))["capabilities"] as? [String: Any]
        XCTAssertEqual(caps?["mesh"] as? Bool, false)
        XCTAssertEqual(caps?["mesh_features"] as? [String], [])
        XCTAssertEqual(caps?["mesh_commands"] as? [String], [])
        XCTAssertEqual((caps?["mesh_adapter"] as? [String: Any])?["error_code"] as? String, "firewall_failed")

        let status = try object(MeshProxyCoexistence.status(Data(#"{"network":{"id":"office"}}"#.utf8), ledger: ledger))
        let shown = MeshView.adapter(status: status)
        XCTAssertEqual(shown?["state"] as? String, "failed")
        XCTAssertEqual(shown?["reason"] as? String, "firewall_failed")
    }

    func testAnEngineWithoutMeshIsNotGivenTheCapability() {
        var ledger = MeshAdapterLedger()
        ledger.failedToStart(.routeFailed)
        let off = Data(#"{"capabilities":{"mesh":false}}"#.utf8)
        XCTAssertEqual(MeshProxyCoexistence.capabilities(off, ledger: ledger), off)
        XCTAssertNil(MeshProxyCoexistence.capabilities(nil, ledger: ledger))
    }

    // MARK: Inbound guard

    private let me: [UInt8] = [198, 18, 0, 1]
    private let member: [UInt8] = [192, 0, 2, 10]

    private func ipv4(proto: UInt8, from: [UInt8], to: [UInt8], payload: [UInt8], fragment: UInt16 = 0) -> [UInt8] {
        var packet: [UInt8] = [0x45, 0, 0, 0, 0, 0, UInt8(fragment >> 8), UInt8(fragment & 0xFF), 64, proto, 0, 0]
        packet += from + to + payload
        let length = packet.count
        packet[2] = UInt8(length >> 8)
        packet[3] = UInt8(length & 0xFF)
        return packet
    }

    private func tcp(from: UInt16, to: UInt16, flags: UInt8) -> [UInt8] {
        var header = [UInt8](repeating: 0, count: 20)
        header[0] = UInt8(from >> 8); header[1] = UInt8(from & 0xFF)
        header[2] = UInt8(to >> 8); header[3] = UInt8(to & 0xFF)
        header[12] = 0x50
        header[13] = flags
        return header
    }

    private func udp(from: UInt16, to: UInt16) -> [UInt8] {
        [UInt8(from >> 8), UInt8(from & 0xFF), UInt8(to >> 8), UInt8(to & 0xFF), 0, 8, 0, 0]
    }

    private func allows(_ guardian: MeshInboundGuard, _ packet: [UInt8]) -> Bool {
        packet.withUnsafeBufferPointer { guardian.allowsInbound($0) }
    }

    private func note(_ guardian: MeshInboundGuard, _ packet: [UInt8]) {
        guardian.noteOutbound(Data(packet))
    }

    func testTheGuardNeedsAnAddressAndAPortToProtect() {
        XCTAssertNil(MeshInboundGuard(localAddresses: [], protectedPorts: [8890]))
        XCTAssertNil(MeshInboundGuard(localAddresses: ["198.18.0.1/24"], protectedPorts: []))
        XCTAssertNil(MeshInboundGuard(localAddresses: ["not an address"], protectedPorts: [8890]))
        XCTAssertNotNil(MeshInboundGuard(localAddresses: ["198.18.0.1/24", "fd00:4e43::1/64"], protectedPorts: [8890]))
    }

    func testTheGuardLetsOnlyAnswersToTheMacIn() throws {
        let guardian = try XCTUnwrap(MeshInboundGuard(localAddresses: ["198.18.0.1/24"], protectedPorts: [8890]))
        // A new connection (SYN) is dropped, the answer to the Mac's own (SYN+ACK) and later segments pass.
        XCTAssertFalse(allows(guardian, ipv4(proto: 6, from: member, to: me, payload: tcp(from: 50000, to: 22, flags: 0x02))))
        XCTAssertTrue(allows(guardian, ipv4(proto: 6, from: member, to: me, payload: tcp(from: 22, to: 50000, flags: 0x12))))
        XCTAssertTrue(allows(guardian, ipv4(proto: 6, from: member, to: me, payload: tcp(from: 22, to: 50000, flags: 0x10))))
        // Never the proxy's port, whatever the flags.
        XCTAssertFalse(allows(guardian, ipv4(proto: 6, from: member, to: me, payload: tcp(from: 22, to: 8890, flags: 0x10))))
        // Forwarding: addressed to someone else.
        XCTAssertFalse(allows(guardian, ipv4(proto: 6, from: member, to: [203, 0, 113, 5], payload: tcp(from: 22, to: 50000, flags: 0x10))))
        // Pings: the request is dropped, the reply passes.
        XCTAssertFalse(allows(guardian, ipv4(proto: 1, from: member, to: me, payload: [8, 0, 0, 0, 0, 0, 0, 0])))
        XCTAssertTrue(allows(guardian, ipv4(proto: 1, from: member, to: me, payload: [0, 0, 0, 0, 0, 0, 0, 0])))
        // Truncated and unknown packets are dropped.
        XCTAssertFalse(allows(guardian, [0x45, 0, 0]))
        XCTAssertFalse(allows(guardian, ipv4(proto: 6, from: member, to: me, payload: [0, 1, 2])))
        XCTAssertFalse(allows(guardian, ipv4(proto: 47, from: member, to: me, payload: [0, 0, 0, 0])))
    }

    func testAUdpReplyNeedsTheQueryTheMacSent() throws {
        var clock: TimeInterval = 1000
        let guardian = try XCTUnwrap(MeshInboundGuard(
            localAddresses: ["198.18.0.1/24"], protectedPorts: [8890], now: { clock }
        ))
        let reply = ipv4(proto: 17, from: member, to: me, payload: udp(from: 53, to: 51000))
        XCTAssertFalse(allows(guardian, reply))
        note(guardian, ipv4(proto: 17, from: me, to: member, payload: udp(from: 51000, to: 53)))
        XCTAssertTrue(allows(guardian, reply))
        // Another remote port, another host and the proxy's port are not answers.
        XCTAssertFalse(allows(guardian, ipv4(proto: 17, from: member, to: me, payload: udp(from: 54, to: 51000))))
        XCTAssertFalse(allows(guardian, ipv4(proto: 17, from: [192, 0, 2, 11], to: me, payload: udp(from: 53, to: 51000))))
        note(guardian, ipv4(proto: 17, from: me, to: member, payload: udp(from: 8890, to: 53)))
        XCTAssertFalse(allows(guardian, ipv4(proto: 17, from: member, to: me, payload: udp(from: 53, to: 8890))))
        // The conversation lapses.
        clock += MeshInboundGuard.flowLifetime + 1
        XCTAssertFalse(allows(guardian, reply))
    }

    func testTheGuardJudgesIpv6TooAndFragments() throws {
        let guardian = try XCTUnwrap(MeshInboundGuard(localAddresses: ["fd00:4e43::1/64"], protectedPorts: [8890]))
        let mine = [UInt8]([0xfd, 0x00, 0x4e, 0x43]) + [UInt8](repeating: 0, count: 11) + [1]
        let theirs = [UInt8]([0x20, 0x01, 0x0d, 0xb8]) + [UInt8](repeating: 0, count: 11) + [9]
        func v6(next: UInt8, payload: [UInt8]) -> [UInt8] {
            var packet: [UInt8] = [0x60, 0, 0, 0, 0, UInt8(payload.count), next, 64]
            packet += theirs + mine + payload
            return packet
        }
        XCTAssertFalse(allows(guardian, v6(next: 6, payload: tcp(from: 50000, to: 22, flags: 0x02))))
        XCTAssertTrue(allows(guardian, v6(next: 6, payload: tcp(from: 22, to: 50000, flags: 0x12))))
        XCTAssertFalse(allows(guardian, v6(next: 58, payload: [128, 0, 0, 0, 0, 0, 0, 0])))
        XCTAssertTrue(allows(guardian, v6(next: 58, payload: [129, 0, 0, 0, 0, 0, 0, 0])))
        // A later IPv4 fragment has no ports and is let go: the first fragment decides.
        XCTAssertTrue(allows(guardian, [UInt8]()) == false)
        let local4 = try XCTUnwrap(MeshInboundGuard(localAddresses: ["198.18.0.1/24"], protectedPorts: [8890]))
        XCTAssertTrue(allows(local4, ipv4(proto: 6, from: member, to: me, payload: [1, 2, 3, 4], fragment: 0x00B9)))
    }

    func testOnlyEchoRepliesAndErrorsGetInFromTheMesh() throws {
        let guardian = try XCTUnwrap(MeshInboundGuard(localAddresses: ["198.18.0.1/24", "fd00:4e43::1/64"], protectedPorts: [8890]))
        for type: UInt8 in [0, 3, 11, 12] {
            XCTAssertTrue(allows(guardian, ipv4(proto: 1, from: member, to: me, payload: [type, 4, 0, 0, 0, 0, 0, 0])), "type \(type)")
        }
        // Echo request, source quench, redirect, timestamp, router advertisement: all dropped.
        for type: UInt8 in [8, 4, 5, 13, 9] {
            XCTAssertFalse(allows(guardian, ipv4(proto: 1, from: member, to: me, payload: [type, 0, 0, 0, 0, 0, 0, 0])), "type \(type)")
        }
        let mine = [UInt8]([0xfd, 0x00, 0x4e, 0x43]) + [UInt8](repeating: 0, count: 11) + [1]
        let theirs = [UInt8]([0x20, 0x01, 0x0d, 0xb8]) + [UInt8](repeating: 0, count: 11) + [9]
        func v6(_ type: UInt8) -> [UInt8] {
            [0x60, 0, 0, 0, 0, 8, 58, 64] + theirs + mine + [type, 0, 0, 0, 0, 0, 0, 0]
        }
        for type: UInt8 in [1, 2, 3, 4, 129] {
            XCTAssertTrue(allows(guardian, v6(type)), "type \(type)")
        }
        // Echo request, router solicitation and advertisement, neighbour solicitation and advertisement, redirect.
        for type: UInt8 in [128, 133, 134, 135, 136, 137] {
            XCTAssertFalse(allows(guardian, v6(type)), "type \(type)")
        }
    }

    // MARK: Scope follows the engine

    func testTheScopeIsDecidedOnEveryAnswerNotOnlyAtTheStart() throws {
        func status(_ routes: [String]?) -> Data {
            var object: [String: Any] = ["networks": []]
            if let routes {
                object["tunnel"] = ["routes": routes, "routesVersion": 2, "dns": ["servers": [], "matchDomains": []]]
            }
            return try! JSONSerialization.data(withJSONObject: object)
        }
        let none = MeshScope.snapshot(status: status(nil))
        XCTAssertEqual(none, .empty)
        XCTAssertEqual(MeshScope.snapshot(status: status([])), .empty)
        let joined = MeshScope.snapshot(status: status(["192.0.2.0/24"]))
        guard case let .scoped(tunnel) = joined else { return XCTFail("expected a scope") }
        XCTAssertEqual(tunnel.routes, ["192.0.2.0/24"])

        // Connected with no network: nothing to do. A network joins later: the settings are applied.
        XCTAssertEqual(MeshScope.step(none, applied: nil, rejected: nil, holds: false), .none)
        XCTAssertEqual(MeshScope.step(joined, applied: nil, rejected: nil, holds: false), .apply(tunnel))
        // The same scope again is left alone, also when it cannot be written.
        XCTAssertEqual(MeshScope.step(joined, applied: tunnel, rejected: nil, holds: true), .none)
        XCTAssertEqual(MeshScope.step(joined, applied: nil, rejected: tunnel, holds: false), .none)
        // The last network leaves: the settings and a failed adapter are cleared once.
        XCTAssertEqual(MeshScope.step(none, applied: tunnel, rejected: nil, holds: true), .remove)
        XCTAssertEqual(MeshScope.step(none, applied: nil, rejected: nil, holds: true), .remove)
    }

    func testAnAnswerThatIsNotAStatusChangesNothing() {
        XCTAssertEqual(MeshScope.snapshot(status: nil), .unknown)
        XCTAssertEqual(MeshScope.snapshot(status: Data("nope".utf8)), .unknown)
        XCTAssertEqual(MeshScope.snapshot(status: Data(#"{"ok":false,"error":"x"}"#.utf8)), .unknown)
        let tunnel = MeshTunnel(routes: ["192.0.2.0/24"], routesVersion: 1)
        XCTAssertEqual(MeshScope.step(.unknown, applied: tunnel, rejected: nil, holds: true), .none)
    }

    func testClearingTheLedgerForgetsTheMesh() {
        var ledger = MeshAdapterLedger()
        let first = tunnel(["192.0.2.0/24"])
        ledger.begin(first)
        _ = ledger.refused(.routeFailed)
        XCTAssertEqual(ledger.state, .failed(.routeFailed))
        ledger.cleared()
        XCTAssertEqual(ledger, MeshAdapterLedger())
        XCTAssertEqual(ledger.state, .idle)
    }

    // MARK: Failing closed

    func testOnlyRangesNothingCarriesAreSealed() {
        let confirmed = tunnel(["192.0.2.0/24"])
        let candidate = tunnel(["192.0.2.0/24", "198.51.100.0/24"])
        XCTAssertEqual(MeshScope.unprotected(candidate: candidate, confirmed: confirmed), ["198.51.100.0/24"])
        XCTAssertEqual(MeshScope.unprotected(candidate: candidate, confirmed: nil), ["192.0.2.0/24", "198.51.100.0/24"])
        XCTAssertEqual(MeshScope.unprotected(candidate: confirmed, confirmed: confirmed), [])
        let interface = MeshScope.sealing(routes: ["198.51.100.0/24"], base: .proxy)
        XCTAssertEqual(interface.includedRoutes, ["198.51.100.0/24"])
        XCTAssertTrue(interface.dnsServers.isEmpty)
    }

    func testASealedRangeLetsNothingOutOrIn() throws {
        let guardian = try XCTUnwrap(MeshInboundGuard(localAddresses: ["198.18.0.1/24"], protectedPorts: [8890]))
        let toMember = Data(ipv4(proto: 6, from: me, to: member, payload: tcp(from: 50000, to: 22, flags: 0x02)))
        let toOther = Data(ipv4(proto: 6, from: me, to: [198, 51, 100, 7], payload: tcp(from: 50000, to: 22, flags: 0x02)))
        let answer = ipv4(proto: 6, from: member, to: me, payload: tcp(from: 22, to: 50000, flags: 0x12))
        XCTAssertTrue(guardian.allowsOutbound(toMember))
        guardian.seal(["192.0.2.0/24"])
        XCTAssertEqual(guardian.sealedRanges, 1)
        XCTAssertFalse(guardian.allowsOutbound(toMember))
        XCTAssertTrue(guardian.allowsOutbound(toOther))
        XCTAssertFalse(guardian.allowsOutbound(Data([0x45, 0])))
        XCTAssertFalse(allows(guardian, answer))
        // Applying the scope lifts the seal.
        guardian.seal([])
        XCTAssertTrue(guardian.allowsOutbound(toMember))
        XCTAssertTrue(allows(guardian, answer))
    }

    func testSealedRangesMatchByPrefixForBothFamilies() throws {
        let v4 = try XCTUnwrap(SealedRange("192.0.2.128/25"))
        XCTAssertTrue(v4.contains([192, 0, 2, 200]))
        XCTAssertFalse(v4.contains([192, 0, 2, 100]))
        XCTAssertFalse(v4.contains([192, 0, 3, 200]))
        let v6 = try XCTUnwrap(SealedRange("2001:db8::/32"))
        XCTAssertTrue(v6.contains([0x20, 0x01, 0x0d, 0xb8] + [UInt8](repeating: 7, count: 12)))
        XCTAssertFalse(v6.contains([0x20, 0x01, 0x0d, 0xb9] + [UInt8](repeating: 7, count: 12)))
        XCTAssertFalse(v6.contains([192, 0, 2, 1]))
        XCTAssertNil(SealedRange("not a range"))
    }
}
