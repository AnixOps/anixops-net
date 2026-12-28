import Foundation
@testable import NetworkCoreBridge
@testable import NetworkCorePhoneLink
import XCTest

/// The answers to a computer, against the file the Rust tests read (`crates/client-mcp/tests/phone_answers.rs`).
final class PhoneLinkTypesTests: XCTestCase {
    private static func fixture() throws -> [String: Any] {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let url = root.appendingPathComponent("crates/client-mcp/tests/fixtures/phone_answers.json")
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try XCTUnwrap(object as? [String: Any])
    }

    private func object<T: Encodable>(_ value: T) throws -> NSObject {
        let data = try JSONEncoder().encode(value)
        return try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? NSObject)
    }

    private func part(_ name: String) throws -> NSObject {
        let fixture = try Self.fixture()
        return try XCTUnwrap(fixture[name] as? NSObject)
    }

    func testStatusIsWrittenAsTheCoreWritesIt() throws {
        let connected = PhoneLinkStatus(
            connected: true, mode: .rule, subscription: "sub.example.com", node: "香港 01", takeover: .tunnelAndProxy
        )
        let disconnected = PhoneLinkStatus(
            connected: false, mode: .global, subscription: "https://a.example/link", node: nil, takeover: .tunnel
        )
        XCTAssertEqual(try object([connected, disconnected]), try part("status"))
    }

    func testNodesListTheSubscriptionInUseFirst() throws {
        func node(_ id: String, _ name: String, _ kind: String) -> NativeImportReport.Node {
            NativeImportReport.Node(id: id, name: name, protocol: kind, server: "203.0.113.7", port: 443, outbound: [:])
        }
        func group(_ id: String, _ name: String, _ nodes: [NativeImportReport.Node], _ selected: String?)
            -> SubscriptionGroup {
            SubscriptionGroup(
                id: id,
                name: name,
                library: NodeLibrary(subscriptionURL: nil, nodes: nodes, selectedID: selected, updatedAt: Date())
            )
        }
        let groups = SubscriptionGroups(
            groups: [
                group("2", "other", [node("c", "c", "vless")], "c"),
                group("1", "sub.example.com", [node("a", "香港 01", "trojan"), node("b", "b", "hysteria2")], "a"),
                group("3", "empty", [], nil),
            ],
            activeID: "1"
        )
        let list = PhoneLinkNodeGroup.list(groups) { group, node in group == "1" && node == "a" ? 42 : nil }
        XCTAssertEqual(try object(list), try part("nodes"))
    }

    func testLogLinesAreWrittenAsTheCoreWritesThem() throws {
        let levels: [(DiagnosticLevel, String)] = [(.error, "a"), (.warning, "b"), (.info, "c"), (.debug, "d")]
        let lines = levels.enumerated().map { index, entry in
            AgentLogLine(TunnelDiagnosticEvent(
                time: Date(timeIntervalSince1970: 1_700_000_000 + Double(index) / 1000),
                message: entry.1,
                level: entry.0
            ))
        }
        let writtenObject = try object(lines)
        let written = try XCTUnwrap(writtenObject as? [[String: Any]])
        let expectedObject = try part("logs")
        let expected = try XCTUnwrap(expectedObject as? [[String: Any]])
        XCTAssertEqual(written.count, expected.count)
        for (line, sample) in zip(written, expected) {
            XCTAssertEqual(line["level"] as? String, sample["level"] as? String)
            XCTAssertEqual(line["message"] as? String, sample["message"] as? String)
            // A millisecond of rounding: the time passes through seconds as a Double.
            let at = try XCTUnwrap(line["at_ms"] as? NSNumber).int64Value
            let sampleAt = try XCTUnwrap(sample["at_ms"] as? NSNumber).int64Value
            XCTAssertLessThanOrEqual(abs(at - sampleAt), 1)
            XCTAssertEqual(line.count, sample.count)
        }
    }

    func testRepliesAreEnvelopes() throws {
        XCTAssertEqual(PhoneLinkReply.done.envelope, #"{"ok":{}}"#)
        XCTAssertEqual(PhoneLinkReply.error("denied").envelope, #"{"error":"denied"}"#)
        XCTAssertEqual(PhoneLinkReply.answer(Data("[1]".utf8)).envelope, #"{"ok":[1]}"#)
        XCTAssertNotNil(PhoneLinkReply.answer(Data("junk".utf8)).envelope.range(of: "error"))
    }

    /// The real library: its interface version, an identity, a listener that hands out nothing, and stop.
    func testTheLibraryListensAndStops() throws {
        let library = PhoneLinkFFI()
        let identity = try library.generateIdentity()
        let listener = try library.start(identity: identity, port: 0, paired: [])
        XCTAssertNotEqual(listener.port, 0)
        try library.setContent(listener.handle, level: "headers")
        try library.setPaired(listener.handle, paired: [])
        XCTAssertNil(try library.nextRequest(listener.handle, timeoutMillis: 10))
        XCTAssertFalse(library.beginAction(listener.handle, request: 1))
        XCTAssertThrowsError(try library.reply(listener.handle, request: 1, with: .done))
        library.stop(listener.handle)
        XCTAssertThrowsError(try library.nextRequest(listener.handle, timeoutMillis: 10))
        XCTAssertThrowsError(try library.join(identity: identity, code: "junk", name: "phone", port: 1))
    }
}
