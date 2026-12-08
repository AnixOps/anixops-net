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
}
