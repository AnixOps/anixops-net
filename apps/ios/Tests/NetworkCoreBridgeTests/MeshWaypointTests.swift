@testable import NetworkCoreBridge
import XCTest

/// The Mac's setting 「作为双向途经点」: the checks before anything is sent (`client-core`'s `backend/mesh/bidirectional.rs`),
/// how it is kept in the saved network, and what the snapshot gets from it.
final class MeshWaypointTests: XCTestCase {
    // 10.144.144.0/24 and the 10.144.x addresses below are the mesh's virtual segment (the network's own address range),
    // not documentation addresses: the grants must stay clear of it.

    /// 32 bytes of 0x01 in standard base64.
    private let key = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="

    private func network(
        relay: Bool = true,
        forward: Bool = true,
        secure: Bool = true,
        role: String? = nil,
        waypoint: [String: Any]? = nil
    ) throws -> MeshNetwork {
        var node: [String: Any] = ["address": "10.144.144.5/24", "relay": relay, "waypoint_relay": forward]
        if let role {
            node["role"] = role
        }
        if let waypoint {
            node["bidirectional_waypoint"] = waypoint
        }
        let config: [String: Any] = [
            "config_version": 1,
            "network": ["name": "office", "secure_mode": secure],
            "node": node,
        ]
        let data = try JSONSerialization.data(withJSONObject: config, options: [.sortedKeys])
        return MeshNetwork(name: "office", config: String(decoding: data, as: UTF8.self), joined: true)
    }

    private func grant(_ target: String, subnet: Bool, key: String? = nil) -> MeshWaypointGrant {
        MeshWaypointGrant(memberKey: key ?? self.key, isSubnet: subnet, target: target)
    }

    private func refusal(_ setting: MeshWaypointSetting, in network: MeshNetwork) -> MeshWaypoint.Refusal? {
        if case let .failure(failure) = MeshWaypoint.checked(setting, in: network) {
            return failure
        }
        return nil
    }

    func testGrantsAreCheckedLikeTheSharedLayer() throws {
        let network = try network()
        let ok = MeshWaypointSetting(enabled: true, grants: [grant("192.0.2.0/24", subnet: true), grant("192.0.2.7", subnet: false)])
        XCTAssertNil(refusal(ok, in: network))
        let bad: [MeshWaypointGrant] = [
            grant("192.0.2.1/24", subnet: true), // host bits
            grant("10.144.144.0/24", subnet: true), // overlaps this network's segment
            grant("10.144.0.0/16", subnet: true),
            grant("10.144.144.5", subnet: false), // this device
            grant("192.0.2.0", subnet: true), // no prefix length
            grant("192.0.2.0/24", subnet: false),
            grant("not-an-address", subnet: false),
            grant("192.0.2.0/24", subnet: true, key: "AQID"), // not 32 bytes
            grant("192.0.2.0/24", subnet: true, key: "%%%"),
        ]
        for item in bad {
            XCTAssertEqual(refusal(MeshWaypointSetting(enabled: false, grants: [item]), in: network), .invalid, "\(item)")
        }
    }

    func testGrantTargetsAreSavedInTheCanonicalForm() throws {
        let network = try network()
        let setting = MeshWaypointSetting(enabled: false, grants: [
            grant("2001:DB8:0::1", subnet: false),
            grant("2001:db8::1", subnet: false), // the same address: one grant
            grant("2001:DB8:0:0::/32", subnet: true),
            grant(" 192.0.2.7 ", subnet: false),
        ])
        guard case let .success(saved) = MeshWaypoint.checked(setting, in: network) else {
            return XCTFail("refused")
        }
        XCTAssertEqual(saved.grants.map(\.target), ["2001:db8::1", "2001:db8::/32", "192.0.2.7"])
    }

    func testDuplicatesAreDroppedAndTurningItOnNeedsEveryPrerequisite() throws {
        let twice = MeshWaypointSetting(enabled: false, grants: [grant("192.0.2.0/24", subnet: true), grant(" 192.0.2.0/24", subnet: true)])
        if case let .success(kept) = MeshWaypoint.checked(twice, in: try network()) {
            XCTAssertEqual(kept.grants.count, 1)
        } else {
            XCTFail("a valid setting was refused")
        }
        let on = MeshWaypointSetting(enabled: true, grants: [])
        XCTAssertNil(refusal(on, in: try network()))
        XCTAssertEqual(refusal(on, in: try network(role: "client")), .notFull)
        XCTAssertEqual(refusal(on, in: try network(secure: false)), .notSecure)
        XCTAssertEqual(refusal(on, in: try network(relay: false)), .relayOff)
        XCTAssertEqual(refusal(on, in: try network(forward: false)), .forwardOff)
        // Turning it off is never blocked.
        XCTAssertNil(refusal(MeshWaypointSetting(enabled: false, grants: []), in: try network(relay: false, forward: false)))
    }

    func testTheSettingIsKeptInTheSavedNetworkAndLeavesTheRest() throws {
        let setting = MeshWaypointSetting(enabled: true, grants: [grant("192.0.2.0/24", subnet: true), grant("192.0.2.7", subnet: false)])
        let saved = try XCTUnwrap(try network().settingWaypoint(setting))
        XCTAssertEqual(saved.waypointSetting, setting)
        XCTAssertTrue(saved.relay && saved.waypointRelay)
        XCTAssertEqual(try network().waypointSetting, MeshWaypointSetting(enabled: false, grants: []))
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "MeshWaypointTests"))
        defaults.removePersistentDomain(forName: "MeshWaypointTests")
        defer { defaults.removePersistentDomain(forName: "MeshWaypointTests") }
        MeshNetworkLibrary.store([try network()], defaults)
        XCTAssertTrue(MeshNetworkLibrary.setWaypoint("office", setting, defaults))
        XCTAssertEqual(MeshNetworkLibrary.load(defaults).first?.waypointSetting, setting)
        XCTAssertFalse(MeshNetworkLibrary.setWaypoint("other", setting, defaults))
    }

    func testTheCommandCarriesTheWholeSetting() throws {
        let setting = MeshWaypointSetting(enabled: true, grants: [grant("192.0.2.7", subnet: false)])
        let data = RuntimeControl.meshSetBidirectionalWaypoint(network: "office", setting: setting).request
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(object["cmd"] as? String, "mesh_set_bidirectional_waypoint")
        XCTAssertEqual(object["network"] as? String, "office")
        let sent = try XCTUnwrap(object["bidirectional_waypoint"] as? [String: Any])
        XCTAssertEqual(sent["enabled"] as? Bool, true)
        let grants = try XCTUnwrap(sent["grants"] as? [[String: String]])
        XCTAssertEqual(grants, [["member_key": key, "to_peer": "192.0.2.7"]])
    }

    func testTheSnapshotGetsTheSavedSettingAndThePageReadsIt() throws {
        let status: [String: Any] = [
            "network": ["id": "office", "name": "office", "state": "joined"],
            "self": ["id": "m-self", "name": "par-pc", "role": "server", "address": "10.144.144.5/24"],
            "members": [["id": "m-1", "name": "fra-gw", "role": "server", "state": "online", "address": "10.144.144.1/24", "authenticatedStaticKey": key]],
        ]
        let setting = MeshWaypointSetting(enabled: false, grants: [grant("192.0.2.0/24", subnet: true)])
        let marked = MeshWaypoint.marking(status, saved: [try XCTUnwrap(try network(relay: false).settingWaypoint(setting))])
        let capabilities = TunnelMeshStatus.Capabilities.decoded(
            from: Data(#"{"capabilities":{"mesh":true,"mesh_features":["mesh_path_bidirectional"],"mesh_commands":["mesh_set_paths","mesh_set_bidirectional_waypoint"]}}"#.utf8)
        )
        let waypoint = try XCTUnwrap(MeshBidirectional.view(status: marked, capabilities: capabilities)["waypoint"] as? [String: Any])
        XCTAssertEqual(waypoint["canEdit"] as? Bool, true)
        XCTAssertEqual(waypoint["blocker"] as? String, "relay_off")
        XCTAssertEqual(MeshWaypointSetting(view: waypoint), setting)
        XCTAssertEqual((waypoint["grants"] as? [[String: Any]])?.first?["name"] as? String, "fra-gw")
        // A network that is not saved here has no setting: read only.
        let unsaved = try XCTUnwrap(MeshBidirectional.view(status: MeshWaypoint.marking(status, saved: []), capabilities: capabilities)["waypoint"] as? [String: Any])
        XCTAssertEqual(unsaved["note"] as? String, "not_saved")
        XCTAssertEqual(unsaved["canEdit"] as? Bool, false)
    }

    func testAGrantTakenBackIsPutBackAtItsPlaceOnce() {
        let a = grant("192.0.2.0/24", subnet: true)
        let b = grant("192.0.2.7", subnet: false)
        let c = grant("198.51.100.0/24", subnet: true)
        let rest = MeshWaypointSetting(enabled: true, grants: [a, c])
        XCTAssertEqual(rest.putting(b, at: 1).grants, [a, b, c])
        XCTAssertEqual(rest.putting(b, at: 99).grants, [a, c, b])
        XCTAssertEqual(rest.putting(a, at: 0).grants, [a, c])
        XCTAssertEqual(MeshWaypointSetting.grant(key: key, target: " 192.0.2.0/24 ")?.isSubnet, true)
        XCTAssertEqual(MeshWaypointSetting.grant(key: key, target: "192.0.2.7")?.isSubnet, false)
        XCTAssertNil(MeshWaypointSetting.grant(key: key, target: "  "))
    }
}
