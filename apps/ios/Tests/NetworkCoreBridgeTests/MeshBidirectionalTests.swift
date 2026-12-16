@testable import NetworkCoreBridge
import XCTest

/// `MeshBidirectional` is a copy of the shared layer's `view.mesh_bidirectional`: every sample in
/// `crates/client-view/fixtures/mesh_bidirectional.json` is run here too (docs/compat-register.md, removed with T9b-2).
final class MeshBidirectionalTests: XCTestCase {
    private static func samples() throws -> [[String: Any]] {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let url = root.appendingPathComponent("crates/client-view/fixtures/mesh_bidirectional.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url), options: [.fragmentsAllowed])
        return try XCTUnwrap(object as? [[String: Any]])
    }

    /// Whether `actual` has everything `expected` lists: an object may have more fields, a list has as many entries.
    private func contains(_ actual: Any?, _ expected: Any) -> Bool {
        switch (actual, expected) {
        case let (actual as [String: Any], expected as [String: Any]):
            return expected.allSatisfy { name, want in
                guard let got = actual[name] else { return false }
                return contains(got, want)
            }
        case let (actual as [Any], expected as [Any]):
            return actual.count == expected.count && zip(actual, expected).allSatisfy { contains($0, $1) }
        case (is NSNull, is NSNull):
            return true
        case let (actual as NSObject, expected as NSObject):
            return actual == expected
        default:
            return false
        }
    }

    func testEverySampleGetsTheAnswerItLists() throws {
        let cases = try Self.samples()
        XCTAssertGreaterThanOrEqual(cases.count, 12, "the samples are missing")
        for sample in cases {
            let data = sample["capabilities"].flatMap {
                try? JSONSerialization.data(withJSONObject: $0, options: [.fragmentsAllowed])
            }
            let answer = MeshBidirectional.view(
                status: sample["status"],
                capabilities: TunnelMeshStatus.Capabilities.decoded(from: data),
                target: sample["target"] as? String
            )
            XCTAssertTrue(contains(answer, try XCTUnwrap(sample["answer"])), "\(sample["name"] ?? ""): got \(answer)")
        }
    }

    func testTheFeatureAndTheCommandBothAreRequired() throws {
        func decoded(_ features: String, _ commands: String) -> TunnelMeshStatus.Capabilities? {
            TunnelMeshStatus.Capabilities.decoded(
                from: Data(#"{"capabilities":{"mesh":true,"mesh_features":\#(features),"mesh_commands":\#(commands)}}"#.utf8)
            )
        }
        let full = try XCTUnwrap(decoded(#"["mesh_path_bidirectional"]"#, #"["mesh_set_paths","mesh_set_bidirectional_waypoint"]"#))
        XCTAssertTrue(full.canBidirectionalPaths && full.canSetBidirectionalWaypoint)
        let noFeature = try XCTUnwrap(decoded("[]", #"["mesh_set_paths","mesh_set_bidirectional_waypoint"]"#))
        XCTAssertFalse(noFeature.canBidirectionalPaths || noFeature.canSetBidirectionalWaypoint)
        let noCommand = try XCTUnwrap(decoded(#"["mesh_path_bidirectional"]"#, #"["mesh_set_paths"]"#))
        XCTAssertTrue(noCommand.canBidirectionalPaths)
        XCTAssertFalse(noCommand.canSetBidirectionalWaypoint)
    }
}
