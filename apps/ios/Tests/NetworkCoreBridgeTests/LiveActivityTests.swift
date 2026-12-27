import Foundation
import NetworkCoreBridge
import XCTest

/// The data behind the activity and request pages (AnixOps Design `guidelines/live-data.md`).
final class LiveActivityTests: XCTestCase {
    private func connections() throws -> RuntimeControl.Connections {
        let json = """
        {"traffic":{"upload_total":0,"download_total":0,"upload_rate":0,"download_rate":0,"active":3},
         "active":[
           {"id":1,"network":"udp","host":"video.example.com","destination":"198.51.100.1:443","rule":"RULE-SET,media",
            "chain":["Media","jp-1"],"outbound":"jp-1","started_at_ms":1000,"ended_at_ms":null,"upload":10,"download":90,"error":null},
           {"id":2,"network":"tcp","host":"img.example.cn","destination":"203.0.113.8:80","rule":"GEOIP,CN",
            "chain":[],"outbound":"DIRECT","started_at_ms":3000,"ended_at_ms":null,"upload":1,"download":1,"error":null},
           {"id":3,"network":"tcp","host":"video.example.com","destination":"198.51.100.1:80","rule":"FINAL",
            "chain":["hk-1"],"outbound":"hk-1","started_at_ms":5000,"ended_at_ms":null,"upload":0,"download":0,"error":null}],
         "closed":[
           {"id":4,"network":"tcp","host":"ads.example.net","destination":"198.51.100.90:443","rule":"RULE-SET,ads",
            "chain":[],"outbound":"REJECT","started_at_ms":9000,"ended_at_ms":9000,"upload":0,"download":0,"error":"rejected"},
           {"id":5,"network":"tcp","host":"chat.example.io","destination":"198.51.100.66:5222","rule":"FINAL",
            "chain":["Proxy","hk-1"],"outbound":"hk-1","started_at_ms":1000,"ended_at_ms":11000,"upload":4,"download":0,"error":"connect_failed"},
           {"id":6,"network":"tcp","host":"video.example.com","destination":"198.51.100.2:443","rule":"FINAL",
            "chain":["Media","jp-1"],"outbound":"jp-1","started_at_ms":1000,"ended_at_ms":4000,"upload":0,"download":200,"error":null}]}
        """
        return try XCTUnwrap(RuntimeControl.decodeConnections(Data(json.utf8)))
    }

    private func date(_ seconds: Double) -> Date {
        Date(timeIntervalSince1970: seconds)
    }

    func testThroughputWindowsAverageTheirBuckets() {
        var history = ThroughputHistory()
        for second in 0..<70 {
            history.append(upload: UInt64(second), download: UInt64(second * 2), at: date(Double(second)))
        }
        XCTAssertEqual(history.samples(.minute).count, 60)
        XCTAssertEqual(history.samples(.minute).first?.upload, 10)
        XCTAssertEqual(history.samples(.tenMinutes).count, 14)
        XCTAssertEqual(history.samples(.tenMinutes).first?.upload, 2)
        XCTAssertEqual(history.samples(.tenMinutes).first?.download, 4)
        XCTAssertEqual(history.samples(.hour).count, 2)
        XCTAssertEqual(history.peak(.minute).upload, 69)
        XCTAssertEqual(history.peak(.minute).download, 138)
        XCTAssertEqual(history.scale(.minute), 138)
        history.reset()
        XCTAssertTrue(history.samples(.minute).isEmpty)
        XCTAssertEqual(history.scale(.minute), 1)
    }

    func testWindowsKeepTheirCapacity() {
        var history = ThroughputHistory()
        for second in 0..<(30 * 130) {
            history.append(upload: 1, download: 1, at: date(Double(second)))
        }
        XCTAssertEqual(history.samples(.minute).count, 60)
        XCTAssertEqual(history.samples(.tenMinutes).count, 120)
        XCTAssertEqual(history.samples(.hour).count, 120)
    }

    func testMarkersAreConnectsAndNetworkChangesInsideTheWindow() {
        let now = date(10_000)
        let events = [
            DashboardEventLog.Event(date: date(9_990), kind: .connected, text: "a"),
            DashboardEventLog.Event(date: date(9_980), kind: .error, text: "b"),
            DashboardEventLog.Event(date: date(9_970), kind: .network, text: "c"),
            DashboardEventLog.Event(date: date(9_000), kind: .network, text: "d"),
        ]
        XCTAssertEqual(ThroughputHistory.markers(events, window: .minute, now: now).map(\.text), ["a", "c"])
        XCTAssertEqual(ThroughputHistory.markers(events, window: .tenMinutes, now: now).map(\.text), ["a", "c"])
        XCTAssertEqual(ThroughputHistory.markers(events, window: .hour, now: now).map(\.text), ["a", "c", "d"])
    }

    func testOnlyTheNodeHopIsMeasuredToday() {
        let path = LatencyPath(node: 42)
        XCTAssertEqual(path.hops.map(\.kind), [.gateway, .dns, .node])
        XCTAssertEqual(path.hops[0].measurement, .unavailable)
        XCTAssertEqual(path.hops[1].measurement, .unavailable)
        XCTAssertEqual(path.hops[2].measurement, .milliseconds(42))
        XCTAssertEqual(path.total, 42)
        XCTAssertNil(path.slowest, "one measured hop has no share")
        XCTAssertEqual(LatencyPath(node: nil).hops[2].measurement, .pending)
        XCTAssertNil(LatencyPath(node: nil).total)
    }

    func testTheSlowestHopHasItsShare() throws {
        let probe = PathLatency(gateway: .init(address: "192.168.1.1", milliseconds: 5), dns: [.init(address: "223.5.5.5", milliseconds: 15)])
        let path = LatencyPath(node: 40, probe: probe)
        XCTAssertEqual(path.total, 60)
        let slowest = try XCTUnwrap(path.slowest)
        XCTAssertEqual(slowest.kind, .node)
        XCTAssertEqual(slowest.share, 67)
    }

    func testTheCurrentNodeComesFromTheGroups() throws {
        let json = """
        {"groups":[
         {"id":"Proxy","type":"select","now":"hk-1","members":[{"name":"hk-1","latency_ms":38},{"name":"jp-1","latency_ms":72}]},
         {"id":"Media","type":"url-test","now":"jp-1","members":[{"name":"jp-1","latency_ms":72},{"name":"us-1","latency_ms":null}]}]}
        """
        let groups = try XCTUnwrap(RuntimeControl.decode(RuntimeControl.Groups.self, from: Data(json.utf8))).groups
        let named = LatencyPath.currentNode(nodeName: "jp-1", groups: groups)
        XCTAssertEqual(named.group, "Proxy")
        XCTAssertEqual(named.node, "jp-1")
        XCTAssertEqual(named.milliseconds, 72)
        let fallback = LatencyPath.currentNode(nodeName: nil, groups: groups)
        XCTAssertEqual(fallback.group, "Proxy")
        XCTAssertEqual(fallback.node, "hk-1")
        XCTAssertEqual(fallback.milliseconds, 38)
        let none = LatencyPath.currentNode(nodeName: "x", groups: [])
        XCTAssertNil(none.group)
        XCTAssertEqual(none.node, "x")
        XCTAssertNil(none.milliseconds)
    }

    func testRouteBreakdownCountsActiveRoutesAndRecentRejections() throws {
        let list = try connections()
        let breakdown = RouteBreakdown.make(list, now: date(12))
        XCTAssertEqual(breakdown.proxy, 2)
        XCTAssertEqual(breakdown.direct, 1)
        XCTAssertEqual(breakdown.rejected, 1)
        XCTAssertEqual(breakdown.active, 3)
        XCTAssertEqual(breakdown.total, 4)
        XCTAssertEqual(breakdown.topSites.map(\.host), ["video.example.com", "img.example.cn"])
        XCTAssertEqual(breakdown.topSites.first?.connections, 2)
        // A rejection older than the window is not counted.
        XCTAssertEqual(RouteBreakdown.make(list, now: date(500)).rejected, 0)
    }

    func testTopSitesAreLimited() throws {
        let list = try connections()
        XCTAssertEqual(RouteBreakdown.make(list, now: date(12), siteLimit: 1).topSites.count, 1)
        XCTAssertTrue(RouteBreakdown.make(list, now: date(12), siteLimit: 0).topSites.isEmpty)
    }

    func testRibbonSplitsProxyAndDirectByHour() throws {
        let calendar = Calendar.current
        let now = Date()
        let midnight = calendar.startOfDay(for: now)
        let threeAM = try XCTUnwrap(calendar.date(byAdding: .hour, value: 3, to: midnight))
        var stats = TrafficStats()
        stats.add(host: "a.example", policy: "Proxy", upload: 10, download: 90, at: threeAM)
        stats.add(host: "b.example", policy: "DIRECT", upload: 5, download: 45, direct: true, at: threeAM)
        let today = TrafficRibbon.make(stats, period: .today, now: now, calendar: calendar)
        XCTAssertEqual(today.cells.count, 24)
        XCTAssertEqual(today.cells[3].proxy, 100)
        XCTAssertEqual(today.cells[3].direct, 50)
        XCTAssertEqual(today.proxyTotal, 100)
        XCTAssertEqual(today.directTotal, 50)
        XCTAssertEqual(today.total, 150)
        XCTAssertEqual(today.directPercent, 33)
        XCTAssertEqual(today.peak, 100)
        XCTAssertEqual(today.intensity(50), 0.5, accuracy: 0.0001)
        XCTAssertEqual(today.intensity(0), 0)
        let week = TrafficRibbon.make(stats, period: .week, now: now, calendar: calendar)
        XCTAssertEqual(week.cells.count, 7)
        XCTAssertEqual(week.cells[6].total, 150)
        XCTAssertNil(TrafficRibbon.make(nil, period: .today, now: now, calendar: calendar).directPercent)
    }

    func testRibbonReadsDirectFromThePolicyOfOlderHours() throws {
        let calendar = Calendar.current
        let now = Date()
        let hourStart = calendar.startOfDay(for: now)
        var hour = TrafficStats.Hour(start: hourStart)
        hour.download = 80
        hour.upload = 20
        hour.policies = ["Proxy": 60, "DIRECT": 40]
        XCTAssertNil(hour.direct)
        XCTAssertEqual(hour.directBytes, 40)
        let ribbon = TrafficRibbon.make(TrafficStats(hours: [hour]), period: .today, now: now, calendar: calendar)
        XCTAssertEqual(ribbon.cells[0].direct, 40)
        XCTAssertEqual(ribbon.cells[0].proxy, 60)
    }

    func testStatsOfOlderVersionsStillDecode() throws {
        let old = """
        {"hours":[{"start":1800000000,"upload":1,"download":2,"hosts":{"a":3},"policies":{"DIRECT":3}}]}
        """
        let stats = try TrafficStats.decoded(from: Data(old.utf8))
        XCTAssertNil(stats.hours.first?.direct)
        XCTAssertEqual(stats.hours.first?.directBytes, 3)
    }

    func testCounterRecordsDirectBytes() throws {
        var counter = TrafficStatsCounter()
        var stats = TrafficStats()
        counter.ingest(try connections(), into: &stats, at: Date())
        XCTAssertEqual(stats.hours.count, 1)
        XCTAssertEqual(stats.hours.first?.direct, 2)
    }

    func testRuleHitsKeepTheBusiestFiveAndTheFinalShare() throws {
        let json = """
        {"generation":1,"rules":[
          {"rule":"DOMAIN-SUFFIX,a.example","target":"DIRECT","hits":30,"last_hit_at_ms":1},
          {"rule":"RULE-SET,ads","target":"REJECT","hits":10,"last_hit_at_ms":1},
          {"rule":"DOMAIN-SUFFIX,b.example","target":"Proxy","hits":50,"last_hit_at_ms":1},
          {"rule":"GEOIP,CN","target":"DIRECT","hits":0,"last_hit_at_ms":null}],
         "final":{"rule":"FINAL","target":"Proxy","hits":10,"last_hit_at_ms":1}}
        """
        let hits = try XCTUnwrap(RuntimeControl.decode(RuntimeControl.RuleHits.self, from: Data(json.utf8)))
        let summary = RuleHitSummary.make(hits, limit: 2)
        XCTAssertEqual(summary.rows.map(\.rule), ["DOMAIN-SUFFIX,b.example", "DOMAIN-SUFFIX,a.example"])
        XCTAssertEqual(summary.rows.map(\.route), [.proxy, .direct])
        XCTAssertEqual(summary.totalHits, 100)
        XCTAssertEqual(summary.finalHits, 10)
        XCTAssertEqual(summary.finalPercent, 10)
        XCTAssertEqual(RuleHitSummary.route(ofTarget: "REJECT-DROP"), .reject)
        XCTAssertNil(RuleHitSummary.make(
            try XCTUnwrap(RuntimeControl.decode(
                RuntimeControl.RuleHits.self,
                from: Data(#"{"generation":1,"rules":[],"final":{"rule":"FINAL","target":"Proxy","hits":0,"last_hit_at_ms":null}}"#.utf8)
            ))
        ).finalPercent)
    }

    func testStateFilterSeparatesEndedFromFailed() throws {
        let list = try connections()
        let all = list.active + list.closed
        func ids(_ filter: RequestStateFilter) -> [UInt64] {
            all.filter(filter.matches).map(\.id)
        }
        XCTAssertEqual(ids(.all), [1, 2, 3, 4, 5, 6])
        XCTAssertEqual(ids(.active), [1, 2, 3])
        XCTAssertEqual(ids(.ended), [6])
        XCTAssertEqual(ids(.failed), [4, 5])
    }

    func testTokensOfOneKindAreAlternativesAndKindsCombine() throws {
        let list = try connections()
        let all = list.active + list.closed
        var query = RequestQuery()
        query.add(RequestToken(.site, "video.example.com"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [1, 3, 6])
        query.add(RequestToken(.site, "img.example.cn"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [1, 2, 3, 6])
        query.add(RequestToken(.policy, "Media"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [1, 6])
        query.state = .active
        XCTAssertEqual(all.filter(query.matches).map(\.id), [1])
        query.add(RequestToken(.policy, "Media"))
        XCTAssertEqual(query.tokens.count, 3, "the same token is not added twice")
        query.remove(RequestToken(.policy, "Media"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [1, 2, 3])
        XCTAssertFalse(query.isEmpty)
        XCTAssertTrue(RequestQuery().isEmpty)
    }

    func testRuleAndStatusTokens() throws {
        let list = try connections()
        let all = list.active + list.closed
        var query = RequestQuery()
        query.add(RequestToken(.rule, "FINAL"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [3, 5, 6])
        query.add(RequestToken(.status, "failed"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [5])
    }

    func testRouteTokensFollowTheRoute() throws {
        let list = try connections()
        let all = list.active + list.closed
        var query = RequestQuery()
        query.add(RequestToken(.route, "direct"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [2])
        query = RequestQuery()
        query.add(RequestToken(.route, "reject"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [4])
        query = RequestQuery()
        query.add(RequestToken(.route, "proxy"))
        XCTAssertEqual(all.filter(query.matches).map(\.id), [1, 3, 5, 6])
    }

    func testFreeTextSearchesAfterTheTokens() throws {
        let list = try connections()
        let all = list.active + list.closed
        var query = RequestQuery()
        query.add(RequestToken(.site, "video.example.com"))
        query.text = "jp-1"
        XCTAssertEqual(all.filter(query.matches).map(\.id), [1, 6])
    }

    func testTypedTokensBecomeTokens() {
        var query = RequestQuery()
        query.text = "site:video.example.com"
        XCTAssertTrue(query.commitText())
        XCTAssertEqual(query.tokens, [RequestToken(.site, "video.example.com")])
        XCTAssertEqual(query.text, "")
        query.text = "zz:FINAL"
        XCTAssertFalse(query.commitText(), "an unknown key is plain text")
        XCTAssertEqual(query.text, "zz:FINAL")
        query.text = "rule\u{FF1A}FINAL"
        XCTAssertTrue(query.commitText(), "a full-width colon also separates")
        XCTAssertEqual(query.tokens.last, RequestToken(.rule, "FINAL"))
        query.text = "policy: Media "
        XCTAssertTrue(query.commitText())
        XCTAssertEqual(query.tokens.last, RequestToken(.policy, "Media"))
        query.text = "word"
        XCTAssertFalse(query.commitText())
        XCTAssertEqual(query.text, "word")
        query.text = "site:"
        XCTAssertFalse(query.commitText())
    }

    func testLocalizedTokenWordsComeFromTheCaller() {
        let aliases: [RequestToken.Kind: [String]] = [.rule: ["guize"]]
        XCTAssertEqual(RequestQuery.token(from: "guize:FINAL", aliases: aliases), RequestToken(.rule, "FINAL"))
        XCTAssertNil(RequestQuery.token(from: "guize:FINAL"))
    }

    func testFooterTotals() throws {
        let list = try connections()
        let totals = RequestTotals(shown: list.active, of: 6)
        XCTAssertEqual(totals.shown, 3)
        XCTAssertEqual(totals.total, 6)
        XCTAssertEqual(totals.active, 3)
        XCTAssertEqual(totals.upload, 11)
        XCTAssertEqual(totals.download, 91)
    }

    func testTimelineBarsSpanTheVisibleRange() throws {
        let list = try connections()
        let all = list.active + list.closed
        let now = date(11)
        let timeline = RequestTimeline(rows: all, now: now)
        XCTAssertEqual(timeline.start, date(1))
        XCTAssertEqual(timeline.end, date(11))
        let active = timeline.bar(for: all[0], now: now)
        XCTAssertEqual(active.lower, 0, accuracy: 0.0001)
        XCTAssertEqual(active.upper, 1, accuracy: 0.0001, "an active connection reaches the right edge")
        let ended = timeline.bar(for: all[5], now: now)
        XCTAssertEqual(ended.lower, 0, accuracy: 0.0001)
        XCTAssertEqual(ended.upper, 0.3, accuracy: 0.0001)
        let instant = timeline.bar(for: all[3], now: now)
        XCTAssertEqual(instant.lower, 0.8, accuracy: 0.0001)
        XCTAssertGreaterThan(instant.upper, instant.lower, "a rejected connection still has a sliver")
    }

    func testTimelineOfNothingHasARange() {
        let timeline = RequestTimeline(rows: [], now: date(5))
        XCTAssertGreaterThan(timeline.end, timeline.start)
    }

    func testRouteDecisionNamesTheRuleTheGroupsAndTheReason() throws {
        let list = try connections()
        let hitsJson = """
        {"generation":1,"rules":[
          {"rule":"RULE-SET,ads","target":"REJECT","hits":1,"last_hit_at_ms":1},
          {"rule":"RULE-SET,media","target":"Media","hits":2,"last_hit_at_ms":1}],
         "final":{"rule":"FINAL","target":"Proxy","hits":3,"last_hit_at_ms":1}}
        """
        let groupsJson = """
        {"groups":[{"id":"Media","type":"url-test","now":"jp-1","members":[{"name":"jp-1","latency_ms":42}]},
                   {"id":"hk-1","type":"select","now":"hk-1","members":[]}]}
        """
        let hits = RuntimeControl.decode(RuntimeControl.RuleHits.self, from: Data(hitsJson.utf8))
        let groups = try XCTUnwrap(RuntimeControl.decode(RuntimeControl.Groups.self, from: Data(groupsJson.utf8))).groups
        let decision = RouteDecision(for: list.active[0], hits: hits, groups: groups)
        XCTAssertEqual(decision.rule, "RULE-SET,media")
        XCTAssertEqual(decision.position, 2)
        XCTAssertEqual(decision.ruleSet, "media")
        XCTAssertFalse(decision.isFinal)
        XCTAssertEqual(decision.groups, ["Media"])
        XCTAssertEqual(decision.outbound, "jp-1")
        XCTAssertEqual(decision.reason, .byLatency(42))

        let final = RouteDecision(for: list.closed[1], hits: hits, groups: groups)
        XCTAssertTrue(final.isFinal)
        XCTAssertNil(final.position)
        XCTAssertNil(final.ruleSet)
        XCTAssertEqual(final.groups, ["Proxy"])
        XCTAssertNil(final.reason, "a group the engine did not list gives no reason")

        let direct = RouteDecision(for: list.active[1])
        XCTAssertEqual(direct.groups, [])
        XCTAssertEqual(direct.outbound, "DIRECT")
        XCTAssertNil(direct.position)
    }

    func testCopyAsRuleFollowsTheRoute() throws {
        let list = try connections()
        XCTAssertEqual(RuleSuggestion.line(for: list.active[0]), "DOMAIN,video.example.com,PROXY")
        XCTAssertEqual(RuleSuggestion.line(for: list.active[1]), "DOMAIN,img.example.cn,DIRECT")
        XCTAssertEqual(RuleSuggestion.line(for: list.closed[0]), "DOMAIN,ads.example.net,REJECT")
        XCTAssertEqual(
            RuleSuggestion.lines(for: [list.active[0], list.active[1], list.active[0]]),
            "DOMAIN,video.example.com,PROXY\nDOMAIN,img.example.cn,DIRECT"
        )
        let bare = """
        {"id":9,"network":"tcp","host":null,"destination":"203.0.113.7:443","rule":"FINAL","chain":[],"outbound":"DIRECT",
         "started_at_ms":1000,"ended_at_ms":null,"upload":0,"download":0,"error":null}
        """
        let connection = try JSONDecoder().decode(RuntimeControl.Connection.self, from: Data(bare.utf8))
        XCTAssertEqual(RuleSuggestion.line(for: connection), "IP-CIDR,203.0.113.7/32,DIRECT,no-resolve")
    }

    // MARK: Connection details and path latency (kernel connection-details.md)

    private func make(_ extra: String) throws -> RuntimeControl.Connection {
        let json = """
        {"id":7,"network":"tcp","host":"example.com","destination":"example.com:443","rule":"DOMAIN-SUFFIX,example.com",
         "chain":["Proxy","Auto","node-a"],"outbound":"node-a","started_at_ms":1000,"ended_at_ms":null,"upload":1,"download":2,
         "error":null\(extra)}
        """
        return try JSONDecoder().decode(RuntimeControl.Connection.self, from: Data(json.utf8))
    }

    func testAConnectionWithoutDetailsHasNone() throws {
        let plain = try make("")
        XCTAssertNil(plain.processPath)
        XCTAssertNil(plain.pid)
        XCTAssertNil(plain.app)
        XCTAssertNil(plain.lanDevice)
        XCTAssertNil(plain.routeTrace)
        XCTAssertNil(plain.details.remoteIP)
        XCTAssertNil(plain.details.remoteGeo)
    }

    func testProcessSourceAndAddressDecode() throws {
        let local = try make("""
        ,"process_path":"/Applications/Browser.app/Contents/MacOS/Browser","pid":412,"source":{"kind":"local"},
        "remote_ip":"203.0.113.9","remote_geo":{"country":"CN","asn":13335}
        """)
        XCTAssertEqual(local.pid, 412)
        XCTAssertEqual(local.app?.name, "Browser")
        XCTAssertEqual(local.app?.path, "/Applications/Browser.app")
        XCTAssertEqual(local.details.source?.isLocal, true)
        XCTAssertNil(local.lanDevice)
        XCTAssertEqual(local.details.remoteIP, "203.0.113.9")
        XCTAssertEqual(local.details.remoteGeo?.label, "CN · AS13335")

        let lan = try make(#","source":{"kind":"lan","address":"192.168.1.23","device":"living-room-tv"},"remote_geo":{"asn":64500}"#)
        XCTAssertEqual(lan.lanDevice, "living-room-tv")
        XCTAssertEqual(lan.details.remoteGeo?.label, "AS64500")
        let bare = try make(#","source":{"kind":"lan","address":"192.168.1.40"}"#)
        XCTAssertEqual(bare.lanDevice, "192.168.1.40")
    }

    func testAnApplicationIsNamedFromItsPath() {
        XCTAssertEqual(AppIdentity(processPath: "/usr/bin/curl")?.name, "curl")
        XCTAssertEqual(AppIdentity(processPath: "/usr/bin/curl")?.path, "/usr/bin/curl")
        XCTAssertEqual(AppIdentity(processPath: #"C:\Program Files\Tool\tool.exe"#)?.name, "tool")
        XCTAssertEqual(AppIdentity(processPath: "/Applications/Suite.app/Contents/Helpers/Helper.app/Contents/MacOS/Helper")?.name, "Suite")
        XCTAssertNil(AppIdentity(processPath: ""))
    }

    func testTheRouteTraceDecodes() throws {
        let connection = try make("""
        ,"route_trace":{"mode":"rule","checked":[
          {"index":3,"rule":"GEOIP,CN","result":"no_match"},
          {"index":7,"rule":"IP-CIDR,10.0.0.0/8,no-resolve","result":"skipped_no_address"}],
         "checked_total":12,"skipped_by_index":3480,
         "matched":{"index":3491,"rule":"DOMAIN-SUFFIX,example.com"},
         "groups":[{"group":"Proxy","kind":"select","picked":"Auto","reason":"selected"},
                   {"group":"Auto","kind":"url-test","picked":"node-a","reason":"fastest"}],
         "outbound":"node-a"}
        """)
        let trace = try XCTUnwrap(connection.routeTrace)
        XCTAssertEqual(trace.mode, "rule")
        XCTAssertEqual(trace.checked.map(\.result), [.noMatch, .skippedNoAddress])
        XCTAssertEqual(trace.checkedTotal, 12)
        XCTAssertEqual(trace.omitted, 10)
        XCTAssertEqual(trace.skippedByIndex, 3480)
        XCTAssertEqual(trace.matched?.index, 3491)
        XCTAssertEqual(trace.groups.map(\.reason), [.selected, .fastest])
        XCTAssertEqual(trace.outbound, "node-a")
        let decision = RouteDecision(for: connection)
        XCTAssertEqual(decision.position, 3492, "counted from 1, like the rule hits")
        XCTAssertNotNil(decision.trace)
    }

    func testAFinalRuleTraceAndUnknownValuesDecode() throws {
        let connection = try make("""
        ,"route_trace":{"mode":"global","checked":[{"index":0,"rule":"X","result":"later_kind"}],"checked_total":1,
         "skipped_by_index":0,"matched":{"index":null,"rule":"FINAL"},
         "groups":[{"group":"G","kind":"select","picked":"n","reason":"new_reason"}],"outbound":"n"}
        """)
        let trace = try XCTUnwrap(connection.routeTrace)
        XCTAssertNil(trace.matched?.index)
        XCTAssertEqual(trace.checked.first?.result, .noMatch)
        XCTAssertNil(trace.groups.first?.reason)
        XCTAssertNil(RouteDecision(for: connection).position)
    }

    func testPathLatencyDecodesAndFeedsTheHops() throws {
        let json = """
        {"measured_at_ms":1764380000000,"gateway":{"address":"192.168.1.1","ms":2},
         "dns":[{"server":"223.5.5.5","ms":14},{"server":"https://dns.example/dns-query","error":"timeout"}]}
        """
        let probe = try XCTUnwrap(RuntimeControl.decode(PathLatency.self, from: Data(json.utf8)))
        XCTAssertEqual(probe.gateway?.milliseconds, 2)
        XCTAssertEqual(probe.dns[1].failure, .timeout)
        XCTAssertEqual(probe.fastestDNS?.address, "223.5.5.5")
        XCTAssertNotNil(probe.measuredAt)
        let path = LatencyPath(node: 40, probe: probe)
        XCTAssertEqual(path.hops[0].measurement, .milliseconds(2))
        XCTAssertEqual(path.hops[1].measurement, .milliseconds(14))
        XCTAssertEqual(path.hops[1].probes.count, 2)
        XCTAssertEqual(path.total, 56)
    }

    func testAFailedProbeIsNotMeasurableWithItsReason() throws {
        let json = """
        {"measured_at_ms":1,"gateway":{"address":"192.168.1.1","error":"not_permitted"},
         "dns":[{"server":"223.5.5.5","error":"unreachable"},{"server":"8.8.8.8","error":"timeout"}]}
        """
        let probe = try XCTUnwrap(RuntimeControl.decode(PathLatency.self, from: Data(json.utf8)))
        let path = LatencyPath(node: nil, probe: probe)
        XCTAssertEqual(path.hops[0].measurement, .unavailable)
        XCTAssertEqual(path.hops[0].failure, .notPermitted)
        XCTAssertEqual(path.hops[1].measurement, .unavailable)
        XCTAssertEqual(path.hops[1].failure, .unreachable)
        XCTAssertNil(path.total)
        let none = try XCTUnwrap(RuntimeControl.decode(PathLatency.self, from: Data(#"{"measured_at_ms":1,"gateway":null,"dns":[]}"#.utf8)))
        XCTAssertNil(none.gateway)
        XCTAssertEqual(LatencyPath(node: 1, probe: none).hops[0].measurement, .unavailable)
    }

    func testTheDetailCommandsEncode() throws {
        let on = try XCTUnwrap(JSONSerialization.jsonObject(
            with: RuntimeControl.setConnectionDetails(process: true, routeTrace: true).request
        ) as? [String: Any])
        XCTAssertEqual(on["cmd"] as? String, "set_connection_details")
        XCTAssertEqual(on["process"] as? Bool, true)
        XCTAssertEqual(on["route_trace"] as? Bool, true)
        let probe = try XCTUnwrap(JSONSerialization.jsonObject(
            with: RuntimeControl.pathLatency(timeoutMs: 500).request
        ) as? [String: Any])
        XCTAssertEqual(probe["cmd"] as? String, "path_latency")
        XCTAssertEqual(probe["timeout_ms"] as? Int, 500)
        let plain = try XCTUnwrap(JSONSerialization.jsonObject(
            with: RuntimeControl.pathLatency(timeoutMs: nil).request
        ) as? [String: Any])
        XCTAssertNil(plain["timeout_ms"])
    }

    func testOnlyTheLatencyProbeWaitsForTheNetwork() {
        XCTAssertTrue(RuntimeControl.waitsForNetwork(RuntimeControl.pathLatency(timeoutMs: nil).request))
        XCTAssertTrue(RuntimeControl.waitsForNetwork(RuntimeControl.pathLatency(timeoutMs: 3000).request))
        XCTAssertFalse(RuntimeControl.waitsForNetwork(RuntimeControl.traffic.request))
        // The name elsewhere in a request is not the command.
        XCTAssertFalse(RuntimeControl.waitsForNetwork(RuntimeControl.resumeOutbound(node: "path_latency").request))
        XCTAssertFalse(RuntimeControl.waitsForNetwork(Data("path_latency".utf8)))
    }

    func testApplicationsAndDevicesAreCounted() throws {
        let list = [
            try make(#","process_path":"/Applications/A.app/Contents/MacOS/A","pid":1"#),
        ]
        XCTAssertEqual(AppTraffic.summarize(list).first?.app.name, "A")
        let query = RequestToken(.app, "A")
        XCTAssertTrue(query.matches(list[0]))
        XCTAssertFalse(RequestToken(.app, "B").matches(list[0]))
        let device = try make(#","source":{"kind":"lan","address":"192.168.1.23","device":"tv"}"#)
        XCTAssertEqual(DeviceTraffic.summarize([device, device]).first?.connections, 2)
        XCTAssertTrue(RequestToken(.device, "tv").matches(device))
    }
}
