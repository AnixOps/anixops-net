import Foundation
import XCTest

@testable import NetworkCoreView

/// Every `view.*` sample of `crates/client-view/fixtures/cases.json` goes through the real shared-layer library, the
/// same samples the Rust, Windows and Android tests run.
final class ClientViewFixtureTests: XCTestCase {
    private static func cases() throws -> [[String: Any]] {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let url = root.appendingPathComponent("crates/client-view/fixtures/cases.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url), options: [.fragmentsAllowed])
        return try XCTUnwrap(object as? [[String: Any]])
    }

    /// Both sides through `JSONSerialization`, so numbers, booleans and nulls compare alike.
    private static func normalised(_ value: Any) throws -> Any {
        let data = try JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed, .sortedKeys])
        return try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
    }

    func testEverySampleGetsTheAnswerItLists() throws {
        let cases = try Self.cases()
        XCTAssertGreaterThan(cases.count, 40, "the samples are missing")
        var refused = 0
        for sample in cases {
            let command = try XCTUnwrap(sample["command"] as? String)
            let args = sample["args"] as? [String: Any] ?? [:]
            if sample["refused"] != nil {
                refused += 1
                XCTAssertThrowsError(try ClientView.invoke(command, args), "\(command) should be refused") { error in
                    guard case ClientViewError.refused(let name, _) = error else {
                        return XCTFail("\(command): \(error)")
                    }
                    XCTAssertEqual(name, command)
                }
                continue
            }
            let got = try Self.normalised(try ClientView.invoke(command, args)) as AnyObject
            let expected = try Self.normalised(try XCTUnwrap(sample["answer"])) as AnyObject
            XCTAssertTrue(got.isEqual(expected), "\(command) \(args.keys.sorted()): got \(got), expected \(expected)")
        }
        XCTAssertGreaterThan(refused, 0, "the refused samples are missing")
    }

    func testAnUnknownCommandIsRefusedNotTransport() {
        XCTAssertThrowsError(try ClientView.invoke("view.nothing_like_it")) { error in
            XCTAssertEqual(
                error as? ClientViewError,
                .refused(command: "view.nothing_like_it", message: "unknown command view.nothing_like_it"))
        }
    }

    func testAnEmptyAnswerListsAsJSONNull() throws {
        let sample = try XCTUnwrap(Self.cases().first { ($0["answer"] is NSNull) && $0["refused"] == nil })
        let command = try XCTUnwrap(sample["command"] as? String)
        let got = try ClientView.invoke(command, sample["args"] as? [String: Any] ?? [:])
        XCTAssertTrue(got is NSNull)
    }

    func testTheEnvelopeReaderRefusesWhatIsNotAnEnvelope() {
        XCTAssertThrowsError(try ClientView.read(Data("[1]".utf8), for: "view.x"))
        XCTAssertThrowsError(try ClientView.read(Data("{}".utf8), for: "view.x"))
        XCTAssertThrowsError(try ClientView.read(Data([0xff, 0xfe]), for: "view.x"))
        XCTAssertEqual(try ClientView.read(Data(#"{"ok":3}"#.utf8), for: "view.x") as? Int, 3)
    }

    func testTheAsyncCallGivesTheSameAnswer() async throws {
        let sample = try XCTUnwrap(Self.cases().first { $0["refused"] == nil })
        let command = try XCTUnwrap(sample["command"] as? String)
        let args = sample["args"] as? [String: Any] ?? [:]
        let sync = try Self.normalised(try ClientView.invoke(command, args)) as AnyObject
        let later = try Self.normalised(try await ClientView.invokeAsync(command, args)) as AnyObject
        XCTAssertTrue(sync.isEqual(later))
    }

    /// 500 members, repeated: the time goes to the log first and gets a limit once CI has real numbers (docs/architecture/apple-client-view.md §2.7).
    func testALargeSnapshotTimingIsLogged() throws {
        let members: [[String: Any]] = (0..<500).map { index in
            ["id": "m\(index)", "name": "Host \(index)", "online": index % 2 == 0, "address": "192.0.2.\(index % 250)/24"]
        }
        let args: [String: Any] = ["status": ["members": members, "network": ["state": "joined"]], "query": ""]
        let started = Date()
        for _ in 0..<20 {
            _ = try ClientView.invoke("view.mesh_members", args)
        }
        let elapsed = Date().timeIntervalSince(started)
        print("client-view timing: 20 calls of view.mesh_members with 500 members took \(elapsed) s")
    }
}
