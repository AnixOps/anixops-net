@testable import NetworkCoreBridge
import XCTest

/// `MeshView` gives the answers the Rust `view.mesh_*` commands give: every `view.mesh_*` sample in
/// `crates/client-view/fixtures/cases.json` is run here too.
final class MeshViewTests: XCTestCase {
    private static func cases() throws -> [[String: Any]] {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let url = root.appendingPathComponent("crates/client-view/fixtures/cases.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url), options: [.fragmentsAllowed])
        let all = try XCTUnwrap(object as? [[String: Any]])
        return all.filter { ($0["command"] as? String)?.hasPrefix("view.mesh_") == true }
    }

    private static func answer(_ command: String, _ args: [String: Any]) -> Any? {
        let status = args["status"]
        let string = { (name: String) in args[name] as? String ?? "" }
        switch command {
        case "view.mesh_adapter": return MeshView.orNull(MeshView.adapter(status: status))
        case "view.mesh_entry": return MeshView.entry(status: status)
        case "view.mesh_members":
            return MeshView.members(
                status: status,
                groupBy: string("groupBy"),
                filter: string("filter"),
                sort: string("sort"),
                query: string("query"),
                devices: args["devices"] as? [Any] ?? []
            )
        case "view.mesh_subnets": return MeshView.subnets(status: status, query: string("query"))
        case "view.mesh_paths": return MeshView.paths(status: status)
        case "view.mesh_notices": return MeshView.notices(status: status)
        case "view.mesh_region":
            let capabilityData = args["capabilities"].flatMap {
                try? JSONSerialization.data(withJSONObject: $0, options: [.fragmentsAllowed])
            }
            return MeshView.region(
                status: status,
                capabilities: TunnelMeshStatus.Capabilities.decoded(from: capabilityData),
                platform: args["platform"] as? String
            )
        case "view.mesh_latency_tone": return MeshView.latencyTone(MeshView.unsigned(args["latencyMs"]), unreachable: args["unreachable"] as? Bool ?? false)
        case "view.mesh_peer_lines": return peerLines(args["peers"]) as Any? ?? NSNull()
        case "view.mesh_form": return meshForm(args)
        default: return nil
        }
    }

    private static func decimal<T: FixedWidthInteger>(_ text: String) -> T? {
        guard text.utf8.allSatisfy({ (48...57).contains($0) }) else { return nil }
        return T(text)
    }

    private static func peerLines(_ value: Any?) -> String? {
        guard let peers = value as? [[String: Any]] else { return nil }
        var lines: [String] = []
        for peer in peers {
            guard let server = peer["server"] as? String else { return nil }
            let transport = peer["transport"] == nil ? "tcp" : peer["transport"] as? String ?? ""
            var port = MeshNetworkDraft.defaultPort
            if let value = peer["port"] {
                guard let number = value as? NSNumber,
                      !["d", "f"].contains(String(cString: number.objCType)),
                      let parsed = MeshView.unsigned(number).flatMap(UInt16.init(exactly:)) else { return nil }
                port = parsed
            }
            let host = server.contains(":") ? "[\(server)]" : server
            let line = "\(transport.lowercased())://\(host):\(port)"
            guard let parsed = peerLine(line), parsed["server"] == AnyHashable(server) else { return nil }
            lines.append(line)
        }
        return lines.joined(separator: "\n")
    }

    private static func peerLine(_ line: String) -> [String: AnyHashable]? {
        guard let peer = MeshNetworkDraft.peer(line) else { return nil }
        return ["server": peer.server, "port": Int(peer.port), "transport": peer.transport]
    }

    private static func meshForm(_ args: [String: Any]) -> [String: Any] {
        let current = args["current"] as? [String: Any] ?? [:]
        let initial = args["initial"] as? [String: Any]
        func trimmed(_ form: [String: Any]?, _ key: String) -> String {
            MeshView.text(form, key).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        func peers(_ raw: String) -> (values: [[String: AnyHashable]], invalid: String?) {
            var values: [[String: AnyHashable]] = []
            for entry in raw.components(separatedBy: CharacterSet(charactersIn: "\r\n")) {
                let line = entry.trimmingCharacters(in: .whitespacesAndNewlines)
                if line.isEmpty { continue }
                guard let value = peerLine(line) else { return ([], line) }
                values.append(value)
            }
            return (values, nil)
        }
        let entered = peers(MeshView.text(current, "peers"))
        let saved = peers(MeshView.text(initial, "peers"))
        let rawPort = trimmed(current, "listen")
        let port: UInt16? = decimal(rawPort)
        let next = port == 0 ? nil : port
        let previous: UInt16? = decimal(trimmed(initial, "listen"))
        let portChanged = !rawPort.isEmpty && (next == nil || next != previous)
        let listen = initial != nil && portChanged ? next.map { String($0) } : nil
        var fields: [String] = []
        if initial != nil {
            if entered.values != saved.values || entered.invalid != saved.invalid { fields.append("peers") }
            if trimmed(current, "address") != trimmed(initial, "address") { fields.append("address") }
            if trimmed(current, "range") != trimmed(initial, "range") { fields.append("range") }
            if MeshView.bool(current, "standard") != MeshView.bool(initial, "standard") { fields.append("standard") }
            if portChanged { fields.append("listen") }
            if MeshView.bool(args, "secretEntered") == true { fields.append("secret") }
        }
        return [
            "changed": initial == nil || !fields.isEmpty,
            "fields": fields,
            "listen": listen as Any? ?? NSNull(),
            "peers": entered.values.isEmpty ? NSNull() as Any : entered.values,
            "invalidPeer": entered.invalid as Any? ?? NSNull(),
            "invalidAddress": !trimmed(current, "address").isEmpty && !MeshNetworkDraft.validAddress(trimmed(current, "address")),
            "invalidListen": !rawPort.isEmpty && next == nil,
        ]
    }

    /// Both sides through `JSONSerialization`, so numbers, booleans and nulls compare alike.
    private static func normalised(_ value: Any) throws -> Any {
        let data = try JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed, .sortedKeys])
        return try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
    }

    func testEverySharedSampleGetsTheSameAnswer() throws {
        let cases = try Self.cases()
        XCTAssertGreaterThan(cases.count, 15, "the mesh samples are missing")
        for sample in cases {
            let command = try XCTUnwrap(sample["command"] as? String)
            let args = sample["args"] as? [String: Any] ?? [:]
            let answer = try XCTUnwrap(Self.answer(command, args), "\(command) has no Swift side")
            let got = try Self.normalised(answer) as AnyObject
            let expected = try Self.normalised(try XCTUnwrap(sample["answer"])) as AnyObject
            XCTAssertTrue(got.isEqual(expected), "\(command) \(args.keys.sorted()): got \(got), expected \(expected)")
        }
    }

    func testRegionActionsRequireExplicitCapabilitiesFromTheRunningEngine() {
        var status: [String: Any] = [
            "network": ["state": "joined"],
            "self": ["region": "eu"],
            "regions": [["code": "eu", "local": true], ["code": "ap", "local": false]],
        ]
        func region(_ answer: String?) -> [String: Any] {
            let capabilities = TunnelMeshStatus.Capabilities.decoded(from: answer.map { Data($0.utf8) })
            return MeshView.region(status: status, capabilities: capabilities)
        }
        let request = #"{"capabilities":{"mesh":true,"mesh_features":["mesh_region_requests"]}}"#
        let both = #"{"capabilities":{"mesh":true,"mesh_features":["mesh_region_requests","mesh_region_request_state"]}}"#
        for answer in [
            nil,
            #"{"capabilities":{"mesh":true,"mesh_features":["mesh_region_info","mesh_region_request_state"]}}"#,
            #"{"capabilities":{"mesh":false,"mesh_features":["mesh_region_requests"]}}"#,
            #"{"capabilities":{"mesh":1,"mesh_features":["mesh_region_requests"]}}"#,
            #"{"ok":false,"capabilities":{"mesh":true,"mesh_features":["mesh_region_requests"]}}"#,
        ] {
            XCTAssertEqual(region(answer)["canRequest"] as? Bool, false)
        }
        XCTAssertEqual(region(request)["canRequest"] as? Bool, true)
        status["regions"] = [["code": "eu", "local": true]]
        XCTAssertEqual(region(request)["canRequest"] as? Bool, false)
        status["regions"] = [["code": "eu", "local": true], ["code": "ap", "local": false]]
        status["self"] = ["region": "eu", "regionRequest": ["id": "rq-1", "state": "pending", "region": "ap"]]
        XCTAssertEqual(region(nil)["canWithdraw"] as? Bool, false)
        XCTAssertEqual(region(request)["canWithdraw"] as? Bool, false)
        XCTAssertEqual(region(both)["canWithdraw"] as? Bool, true)
        XCTAssertEqual(region(both)["canRequest"] as? Bool, false)
        status["regions"] = [["code": "eu", "local": true]]
        XCTAssertEqual(region(both)["canWithdraw"] as? Bool, true)
        status["network"] = ["state": "not_joined"]
        XCTAssertEqual(region(both)["canWithdraw"] as? Bool, false)
        status["network"] = ["state": "partial"]
        status["self"] = ["regionRequest": ["id": "rq-1", "state": "pending", "region": "ap"]]
        XCTAssertEqual(region(both)["canWithdraw"] as? Bool, false)
        status["regions"] = [["code": "eu", "local": true], ["code": "ap", "local": false]]
        status["self"] = ["region": "eu", "regionRequest": ["id": "rq-1", "state": "rejected", "region": "ap"]]
        XCTAssertEqual(region(both)["canWithdraw"] as? Bool, false)
        XCTAssertEqual(region(both)["canRequest"] as? Bool, true)
    }

    func testRuntimeEditControlsFollowTheCommandsTheEngineLists() {
        let status: [String: Any] = ["network": ["state": "joined"], "self": ["region": "eu"]]
        let flags = ["canEditPaths", "canSetPolicy", "canSetRelay", "canSetHostMode", "canAdvertise"]
        func panel(_ answer: String?) -> [String: Any] {
            let capabilities = TunnelMeshStatus.Capabilities.decoded(from: answer.map { Data($0.utf8) })
            return MeshView.region(status: status, capabilities: capabilities)
        }
        // No answer, kernel 0.4 (no `mesh_commands`), an empty or refused list, an engine without mesh: none.
        for answer in [
            nil,
            #"{"capabilities":{"mesh":true,"mesh_features":["mesh_region_requests"]}}"#,
            #"{"capabilities":{"mesh":true,"mesh_commands":[]}}"#,
            #"{"capabilities":{"mesh":false,"mesh_commands":["mesh_set_paths"]}}"#,
            #"{"ok":false,"capabilities":{"mesh":true,"mesh_commands":["mesh_set_paths"]}}"#,
        ] {
            for flag in flags { XCTAssertEqual(panel(answer)[flag] as? Bool, false, "\(flag) \(answer ?? "nil")") }
        }
        let all = #"{"capabilities":{"mesh":true,"mesh_commands":["mesh_set_paths","mesh_set_policy","mesh_set_relay","mesh_set_host_mode","mesh_advertise","mesh_withdraw"]}}"#
        for flag in flags { XCTAssertEqual(panel(all)[flag] as? Bool, true, flag) }
        let some = panel(#"{"capabilities":{"mesh":true,"mesh_commands":["mesh_set_paths","mesh_advertise"]}}"#)
        XCTAssertEqual(some["canEditPaths"] as? Bool, true)
        XCTAssertEqual(some["canSetPolicy"] as? Bool, false)
        XCTAssertEqual(some["canAdvertise"] as? Bool, false)
    }

    func testAddressesFallInsideTheirNetworks() throws {
        let net = try XCTUnwrap(MeshView.Cidr("192.168.20.0/24"))
        XCTAssertTrue(net.contains(try XCTUnwrap(MeshView.Address("192.168.20.9"))))
        XCTAssertFalse(net.contains(try XCTUnwrap(MeshView.Address("192.168.21.9"))))
        XCTAssertFalse(net.contains(try XCTUnwrap(MeshView.Address("fd00::1"))))
        let v6 = try XCTUnwrap(MeshView.Cidr("fd00:aa::/64"))
        XCTAssertTrue(v6.contains(try XCTUnwrap(MeshView.Address("fd00:aa::5"))))
        XCTAssertFalse(v6.contains(try XCTUnwrap(MeshView.Address("fd00:ab::5"))))
        XCTAssertNil(MeshView.Cidr("10.0.0.0/33"))
        XCTAssertNil(MeshView.Cidr("example"))
    }

    func testANameAnotherNetworkAnswersMarksTheMember() throws {
        let status: [String: Any] = [
            "network": ["id": "office", "dnsSuffix": "mesh.internal"],
            "self": ["id": "m-self", "name": "Par-Laptop", "domain": "Par-Laptop.lon.mesh.internal"],
            "members": [
                ["id": "m-1", "name": "nas", "domain": "nas.lon.mesh.internal", "state": "online"],
                ["id": "m-2", "name": "tv", "domain": "tv.lon.mesh.internal"],
                ["id": "m-3", "name": "nas", "domain": "nas.par.mesh.internal"],
                ["id": "m-4", "name": "cam"],
            ],
            "networks": [["id": "home", "name": "Home"]],
            "names": [
                ["name": "par-laptop.lon", "addresses": ["10.0.0.5"], "source": "member", "duplicate": true,
                 "answerable": true, "duplicateNetworks": ["lab", "home"]],
                ["name": "nas.lon", "addresses": ["10.0.0.6"], "source": "member", "duplicate": true,
                 "answerable": true, "duplicateNetworks": ["home"]],
                ["name": "tv.lon", "addresses": ["10.0.0.7"], "source": "member", "duplicate": true,
                 "answerable": true],
                ["name": "cam.lon", "addresses": ["10.0.0.8"], "source": "member", "duplicate": true,
                 "answerable": true, "duplicateNetworks": ["home"]],
            ],
        ]
        let everyone = MeshView.allMembers(status)
        let own = try XCTUnwrap(MeshView.memberRow(everyone[0], devices: [], query: "", address: nil))
        XCTAssertEqual(own["marks"] as? [String], ["duplicate"])
        // Network names where `networks[]` has them, else ids.
        XCTAssertEqual(own["duplicateNetworks"] as? [String], ["lab", "Home"])
        XCTAssertEqual(MeshView.duplicateNetworks(status, everyone[1]), ["Home"])
        // `duplicate: true` with no other network is the same-network case, which `duplicateOf` carries.
        let tv = try XCTUnwrap(MeshView.memberRow(everyone[2], devices: [], query: "", address: nil))
        XCTAssertEqual(tv["marks"] as? [String], [])
        XCTAssertNil(tv["duplicateNetworks"])
        // The same host name in another region is another entry (`nas.par`), not `nas.lon`.
        XCTAssertEqual(MeshView.duplicateNetworks(status, everyone[3]), [])
        // Without a domain the member has no entry to match.
        XCTAssertEqual(MeshView.duplicateNetworks(status, everyone[4]), [])
        // Without a known suffix the entry is the first two labels.
        XCTAssertEqual(MeshView.nameKey([:] as [String: Any], ["domain": "nas.lon.corp.internal"]), "nas.lon")
    }

    func testUnmanagedAddressAppliesToManagedNetworkMembersAndFullNodeRolesOtherwise() throws {
        let base: [String: Any] = ["addressManaged": false]
        XCTAssertTrue(MeshView.hasUnmanagedAddress(base, managedNetwork: true))
        XCTAssertFalse(MeshView.hasUnmanagedAddress(base, managedNetwork: false))

        for role in ["border", "gateway", "host", "server"] {
            XCTAssertTrue(MeshView.hasUnmanagedAddress(base.merging(["role": role]) { _, new in new }, managedNetwork: false))
        }
        for role in ["client", "unknown"] {
            XCTAssertFalse(MeshView.hasUnmanagedAddress(base.merging(["role": role]) { _, new in new }, managedNetwork: false))
        }
        XCTAssertFalse(MeshView.hasUnmanagedAddress(["role": "gateway"], managedNetwork: true))
        XCTAssertFalse(MeshView.hasUnmanagedAddress(["addressManaged": NSNull(), "role": "gateway"], managedNetwork: false))
        let json = #"[{"addressManaged":false},{"addressManaged":0},{"addressManaged":"false"},{"addressManaged":true}]"#
        let members = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [[String: Any]])
        XCTAssertEqual(
            members.map { MeshView.hasUnmanagedAddress($0, managedNetwork: true) },
            [true, false, false, false]
        )
    }

    func testRefusedHandshakesHaveTheirOwnNoticeAndAction() {
        let cases: [(code: String, action: String?)] = [
            ("secret_mismatch", "network_settings"),
            ("handshake_refused", "network_settings"),
            ("security_mismatch", "network_settings"),
            ("unencrypted_refused", nil),
        ]
        for (code, action) in cases {
            let status: [String: Any] = ["network": ["state": "joining", "failure": ["code": code, "detail": "203.0.113.7:11010"]]]
            let notices = MeshView.notices(status: status)
            XCTAssertEqual(notices.count, 1, code)
            XCTAssertEqual(notices.first?["id"] as? String, "mesh.notice.\(code)", code)
            XCTAssertEqual(notices.first?["key"] as? String, "failure:\(code)", code)
            XCTAssertEqual(notices.first?["values"] as? [String], ["203.0.113.7:11010"], code)
            XCTAssertEqual(notices.first?["action"] as? String, action, code)
        }
        // A code this client does not know still reads as a join failure.
        let unknown: [String: Any] = ["network": ["state": "joining", "failure": ["code": "later_code"]]]
        XCTAssertEqual(MeshView.notices(status: unknown).first?["id"] as? String, "mesh.notice.join_failed")
    }

    func testARefusedHandshakeOfAForwardSecrecyNetworkAdvisesTheStandardMode() {
        func notice(security: Any, managed: Bool) -> [String: Any]? {
            let network: [String: Any] = [
                "state": "joining", "security": security, "deviceManaged": managed,
                "failure": ["code": "handshake_refused"],
            ]
            return MeshView.notices(status: ["network": network]).first
        }
        let advice = notice(security: "forward_secrecy", managed: false)
        XCTAssertEqual(advice?["id"] as? String, "mesh.notice.handshake_refused_secrecy")
        XCTAssertEqual(advice?["key"] as? String, "failure:handshake_refused_secrecy")
        XCTAssertEqual(advice?["action"] as? String, "network_settings")
        // The standard mode, an unknown mode and a network device configuration manages keep the plain sentence.
        for (security, managed) in [("standard", false), ("none", false), ("forward_secrecy", true)] as [(String, Bool)] {
            let plain = notice(security: security, managed: managed)
            XCTAssertEqual(plain?["id"] as? String, "mesh.notice.handshake_refused", security)
            XCTAssertEqual(plain?["key"] as? String, "failure:handshake_refused", security)
        }
    }

    func testAConfigurationTheEngineCannotStartIsAFailureWithAReason() {
        for code in ["address_missing", "config_rejected"] {
            let status: [String: Any] = ["network": ["state": "failed", "failure": ["code": code]]]
            let notices = MeshView.notices(status: status)
            XCTAssertEqual(notices.count, 1, code)
            XCTAssertEqual(notices.first?["id"] as? String, "mesh.notice.\(code)", code)
            XCTAssertEqual(notices.first?["key"] as? String, "failure:\(code)", code)
            XCTAssertEqual((notices.first?["values"] as? [Any])?.count, 0, code)
            XCTAssertEqual(notices.first?["action"] as? String, "network_settings", code)
        }
    }

    func testDeviceManagedNetworksShowTheirPathsReadOnly() {
        func managed(_ network: [String: Any]) -> Bool? {
            MeshView.paths(status: ["network": network])["deviceManaged"] as? Bool
        }
        XCTAssertEqual(managed(["deviceManaged": true]), true)
        XCTAssertEqual(managed(["deviceManaged": false]), false)
        // Missing (an engine before the field) and a non-boolean are not managed.
        XCTAssertEqual(managed([:]), false)
        XCTAssertEqual(managed(["deviceManaged": "true"]), false)
        // `kind == "managed"` is forward secrecy and has nothing to do with it.
        XCTAssertEqual(managed(["kind": "managed"]), false)
    }

    func testNetworksThatAreNotSavedShowTheirPathsReadOnlyWithTheirOwnNote() {
        func answer(_ network: [String: Any]) -> [String: Any] {
            MeshView.paths(status: ["network": network])
        }
        let foreign = answer(["savedHere": false])
        XCTAssertEqual(foreign["notSaved"] as? Bool, true)
        XCTAssertEqual(foreign["note"] as? String, "not_saved")
        let saved = answer(["savedHere": true])
        XCTAssertEqual(saved["notSaved"] as? Bool, false)
        XCTAssertNil(saved["note"] as? String)
        // Missing (not marked) and a non-boolean are saved.
        XCTAssertEqual(answer([:])["notSaved"] as? Bool, false)
        XCTAssertEqual(answer(["savedHere": "false"])["notSaved"] as? Bool, false)
        XCTAssertNil(answer([:])["note"] as? String)
        // Device configuration wins when both hold.
        XCTAssertEqual(answer(["deviceManaged": true, "savedHere": false])["note"] as? String, "managed")
        XCTAssertEqual(answer(["deviceManaged": true])["note"] as? String, "managed")
    }

    func testTheAppMarksWhetherTheSnapshotNetworkIsSaved() throws {
        let status: [String: Any] = ["network": ["id": "office", "name": "office"], "members": []]
        let saved = MeshView.markSaved(status, savedNames: ["office"])
        XCTAssertEqual((saved["network"] as? [String: Any])?["savedHere"] as? Bool, true)
        let foreign = MeshView.markSaved(status, savedNames: ["other"])
        XCTAssertEqual((foreign["network"] as? [String: Any])?["savedHere"] as? Bool, false)
        XCTAssertEqual((foreign["members"] as? [Any])?.count, 0)
        // No network, no mark.
        XCTAssertNil((MeshView.markSaved(["members": []], savedNames: []) as [String: Any])["network"])
    }

    func testWithoutNamesTheDuplicateMarkComesFromDuplicateOfOnly() throws {
        let status: [String: Any] = [
            "members": [["id": "m-1", "name": "nas", "duplicateOf": ["m-2"]], ["id": "m-2", "name": "nas"]],
        ]
        let everyone = MeshView.allMembers(status)
        let first = try XCTUnwrap(MeshView.memberRow(everyone[0], devices: [], query: "", address: nil))
        XCTAssertEqual(first["marks"] as? [String], ["duplicate"])
        XCTAssertNil(first["duplicateNetworks"])
        let second = try XCTUnwrap(MeshView.memberRow(everyone[1], devices: [], query: "", address: nil))
        XCTAssertEqual(second["marks"] as? [String], [])
    }

    func testStripV04LeavesTheKernel03Fields() throws {
        let status: [String: Any] = [
            "network": ["state": "joined"],
            "regions": [["code": "eu"]],
            "links": [],
            "self": ["id": "a", "region": "eu", "regionBasis": [:], "regionState": "auto", "hostMode": true, "address": "10.0.0.1/24"],
            "members": [["id": "b", "region": "eu", "vms": [], "bridgesExternal": true, "role": "host"]],
            "subnets": [["cidr": "10.1.0.0/24", "region": "eu", "kind": "lan", "name": "x", "state": "ok"]],
        ]
        let expected: [String: Any] = [
            "network": ["state": "joined"],
            "self": ["id": "a", "address": "10.0.0.1/24"],
            "members": [["id": "b", "role": "host"]],
            "subnets": [["cidr": "10.1.0.0/24", "state": "ok"]],
        ]
        let got = try Self.normalised(MeshView.stripV04(status)) as AnyObject
        XCTAssertTrue(got.isEqual(try Self.normalised(expected) as AnyObject), "\(got)")
    }

    func testExternalRoutesFollowTheActiveBridgeAndMatchMemberSearch() throws {
        let status: [String: Any] = [
            "members": [
                ["id": "active", "name": "Active bridge", "subnets": ["192.168.35.0/24", "100.101.2.3/32"]],
                ["id": "backup", "name": "Backup bridge", "subnets": ["100.101.2.3/32", "100.103.0.0/24"]],
            ],
            "subnets": [
                [
                    "kind": "external", "cidr": "100.101.2.3/32", "name": "Storage",
                    "bridge": "backup", "advertisers": [["member": "backup", "inUse": false], ["member": "active", "inUse": true]],
                ],
                [
                    "kind": "external", "cidr": "100.102.0.0/24",
                    "advertisers": [["member": "active", "inUse": true]],
                ],
                [
                    "kind": "external", "cidr": "100.103.0.0/24",
                    "advertisers": [["member": "backup", "inUse": false]],
                ],
            ],
        ]
        func rows(query: String, includesExternalRoutes: Bool) throws -> [[String: Any]] {
            let answer = MeshView.members(
                status: status, groupBy: "none", filter: "all", sort: "name", query: query,
                devices: [], includesExternalRoutes: includesExternalRoutes
            )
            let groups = try XCTUnwrap(answer["groups"] as? [[String: Any]])
            let group = try XCTUnwrap(groups.first)
            return try XCTUnwrap(group["rows"] as? [[String: Any]])
        }
        let all = try rows(query: "", includesExternalRoutes: true)
        XCTAssertEqual(all.map { $0["id"] as? String }, ["active", "backup"])
        let activeChildren = try XCTUnwrap(all.first?["children"] as? [[String: Any]])
        XCTAssertEqual(activeChildren.compactMap { $0["kind"] as? String }, ["subnet", "external", "external"])
        XCTAssertEqual(activeChildren.compactMap { $0["name"] as? String }, ["192.168.35.0/24", "Storage", "100.102.0.0/24"])
        let storage = try XCTUnwrap(activeChildren.first { $0["name"] as? String == "Storage" })
        XCTAssertEqual(storage["address"] as? String, "100.101.2.3")
        XCTAssertTrue(try XCTUnwrap(all.last?["children"] as? [[String: Any]]).isEmpty)

        for query in ["storage", "100.101.2.3", "100.102.0.4"] {
            let matched = try rows(query: query, includesExternalRoutes: true)
            XCTAssertEqual(matched.map { $0["id"] as? String }, ["active"])
            XCTAssertEqual(matched.first?["open"] as? Bool, true)
        }
        let legacy = try rows(query: "", includesExternalRoutes: false)
        let legacyChildren = try XCTUnwrap(legacy.first?["children"] as? [[String: Any]])
        XCTAssertEqual(legacyChildren.compactMap { $0["kind"] as? String }, ["subnet", "subnet"])
    }

    func testMonitorInstancesNeedAllThreeConditionsAndAreCountedNowhere() throws {
        func member(_ name: String, address: String?, connection: String) -> [String: Any] {
            var member: [String: Any] = ["id": name, "name": name, "state": "online", "connection": connection]
            if let address { member["address"] = address }
            return member
        }
        XCTAssertTrue(MeshView.isMonitor(member("HealthCheckNode", address: nil, connection: "relay")))
        XCTAssertTrue(MeshView.isMonitor(member("HealthCheckNode", address: "", connection: "relay")))
        for other in [
            member("HealthCheckNode", address: "10.144.144.9/24", connection: "relay"),
            member("HealthCheckNode", address: nil, connection: "direct"),
            member("HealthCheckNode", address: nil, connection: "unreachable"),
            member("healthchecknode", address: nil, connection: "relay"),
            member("HealthCheckNode-2", address: nil, connection: "relay"),
            member("nas", address: nil, connection: "relay"),
        ] {
            XCTAssertFalse(MeshView.isMonitor(other))
        }
        var own = member("HealthCheckNode", address: nil, connection: "relay")
        own["self"] = true
        XCTAssertFalse(MeshView.isMonitor(own))
        var renamed = member("probe", address: nil, connection: "relay")
        renamed["hostname"] = "HealthCheckNode"
        XCTAssertTrue(MeshView.isMonitor(renamed))
        var laptop = member("HealthCheckNode", address: nil, connection: "relay")
        laptop["hostname"] = "laptop"
        XCTAssertFalse(MeshView.isMonitor(laptop))

        let status: [String: Any] = [
            "network": ["id": "net-1", "name": "home", "state": "joined"],
            "members": [
                member("nas", address: "10.144.144.2/24", connection: "direct"),
                member("HealthCheckNode", address: nil, connection: "relay"),
                member("HealthCheckNode", address: "10.144.144.9/24", connection: "relay"),
            ],
        ]
        let entry = MeshView.entry(status: status)
        XCTAssertEqual(entry["online"] as? Int, 2)
        XCTAssertEqual(entry["total"] as? Int, 2)
        func list(filter: String = "all", query: String = "") -> [String: Any] {
            MeshView.members(status: status, groupBy: "none", filter: filter, sort: "name", query: query, devices: [])
        }
        let all = list()
        XCTAssertEqual(all["total"] as? Int, 2)
        let monitors = try XCTUnwrap(all["monitors"] as? [String: Any])
        XCTAssertEqual(monitors["count"] as? Int, 1)
        XCTAssertEqual(monitors["matched"] as? Int, 1)
        XCTAssertEqual(monitors["open"] as? Bool, false)
        // A filter or query without a match leaves the group out; with a match it opens.
        XCTAssertNil(list(filter: "unreachable")["monitors"])
        XCTAssertNil(list(query: "nas")["monitors"])
        XCTAssertEqual((list(query: "healthcheck")["monitors"] as? [String: Any])?["open"] as? Bool, true)
        // Without a monitor instance the key is absent.
        var plain = status
        plain["members"] = [member("nas", address: "10.144.144.2/24", connection: "direct")]
        let none = MeshView.members(status: plain, groupBy: "none", filter: "all", sort: "name", query: "", devices: [])
        XCTAssertNil(none["monitors"])
    }
}
