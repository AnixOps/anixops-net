@testable import NetworkCoreBridge
import XCTest

/// The Swift mirror of client-view's `interface_addresses` (docs/compat-register.md): the shared samples run against
/// it, then what the tunnel takes from a `mesh_status` answer and writes into its interface and its config.
final class MeshInterfaceAddressesTests: XCTestCase {
    private static let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()

    private func samples() throws -> [[String: Any]] {
        let url = Self.root.appendingPathComponent("crates/client-view/fixtures/interface_addresses.json")
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [[String: Any]])
    }

    func testEverySharedSampleGetsTheSameAnswer() throws {
        let all = try samples()
        XCTAssertGreaterThanOrEqual(all.count, 20)
        for sample in all {
            XCTAssertEqual(sample["command"] as? String, "view.interface_addresses")
            let args = try XCTUnwrap(sample["args"] as? [String: Any])
            let expected = try XCTUnwrap(sample["answer"] as? [String: Any])
            let got = MeshInterfaceAddresses.plan(args: args)
            XCTAssertEqual(got.wanted, expected["wanted"] as? [String], "\(args)")
            XCTAssertEqual(got.add, expected["add"] as? [String], "\(args)")
            XCTAssertEqual(got.remove, expected["remove"] as? [String], "\(args)")
            XCTAssertEqual(got.ready, expected["ready"] as? Bool, "\(args)")
            XCTAssertEqual(got.ignored, expected["ignored"] as? [String], "\(args)")
            XCTAssertEqual(got.version, (expected["version"] as? NSNumber)?.intValue, "\(args)")
        }
    }

    private func status(_ addresses: String, version: Int = 3) -> Data {
        Data(#"{"tunnel":{"routes":["10.144.0.0/24"],"routesVersion":\#(version),"addresses":\#(addresses)}}"#.utf8)
    }

    func testTheTunnelReadsOnlyValidAutomaticAddresses() throws {
        let tunnel = try XCTUnwrap(MeshTunnel(status: status(
            #"["10.144.0.12/24","fd00:4e43:1::7/64","203.0.113.5/24","198.18.0.9/24","bad","10.144.0.9/7"]"#
        )))
        XCTAssertEqual(tunnel.addresses, ["10.144.0.12/24", "fd00:4e43:1::7/64"])
        // None, or a section without the key, is none.
        XCTAssertEqual(try XCTUnwrap(MeshTunnel(status: status("[]"))).addresses, [])
        let bare = Data(#"{"tunnel":{"routes":[],"routesVersion":1}}"#.utf8)
        XCTAssertEqual(try XCTUnwrap(MeshTunnel(status: bare)).addresses, [])
        // A fixed address (`self.address`) is not applied by the Apple tunnel.
        let fixed = Data(#"{"network":{"state":"joined"},"self":{"address":"10.50.0.2"},"tunnel":{"routes":[],"routesVersion":1}}"#.utf8)
        XCTAssertEqual(try XCTUnwrap(MeshTunnel(status: fixed)).addresses, [])
    }

    /// The shared layer reads the version as a whole JSON integer (`as_u64`): 2.5 and 2.0 are none, and so is a
    /// negative or a boolean one.
    func testOnlyAWholeNonNegativeNumberIsARoutesVersion() throws {
        func version(_ raw: String) throws -> Int? {
            let tunnel = try XCTUnwrap(JSONSerialization.jsonObject(
                with: Data(#"{"routes":[],"routesVersion":\#(raw)}"#.utf8)) as? [String: Any])
            return MeshInterfaceAddresses.plan(args: ["status": ["tunnel": tunnel]]).version
        }
        XCTAssertEqual(try version("7"), 7)
        XCTAssertEqual(try version("0"), 0)
        XCTAssertNil(try version("2.5"))
        XCTAssertNil(try version("2.0"))
        XCTAssertNil(try version("-1"))
        XCTAssertNil(try version("true"))
    }

    func testAnAddressChangeIsAChangeOfTheTunnel() throws {
        let first = try XCTUnwrap(MeshTunnel(status: status(#"["10.144.0.9/24"]"#, version: 3)))
        let moved = try XCTUnwrap(MeshTunnel(status: status(#"["10.144.0.12/24"]"#, version: 3)))
        let withdrawn = try XCTUnwrap(MeshTunnel(status: status("[]", version: 3)))
        XCTAssertNotEqual(first, moved)
        XCTAssertNotEqual(moved, withdrawn)
    }

    func testTheInterfaceCarriesTheBaseAndTheEngineAddressesAndNoneTwice() throws {
        let tunnel = try XCTUnwrap(MeshTunnel(status: status(#"["10.144.0.9/24","fd00:4e43:1::7/64"]"#)))
        XCTAssertEqual(
            MeshTunnel.interface(tunnel).addresses,
            TunnelInterface.proxy.addresses + ["10.144.0.9/24", "fd00:4e43:1::7/64"]
        )
        // The address is withdrawn: the base alone.
        let none = try XCTUnwrap(MeshTunnel(status: status("[]")))
        XCTAssertEqual(MeshTunnel.interface(none).addresses, TunnelInterface.proxy.addresses)
        XCTAssertEqual(MeshTunnel.interface(nil).addresses, TunnelInterface.proxy.addresses)
        // An address equal to one of the base is not listed again.
        let same = MeshTunnel(routes: [], routesVersion: 1, addresses: ["198.18.0.1/24"])
        XCTAssertEqual(MeshTunnel.interface(same).addresses, TunnelInterface.proxy.addresses)
    }

    func testBesideTheSystemProxyAnAddressAloneIsNoChange() throws {
        let one = MeshScope.snapshot(status: status(#"["10.144.0.9/24"]"#))
        let two = MeshScope.snapshot(status: status(#"["10.144.0.12/24"]"#))
        XCTAssertEqual(one, two)
        guard case let .scoped(tunnel) = one else { return XCTFail("expected a scoped snapshot") }
        XCTAssertEqual(tunnel.addresses, [])
    }

    func testTheConfigCarriesTheStateFolderOnlyAsAnAbsolutePath() throws {
        let base = EmbeddedRuntimeConfig.meshOnly(["mesh-office": ["type": .string("mesh")]], profileID: "mesh-only")
        func key(_ config: EmbeddedRuntimeConfig) throws -> String? {
            let object = try XCTUnwrap(JSONSerialization.jsonObject(with: config.encoded()) as? [String: Any])
            return object["mesh_state_dir"] as? String
        }
        func with(_ path: String?) -> EmbeddedRuntimeConfig {
            base.withMeshStateDir(path, engineListsAutoAddress: true)
        }
        XCTAssertNil(try key(base))
        XCTAssertEqual(try key(with("/var/mobile/mesh-state")), "/var/mobile/mesh-state")
        XCTAssertNil(try key(with("mesh-state")))
        XCTAssertNil(try key(with(nil)))
        XCTAssertNil(try key(with("/" + String(repeating: "a", count: 4096))))
        XCTAssertNotNil(try key(with("/" + String(repeating: "a", count: 4095))))
    }

    /// An engine that does not list `mesh_auto_address` refuses the unknown key and the whole config with it, so the
    /// key is written only while the capabilities list it (client-core's `engine_lists_auto_address`).
    func testTheStateFolderIsWrittenOnlyWhileTheEngineListsAutoAddress() throws {
        func answer(_ features: String) -> Data {
            Data(#"{"capabilities":{"mesh":true,"mesh_features":\#(features)}}"#.utf8)
        }
        let listed = MeshSupport.listsAutoAddress(capabilitiesAnswer: answer(#"["mesh_region_requests","mesh_auto_address"]"#))
        let unlisted = MeshSupport.listsAutoAddress(capabilitiesAnswer: answer(#"["mesh_region_requests"]"#))
        XCTAssertTrue(listed)
        XCTAssertFalse(unlisted)
        XCTAssertFalse(MeshSupport.listsAutoAddress(capabilitiesAnswer: nil))
        XCTAssertFalse(MeshSupport.listsAutoAddress(capabilitiesAnswer: Data(#"{"ok":false}"#.utf8)))
        XCTAssertFalse(MeshSupport.listsAutoAddress(capabilitiesAnswer: Data(#"{"capabilities":{"mesh":true}}"#.utf8)))

        let base = EmbeddedRuntimeConfig.meshOnly(["mesh-office": ["type": .string("mesh")]], profileID: "mesh-only")
        func key(listed: Bool) throws -> String? {
            let config = base.withMeshStateDir("/var/mobile/mesh-state", engineListsAutoAddress: listed)
            let object = try XCTUnwrap(JSONSerialization.jsonObject(with: config.encoded()) as? [String: Any])
            return object["mesh_state_dir"] as? String
        }
        XCTAssertEqual(try key(listed: listed), "/var/mobile/mesh-state")
        XCTAssertNil(try key(listed: unlisted))
    }
}
