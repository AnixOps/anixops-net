@testable import NetworkCoreBridge
import XCTest

final class FastestNodeTests: XCTestCase {
    private func node(_ id: String, protocol kind: String = "trojan") -> NativeImportReport.Node {
        let json = """
        {"id":"\(id)","name":"\(id)","protocol":"\(kind)","server":"s.example","port":443,
         "outbound":{"type":"\(kind)","server":"s.example","port":443,"password":"p"}}
        """
        return try! JSONDecoder().decode(NativeImportReport.Node.self, from: Data(json.utf8))
    }

    func testProtocolsAreListedOnceInOrderOfAppearance() {
        let nodes = [node("a", protocol: "VLESS"), node("b"), node("c", protocol: "vless"), node("d", protocol: "tuic")]
        XCTAssertEqual(NodeProtocols.available(in: nodes), ["vless", "trojan", "tuic"])
        XCTAssertEqual(NodeProtocols.normalized(["vless", "hysteria2"], in: nodes), ["vless"])
    }

    func testProtocolFilterKeepsOnlyChosenProtocolsAndCombinesWithSearch() {
        let nodes = [node("a1", protocol: "vless"), node("a2", protocol: "trojan"), node("b1", protocol: "vless")]
        XCTAssertTrue(NodeFilter("", protocols: []).isEmpty)
        XCTAssertFalse(NodeFilter("", protocols: ["vless"]).isEmpty)
        XCTAssertEqual(NodeFilter("", protocols: ["vless"]).apply(nodes).map(\.id), ["a1", "b1"])
        XCTAssertEqual(NodeFilter("", protocols: ["vless", "trojan"]).apply(nodes).map(\.id), ["a1", "a2", "b1"])
        XCTAssertEqual(NodeFilter("a1", protocols: ["vless"]).apply(nodes).map(\.id), ["a1"])
        XCTAssertEqual(NodeFilter("", protocols: ["tuic"]).apply(nodes).map(\.id), [])
    }

    func testPickChoosesLowestDelayAndIgnoresUnmeasuredNodes() {
        let nodes = [node("a"), node("b"), node("c"), node("d")]
        let delays = ["a": 300, "b": 80, "c": 80]
        XCTAssertEqual(FastestNode.pick(from: nodes) { delays[$0.id] }?.id, "b")
        XCTAssertNil(FastestNode.pick(from: nodes) { _ in nil })
        XCTAssertNil(FastestNode.pick(from: [], latency: { _ in 1 }))
    }

    func testAutomaticPickSwitchesOnlyForClearGain() {
        XCTAssertTrue(FastestNode.isWorthSwitching(currentMillis: nil, bestMillis: 100))
        XCTAssertTrue(FastestNode.isWorthSwitching(currentMillis: 300, bestMillis: 100))
        XCTAssertFalse(FastestNode.isWorthSwitching(currentMillis: 110, bestMillis: 100))
        XCTAssertFalse(FastestNode.isWorthSwitching(currentMillis: 500, bestMillis: 450))
        XCTAssertTrue(FastestNode.isWorthSwitching(currentMillis: 500, bestMillis: 400))
    }

    func testAutoPickIsDueEveryThirtyMinutes() {
        let start = Date(timeIntervalSince1970: 1000)
        XCTAssertTrue(FastestNode.AutoPick.isDue(last: nil, now: start))
        XCTAssertFalse(FastestNode.AutoPick.isDue(last: start, now: start.addingTimeInterval(29 * 60)))
        XCTAssertTrue(FastestNode.AutoPick.isDue(last: start, now: start.addingTimeInterval(30 * 60)))
    }

    func testPickFastestShortcutIsRegistered() {
        XCTAssertTrue(AppShortcut.all.contains(AppShortcut.pickFastest))
        XCTAssertEqual(AppShortcut.pickFastest.display, "⌥⌘T")
    }
}
