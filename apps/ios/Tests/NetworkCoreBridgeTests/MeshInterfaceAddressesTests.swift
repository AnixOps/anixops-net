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
        XCTAssertNil(try key(base))
        XCTAssertEqual(try key(base.withMeshStateDir("/var/mobile/mesh-state")), "/var/mobile/mesh-state")
        XCTAssertNil(try key(base.withMeshStateDir("mesh-state")))
        XCTAssertNil(try key(base.withMeshStateDir(nil)))
        XCTAssertNil(try key(base.withMeshStateDir("/" + String(repeating: "a", count: 4096))))
        XCTAssertNotNil(try key(base.withMeshStateDir("/" + String(repeating: "a", count: 4095))))
    }
}
