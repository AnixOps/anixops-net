@testable import NetworkCoreBridge
import XCTest

/// The 添加网络 form, the saved networks and their outbounds in the tunnel profile (docs/mesh-ui.md, 添加网络;
/// networkcore_anixops docs/architecture/mesh-module.md, 配置).
final class MeshNetworksTests: XCTestCase {
    private func draft(
        name: String = "office",
        secret: String = "s3cret",
        peers: String = "203.0.113.10:11010",
        address: String = "192.0.2.5/24",
        security: MeshNetworkDraft.Security? = .forwardSecrecy
    ) -> MeshNetworkDraft {
        var draft = MeshNetworkDraft()
        draft.name = name
        draft.secret = secret
        draft.peers = peers
        draft.address = address
        draft.security = security
        return draft
    }

    private func object(_ text: String) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any])
    }

    func testDraftProblemsInOrder() {
        XCTAssertEqual(draft(name: " ").problem, .name)
        XCTAssertEqual(draft(name: String(repeating: "a", count: 65)).problem, .name)
        XCTAssertEqual(draft(name: "a/b").problem, .name)
        XCTAssertEqual(draft(secret: "").problem, .secret)
        XCTAssertEqual(draft(peers: " \n ").problem, .peers)
        XCTAssertEqual(draft(peers: "203.0.113.10:0").problem, .peer("203.0.113.10:0"))
        XCTAssertEqual(draft(peers: "host:70000").problem, .peer("host:70000"))
        XCTAssertEqual(draft(peers: "[2001:db8::1").problem, .peer("[2001:db8::1"))
        XCTAssertEqual(draft(peers: "a:b:c").problem, .peer("a:b:c"))
        XCTAssertEqual(draft(peers: "bad host").problem, .peer("bad host"))
        // A blank address is the automatic one, which only the standard mode gets: forward secrecy needs a fixed address.
        XCTAssertEqual(draft(address: "").problem, .autoNeedsStandard)
        XCTAssertEqual(draft(address: "   ").problem, .autoNeedsStandard)
        XCTAssertNil(draft(address: "", security: .standard).problem)
        var withoutAuto = draft(address: "")
        withoutAuto.autoAddress = false
        XCTAssertEqual(withoutAuto.problem, .addressMissing)
        XCTAssertEqual(draft(address: "192.0.2.5").problem, .address)
        XCTAssertEqual(draft(address: "auto").problem, .address)
        XCTAssertEqual(draft(address: "fd00::1/64").problem, .address)
        XCTAssertEqual(draft(address: "192.0.2.5/31").problem, .address)
        XCTAssertEqual(draft(address: "10.144.144.300/24").problem, .address)
        XCTAssertNil(draft(address: "192.0.2.5/24").problem)
        XCTAssertNil(draft(name: "办公室").problem)
    }

    func testDraftWithoutAnEncryptionModeIsInvalid() {
        // The form starts without a mode and never picks one.
        XCTAssertNil(MeshNetworkDraft().security)
        XCTAssertEqual(draft(security: nil).problem, .encryptionMissing)
        XCTAssertNil(draft(security: nil).network())
        XCTAssertNil(draft(security: .forwardSecrecy).problem)
        XCTAssertNil(draft(security: .standard).problem)
        // Every earlier problem is still said first.
        XCTAssertEqual(draft(address: "192.0.2.5/31", security: nil).problem, .address)
        XCTAssertEqual(draft(name: "", security: nil).problem, .name)
    }

    func testDraftRejectsEmbeddedNULInOtherwiseValidNetworkName() {
        let valid = draft(name: "办公室-office")
        XCTAssertNil(valid.problem)
        XCTAssertEqual(valid.network()?.name, "办公室-office")

        let invalid = draft(name: "办公室\u{0}-office")
        XCTAssertEqual(invalid.problem, .name)
        XCTAssertNil(invalid.network())
    }

    func testASavedNetworkWithoutAnAddressIsMissingOne() {
        func network(_ config: String) -> MeshNetwork {
            MeshNetwork(name: "office", config: config, joined: true)
        }
        XCTAssertTrue(network(#"{"config_version":1,"network":{"name":"office"},"node":{"role":"access"}}"#).addressMissing)
        XCTAssertTrue(network(#"{"config_version":1,"network":{"name":"office"},"node":{"role":"access","address":"  "}}"#).addressMissing)
        XCTAssertTrue(network(#"{"config_version":1,"network":{"name":"office"}}"#).addressMissing)
        XCTAssertFalse(network(#"{"config_version":1,"network":{"name":"office"},"node":{"address":"10.0.0.2/24"}}"#).addressMissing)
        // A panel's allocations do not stand in for an address: the kernel needs node.address.
        XCTAssertTrue(network(#"{"config_version":1,"network":{"name":"office","address_allocations":[{"address":"10.0.0.9/24"}]},"node":{}}"#).addressMissing)
        XCTAssertFalse(network("not json").addressMissing)
    }

    func testPeerLines() throws {
        let plain = try XCTUnwrap(MeshNetworkDraft.peer("mesh.example.net"))
        XCTAssertEqual(plain.server, "mesh.example.net")
        XCTAssertEqual(plain.port, MeshNetworkDraft.defaultPort)
        XCTAssertEqual(plain.transport, "tcp")

        let udp = try XCTUnwrap(MeshNetworkDraft.peer("UDP://203.0.113.10:11011"))
        XCTAssertEqual(udp.server, "203.0.113.10")
        XCTAssertEqual(udp.port, 11011)
        XCTAssertEqual(udp.transport, "udp")

        let v6 = try XCTUnwrap(MeshNetworkDraft.peer("tcp://[2001:db8::1]:443"))
        XCTAssertEqual(v6.server, "2001:db8::1")
        XCTAssertEqual(v6.port, 443)

        let v6Default = try XCTUnwrap(MeshNetworkDraft.peer("[2001:db8::1]"))
        XCTAssertEqual(v6Default.port, MeshNetworkDraft.defaultPort)
        XCTAssertNil(MeshNetworkDraft.peer("[not-v6]:1"))
        XCTAssertNil(MeshNetworkDraft.peer("tcp://udp://192.0.2.10"))
    }

    func testScopedIPv6PeersPreserveNumericScopes() throws {
        for scope in ["0", "0003", "4294967295"] {
            let server = "2001:db8::1%\(scope)"
            let peer = try XCTUnwrap(MeshNetworkDraft.peer("UDP://[\(server)]:443"))
            XCTAssertEqual(peer.server, server)
            XCTAssertEqual(peer.port, 443)
            XCTAssertEqual(peer.transport, "udp")
            XCTAssertEqual(MeshNetworkDraft.peer("[\(server)]")?.port, MeshNetworkDraft.defaultPort)
        }

        for scope in ["", "+3", "eth0", "4294967296", "3%4"] {
            let line = "[2001:db8::1%\(scope)]:443"
            XCTAssertNil(MeshNetworkDraft.peer(line), line)
        }
        XCTAssertNil(MeshNetworkDraft.peer("[2001:db8::1%3]:+443"))
        let form = draft(peers: "udp://[2001:db8::1%0003]:443", address: "192.0.2.5/24")
        let config = try object(try XCTUnwrap(form.network(desktop: false)).config)
        let peers = try XCTUnwrap(config["peers"] as? [[String: Any]])
        XCTAssertEqual(peers.first?["server"] as? String, "2001:db8::1%0003")
    }

    func testPhoneNetworkIsAnAccessNodeWithoutTheSecret() throws {
        var form = draft(name: " office ", peers: "203.0.113.10\n\nudp://[2001:db8::1]:11011", address: "192.0.2.5/24")
        form.security = .standard
        let network = try XCTUnwrap(form.network(desktop: false))
        XCTAssertEqual(network.name, "office")
        XCTAssertTrue(network.joined)
        XCTAssertFalse(network.config.contains("s3cret"))

        let config = try object(network.config)
        XCTAssertEqual(config["config_version"] as? Int, 1)
        let net = try XCTUnwrap(config["network"] as? [String: Any])
        XCTAssertEqual(net["name"] as? String, "office")
        XCTAssertEqual(net["kind"] as? String, "legacy")
        XCTAssertEqual(net["secure_mode"] as? Bool, false)
        XCTAssertNil(net["secret"])
        let node = try XCTUnwrap(config["node"] as? [String: Any])
        XCTAssertEqual(node["role"] as? String, "access")
        XCTAssertEqual(node["address"] as? String, "192.0.2.5/24")
        XCTAssertNil(node["listen_port"])
        XCTAssertNil(node["listen"])
        XCTAssertNil(node["relay"])
        XCTAssertEqual(MeshListen.defaults([network], enabled: false), [network])
        #if os(iOS)
        XCTAssertEqual(form.network(), network)
        #endif
        let peers = try XCTUnwrap(config["peers"] as? [[String: Any]])
        XCTAssertEqual(peers.count, 2)
        XCTAssertEqual(peers[0]["server"] as? String, "203.0.113.10")
        XCTAssertEqual(peers[0]["port"] as? Int, 11010)
        XCTAssertEqual(peers[0]["transport"] as? String, "tcp")
        XCTAssertEqual(peers[1]["server"] as? String, "2001:db8::1")
        XCTAssertEqual(peers[1]["transport"] as? String, "udp")

        let managed = try object(try XCTUnwrap(draft().network()).config)
        let managedNetwork = try XCTUnwrap(managed["network"] as? [String: Any])
        XCTAssertEqual(managedNetwork["kind"] as? String, "managed")
        XCTAssertEqual(managedNetwork["secure_mode"] as? Bool, true)
        let managedNode = try XCTUnwrap(managed["node"] as? [String: Any])
        XCTAssertEqual(managedNode["address"] as? String, "192.0.2.5/24")

        XCTAssertNil(draft(secret: "").network())
        XCTAssertNil(draft(address: "").network())
    }

    /// A network that is a bidirectional waypoint stays in secure mode: switching it to the standard (legacy) mode is
    /// refused before anything is saved (`edit_waypoint_standard`, as `client-core`); with the setting off it is allowed.
    func testASecureNetworkThatIsAWaypointCannotSwitchToTheStandardMode() throws {
        func saved(kind: String, waypoint: Bool) -> MeshNetwork {
            MeshNetwork(name: "office", config: """
                {"config_version":1,"network":{"name":"office","kind":"\(kind)"},
                 "node":{"address":"192.0.2.5/24","bidirectional_waypoint":{"enabled":\(waypoint),"grants":[]}},
                 "peers":[{"server":"192.0.2.10"}]}
                """, joined: false)
        }
        func standardEdit(of network: MeshNetwork) throws -> (MeshNetworkDraft, MeshNetworkDraft) {
            let initial = try XCTUnwrap(network.editDraft)
            var edit = initial
            edit.security = .standard
            return (initial, edit)
        }
        let waypoint = saved(kind: "managed", waypoint: true)
        let (initial, edit) = try standardEdit(of: waypoint)
        XCTAssertTrue(edit.switchesWaypointToStandard(of: waypoint, from: initial))
        // Nothing changed, or the change is to secure mode, or the setting is off: not refused.
        XCTAssertFalse(initial.switchesWaypointToStandard(of: waypoint, from: initial))
        let off = saved(kind: "managed", waypoint: false)
        XCTAssertFalse(edit.switchesWaypointToStandard(of: off, from: initial))
        // A network that is already standard keeps the setting as saved: the edit does not switch anything.
        let legacy = saved(kind: "legacy", waypoint: true)
        XCTAssertFalse(edit.switchesWaypointToStandard(of: legacy, from: initial))
        var back = try XCTUnwrap(legacy.editDraft)
        back.security = .forwardSecrecy
        XCTAssertFalse(back.switchesWaypointToStandard(of: legacy))
    }

    func testEditingOnlyChangedFieldsKeepsTheLatestConfiguration() throws {
        let original = MeshNetwork(name: "office", config: """
            {"config_version":1,"network":{"name":"office","kind":"legacy"},"node":{"listen":[]},
             "peers":[{"server":"192.0.2.10"}],"routing":{"policy":"hops"}}
            """, joined: false)
        let initial = try XCTUnwrap(original.editDraft)
        XCTAssertEqual(initial.security, .standard)
        XCTAssertTrue(initial.secret.isEmpty)
        // A blank address is the automatic one of a standard-mode network.
        XCTAssertNil(initial.editProblem)
        var edit = initial
        edit.peers = " TCP://192.0.2.10\r\n "
        XCTAssertFalse(edit.hasChanges(from: initial))
        edit.address = "192.0.2.5/+24"
        XCTAssertEqual(edit.editProblem, .address)
        edit.address = " 192.0.2.5/24 "
        edit.secret = "replacement"
        XCTAssertNil(edit.editProblem)
        let latest = MeshNetwork(name: original.name,
                                 config: original.config.replacingOccurrences(of: "192.0.2.10", with: "192.0.2.20"),
                                 joined: true)
        let merged = try XCTUnwrap(edit.applying(to: latest, from: initial))
        let config = try object(merged.config)
        XCTAssertTrue(merged.joined)
        XCTAssertEqual(merged.name, "office")
        XCTAssertFalse(merged.config.contains("replacement"))
        XCTAssertEqual(config["peers"] as? [[String: String]], [["server": "192.0.2.20"]])
        XCTAssertEqual((config["node"] as? [String: Any])?["address"] as? String, "192.0.2.5/24")
        XCTAssertEqual((config["node"] as? [String: Any])?["listen"] as? [String], [])
        XCTAssertEqual((config["routing"] as? [String: String])?["policy"], "hops")
    }

    func testEditorAndOfflineStatusUseTheSameEncryptionMode() {
        let cases: [(String, MeshNetworkDraft.Security)] = [
            (#"{"name":"office","kind":"legacy"}"#, .standard),
            (#"{"name":"office","kind":"legacy","secure_mode":false}"#, .standard),
            (#"{"name":"office","kind":"legacy","secure_mode":true}"#, .forwardSecrecy),
            (#"{"name":"office","kind":"managed"}"#, .forwardSecrecy),
            (#"{"name":"office"}"#, .forwardSecrecy),
        ]
        for (settings, expected) in cases {
            let config = #"""
                {"config_version":1,"network":\#(settings),"node":{"address":"192.0.2.5/24"},
                 "peers":[{"server":"192.0.2.10"}]}
                """#
            let network = MeshNetwork(name: "office", config: config, joined: false)
            XCTAssertEqual(network.editDraft?.security, expected, settings)
            let status = TunnelMeshOutcome.entry(of: network, failure: nil)
            XCTAssertEqual(status["security"] as? String, expected.rawValue, settings)
        }
    }

    func testAnUnencryptedProfileCannotBeEdited() {
        let config = #"{"config_version":1,"network":{"name":"office","kind":"legacy","cipher":"none"},"peers":[]}"#
        let network = MeshNetwork(name: "office", config: config, joined: false)
        XCTAssertEqual(network.security, "none")
        XCTAssertNil(network.editDraft)
    }

    #if os(macOS)
    func testMacStandardNetworkListensByDefault() throws {
        let form = draft(address: "192.0.2.5/24", security: .standard)
        let network = try XCTUnwrap(form.network())
        let config = try object(network.config)
        let node = try XCTUnwrap(config["node"] as? [String: Any])
        XCTAssertEqual(node["role"] as? String, "full")
        XCTAssertNil(node["waypoint_relay"])
        XCTAssertEqual(node["relay"] as? Bool, false)
        XCTAssertEqual(node["address"] as? String, "192.0.2.5/24")
        let listeners = try XCTUnwrap(node["listen"] as? [[String: Any]])
        XCTAssertEqual(listeners.compactMap { $0["transport"] as? String }, ["tcp", "udp"])
        let port = try XCTUnwrap(listeners.first?["port"] as? Int)
        XCTAssertGreaterThanOrEqual(port, 11010)
        XCTAssertEqual(listeners.last?["port"] as? Int, port)
    }
    #endif

    func testRuntimeConfigAddsTheSecret() throws {
        let network = try XCTUnwrap(draft().network())
        let config = try object(try XCTUnwrap(network.runtimeConfigJSON(secret: "s3cret")))
        XCTAssertEqual((config["network"] as? [String: Any])?["secret"] as? String, "s3cret")

        let entry = try XCTUnwrap(network.outboundEntry(secret: "s3cret"))
        XCTAssertEqual(entry["type"], .string("mesh"))
        XCTAssertEqual(entry["config_version"], .int(1))
        guard case let .object(inner)? = entry["network"] else {
            return XCTFail("network is not an object")
        }
        XCTAssertEqual(inner["secret"], .string("s3cret"))

        XCTAssertNil(MeshNetwork(name: "x", config: "[]", joined: true).outboundEntry(secret: "s"))
    }

    func testMeshSecretsKeepLiteralSlashesInEngineInput() throws {
        let network = try XCTUnwrap(draft().network())
        let secret = "secret/with/slashes"
        let key = Data(repeating: 0xff, count: 32).base64EncodedString()
        let config = try XCTUnwrap(network.runtimeConfigJSON(secret: secret, privateKey: key))
        let control = RuntimeControl.meshSaveNetwork(configJSON: config).request
        let outbound = try XCTUnwrap(network.outboundEntry(secret: secret, privateKey: key))
        let profile = EmbeddedRuntimeConfig.meshOnly([network.outboundKey: outbound], profileID: "mesh-only")
        let start = try EngineBudget.encoded(profile)

        for json in [config, String(decoding: control, as: UTF8.self), String(decoding: start, as: UTF8.self)] {
            XCTAssertTrue(json.contains(#""secret":"\#(secret)""#))
            XCTAssertTrue(json.contains(#""private_key":"\#(key)""#))
            XCTAssertFalse(json.contains(#"\/"#))
        }
    }

    func testRuntimeConfigAddsThePrivateKeyOnlyWhenGiven() throws {
        let network = try XCTUnwrap(draft(address: "192.0.2.5/24").network())
        let key = try MeshNetworkLibrary.newPrivateKey()
        let with = try object(try XCTUnwrap(network.runtimeConfigJSON(secret: "s", privateKey: key)))
        let node = try XCTUnwrap(with["node"] as? [String: Any])
        XCTAssertEqual(node["private_key"] as? String, key)
        #if os(macOS)
        XCTAssertEqual(node["role"] as? String, "full")
        XCTAssertEqual(node["relay"] as? Bool, false)
        XCTAssertEqual((node["listen"] as? [[String: Any]])?.count, 2)
        #else
        XCTAssertEqual(node["role"] as? String, "access")
        XCTAssertNil(node["listen"])
        #endif
        XCTAssertEqual(node["address"] as? String, "192.0.2.5/24")
        XCTAssertEqual((with["network"] as? [String: Any])?["secret"] as? String, "s")

        let without = try object(try XCTUnwrap(network.runtimeConfigJSON(secret: "s")))
        XCTAssertNil((without["node"] as? [String: Any])?["private_key"])

        let bare = MeshNetwork(name: "x", config: "{}", joined: true)
        let made = try XCTUnwrap(bare.runtimeConfig(secret: "s", privateKey: key))
        XCTAssertEqual((made["node"] as? [String: Any])?["private_key"] as? String, key)

        let entry = try XCTUnwrap(network.outboundEntry(secret: "s", privateKey: key))
        guard case let .object(inner)? = entry["node"] else {
            return XCTFail("node is not an object")
        }
        XCTAssertEqual(inner["private_key"], .string(key))
    }

    func testRuntimeConfigAddsTheInstanceID() throws {
        let network = try XCTUnwrap(draft().network())
        let id = MeshNetworkLibrary.newInstanceID()
        let key = try MeshNetworkLibrary.newPrivateKey()
        let config = try object(try XCTUnwrap(network.runtimeConfigJSON(secret: "s", privateKey: key, instanceID: id)))
        let node = try XCTUnwrap(config["node"] as? [String: Any])
        XCTAssertEqual(node["instance_id"] as? String, id)
        XCTAssertEqual(node["private_key"] as? String, key)
        let entry = try XCTUnwrap(network.outboundEntry(secret: "s", privateKey: key, instanceID: id))
        guard case let .object(inner)? = entry["node"] else {
            return XCTFail("node is not an object")
        }
        XCTAssertEqual(inner["instance_id"], .string(id))

        let bare = try object(try XCTUnwrap(network.runtimeConfigJSON(secret: "s")))
        XCTAssertNil((bare["node"] as? [String: Any])?["instance_id"])
    }

    func testInstanceIDValidation() {
        XCTAssertTrue(MeshNetworkLibrary.isValidInstanceID(MeshNetworkLibrary.newInstanceID()))
        let made = MeshNetworkLibrary.newInstanceID()
        XCTAssertEqual(made, made.lowercased())
        XCTAssertNotEqual(made, MeshNetworkLibrary.newInstanceID())
        XCTAssertTrue(MeshNetworkLibrary.isValidInstanceID("a"))
        XCTAssertTrue(MeshNetworkLibrary.isValidInstanceID("A-1-b"))
        XCTAssertTrue(MeshNetworkLibrary.isValidInstanceID(String(repeating: "a", count: 64)))
        XCTAssertFalse(MeshNetworkLibrary.isValidInstanceID(String(repeating: "a", count: 65)))
        XCTAssertFalse(MeshNetworkLibrary.isValidInstanceID(""))
        XCTAssertFalse(MeshNetworkLibrary.isValidInstanceID("-a"))
        XCTAssertFalse(MeshNetworkLibrary.isValidInstanceID("a_b"))
        XCTAssertFalse(MeshNetworkLibrary.isValidInstanceID("a b"))
        XCTAssertFalse(MeshNetworkLibrary.isValidInstanceID("é"))
    }

    func testPrivateKeyValidation() throws {
        func base64(_ count: Int) -> String {
            Data(repeating: 7, count: count).base64EncodedString()
        }
        XCTAssertTrue(MeshNetworkLibrary.isValidPrivateKey(base64(32)))
        XCTAssertFalse(MeshNetworkLibrary.isValidPrivateKey(base64(31)))
        XCTAssertFalse(MeshNetworkLibrary.isValidPrivateKey(base64(33)))
        XCTAssertFalse(MeshNetworkLibrary.isValidPrivateKey(""))
        XCTAssertFalse(MeshNetworkLibrary.isValidPrivateKey("not base64 !!"))

        let first = try MeshNetworkLibrary.newPrivateKey()
        let second = try MeshNetworkLibrary.newPrivateKey()
        XCTAssertTrue(MeshNetworkLibrary.isValidPrivateKey(first))
        XCTAssertTrue(MeshNetworkLibrary.isValidPrivateKey(second))
        XCTAssertNotEqual(first, second)
        XCTAssertNotEqual(MeshNetworkLibrary.privateKeyAccount("a"), MeshNetworkLibrary.secretAccount("a"))
    }

    func testOutboundKeysAreDistinctAndPlain() {
        XCTAssertEqual(MeshNetwork(name: "office-1.lab_a", config: "{}", joined: true).outboundKey, "mesh-office-1.lab_a")
        let spaced = MeshNetwork(name: "a b", config: "{}", joined: true).outboundKey
        let underscored = MeshNetwork(name: "a_b", config: "{}", joined: true).outboundKey
        XCTAssertEqual(spaced, "mesh-x612062")
        XCTAssertNotEqual(spaced, underscored)
        let chinese = MeshNetwork(name: "办公室", config: "{}", joined: true).outboundKey
        XCTAssertTrue(chinese.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || "._-".contains($0)) })
    }

    func testRejoinCommandsCoverTheJoinedNetworksTheStartConfigCarries() throws {
        let office = MeshNetwork(name: "office", config: "{}", joined: true)
        let home = MeshNetwork(name: "a b", config: "{}", joined: true)
        let left = MeshNetwork(name: "left", config: "{}", joined: false)
        let nokey = MeshNetwork(name: "nokey", config: "{}", joined: true)
        let outbounds: [String: [String: JSONValue]] = [
            office.outboundKey: ["type": .string("mesh")],
            home.outboundKey: ["type": .string("mesh")],
            left.outboundKey: ["type": .string("mesh")],
        ]
        let commands = MeshNetworkLibrary.rejoinCommands([office, home, left, nokey], outbounds: outbounds)
        XCTAssertEqual(
            commands.map { String(decoding: $0.request, as: UTF8.self) },
            [#"{"cmd":"mesh_join","network":"a b"}"#, #"{"cmd":"mesh_join","network":"office"}"#]
        )
        XCTAssertTrue(MeshNetworkLibrary.rejoinCommands([office], outbounds: [:]).isEmpty)
        XCTAssertTrue(MeshNetworkLibrary.rejoinCommands([], outbounds: outbounds).isEmpty)
    }

    func testRejoinRefusalIsOnlyAnErrorAnswerOrNone() {
        XCTAssertTrue(MeshNetworkLibrary.rejoinRefused(answer: nil))
        XCTAssertTrue(MeshNetworkLibrary.rejoinRefused(answer: Data(#"{"ok":false,"error":{"code":"x"}}"#.utf8)))
        XCTAssertTrue(MeshNetworkLibrary.rejoinRefused(answer: Data("nope".utf8)))
        XCTAssertFalse(MeshNetworkLibrary.rejoinRefused(answer: Data(#"{"ok":true}"#.utf8)))
        XCTAssertFalse(MeshNetworkLibrary.rejoinRefused(answer: Data(#"{"joined":true}"#.utf8)))
    }

    func testTheReleaseGateKeepsJoinedNetworksOutOfTheTunnel() throws {
        let joined = MeshNetwork(name: "a", config: #"{"config_version":1}"#, joined: true)
        XCTAssertNil(MeshNetworkLibrary.gatedProfileValue([joined], enabled: false))
        let value = try XCTUnwrap(MeshNetworkLibrary.gatedProfileValue([joined], enabled: true))
        XCTAssertEqual(MeshNetworkLibrary.gatedNetworks(fromProfileValue: value, enabled: false), [])
        XCTAssertEqual(MeshNetworkLibrary.gatedNetworks(fromProfileValue: value, enabled: true), [joined])
        // The build's own gate is open (client 1.2.0): the defaults carry the joined network.
        // JSONEncoder's key order is not stable between runs, so compare what the value decodes to.
        let defaultValue = try XCTUnwrap(MeshNetworkLibrary.gatedProfileValue([joined]))
        XCTAssertEqual(MeshNetworkLibrary.fromProfileValue(defaultValue), [joined])
        XCTAssertEqual(MeshNetworkLibrary.gatedNetworks(fromProfileValue: value), [joined])
    }

    func testProfileValueKeepsJoinedNetworksOnly() throws {
        let joined = MeshNetwork(name: "a", config: #"{"config_version":1}"#, joined: true)
        let saved = MeshNetwork(name: "b", config: #"{"config_version":1}"#, joined: false)
        XCTAssertNil(MeshNetworkLibrary.profileValue([saved]))
        let value = try XCTUnwrap(MeshNetworkLibrary.profileValue([joined, saved]))
        XCTAssertFalse(String(decoding: value, as: UTF8.self).contains("secret"))
        XCTAssertEqual(MeshNetworkLibrary.fromProfileValue(value), [joined])
        XCTAssertEqual(MeshNetworkLibrary.fromProfileValue(nil), [])
        XCTAssertEqual(MeshNetworkLibrary.fromProfileValue(Data("{".utf8)), [])
    }

    func testOutboundsLeaveOutNetworksWithoutASecret() throws {
        let a = try XCTUnwrap(draft(name: "a").network())
        let b = try XCTUnwrap(draft(name: "b").network())
        let built = MeshNetworkLibrary.outbounds([a, b]) { $0 == "a" ? "k" : nil }
        XCTAssertEqual(Array(built.outbounds.keys), ["mesh-a"])
        XCTAssertEqual(built.missing, ["b"])
    }

    func testLibraryKeepsOneJoinedNetwork() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "MeshNetworksTests"))
        defaults.removePersistentDomain(forName: "MeshNetworksTests")
        defer {
            defaults.removePersistentDomain(forName: "MeshNetworksTests")
        }
        MeshNetworkLibrary.store(
            [
                MeshNetwork(name: "a", config: "{}", joined: true),
                MeshNetwork(name: "b", config: "{}", joined: false),
            ],
            defaults
        )
        MeshNetworkLibrary.setJoined("b", true, defaults)
        XCTAssertEqual(MeshNetworkLibrary.load(defaults).filter(\.joined).map(\.name), ["b"])
        MeshNetworkLibrary.setJoined("b", false, defaults)
        XCTAssertEqual(MeshNetworkLibrary.load(defaults).filter(\.joined).map(\.name), [])
    }

    func testClearingJoinedNetworksRetainsSettingsAndAllowsRejoining() throws {
        let suite = "MeshNetworksClearJoined"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }

        let office = MeshNetwork(name: "office", config: #"{"routing":{"policy":"hops"}}"#, joined: true)
        let studio = MeshNetwork(name: "studio", config: #"{"routing":{"policy":"latency"}}"#, joined: true)
        let home = MeshNetwork(name: "home", config: "{}", joined: false)
        MeshNetworkLibrary.store([office, studio, home], defaults)

        MeshNetworkLibrary.clearJoinedNetworks(defaults)
        let saved = MeshNetworkLibrary.load(try XCTUnwrap(UserDefaults(suiteName: suite)))
        XCTAssertEqual(saved, [
            MeshNetwork(name: office.name, config: office.config, joined: false),
            MeshNetwork(name: studio.name, config: studio.config, joined: false),
            home,
        ])
        XCTAssertNil(MeshNetworkLibrary.gatedProfileValue(saved, enabled: true))
        XCTAssertEqual(
            MeshNetworkLibrary.savedNames(fromProfileValue: MeshNetworkLibrary.savedNamesValue(saved)),
            Set(["office", "studio", "home"])
        )

        MeshNetworkLibrary.setJoined(studio.name, true, defaults)
        let profile = MeshNetworkLibrary.gatedProfileValue(MeshNetworkLibrary.load(defaults), enabled: true)
        XCTAssertEqual(MeshNetworkLibrary.fromProfileValue(profile), [studio])
    }

    func testRoutingEditsAreWrittenIntoTheSavedConfigurationAndReachTheEngine() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "MeshNetworksRouting"))
        defaults.removePersistentDomain(forName: "MeshNetworksRouting")
        defer {
            defaults.removePersistentDomain(forName: "MeshNetworksRouting")
        }
        let network = try XCTUnwrap(draft(address: "192.0.2.5/24").network(desktop: false))
        MeshNetworkLibrary.store([network, MeshNetwork(name: "b", config: "{}", joined: false)], defaults)
        // A configuration with no routing section: no paths and the default policy.
        let before = try XCTUnwrap(network.routing)
        XCTAssertEqual(before.paths, [])
        XCTAssertEqual(before.policy, "latency")

        let paths = [
            MeshRoutingPath(target: .subnet("192.168.20.0/24"), via: ["10.144.0.1"]),
            MeshRoutingPath(target: .peer("10.144.0.7"), via: ["10.144.0.1", "10.144.0.2"]),
        ]
        XCTAssertTrue(MeshNetworkLibrary.setRouting("office", paths: paths, defaults))
        XCTAssertTrue(MeshNetworkLibrary.setRouting("office", policy: "hops", defaults))
        let saved = try XCTUnwrap(MeshNetworkLibrary.load(defaults).first { $0.name == "office" })
        // Both stay, and so does the rest of the configuration.
        let routing = try XCTUnwrap(saved.routing)
        XCTAssertEqual(routing.paths, paths)
        XCTAssertEqual(routing.policy, "hops")
        let config = try object(saved.config)
        XCTAssertEqual((config["node"] as? [String: Any])?["address"] as? String, "192.0.2.5/24")
        XCTAssertEqual((config["peers"] as? [Any])?.count, 1)
        // The engine's own form of the paths: what was sent is what is saved.
        let written = try XCTUnwrap((config["routing"] as? [String: Any])?["paths"] as? [[String: Any]])
        XCTAssertEqual(written.map { $0["to_subnet"] as? String ?? $0["to_peer"] as? String }, ["192.168.20.0/24", "10.144.0.7"])
        XCTAssertEqual(written[1]["via"] as? [String], ["10.144.0.1", "10.144.0.2"])
        // The saved configuration is what the start hands the engine.
        let entry = try XCTUnwrap(saved.outboundEntry(secret: "s"))
        guard case let .object(routingEntry)? = entry["routing"] else {
            return XCTFail("the outbound entry has no routing section")
        }
        XCTAssertEqual(routingEntry["policy"], JSONValue.string("hops"))
        // The way back: the old values put in place again.
        XCTAssertTrue(MeshNetworkLibrary.setRouting("office", paths: before.paths, policy: before.policy, defaults))
        let restored = try XCTUnwrap(MeshNetworkLibrary.load(defaults).first { $0.name == "office" }?.routing)
        XCTAssertEqual(restored.paths, [])
        XCTAssertEqual(restored.policy, "latency")
        // Another network is left alone, and an unknown one or an unreadable configuration is refused.
        XCTAssertEqual(MeshNetworkLibrary.load(defaults).first { $0.name == "b" }?.config, "{}")
        XCTAssertFalse(MeshNetworkLibrary.setRouting("elsewhere", policy: "hops", defaults))
        XCTAssertNil(MeshNetwork(name: "x", config: "[", joined: true).settingRouting(policy: "hops"))
    }

    func testWithMeshAddsOutboundsBesideTheRoutingSection() {
        let mesh: [String: [String: JSONValue]] = [
            "mesh-office": ["type": .string("mesh")],
            "n1": ["type": .string("mesh")],
        ]
        let routed = EmbeddedRuntimeConfig(
            outbound: .shadowsocks(server: "203.0.113.1", port: 8388, method: "aes-256-gcm", password: "p"),
            profileID: "p"
        ).withRouting(EmbeddedRuntimeConfig.Routing(
            outbounds: ["n1": ["type": .string("shadowsocks")]],
            rules: ["FINAL,n1"],
            groups: []
        ))
        let meshed = routed.withMesh(mesh)
        XCTAssertEqual(meshed.routing?.outbounds["mesh-office"], ["type": .string("mesh")])
        // A node of the same key stays.
        XCTAssertEqual(meshed.routing?.outbounds["n1"], ["type": .string("shadowsocks")])
        XCTAssertEqual(meshed.routing?.rules, ["FINAL,n1"])
        XCTAssertEqual(routed.withMesh([:]), routed)
    }

    func testWithMeshGivesTheSelectedNodeARoutingSection() throws {
        let alone = EmbeddedRuntimeConfig(
            outbound: .shadowsocks(server: "203.0.113.1", port: 8388, method: "aes-256-gcm", password: "p"),
            profileID: "p"
        )
        let meshed = alone.withMesh(["mesh-office": ["type": .string("mesh")]])
        let routing = try XCTUnwrap(meshed.routing)
        XCTAssertEqual(routing.rules, ["FINAL,node"])
        XCTAssertEqual(routing.global, "node")
        XCTAssertEqual(routing.outbounds["node"]?["type"], .string("shadowsocks"))
        XCTAssertEqual(routing.outbounds["node"]?["password"], .string("p"))
        XCTAssertEqual(routing.outbounds["mesh-office"], ["type": .string("mesh")])
    }

    func testWithMeshLeavesAWholeDeviceTunnelUnchanged() {
        let wireguard = EmbeddedRuntimeConfig(
            outbound: .wireguard(EmbeddedRuntimeConfig.WireGuardPeer(
                privateKey: "k", peerPublicKey: "p", presharedKey: nil, server: "203.0.113.1", port: 51820,
                persistentKeepaliveSecs: nil
            )),
            profileID: "p"
        )
        XCTAssertEqual(wireguard.withMesh(["mesh-office": ["type": .string("mesh")]]), wireguard)
    }

    func testStartSecretsCarryMeshSecrets() {
        let secrets = TunnelStartSecrets(meshSecrets: ["office": "k"])
        XCTAssertFalse(secrets.isEmpty)
        XCTAssertEqual(TunnelStartSecrets(options: secrets.options)?.meshSecrets, ["office": "k"])
    }
}
