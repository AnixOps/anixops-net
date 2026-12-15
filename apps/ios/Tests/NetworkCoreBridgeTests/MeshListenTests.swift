import XCTest
@testable import NetworkCoreBridge

/// The default listening port of a Mac (docs/architecture/mesh-client.md, 默认监听): a new network is a full node that
/// listens, a phone's is an access node, and a network saved before stays as it is.
final class MeshListenTests: XCTestCase {
    private func draft(name: String = "office") -> MeshNetworkDraft {
        var form = MeshNetworkDraft()
        form.name = name
        form.secret = "s3cret"
        form.peers = "203.0.113.10"
        form.address = "10.144.144.5/24"
        form.security = .forwardSecrecy
        return form
    }

    private func node(_ network: MeshNetwork?) throws -> [String: Any] {
        let text = try XCTUnwrap(network).config
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any])
        return try XCTUnwrap(object["node"] as? [String: Any])
    }

    func testMacNetworkIsAFullNodeListeningOnTcpAndUdp() throws {
        let node = try node(draft().network(fullNode: true, portFree: { _ in true }))
        XCTAssertEqual(node["role"] as? String, "full")
        XCTAssertEqual(node["relay"] as? Bool, false)
        XCTAssertEqual(node["address"] as? String, "10.144.144.5/24")
        let listen = try XCTUnwrap(node["listen"] as? [[String: Any]])
        XCTAssertEqual(listen.map { $0["transport"] as? String }, ["tcp", "udp"])
        XCTAssertEqual(listen.map { $0["port"] as? Int }, [11010, 11010])
    }

    func testPortSkipsTakenAndOccupiedPorts() throws {
        let taken = try node(draft().network(fullNode: true, takenPorts: [11010, 11011], portFree: { $0 != 11012 }))
        XCTAssertEqual(MeshListen.ports(in: try json(taken)), [11013, 11013])
        XCTAssertNil(MeshListen.choosePort(taken: [], free: { _ in false }))
        let none = try node(draft().network(fullNode: true, portFree: { _ in false }))
        XCTAssertNil(none["listen"])
        XCTAssertEqual(none["role"] as? String, "full")
    }

    func testPhoneNetworkStaysAnAccessNodeWithoutListening() throws {
        let node = try node(draft().network(fullNode: false, takenPorts: [], portFree: { _ in true }))
        XCTAssertEqual(node["role"] as? String, "access")
        XCTAssertNil(node["listen"])
        XCTAssertNil(node["relay"])
    }

    func testOnlyTheMacListensByDefault() {
        #if os(macOS)
        XCTAssertTrue(MeshListen.byDefault)
        #else
        XCTAssertFalse(MeshListen.byDefault)
        #endif
    }

    func testSavedNetworksAreNotChanged() throws {
        let old = #"{"config_version":1,"network":{"name":"office"},"node":{"role":"access","address":"10.144.144.5/24"}}"#
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "MeshListenTests-\(UUID().uuidString)"))
        MeshNetworkLibrary.store([MeshNetwork(name: "office", config: old, joined: true)], defaults)
        let loaded = MeshNetworkLibrary.load(defaults)
        XCTAssertEqual(loaded.first?.config, old)
        XCTAssertEqual(MeshListen.ports(in: old), [])
        // Joining it again hands the engine the same configuration: no role, no relay and no port is added.
        MeshNetworkLibrary.setJoined("office", true, defaults)
        let rejoined = try XCTUnwrap(MeshNetworkLibrary.load(defaults).first)
        XCTAssertEqual(rejoined.config, old)
        XCTAssertEqual(MeshNetworkLibrary.profileValue([rejoined]).flatMap { MeshNetworkLibrary.fromProfileValue($0).first?.config }, old)
    }

    func testTakenPortsComeFromTheOtherSavedNetworks() throws {
        let a = try XCTUnwrap(draft(name: "a").network(fullNode: true, portFree: { _ in true }))
        let b = try XCTUnwrap(draft(name: "b").network(fullNode: true, takenPorts: MeshListen.takenPorts([a], except: "b"), portFree: { _ in true }))
        XCTAssertEqual(MeshListen.ports(in: a.config), [11010, 11010])
        XCTAssertEqual(MeshListen.ports(in: b.config), [11011, 11011])
        XCTAssertEqual(MeshListen.takenPorts([a, b], except: "a"), [11011, 11011])
        XCTAssertEqual(MeshListen.ports(in: "[]"), [])
    }

    func testRelaySwitchIsOfferedOnAMacFullNode() {
        let status: [String: Any] = ["network": ["state": "joined"], "self": ["role": "server"]]
        XCTAssertTrue(MeshRelay.offered(status: status, platform: MeshRelay.desktop))
        XCTAssertFalse(MeshRelay.offered(status: status, platform: "mobile"))
    }

    private func json(_ node: [String: Any]) throws -> String {
        let data = try JSONSerialization.data(withJSONObject: ["node": node])
        return String(decoding: data, as: UTF8.self)
    }
}
