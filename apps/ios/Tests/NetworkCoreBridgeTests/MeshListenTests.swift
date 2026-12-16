@testable import NetworkCoreBridge
import XCTest

final class MeshListenTests: XCTestCase {
    private struct ListenCase: Decodable {
        let enabled: Bool
        let taken: Set<UInt16>
        let busy: Set<UInt16>
        let input: MeshListen.Config
        let expected: MeshListen.Config
    }

    func testSharedDesktopAndPhoneDefaults() throws {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { root.deleteLastPathComponent() }
        let data = try Data(contentsOf: root.appendingPathComponent("crates/client-core/fixtures/mesh-listen.json"))
        let cases = try JSONDecoder().decode([ListenCase].self, from: data)
        XCTAssertFalse(cases.isEmpty)
        for sample in cases {
            let actual = MeshListen.applying(to: sample.input, enabled: sample.enabled, taken: sample.taken) {
                !sample.busy.contains($0)
            }
            XCTAssertEqual(actual, sample.expected)
            XCTAssertEqual(MeshListen.applying(to: actual, enabled: sample.enabled, taken: []) { _ in
                XCTFail("重复加载不应重新选择端口")
                return true
            }, actual)
        }
    }

    private let old = MeshNetwork(
        name: "orchard",
        config: #"{"network":{"kind":"legacy","name":"orchard"},"node":{"role":"access"},"routing":{"policy":"hops"}}"#,
        joined: true
    )

    private func config(_ network: MeshNetwork) throws -> MeshListen.Config {
        try JSONDecoder().decode(MeshListen.Config.self, from: Data(network.config.utf8))
    }

    func testJoinedPortsAndExhaustion() throws {
        let reserved = MeshNetwork(
            name: "garden",
            config: #"{"network":{"kind":"legacy"},"node":{"listen":[{"transport":"tcp"}]}}"#,
            joined: true
        )
        var inactive = reserved
        inactive.name = "meadow"
        inactive.joined = false
        inactive.config = #"{"network":{"kind":"legacy"},"node":{"listen":[{"port":11012}]}}"#
        let result = MeshListen.defaults([old, reserved, inactive], enabled: true) { $0 != 11011 }
        XCTAssertEqual(MeshListen.ports(try config(result[0])), [11012])
        XCTAssertEqual(result[2], inactive)
        let exhausted = MeshListen.defaults([old], enabled: true) { _ in false }
        XCTAssertEqual(try config(exhausted[0])["node"], .object(["role": .string("full"), "relay": .bool(false)]))
    }

    #if os(macOS)
    func testTunnelKeepsOrReplacesStoredAutomaticPort() throws {
        let suite = "MeshListenTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let original = MeshListen.defaults([old], enabled: true) { $0 == 11012 }
        XCTAssertEqual(original.first?.automaticPort, 11012)
        var probes = [UInt16]()
        let available = MeshListen.starting(original, defaults: defaults) {
            probes.append($0)
            return true
        }
        XCTAssertEqual(probes, [11012])
        XCTAssertEqual(available, original)

        let replaced = MeshListen.starting(original, defaults: defaults) { $0 == 11011 }
        let replacement = try XCTUnwrap(replaced.first)
        XCTAssertEqual(replacement.automaticPort, 11011)
        XCTAssertEqual(MeshListen.ports(try config(replacement)), [11011])
        probes.removeAll()
        let restarted = MeshListen.starting(original, defaults: defaults) {
            probes.append($0)
            return true
        }
        XCTAssertEqual(probes, [11011])
        XCTAssertEqual(restarted, replaced)

        var explicit = old
        explicit.config = #"{"network":{"kind":"legacy","name":"orchard"},"node":{"role":"full","relay":true,"listen":[{"transport":"tcp","port":12000}]}}"#
        XCTAssertEqual(MeshListen.starting([explicit], defaults: defaults) { _ in
            XCTFail("显式监听端口不应触发探测")
            return false
        }, [explicit])
    }

    func testTunnelRemembersPortForOldProfile() throws {
        let suite = "MeshListenTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let started = MeshListen.starting([old], defaults: defaults) { $0 == 11012 }
        let network = try XCTUnwrap(started.first)
        XCTAssertEqual(network.automaticPort, 11012)
        XCTAssertEqual(MeshListen.ports(try config(network)), [11012])
        var probes = [UInt16]()
        XCTAssertEqual(MeshListen.starting([old], defaults: defaults) {
            probes.append($0)
            return true
        }, started)
        XCTAssertEqual(probes, [11012])
    }

    func testProfileSyncBeforeStartAndAfterPortChange() throws {
        let suite = "MeshListenTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let migrated = MeshListen.defaults([old]) { $0 == 11012 }
        MeshNetworkLibrary.store(migrated, defaults)
        let key = TunnelProfileKeys.meshNetworks
        var profile: [String: Any] = [key: try JSONEncoder().encode([old]), TunnelProfileKeys.meshOnly: true]
        XCTAssertTrue(MeshNetworkLibrary.syncProfile(&profile, defaults: defaults))
        XCTAssertEqual(profile[key] as? Data, MeshNetworkLibrary.profileValue(migrated))
        XCTAssertFalse(MeshNetworkLibrary.syncProfile(&profile, defaults: defaults))
        XCTAssertTrue(MeshNetworkLibrary.syncProfile(&profile, ports: [old.name: 11014], defaults: defaults))
        let saved = MeshNetworkLibrary.load(defaults)
        XCTAssertEqual(saved.first?.automaticPort, 11014)
        XCTAssertEqual(profile[key] as? Data, MeshNetworkLibrary.profileValue(saved))
        XCTAssertEqual(profile[TunnelProfileKeys.meshOnly] as? Bool, true)
    }

    func testMacAppAndTunnelPermitPortProbesAndListeners() throws {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<3 { root.deleteLastPathComponent() }
        for target in ["NetworkCoreMac", "NetworkCoreMacTunnel"] {
            let url = root.appendingPathComponent("Entitlements/\(target).entitlements")
            let plist = try PropertyListSerialization.propertyList(from: Data(contentsOf: url), format: nil)
            let keys = try XCTUnwrap(plist as? [String: Any])
            for key in ["app-sandbox", "network.client", "network.server"] {
                XCTAssertEqual(keys["com.apple.security.\(key)"] as? Bool, true, target)
            }
        }
    }

    func testMacLoadSaveAndOldProfile() throws {
        let suite = "MeshListenTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let data = try JSONEncoder().encode([old])
        defaults.set(data, forKey: MeshNetworkLibrary.defaultsKey)
        let loaded = MeshNetworkLibrary.load(defaults)
        let saved = try XCTUnwrap(defaults.data(forKey: MeshNetworkLibrary.defaultsKey))
        XCTAssertEqual(try JSONDecoder().decode([MeshNetwork].self, from: saved), loaded)
        XCTAssertEqual(MeshNetworkLibrary.load(defaults), loaded)
        MeshNetworkLibrary.store([old], defaults)
        let stored = try XCTUnwrap(defaults.data(forKey: MeshNetworkLibrary.defaultsKey))
        let written = try JSONDecoder().decode([MeshNetwork].self, from: stored)
        for networks in [loaded, written, MeshNetworkLibrary.fromProfileValue(data)] {
            let network = try XCTUnwrap(networks.first)
            XCTAssertEqual(network.routing?.policy, "hops")
            let object = try config(network)
            guard case let .object(node)? = object["node"] else { return XCTFail() }
            XCTAssertEqual(node["role"], .string("full"))
            XCTAssertNil(node["waypoint_relay"])
            XCTAssertNil(node["address"])
            XCTAssertEqual(node["relay"], .bool(false))
            let port = try XCTUnwrap(MeshListen.ports(object).first)
            XCTAssertGreaterThanOrEqual(port, 11010)
            XCTAssertEqual(node["listen"], .array([
                .object(["transport": .string("tcp"), "port": .int(Int64(port))]),
                .object(["transport": .string("udp"), "port": .int(Int64(port))]),
            ]))
        }
    }

    func testVirtualIngressAtStartAndLiveSave() {
        let guardPorts = MeshIngress()
        guardPorts.protect(["node": .object(["listen": .array([.object([:])])])])
        let save = #"{"cmd":"mesh_save_network","config":{"node":{"listen":[{"port":11011}]}}}"#
        guardPorts.protectSave(Data(save.utf8))
        XCTAssertEqual(guardPorts.ports, [11010, 11011])
        func blocked(_ bytes: [UInt8]) -> Bool {
            bytes.withUnsafeBufferPointer { MeshIngress.blocks($0, ports: guardPorts.ports) }
        }
        var tcp = [UInt8](repeating: 0, count: 44)
        tcp[0] = 0x46
        tcp[9] = 6
        tcp[26] = 0x2B
        tcp[27] = 0x02
        XCTAssertTrue(blocked(tcp))
        tcp[27] = 0x04
        XCTAssertFalse(blocked(tcp))
        var udp = [UInt8](repeating: 0, count: 64)
        udp[0] = 0x60
        udp[6] = 60
        udp[40] = 44
        udp[48] = 17
        udp[58] = 0x2B
        udp[59] = 0x03
        XCTAssertTrue(blocked(udp))
        XCTAssertTrue(blocked(Array(udp.prefix(59))))
        udp[59] = 0x04
        XCTAssertFalse(blocked(udp))
        XCTAssertTrue(blocked([0x45]))
    }
    #endif
}
