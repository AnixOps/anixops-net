@testable import NetworkCoreBridge
import XCTest

/// The Swift mirror of client-view's `mesh_address` (docs/compat-register.md): the shared samples run against it, then
/// the form and the saved configuration it writes (docs/mesh-ui.md, 添加网络).
final class MeshAddressPlanTests: XCTestCase {
    private static let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()

    private func samples(_ path: String) throws -> [[String: Any]] {
        let data = try Data(contentsOf: Self.root.appendingPathComponent(path))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [[String: Any]])
    }

    /// `view.address_plan` as the Swift side answers it; `autoAddress` missing is taken as accepted (as the Rust test hook).
    private func answer(_ args: [String: Any]) -> [String: Any] {
        let auto = args["autoAddress"] as? Bool ?? true
        let address = (args["address"] as? String) ?? ""
        let result = MeshAddressPlan.plan(
            address: address, range: (args["range"] as? String) ?? "", standard: args["standard"] as? Bool, autoAddress: auto
        )
        var plan: MeshAddressPlan.Plan?
        var problem: String?
        switch result {
        case let .success(value): plan = value
        case let .failure(value): problem = value.rawValue
        }
        return [
            "mode": address.trimmingCharacters(in: .whitespaces).isEmpty ? "auto" : "fixed",
            "address": plan?.address as Any? ?? NSNull(),
            "range": plan?.range as Any? ?? NSNull(),
            "problem": problem as Any? ?? NSNull(),
            "hintId": MeshAddressPlan.hintID(autoAddress: auto),
            "autoAddress": auto,
        ]
    }

    private func same(_ left: Any, _ right: Any) throws -> Bool {
        func normal(_ value: Any) throws -> AnyObject {
            let data = try JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed, .sortedKeys])
            return try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]) as AnyObject
        }
        return try normal(left).isEqual(normal(right))
    }

    func testEverySharedAddressPlanSampleGetsTheSameAnswer() throws {
        var count = 0
        for path in ["crates/client-view/fixtures/address_plan.json", "crates/client-view/fixtures/cases.json"] {
            for sample in try samples(path) {
                let args = sample["args"] as? [String: Any] ?? [:]
                let command = sample["command"] as? String ?? "view.address_plan"
                guard command == "view.address_plan" else { continue }
                let got = answer(args)
                XCTAssertTrue(try same(got, try XCTUnwrap(sample["answer"])), "\(args): got \(got)")
                count += 1
            }
        }
        XCTAssertGreaterThan(count, 15)
    }

    func testEverySharedAcquiringSampleGetsTheSameAnswer() throws {
        var count = 0
        for sample in try samples("crates/client-view/fixtures/cases.json")
        where sample["command"] as? String == "view.address_acquiring" {
            let args = try XCTUnwrap(sample["args"] as? [String: Any])
            let expected = sample["answer"] as? [String: Any]
            let got = MeshAddressPlan.acquiring(status: args["status"])
            if let expected {
                XCTAssertEqual(got?.reasonID, expected["reasonId"] as? String, "\(args)")
                XCTAssertEqual(got?.action, expected["action"] as? String, "\(args)")
                XCTAssertEqual(expected["id"] as? String, "mesh.joining.assigning_address")
            } else {
                XCTAssertNil(got, "\(args)")
            }
            count += 1
        }
        XCTAssertGreaterThan(count, 5)
    }

    func testTheRangeIsCanonicalPrivateAndBetween8And30() {
        for good in ["10.0.0.0/8", " 192.168.50.0/24 ", "172.16.0.0/12", "100.64.0.0/10", "100.127.255.252/30", "10.88.0.0/24"] {
            XCTAssertEqual(MeshAddressPlan.range(good), good.trimmingCharacters(in: .whitespaces), good)
        }
        for bad in [
            "", "10.0.0.0", "10.0.0.1/24", "10.0.0.0/7", "10.0.0.0/31", "10.0.0.0/+24", "10.0.0.0/08", "10.0.0.0/008",
            "10.0.0.0/024x", "010.0.0.0/8", "11.0.0.0/8", "172.15.0.0/16", "172.32.0.0/16", "192.0.2.0/24",
            "100.128.0.0/16", "172.16.0.0/11", "100.0.0.0/8", "2001:db8::/32", "10.0.0.0/8/8", "10.0.0/8", "256.0.0.0/8",
        ] {
            XCTAssertNil(MeshAddressPlan.range(bad), bad)
        }
    }

    func testTheEngineTakesABlankAddress() {
        XCTAssertTrue(MeshAddressPlan.kernelAcceptsAutoAddress)
        let draft = MeshNetworkDraft()
        XCTAssertTrue(draft.autoAddress)
        XCTAssertTrue(draft.internalDomains)
        XCTAssertEqual(MeshAddressPlan.hintID(autoAddress: draft.autoAddress), "mesh.add.address_hint")
    }

    private func form(address: String = "", range: String = "", security: MeshNetworkDraft.Security? = .standard,
                      auto: Bool = true) -> MeshNetworkDraft {
        var draft = MeshNetworkDraft()
        draft.name = "office"
        draft.secret = "s3cret"
        draft.peers = "203.0.113.10:11010"
        draft.address = address
        draft.range = range
        draft.security = security
        draft.autoAddress = auto
        return draft
    }

    private func object(_ text: String) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any])
    }

    func testABlankAddressJoinsWithoutAnAddressWhenTheKernelTakesIt() throws {
        let config = try object(try XCTUnwrap(form(range: " 10.88.0.0/24 ").network(desktop: false)).config)
        let node = try XCTUnwrap(config["node"] as? [String: Any])
        XCTAssertNil(node["address"])
        XCTAssertEqual(node["auto_network"] as? String, "10.88.0.0/24")
        let bare = try object(try XCTUnwrap(form().network(desktop: false)).config)
        XCTAssertNil((bare["node"] as? [String: Any])?["auto_network"])
    }

    func testTheFormRefusesWhatThePlanRefuses() {
        XCTAssertEqual(form(auto: false).problem, .addressMissing)
        XCTAssertEqual(form(range: "192.0.2.0/24").problem, .range)
        XCTAssertEqual(form(address: "192.0.2.5/24", range: "10.88.0.0/24").problem, .rangeWithAddress)
        XCTAssertEqual(form(security: .forwardSecrecy).problem, .autoNeedsStandard)
        XCTAssertEqual(form(security: nil).problem, .encryptionMissing)
        XCTAssertNil(form(address: "192.0.2.5/24", security: .forwardSecrecy).problem)
        XCTAssertNil(form(auto: false).network(desktop: false))
    }

    func testANewNetworkResolvesInternalDomainsUnlessTheFormSaysNo() throws {
        var draft = form(address: "192.0.2.5/24")
        let on = try object(try XCTUnwrap(draft.network(desktop: false)).config)
        XCTAssertEqual((on["dns"] as? [String: Any])?["enabled"] as? Bool, true)
        draft.internalDomains = false
        let off = try object(try XCTUnwrap(draft.network(desktop: false)).config)
        XCTAssertEqual((off["dns"] as? [String: Any])?["enabled"] as? Bool, false)
    }

    func testABlankSavedAddressIsMissingUnlessTheEngineTakesItForALegacyNetwork() {
        func network(_ kind: String) -> MeshNetwork {
            MeshNetwork(name: "office", config: #"{"config_version":1,"network":{"name":"office","kind":"\#(kind)"},"node":{}}"#,
                        joined: true)
        }
        XCTAssertFalse(network("legacy").addressMissing)
        XCTAssertTrue(network("managed").addressMissing)
        XCTAssertTrue(network("legacy").lacksAddress(autoAddress: false))
        XCTAssertFalse(network("legacy").lacksAddress(autoAddress: true))
        XCTAssertTrue(network("managed").lacksAddress(autoAddress: true))
        let fixed = MeshNetwork(name: "o", config: #"{"node":{"address":"192.0.2.5/24"}}"#, joined: true)
        XCTAssertFalse(fixed.lacksAddress(autoAddress: false))
    }

    func testEditingTheAddressAndTheRangeTogether() throws {
        let saved = MeshNetwork(name: "office", config: """
            {"config_version":1,"network":{"name":"office","kind":"legacy"},
             "node":{"auto_network":"10.88.0.0/24"},"peers":[{"server":"192.0.2.10"}]}
            """, joined: true)
        var initial = try XCTUnwrap(saved.editDraft)
        initial.autoAddress = true
        XCTAssertEqual(initial.range, "10.88.0.0/24")
        XCTAssertNil(initial.editProblem)
        // A new range only.
        var edit = initial
        edit.range = "10.99.0.0/24"
        XCTAssertEqual(edit.review(from: initial).fields, [.range])
        var node = try XCTUnwrap(try object(try XCTUnwrap(edit.applying(to: saved, from: initial)).config)["node"] as? [String: Any])
        XCTAssertEqual(node["auto_network"] as? String, "10.99.0.0/24")
        XCTAssertNil(node["address"])
        // A fixed address takes the range away.
        edit = initial
        edit.address = "192.0.2.5/24"
        edit.range = ""
        node = try XCTUnwrap(try object(try XCTUnwrap(edit.applying(to: saved, from: initial)).config)["node"] as? [String: Any])
        XCTAssertEqual(node["address"] as? String, "192.0.2.5/24")
        XCTAssertNil(node["auto_network"])
        // A fixed address with a range is refused; so is an invalid range.
        edit.range = "10.88.0.0/24"
        XCTAssertNil(edit.applying(to: saved, from: initial))
        edit = initial
        edit.range = "192.0.2.0/24"
        XCTAssertNil(edit.applying(to: saved, from: initial))
    }

    func testAnAutomaticAddressIsRefusedForAConfigurationTheKernelWouldRefuse() throws {
        let saved = MeshNetwork(name: "office", config: """
            {"config_version":1,"network":{"name":"office","kind":"legacy"},
             "node":{"address":"192.0.2.5/24"},"subnets":{"advertise":["192.168.20.0/24"]},"peers":[{"server":"192.0.2.10"}]}
            """, joined: true)
        var initial = try XCTUnwrap(saved.editDraft)
        initial.autoAddress = true
        var edit = initial
        edit.address = ""
        XCTAssertNil(edit.applying(to: saved, from: initial))
    }

    func testTheWaitForAnAddressNamesItsReason() {
        let status: [String: Any] = ["self": ["addressAcquisition": ["state": "acquiring", "reason": "need_range"]]]
        XCTAssertEqual(MeshAddressPlan.acquiring(status: status),
                       MeshAddressPlan.Acquiring(reasonID: "mesh.acquire.need_range", action: "network_settings"))
        XCTAssertNil(MeshAddressPlan.acquiring(status: ["self": ["addressAcquisition": ["state": "ready"]]]))
        XCTAssertNil(MeshAddressPlan.acquiring(status: nil))
    }
}
