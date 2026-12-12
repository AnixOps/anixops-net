import Foundation
import NetworkCoreBridge
import XCTest

final class TunnelMeshOutcomeTests: XCTestCase {
    private let withAddress = #"{"config_version":1,"network":{"name":"office"},"node":{"address":"10.0.0.2/24"}}"#
    private let withoutAddress = #"{"config_version":1,"network":{"name":"office"},"node":{"role":"access"}}"#

    private func network(_ name: String = "office", config: String? = nil, joined: Bool = true) -> MeshNetwork {
        MeshNetwork(name: name, config: config ?? withAddress, joined: joined)
    }

    private func code(of status: [String: Any]) -> String? {
        ((status["network"] as? [String: Any])?["failure"] as? [String: Any])?["code"] as? String
    }

    func testTheReplyCarriesTheOutcomeAndAnOlderReplyHasNone() throws {
        let status = Data(#"{"network":null}"#.utf8)
        let outcome = TunnelMeshOutcome(rejectedCode: 6, leftOut: ["office"])
        let reply = try JSONEncoder().encode(TunnelMeshStatus(status: status, meshOutcome: outcome))
        XCTAssertEqual(try JSONDecoder().decode(TunnelMeshStatus.self, from: reply).meshOutcome, outcome)
        let older = Data(#"{"status":"\#(status.base64EncodedString())"}"#.utf8)
        let decoded = try JSONDecoder().decode(TunnelMeshStatus.self, from: older)
        XCTAssertEqual(decoded.status, status)
        XCTAssertNil(decoded.meshOutcome)
        XCTAssertTrue(TunnelMeshOutcome().isClear)
        XCTAssertFalse(outcome.isClear)
    }

    func testAJoinedNetworkThatCannotRunSaysWhy() {
        XCTAssertNil(TunnelMeshOutcome().failureCode(of: network()))
        XCTAssertEqual(TunnelMeshOutcome(rejectedCode: 6).failureCode(of: network()), "config_rejected")
        XCTAssertEqual(TunnelMeshOutcome().failureCode(of: network(), stopRejected: true), "config_rejected")
        XCTAssertEqual(TunnelMeshOutcome(leftOut: ["office"]).failureCode(of: network()), "credentials_unavailable")
        XCTAssertNil(TunnelMeshOutcome(leftOut: ["other"]).failureCode(of: network()))
        // The missing address is the more specific reason, and applies with no outcome at all.
        XCTAssertEqual(TunnelMeshOutcome().failureCode(of: network(config: withoutAddress)), "address_missing")
        XCTAssertEqual(
            TunnelMeshOutcome(rejectedCode: 6).failureCode(of: network(config: withoutAddress)), "address_missing"
        )
        // A network that is not joined is not failing.
        XCTAssertNil(TunnelMeshOutcome(rejectedCode: 6, leftOut: ["office"]).failureCode(of: network(joined: false)))
    }

    func testARefusalIsMergedIntoALiveStatusThatShowsTheNetworkJoining() {
        let outcome = TunnelMeshOutcome(rejectedCode: 6)
        let joining: [String: Any] = ["network": ["id": "office", "state": "joining", "failure": NSNull()]]
        let merged = outcome.merged(into: joining, saved: [network()])
        XCTAssertEqual((merged["network"] as? [String: Any])?["state"] as? String, "failed")
        XCTAssertEqual(code(of: merged), "config_rejected")
        XCTAssertEqual(MeshView.notices(status: merged).first?["id"] as? String, "mesh.notice.config_rejected")

        let missingKeys = TunnelMeshOutcome(leftOut: ["office"]).merged(into: joining, saved: [network()])
        XCTAssertEqual(code(of: missingKeys), "credentials_unavailable")
        XCTAssertEqual(
            MeshView.notices(status: missingKeys).first?["id"] as? String, "mesh.notice.credentials_unavailable"
        )

        // No outcome needed for an address the saved network lacks.
        let noAddress = TunnelMeshOutcome().merged(into: joining, saved: [network(config: withoutAddress)])
        XCTAssertEqual(code(of: noAddress), "address_missing")
    }

    func testAStatusWithoutTheNetworkShowsTheFailingSavedOne() {
        let outcome = TunnelMeshOutcome(rejectedCode: 6)
        for status in [[:], ["network": NSNull()], ["network": [String: Any]()]] as [[String: Any]] {
            let merged = outcome.merged(into: status, saved: [network("calm", joined: false), network()])
            let shown = merged["network"] as? [String: Any]
            XCTAssertEqual(shown?["id"] as? String, "office")
            XCTAssertEqual(shown?["state"] as? String, "failed")
            XCTAssertEqual(shown?["savedHere"] as? Bool, true)
            XCTAssertEqual(code(of: merged), "config_rejected")
        }
    }

    func testTheEnginesOwnAnswerIsKept() {
        let outcome = TunnelMeshOutcome(rejectedCode: 6, leftOut: ["office"])
        let saved = [network()]
        let running: [String: Any] = ["network": ["id": "office", "state": "joined", "failure": NSNull()]]
        XCTAssertEqual(
            (outcome.merged(into: running, saved: saved)["network"] as? [String: Any])?["state"] as? String, "joined"
        )
        let own: [String: Any] = [
            "network": ["id": "office", "state": "joining", "failure": ["code": "secret_mismatch"]],
        ]
        XCTAssertEqual(code(of: outcome.merged(into: own, saved: saved)), "secret_mismatch")
        // Another network on the page, or nothing to report: the status is returned as it is.
        let other: [String: Any] = ["network": ["id": "managed", "state": "joining", "failure": NSNull()]]
        XCTAssertNil(code(of: outcome.merged(into: other, saved: saved)))
        XCTAssertEqual(
            (TunnelMeshOutcome().merged(into: running, saved: saved) as NSDictionary), running as NSDictionary
        )
    }

    // MARK: A live join the engine refused

    private func request(_ object: [String: Any]) -> Data {
        try! JSONSerialization.data(withJSONObject: object)
    }

    private let ok = Data(#"{"ok":true}"#.utf8)
    private let refusal = Data(#"{"ok":false,"error":{"code":"invalid_argument"}}"#.utf8)

    func testARefusedJoinOrSaveIsKeptPerNetworkWithAMappedCode() {
        var outcome = TunnelMeshOutcome()
        outcome.record(request: request(["cmd": "mesh_join", "network": "office"]), answer: refusal)
        XCTAssertEqual(outcome.refused, ["office": "config_rejected"])
        XCTAssertFalse(outcome.isClear)
        let save = request(["cmd": "mesh_save_network", "config": ["network": ["name": "lab"]]])
        outcome.record(request: save, answer: Data(#"{"ok":false,"error":{"code":"secret_mismatch"}}"#.utf8))
        XCTAssertEqual(outcome.refused["lab"], "secret_mismatch")
        // No answer, `unsupported`, and unrelated commands change nothing.
        outcome.record(request: request(["cmd": "mesh_join", "network": "other"]), answer: nil)
        outcome.record(
            request: request(["cmd": "mesh_join", "network": "other"]),
            answer: Data(#"{"ok":false,"error":{"code":"unsupported"}}"#.utf8)
        )
        outcome.record(request: request(["cmd": "traffic"]), answer: refusal)
        XCTAssertEqual(Set(outcome.refused.keys), ["office", "lab"])
    }

    func testTheRefusalEndsWhenTheCauseGoesAway() {
        var outcome = TunnelMeshOutcome(refused: ["office": "config_rejected", "lab": "config_rejected"])
        // A leave or an edit the engine refused changes nothing.
        outcome.record(request: request(["cmd": "mesh_leave", "network": "office"]), answer: refusal)
        XCTAssertEqual(outcome.refused.count, 2)
        // A later join that the engine took.
        outcome.record(request: request(["cmd": "mesh_join", "network": "office"]), answer: ok)
        XCTAssertNil(outcome.refused["office"])
        // Leaving, removing, editing.
        for command in ["mesh_leave", "mesh_remove_network", "mesh_set_paths", "mesh_set_policy"] {
            outcome.refused = ["lab": "config_rejected"]
            outcome.record(request: request(["cmd": command, "network": "lab"]), answer: ok)
            XCTAssertTrue(outcome.refused.isEmpty, command)
        }
        // Saving it again: the new configuration is refused or taken on its own.
        outcome.refused = ["lab": "config_rejected"]
        let save = request(["cmd": "mesh_save_network", "config": ["network": ["name": "lab"]]])
        outcome.record(request: save, answer: ok)
        XCTAssertTrue(outcome.refused.isEmpty)
        // The engine reporting the network as running.
        outcome.refused = ["lab": "config_rejected", "office": "config_rejected"]
        outcome.settle(status: Data(#"{"network":{"id":"lab","state":"joining"}}"#.utf8))
        XCTAssertEqual(outcome.refused.count, 2)
        outcome.settle(status: Data(#"{"network":{"id":"lab","state":"partial"}}"#.utf8))
        XCTAssertEqual(outcome.refused, ["office": "config_rejected"])
        outcome.settle(status: Data(#"{"network":{"id":"office","state":"joined"}}"#.utf8))
        XCTAssertTrue(outcome.isClear)
    }

    func testRepairSuppressesOnlyItsStartupFailureWhileTheEngineReportsItJoining() throws {
        let saved = ["office", "lab"].enumerated().map { index, name in
            network(name, config: """
                {"config_version":1,"network":{"name":"\(name)","kind":"managed","secure_mode":true},
                 "node":{"role":"access","address":"192.0.2.\(20 + index)/24"},"peers":[{"server":"192.0.2.10"}]}
                """)
        }
        let joining: [String: Any] = ["network": ["id": "office", "state": "joining"]]
        let other: [String: Any] = ["network": ["id": "lab", "state": "joining"]]
        let cases = [
            (TunnelMeshOutcome(rejectedCode: 6), "config_rejected"),
            (TunnelMeshOutcome(leftOut: ["office", "lab"]), "credentials_unavailable"),
        ]

        for (initial, failure) in cases {
            var outcome = initial
            XCTAssertEqual(code(of: outcome.merged(into: joining, saved: saved)), failure)
            outcome.record(request: RuntimeControl.meshJoin(network: "office").request, answer: ok)
            let reply = try JSONEncoder().encode(outcome)
            outcome = try JSONDecoder().decode(TunnelMeshOutcome.self, from: reply)
            XCTAssertNil(code(of: outcome.merged(into: joining, saved: saved)))
            XCTAssertEqual(code(of: outcome.merged(into: other, saved: saved)), failure)
            let absent = outcome.merged(into: [:], saved: saved)
            XCTAssertEqual((absent["network"] as? [String: Any])?["id"] as? String, "office")
            XCTAssertEqual(code(of: absent), failure)

            outcome.record(request: RuntimeControl.meshRollbackNetwork(network: "office").request, answer: ok)
            XCTAssertEqual(code(of: outcome.merged(into: joining, saved: saved)), failure)
        }
    }

    func testARefusedNetworkStaysFailedInEveryStatusEvenWhenNotJoinedHere() {
        let outcome = TunnelMeshOutcome(refused: ["office": "config_rejected"])
        let notJoined = network(joined: false)
        XCTAssertEqual(outcome.failureCode(of: notJoined), "config_rejected")
        XCTAssertNil(outcome.failureCode(of: network("calm", joined: false)))
        XCTAssertEqual(
            outcome.failureCode(of: network(config: withoutAddress, joined: false)), "address_missing"
        )
        for status in [
            [:], ["network": NSNull()],
            ["network": ["id": "office", "state": "not_joined", "failure": NSNull()]],
            ["network": ["id": "office", "state": "joining"]],
        ] as [[String: Any]] {
            for _ in 0..<2 {
                let merged = outcome.merged(into: status, saved: [notJoined])
                XCTAssertEqual((merged["network"] as? [String: Any])?["state"] as? String, "failed")
                XCTAssertEqual(code(of: merged), "config_rejected")
            }
        }
        // The engine running the network wins.
        let running: [String: Any] = ["network": ["id": "office", "state": "joined"]]
        XCTAssertEqual(
            outcome.merged(into: running, saved: [notJoined]) as NSDictionary, running as NSDictionary
        )
    }

    func testManagedConflictSurvivesAMissingNetworkAndAnAddresslessRecord() {
        var outcome = TunnelMeshOutcome()
        outcome.record(
            request: request(["cmd": "mesh_join", "network": "office"]),
            answer: Data(#"{"ok":false,"error":{"code":"managed_owner_conflict"}}"#.utf8)
        )
        let saved = [network(config: withoutAddress)]
        let missing = outcome.merged(into: [:], saved: saved)
        XCTAssertEqual(code(of: missing), "managed_owner_conflict")
        XCTAssertEqual((missing["network"] as? [String: Any])?["deviceManaged"] as? Bool, true)
        outcome.settle(status: Data(#"{"network":{"id":"office","state":"joined"}}"#.utf8))
        XCTAssertEqual(outcome.refused["office"], "managed_owner_conflict")
        outcome.settle(status: Data(#"{"network":{"id":"office","state":"joined","deviceManaged":false}}"#.utf8))
        XCTAssertTrue(outcome.isClear)
    }

    func testTheReplyCarriesTheRefusalsAndAnOlderOutcomeHasNone() throws {
        let outcome = TunnelMeshOutcome(refused: ["office": "config_rejected"])
        let data = try JSONEncoder().encode(outcome)
        XCTAssertEqual(try JSONDecoder().decode(TunnelMeshOutcome.self, from: data), outcome)
        let older = Data(#"{"rejectedCode":6,"leftOut":["office"]}"#.utf8)
        let decoded = try JSONDecoder().decode(TunnelMeshOutcome.self, from: older)
        XCTAssertEqual(decoded, TunnelMeshOutcome(rejectedCode: 6, leftOut: ["office"]))
        XCTAssertTrue(decoded.refused.isEmpty)
    }
}
