import Foundation
import NetworkCoreBridge
import XCTest

final class DashboardLayoutTests: XCTestCase {
    func testNewInstallShowsTheActivityCards() {
        let layout = DashboardLayout(storage: "")
        #if os(iOS)
        XCTAssertEqual(layout.visible, [.speed, .usage, .connections, .latency, .recent])
        XCTAssertFalse(layout.isShown(.topHosts))
        #else
        XCTAssertEqual(layout.visible, [.speed, .usage, .latency, .connections, .recent, .topHosts, .rules, .events])
        #endif
        XCTAssertEqual(layout.visible, DashboardLayout.defaultShown)
        XCTAssertEqual(Set(layout.order), Set(DashboardCard.allCases))
        XCTAssertFalse(layout.isShown(.dns))
        XCTAssertFalse(layout.isShown(.groups))
        XCTAssertEqual(DashboardLayout(storage: layout.storage), layout)
    }

    func testLayoutsSavedBeforeTheActivityCardsShowThemAtTheEnd() {
        let layout = DashboardLayout(storage: "speed,usage,-network,groups,top_hosts,dns,exit_ip,events")
        XCTAssertEqual(Array(layout.order.suffix(4)), [.latency, .connections, .rules, .recent])
        XCTAssertEqual(Array(layout.visible.suffix(4)), [.latency, .connections, .rules, .recent])
    }

    func testEmptyInitShowsEveryCardInOrder() {
        let layout = DashboardLayout()
        XCTAssertEqual(layout.order, DashboardCard.allCases)
        XCTAssertEqual(layout.visible, DashboardCard.allCases)
    }

    func testStorageRoundTripsOrderAndHiddenCards() {
        var layout = DashboardLayout()
        layout.setShown(.dns, false)
        layout.move(fromOffsets: IndexSet(integer: 7), toOffset: 0)
        let restored = DashboardLayout(storage: layout.storage)
        XCTAssertEqual(restored, layout)
        XCTAssertEqual(restored.order.first, .events)
        XCTAssertFalse(restored.isShown(.dns))
        XCTAssertFalse(restored.visible.contains(.dns))
    }

    func testUnknownCardsAreDroppedAndNewOnesAppended() {
        let layout = DashboardLayout(storage: "events, -speed,weather,events")
        XCTAssertEqual(layout.order.prefix(2), [.events, .speed])
        XCTAssertEqual(layout.order.count, DashboardCard.allCases.count)
        XCTAssertEqual(Set(layout.order), Set(DashboardCard.allCases))
        XCTAssertFalse(layout.isShown(.speed))
    }

    func testMoveMatchesListOnMove() {
        var layout = DashboardLayout()
        // Move the first card below the third: SwiftUI passes destination 3.
        layout.move(fromOffsets: IndexSet(integer: 0), toOffset: 3)
        XCTAssertEqual(Array(layout.order.prefix(3)), [.usage, .network, .speed])
        layout.move(fromOffsets: IndexSet(integer: 2), toOffset: 0)
        XCTAssertEqual(layout.order, DashboardCard.allCases)
    }

    func testRowsPairNarrowCards() {
        let layout = DashboardLayout(order: [.usage, .speed, .network, .dns, .exitIP, .groups], hidden: [.topHosts, .events, .latency, .connections, .rules, .recent])
        XCTAssertEqual(layout.rows, [[.usage], [.speed], [.network, .dns], [.exitIP], [.groups]])
    }

    func testWideRowsFillFourSlots() {
        let layout = DashboardLayout(order: [.usage, .speed, .network, .dns, .exitIP, .groups], hidden: [.topHosts, .events, .latency, .connections, .rules, .recent])
        XCTAssertEqual(layout.rows(columns: 4), [[.usage, .speed], [.network, .dns, .exitIP], [.groups]])
        XCTAssertEqual(layout.rows(columns: 1), [[.usage], [.speed], [.network], [.dns], [.exitIP], [.groups]])
        XCTAssertEqual(DashboardLayout.span(of: .speed, columns: 4), 2)
        XCTAssertEqual(DashboardLayout.span(of: .speed, columns: 1), 1)
    }
}

final class DashboardDataTests: XCTestCase {
    func testTopHostsSumsActiveAndClosedConnections() throws {
        let json = """
        {"traffic":{"upload_total":0,"download_total":0,"upload_rate":0,"download_rate":0,"active":2},
         "active":[
           {"id":1,"network":"tcp","host":"video.example.com","destination":"198.51.100.1:443","rule":"FINAL",
            "chain":["Proxy","hk-1"],"outbound":"hk-1","started_at_ms":1,"ended_at_ms":null,"upload":10,"download":990,"error":null},
           {"id":2,"network":"udp","host":null,"destination":"203.0.113.9:123","rule":"FINAL",
            "chain":[],"outbound":"DIRECT","started_at_ms":1,"ended_at_ms":null,"upload":1,"download":1,"error":null}],
         "closed":[
           {"id":3,"network":"tcp","host":"video.example.com","destination":"198.51.100.2:443","rule":"FINAL",
            "chain":["Proxy","jp-1"],"outbound":"jp-1","started_at_ms":1,"ended_at_ms":2,"upload":0,"download":200,"error":null},
           {"id":4,"network":"tcp","host":"api.example.org","destination":"[2001:db8::1]:443","rule":"FINAL",
            "chain":[],"outbound":"DIRECT","started_at_ms":1,"ended_at_ms":2,"upload":0,"download":0,"error":"connect_failed"}]}
        """
        let list = try XCTUnwrap(RuntimeControl.decodeConnections(Data(json.utf8)))
        let top = HostTraffic.top(list, limit: 5)
        XCTAssertEqual(top, [
            HostTraffic(host: "video.example.com", bytes: 1200, connections: 2, outbound: "hk-1"),
            HostTraffic(host: "203.0.113.9", bytes: 2, connections: 1, outbound: "DIRECT"),
        ])
        XCTAssertEqual(HostTraffic.top(list, limit: 1).count, 1)
    }

    func testParsesTheTraceAnswer() {
        let text = "fl=1f1\nh=www.example.com\nip=203.0.113.24\nts=1.0\nloc=hk\nwarp=off\n"
        XCTAssertEqual(ExitAddress.parseTrace(text), ExitAddress(ip: "203.0.113.24", region: "HK"))
        XCTAssertEqual(ExitAddress.parseTrace("ip=2001:db8::5\nloc=XX"), ExitAddress(ip: "2001:db8::5", region: nil))
        XCTAssertNil(ExitAddress.parseTrace("<html>blocked</html>"))
    }

    func testEventLogIsNewestFirstBoundedAndSkipsRepeats() throws {
        var log = DashboardEventLog()
        let start = Date(timeIntervalSince1970: 1_000)
        log.record(.connected, "a", at: start)
        log.record(.connected, "a", at: start.addingTimeInterval(30))
        XCTAssertEqual(log.events.count, 1)
        log.record(.connected, "a", at: start.addingTimeInterval(90))
        XCTAssertEqual(log.events.count, 2)
        for index in 0..<30 {
            log.record(.network, "n\(index)", at: start.addingTimeInterval(Double(100 + index)))
        }
        XCTAssertEqual(log.events.count, DashboardEventLog.capacity)
        XCTAssertEqual(log.events.first?.text, "n29")
        let decoded = try JSONDecoder().decode(DashboardEventLog.self, from: JSONEncoder().encode(log))
        XCTAssertEqual(decoded, log)
    }
}

final class LastSessionSummaryTests: XCTestCase {
    func testKeepsTotalsDurationAndHostsOfTheEndedSession() throws {
        let start = Date(timeIntervalSince1970: 1_000)
        let end = Date(timeIntervalSince1970: 1_065)
        let hosts = [HostTraffic(host: "one.one.one.one", bytes: 26_000, connections: 2, outbound: "anx")]
        let summary = try XCTUnwrap(LastSessionSummary.ended(
            traffic: RuntimeControl.Traffic(uploadTotal: 9_000, downloadTotal: 16_000, active: 2),
            topHosts: hosts,
            startedAt: start,
            endedAt: end
        ))
        XCTAssertEqual(summary.total, 25_000)
        XCTAssertEqual(summary.duration, 65)
        XCTAssertEqual(summary.topHosts, hosts)
        let decoded = try JSONDecoder().decode(LastSessionSummary.self, from: JSONEncoder().encode(summary))
        XCTAssertEqual(decoded, summary)
    }

    func testNothingToKeepWithoutTraffic() {
        XCTAssertNil(LastSessionSummary.ended(traffic: nil, topHosts: [], startedAt: nil))
        XCTAssertNil(LastSessionSummary.ended(traffic: RuntimeControl.Traffic(), topHosts: [], startedAt: nil))
    }

    func testUnknownStartHasNoDuration() throws {
        let summary = try XCTUnwrap(LastSessionSummary.ended(
            traffic: RuntimeControl.Traffic(uploadTotal: 1, downloadTotal: 1),
            topHosts: [],
            startedAt: nil
        ))
        XCTAssertNil(summary.duration)
    }
}
