@testable import NetworkCoreBridge
import XCTest

final class AppLogStoreTests: XCTestCase {
    private let t0 = Date(timeIntervalSince1970: 1_000)

    private func tunnel(_ message: String, at offset: TimeInterval) -> TunnelDiagnosticEvent {
        TunnelDiagnosticEvent(time: t0.addingTimeInterval(offset), message: message)
    }

    func testMergesAppAndTunnelLinesNewestFirst() {
        var store = AppLogStore()
        store.record("connect requested", at: t0.addingTimeInterval(1))
        store.record("subscription failed", level: .error, at: t0.addingTimeInterval(5))
        let merged = store.merged(with: [tunnel("start tunnel", at: 3)])
        XCTAssertEqual(merged.map(\.message), ["subscription failed", "start tunnel", "connect requested"])
        XCTAssertEqual(merged.first?.module, .app)
    }

    func testFiltersByLevelModuleAndSearch() {
        var store = AppLogStore()
        store.record("debug line", level: .debug, at: t0)
        store.record("Saved the profile", level: .info, at: t0.addingTimeInterval(1))
        store.record("could not save", level: .error, at: t0.addingTimeInterval(2))
        let others = [tunnel("dns servers: 2", at: 3)]
        XCTAssertEqual(store.merged(with: others, minimum: .info).count, 3)
        XCTAssertEqual(store.merged(with: others, minimum: .error).map(\.message), ["could not save"])
        XCTAssertEqual(store.merged(with: others, modules: [.dns]).map(\.message), ["dns servers: 2"])
        XCTAssertEqual(store.merged(with: others, search: "SAVE").map(\.message), ["could not save", "Saved the profile"])
        XCTAssertEqual(store.merged(with: others, search: "  ").count, 4)
    }

    func testClearEmptiesAppLinesAndHidesOlderTunnelLines() {
        var store = AppLogStore()
        store.record("one", at: t0)
        store.clear(at: t0.addingTimeInterval(10))
        XCTAssertTrue(store.events.isEmpty)
        let tunnelLines = [tunnel("old", at: 5), tunnel("new", at: 20)]
        XCTAssertEqual(store.merged(with: tunnelLines).map(\.message), ["new"])
    }

    func testKeepsOnlyTheNewestLines() {
        var store = AppLogStore()
        for index in 0..<(AppLogStore.capacity + 20) {
            store.record("line \(index)", at: t0.addingTimeInterval(TimeInterval(index)))
        }
        XCTAssertEqual(store.events.count, AppLogStore.capacity)
        XCTAssertEqual(store.events.first?.message, "line 20")
    }

    func testTextIsOldestFirstWithLevelAndModule() {
        var store = AppLogStore()
        store.record("second", level: .warning, at: t0.addingTimeInterval(2))
        store.record("first", at: t0)
        let lines = AppLogStore.text(of: store.merged(with: [])).split(separator: "\n")
        XCTAssertEqual(lines.count, 2)
        XCTAssertTrue(lines[0].hasSuffix("info app first"))
        XCTAssertTrue(lines[1].hasSuffix("warning app second"))
    }
}
