import NetworkCoreBridge
import XCTest

/// `members[].direct` and `self.nat.type` of the status snapshot: the same cases as the Windows and Linux tests.
final class MeshDirectTests: XCTestCase {
    private func member(_ direct: Any?) -> [String: Any] {
        var member: [String: Any] = ["id": "m"]
        if let direct { member["direct"] = direct }
        return member
    }

    func testReadsTheFields() throws {
        let direct = try XCTUnwrap(MeshDirect.read(member: member(
            ["state": "backoff", "reason": "punch_failed", "failures": 3, "method": "punch"]
        )))
        XCTAssertEqual(direct, MeshDirect(state: "backoff", reason: "punch_failed", failures: 3, method: "punch"))
    }

    func testMissingOrMalformedDirectReadsAsNil() {
        XCTAssertNil(MeshDirect.read(member: member(nil)))
        XCTAssertNil(MeshDirect.read(member: member("connected")))
        XCTAssertNil(MeshDirect.read(member: member([String: Any]())))
        XCTAssertNil(MeshDirect.read(member: member(["state": 1])))
        XCTAssertNil(MeshDirect.read(member: member(["state": ""])))
        XCTAssertNil(MeshDirect.read(member: nil))
    }

    func testNegativeOrMissingFailuresAreZero() throws {
        XCTAssertEqual(try XCTUnwrap(MeshDirect.read(member: member(["state": "backoff", "failures": -2]))).failures, 0)
        XCTAssertEqual(try XCTUnwrap(MeshDirect.read(member: member(["state": "backoff"]))).failures, 0)
    }

    private func word(_ direct: [String: Any]) -> MeshDirect.Word? {
        MeshDirect.read(member: member(direct))?.word
    }

    func testStateWords() {
        XCTAssertEqual(word(["state": "connected"]), .connected)
        XCTAssertEqual(word(["state": "connected", "method": "listener"]), .connectedListener)
        XCTAssertEqual(word(["state": "connected", "method": "punch"]), .connectedPunch)
        XCTAssertEqual(word(["state": "connected", "method": "other"]), .connected)
        XCTAssertEqual(word(["state": "trying"]), .trying)
        XCTAssertEqual(word(["state": "backoff", "failures": 2]), .backoff(failures: 2))
        XCTAssertEqual(word(["state": "backoff", "failures": 0]), .backoffWait)
        XCTAssertEqual(word(["state": "backoff"]), .backoffWait)
        XCTAssertEqual(word(["state": "disabled"]), .disabled)
        XCTAssertEqual(word(["state": "not_attempted"]), .notAttempted)
        XCTAssertNil(word(["state": "something_new"]))
    }

    private func reason(_ direct: [String: Any]) -> MeshDirect.Reason? {
        MeshDirect.read(member: member(direct))?.shownReason
    }

    func testReasonOnlyWhereItIsShown() {
        for (code, expected) in [
            ("peer_disable_p2p", MeshDirect.Reason.peerDisableP2p), ("symmetric_nat", .symmetricNat),
            ("punch_failed", .punchFailed), ("no_candidates", .noCandidates), ("nat_unknown", .natUnknown),
            ("on_demand_idle", .onDemandIdle),
        ] {
            for state in ["backoff", "disabled", "not_attempted"] {
                XCTAssertEqual(reason(["state": state, "reason": code]), expected, "\(state) \(code)")
            }
            XCTAssertNil(reason(["state": "connected", "reason": code]))
            XCTAssertNil(reason(["state": "trying", "reason": code]))
        }
        XCTAssertEqual(MeshDirect.Reason.allCases.count, 6)
    }

    func testReasonsWithoutASentenceAreLeftOut() {
        for code in ["all_candidates_failed", "rpc_failed", "connection_ended", "unheard_of"] {
            XCTAssertNil(reason(["state": "backoff", "reason": code]), code)
        }
        XCTAssertNil(reason(["state": "backoff"]))
    }

    func testNatTypes() {
        for (type, expected) in [("open", MeshDirect.Nat.open), ("cone", .cone), ("symmetric", .symmetric), ("unknown", .unknown)] {
            XCTAssertEqual(MeshDirect.nat(own: ["nat": ["type": type]]), expected)
        }
        XCTAssertNil(MeshDirect.nat(own: ["nat": ["type": "full_cone"]]))
        XCTAssertNil(MeshDirect.nat(own: ["nat": "cone"]))
        XCTAssertNil(MeshDirect.nat(own: ["id": "me"]))
        XCTAssertNil(MeshDirect.nat(own: nil))
    }
}
