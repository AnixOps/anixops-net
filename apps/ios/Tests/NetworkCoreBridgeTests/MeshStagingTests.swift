@testable import NetworkCoreBridge
import XCTest

/// The staged mesh join beside the system proxy (`MeshStaging`): install the candidate, then confirm it; a refused
/// one is left pending and the confirmed scope stays. Addresses are from documentation ranges.
final class MeshStagingTests: XCTestCase {
    private struct Refused: Error {}

    /// Stands for the system's settings and the engine: what was written and what was asked, in order.
    private final class Fake {
        var written: [MeshTunnel] = []
        var requests: [String] = []
        var writeError: Error?
        var answer: Data? = Data(#"{"ok":true}"#.utf8)

        func install(_ candidate: MeshStaging.Candidate) -> MeshStaging.Outcome? {
            var outcome: MeshStaging.Outcome?
            MeshStaging.install(
                candidate,
                write: { done in
                    written.append(candidate.tunnel)
                    done(writeError)
                },
                control: { request in
                    self.requests.append(String(data: request, encoding: .utf8) ?? "")
                    return self.answer
                },
                completion: { outcome = $0 }
            )
            return outcome
        }
    }

    private func status(tunnel routes: [String], version: Int = 1, candidate: (Int, [String])? = nil) -> Data {
        var object: [String: Any] = [
            "tunnel": ["routes": routes, "routesVersion": version, "dns": NSNull()] as [String: Any],
        ]
        if let candidate {
            object["candidate"] = [
                "generation": candidate.0, "routes": candidate.1, "addresses": [String](), "dns": NSNull(),
            ] as [String: Any]
        }
        return try! JSONSerialization.data(withJSONObject: object)
    }

    private func candidate(_ data: Data) throws -> MeshStaging.Candidate {
        guard case let .candidate(candidate) = MeshScope.snapshot(status: data) else {
            throw Refused()
        }
        return candidate
    }

    private func text(_ data: Data) -> String {
        String(data: data, encoding: .utf8) ?? ""
    }

    func testAnEngineTakesStagedJoinsOnlyWithBothCommands() {
        func supported(_ commands: String) -> Bool {
            MeshStaging.supported(capabilitiesAnswer: Data(#"{"capabilities":{"mesh":true\#(commands)}}"#.utf8))
        }
        XCTAssertTrue(supported(#","mesh_commands":["mesh_join","mesh_confirm","mesh_abort"]"#))
        XCTAssertFalse(supported(#","mesh_commands":["mesh_join","mesh_confirm"]"#))
        XCTAssertFalse(supported(""))
        XCTAssertFalse(MeshStaging.supported(capabilitiesAnswer: nil))
    }

    func testOnlyAJoinIsTurnedIntoAStagedOne() {
        XCTAssertEqual(
            text(MeshStaging.stagedJoin(RuntimeControl.meshJoin(network: "office").request)),
            #"{"cmd":"mesh_join","network":"office","staged":true}"#
        )
        let leave = RuntimeControl.meshLeave(network: "office").request
        XCTAssertEqual(MeshStaging.stagedJoin(leave), leave)
        XCTAssertEqual(
            text(RuntimeControl.meshConfirm(generation: 3).request), #"{"cmd":"mesh_confirm","generation":3}"#
        )
    }

    /// Every network the profile starts is joined again staged, so its scope is a candidate and not taken as
    /// confirmed; an engine without the commands gets the plain join.
    func testProfileStartedNetworksAreJoinedStaged() {
        let networks = ["b", "a"].map { MeshNetwork(name: $0, config: "{}", joined: true) }
        let outbounds = Dictionary(uniqueKeysWithValues: networks.map { ($0.outboundKey, [String: JSONValue]()) })
        let staged = MeshNetworkLibrary.rejoinCommands(networks, outbounds: outbounds, staged: true)
        XCTAssertEqual(staged.map { text($0.request) }, [
            #"{"cmd":"mesh_join","network":"a","staged":true}"#, #"{"cmd":"mesh_join","network":"b","staged":true}"#,
        ])
        let plain = MeshNetworkLibrary.rejoinCommands(networks, outbounds: outbounds)
        XCTAssertEqual(plain.map { text($0.request) }.first, #"{"cmd":"mesh_join","network":"a"}"#)
    }

    func testAnInstalledCandidateIsConfirmed() throws {
        let fake = Fake()
        let first = try candidate(status(tunnel: [], candidate: (1, ["192.0.2.0/24"])))
        XCTAssertEqual(
            MeshScope.step(.candidate(first), applied: nil, rejected: nil, holds: false), .install(first)
        )
        var ledger = MeshAdapterLedger()
        ledger.begin(first.tunnel)
        XCTAssertEqual(fake.install(first), .confirmed)
        ledger.applied(first.tunnel)
        XCTAssertEqual(fake.written, [first.tunnel])
        XCTAssertEqual(fake.requests, [#"{"cmd":"mesh_confirm","generation":1}"#])
        XCTAssertEqual(ledger.confirmed, first.tunnel)

        // The confirmed scope the engine then publishes is the installed one: no second write.
        let after = status(tunnel: ["192.0.2.0/24"], version: 2)
        let applied = MeshStaging.applied(first, status: after)
        XCTAssertEqual(applied.routesVersion, 2)
        XCTAssertEqual(
            MeshScope.step(MeshScope.snapshot(status: after), applied: applied, rejected: nil, holds: true), .none
        )
    }

    /// A peer's announcement widens the scope: the system refuses it, nothing is confirmed or aborted, the
    /// confirmed settings stay and the same candidate is offered again.
    func testARefusedCandidateKeepsTheConfirmedScopeAndStaysPending() throws {
        let fake = Fake()
        let first = try candidate(status(tunnel: [], candidate: (1, ["192.0.2.0/24"])))
        var ledger = MeshAdapterLedger()
        ledger.begin(first.tunnel)
        XCTAssertEqual(fake.install(first), .confirmed)
        ledger.applied(first.tunnel)

        let routes = ["192.0.2.0/24", "198.51.100.0/24"]
        let answer = status(tunnel: ["192.0.2.0/24"], candidate: (2, routes))
        let wider = try candidate(answer)
        fake.requests = []
        fake.writeError = Refused()
        ledger.begin(wider.tunnel)
        XCTAssertEqual(fake.install(wider), .writeFailed)
        XCTAssertEqual(fake.requests, [])
        XCTAssertEqual(ledger.refused(.routeFailed), .confirmed)
        XCTAssertEqual(ledger.confirmed, first.tunnel)
        XCTAssertEqual(
            MeshScope.step(MeshScope.snapshot(status: answer), applied: ledger.confirmed, rejected: nil, holds: true),
            .install(wider)
        )
    }

    func testAChangedCandidateIsReadAgainAndAnotherRefusalIsNot() throws {
        let fake = Fake()
        let first = try candidate(status(tunnel: [], candidate: (1, ["192.0.2.0/24"])))
        for code in ["stale_candidate", "not_found"] {
            fake.answer = Data(#"{"ok":false,"error":{"code":"\#(code)","detail":""}}"#.utf8)
            XCTAssertEqual(fake.install(first), .superseded)
        }
        fake.answer = Data(#"{"ok":false,"error":{"code":"resource_exhausted","detail":""}}"#.utf8)
        XCTAssertEqual(fake.install(first), .confirmRefused)
        fake.answer = nil
        XCTAssertEqual(fake.install(first), .confirmRefused)
    }

    /// An engine without staging publishes no candidate: the scope is applied as before.
    func testAStatusWithoutACandidateIsAppliedAsBefore() {
        let snapshot = MeshScope.snapshot(status: status(tunnel: ["192.0.2.0/24"]))
        guard case let .scoped(tunnel) = snapshot else { return XCTFail("expected a scope") }
        XCTAssertEqual(MeshScope.step(snapshot, applied: nil, rejected: nil, holds: false), .apply(tunnel))
        XCTAssertNil(MeshStaging.candidate(status: status(tunnel: ["192.0.2.0/24"])))
    }
}
