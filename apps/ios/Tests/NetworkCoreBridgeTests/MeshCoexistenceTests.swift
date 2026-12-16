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
}
