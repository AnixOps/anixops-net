@testable import NetworkCoreBridge
import XCTest

/// The switch 「为其他成员转发」: who is offered it (the rule of `crates/client-view/src/mesh_relay.rs`), how its
/// choice is kept in the saved network, and the words for the engine's refusals.
final class MeshRelayTests: XCTestCase {
    private func status(_ state: String, role: String?) -> [String: Any] {
        var own: [String: Any] = ["id": "s", "name": "device"]
        if let role {
            own["role"] = role
        }
        return ["network": ["state": state], "self": own]
    }

    func testOnlyAJoinedFullNodeOnADesktopIsOffered() {
        for role in ["server", "border", "gateway", "host"] {
            XCTAssertTrue(MeshRelay.offered(status: status("joined", role: role), platform: MeshRelay.desktop), role)
        }
        XCTAssertTrue(MeshRelay.offered(status: status("partial", role: "server"), platform: MeshRelay.desktop))
        XCTAssertFalse(MeshRelay.offered(status: status("joined", role: "server"), platform: "mobile"))
        XCTAssertFalse(MeshRelay.offered(status: status("joined", role: "client"), platform: MeshRelay.desktop))
        XCTAssertFalse(MeshRelay.offered(status: status("joined", role: nil), platform: MeshRelay.desktop))
        for state in ["not_joined", "joining", "failed", ""] {
            XCTAssertFalse(MeshRelay.offered(status: status(state, role: "server"), platform: MeshRelay.desktop), state)
        }
        XCTAssertFalse(MeshRelay.offered(status: nil, platform: MeshRelay.desktop))
    }

    func testTheRegionIsNarrowedOnlyWhenTheWindowNamesItsPlatform() {
        let phone = status("joined", role: "client")
        XCTAssertTrue(MeshRelay.canSet(listed: true, status: phone, platform: nil))
        XCTAssertFalse(MeshRelay.canSet(listed: true, status: phone, platform: MeshRelay.desktop))
        let full = status("joined", role: "server")
        XCTAssertTrue(MeshRelay.canSet(listed: true, status: full, platform: MeshRelay.desktop))
        // An engine that does not list the command stays without the switch.
        XCTAssertFalse(MeshRelay.canSet(listed: false, status: full, platform: MeshRelay.desktop))
        #if os(iOS)
        XCTAssertEqual(MeshRelay.platform, "mobile")
        #else
        XCTAssertEqual(MeshRelay.platform, MeshRelay.desktop)
        #endif
    }

    func testTheEnginesRefusalGetsTheCodeTheUserCanActOn() {
        XCTAssertEqual(
            MeshRelay.refusalCode("invalid_argument", detail: "mesh node.waypoint_relay is on"),
            "relay_waypoint_on"
        )
        XCTAssertEqual(MeshRelay.refusalCode("invalid_argument", detail: "mesh access nodes do not relay"), "relay_not_full")
        XCTAssertEqual(MeshRelay.refusalCode("invalid_argument", detail: "something else"), "invalid_argument")
        XCTAssertEqual(MeshRelay.refusalCode("invalid_argument", detail: nil), "invalid_argument")
        XCTAssertEqual(MeshRelay.refusalCode("managed_owner_conflict", detail: "waypoint_relay"), "managed_owner_conflict")
    }

    func testTheChoiceIsKeptInTheSavedNetworkAndNothingElseChanges() throws {
        let suite = "MeshRelayTests"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        let config = #"{"config_version":1,"network":{"name":"office"},"node":{"address":"10.144.144.5/24","waypoint_relay":true},"peers":[{"server":"203.0.113.10","port":11010}]}"#
        MeshNetworkLibrary.store([
            MeshNetwork(name: "office", config: config, joined: true),
            MeshNetwork(name: "b", config: "{}", joined: false),
        ], defaults)
        let before = try XCTUnwrap(MeshNetworkLibrary.load(defaults).first { $0.name == "office" })
        // Off until the user chooses; the kernel's `waypoint_relay` is read, never written.
        XCTAssertFalse(before.relay)
        XCTAssertTrue(before.waypointRelay)
        XCTAssertTrue(MeshNetworkLibrary.setRelay("office", true, defaults))
        let saved = try XCTUnwrap(MeshNetworkLibrary.load(defaults).first { $0.name == "office" })
        XCTAssertTrue(saved.relay)
        XCTAssertTrue(saved.waypointRelay)
        XCTAssertTrue(saved.joined)
        let root = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(saved.config.utf8)) as? [String: Any])
        XCTAssertEqual((root["node"] as? [String: Any])?["address"] as? String, "10.144.144.5/24")
        XCTAssertEqual((root["peers"] as? [Any])?.count, 1)
        XCTAssertTrue(MeshNetworkLibrary.setRelay("office", false, defaults))
        XCTAssertFalse(try XCTUnwrap(MeshNetworkLibrary.load(defaults).first { $0.name == "office" }).relay)
        // Another network is left alone, and an unknown one or an unreadable configuration is refused.
        XCTAssertEqual(MeshNetworkLibrary.load(defaults).first { $0.name == "b" }?.config, "{}")
        XCTAssertFalse(MeshNetworkLibrary.setRelay("elsewhere", true, defaults))
        XCTAssertNil(MeshNetwork(name: "x", config: "[", joined: true).settingRelay(true))
        defaults.removePersistentDomain(forName: suite)
    }
}
