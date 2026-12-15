import XCTest

/// 主窗口详情列的无障碍几何门禁（docs/ui-ux.md）。在演示窗口中逐页导航并操作系统侧栏按钮。
@MainActor
final class MacSidebarGeometryTests: XCTestCase {
    private struct Page {
        let section: String
        var subpage = ""
        var row: String? = nil
        var name: String { subpage.isEmpty ? section : "\(section)-\(subpage)" }
        var sidebarID: String { "sidebar-\(row ?? name)" }
    }

    private static let groups = Page(section: "proxies", subpage: "groups")
    private static let proxies = [Page(section: "proxies"), groups]
    private static let debugProxies = [Page(section: "proxies", row: "proxies-subscription"), groups]
    private static let rules = ["mine", "sets", "dns", "tools"].map { Page(section: "rules", subpage: $0) }
    private static let proxyRules = [Page(section: "rules", subpage: "mine", row: "rules")] + rules.dropFirst()
    private static let extensionPages = [Page(section: "extensions", subpage: "plugins", row: "extensions")]
        + ["mappings", "decryption"].map { Page(section: "extensions", subpage: $0) }
    private static let mesh = [Page(section: "mesh", subpage: "overview", row: "mesh")]
        + ["members", "subnets", "paths", "own"].map { Page(section: "mesh", subpage: $0) }

    private static let proxyPages = [Page(section: "home")] + proxies + mesh + proxyRules + extensionPages
        + [Page(section: "activity"), Page(section: "requests")]
    private static let debugPages = [Page(section: "activity")] + extensionPages + [Page(section: "exit")] + debugProxies + rules

    private static let widths = [900, 1024, 1280, 1440]

    private enum SidebarState: String, CaseIterable {
        case initial, collapsed, reexpanded

        var shown: Bool { self != .collapsed }
    }

    func testSidebarGeometry() throws {
        continueAfterFailure = true
        let environment = ProcessInfo.processInfo.environment
        let language = try XCTUnwrap(environment["ANIXOPS_SIDEBAR_LANGUAGE"])
        let appearance = try XCTUnwrap(environment["ANIXOPS_SIDEBAR_APPEARANCE"])
        let path = try XCTUnwrap(environment["ANIXOPS_APP"])
        let terms = try XCTUnwrap(environment["ANIXOPS_TERMS"])
        guard ["en", "zh-Hans"].contains(language), ["light", "dark"].contains(appearance) else {
            return XCTFail("invalid language or appearance: \(language) \(appearance)")
        }
        let ready = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: ready) }
        let app = XCUIApplication(url: URL(fileURLWithPath: path))
        for width in Self.widths {
            for (mode, pages) in [("proxy", Self.proxyPages), ("debug", Self.debugPages)] {
                try? FileManager.default.removeItem(at: ready)
                // dns 选项加载演示规则、策略组和 DNS 数据，导航仍从当前模式的首页开始。
                app.launchArguments = [
                    "-AnixOpsDemo", "YES", "-AnixOpsMode", mode, "-AnixOpsSection", mode == "proxy" ? "home" : "activity",
                    "-AnixOpsSubpage", "dns", "-AnixOpsSidebarTestWidth", String(width), "-AnixOpsReadyFile", ready.path,
                    "-AppleLanguages", "(\(language))", "-appearance", appearance, "-terms-accepted-version", terms,
                    "-ApplePersistenceIgnoreState", "YES", "-NSQuitAlwaysKeepsWindows", "NO",
                    "-NSTextInsertionPointBlinkPeriodOn", "100000000", "-NSTextInsertionPointBlinkPeriodOff", "0",
                ]
                let name = "mac-sidebar-\(width)-\(language)-\(appearance)-\(mode)"
                walk(app, pages: pages, width: width, language: language, appearance: appearance, ready: ready, name: name)
            }
        }
    }

    private func walk(
        _ app: XCUIApplication, pages: [Page], width: Int, language: String, appearance: String, ready: URL, name: String
    ) {
        app.launch()
        defer { app.terminate() }
        let window = app.windows.firstMatch
        guard window.waitForExistence(timeout: 15) else {
            return XCTFail("\(name): no main window")
        }
        waitForReady(ready, width: width, appearance: appearance, name: name)
        let sidebar = window.descendants(matching: .any)["sidebar-column"].firstMatch
        guard sidebar.waitForExistence(timeout: 5) else { return XCTFail("\(name): no initial sidebar") }
        XCTAssertEqual(sidebar.label, language == "en" ? "Sidebar" : "侧边栏", "\(name): wrong app language")
        for page in pages {
            XCTContext.runActivity(named: "\(name)-\(page.name)") { _ in
                checkPage(page, in: window, sidebar: sidebar, width: width, name: "\(name)-\(page.name)")
            }
        }
    }

    private func checkPage(_ page: Page, in window: XCUIElement, sidebar: XCUIElement, width: Int, name: String) {
        let detail = window.descendants(matching: .any)["detail-page-\(page.name)"].firstMatch
        if !detail.exists {
            let row = sidebar.descendants(matching: .any)[page.sidebarID].firstMatch
            if row.waitForExistence(timeout: 5) {
                scrollRowIntoView(row, in: sidebar, name: name)
                row.click()
            } else {
                XCTFail("\(name): no sidebar row \(page.sidebarID)")
            }
        }
        if !detail.waitForExistence(timeout: 5) {
            XCTFail("\(name): expected page is missing; \(sidebarDiagnostics(sidebar, page: page, window: window))")
            let dump = XCTAttachment(string: window.debugDescription)
            dump.name = "\(name)-ax-tree"
            dump.lifetime = .keepAlways
            add(dump)
        }
        for state in SidebarState.allCases {
            let stateName = "\(name)-\(state.rawValue)"
            if state != .initial && !toggleSidebar(in: window, name: stateName) { return }
            window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: -4)).hover()
            waitForSidebar(sidebar, in: window, shown: state.shown, name: stateName)
            waitForDetailSettled(detail, name: stateName)
            recordLayoutProbe(detail, window: window, stateName: stateName)
            XCTContext.runActivity(named: stateName) { activity in
                let screenshot = XCTAttachment(data: window.screenshot().pngRepresentation, uniformTypeIdentifier: "public.png")
                screenshot.name = stateName
                screenshot.lifetime = .keepAlways
                activity.add(screenshot)
                assertGeometry(window: window, detail: detail, sidebar: sidebar, width: width, state: state, name: stateName)
            }
        }
    }

    /// The sidebar list scrolls, and a row below its clip rect still has an AX frame (screen y beyond the scroll view's
    /// bottom edge). Clicking that frame hits whatever is under the clip, not the row, so the page never changes
    /// (seen: "Activity" at y 729 under a sidebar scroll view ending at y 697). Scroll until the row is inside it.
    /// The scroll clamps to the very end (row below) or the very top (row above) instead of stepping by a fixed
    /// distance: the wheel distance per event varies, which made the final offset, and so the screenshots, nondeterministic.
    private func scrollRowIntoView(_ row: XCUIElement, in sidebar: XCUIElement, name: String) {
        let scroller = sidebar.scrollViews.firstMatch
        guard scroller.exists else { return }
        let viewport = scroller.frame
        var delta: CGFloat = -10000
        for _ in 0..<4 {
            let frame = row.frame
            if frame.minY >= viewport.minY && frame.maxY <= viewport.maxY { return }
            let below = frame.maxY > viewport.maxY
            scroller.scroll(byDeltaX: 0, deltaY: below ? delta : -delta)
            let moved = waitForStableFrame(of: row).minY - frame.minY
            // The delta sign differs between input devices; if the row moved away from the viewport, flip it.
            if moved != 0 && below == (moved > 0) { delta = -delta }
        }
        XCTFail("\(name): sidebar row never scrolled into view, row \(row.frame), sidebar scroll view \(viewport)")
    }

    /// Returns the row frame once two consecutive samples (0.1 s apart) agree, or the last sample after 3 s.
    private func waitForStableFrame(of element: XCUIElement) -> CGRect {
        let deadline = Date().addingTimeInterval(3)
        var previous = element.frame
        while Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.1))
            let current = element.frame
            if current == previous { return current }
            previous = current
        }
        return previous
    }

    /// Diagnostic probe: full-precision frames of tables, columns, cells and static texts from ONE snapshot.
    private func recordLayoutProbe(_ detail: XCUIElement, window: XCUIElement, stateName: String) {
        func f(_ r: CGRect) -> String {
            "x=\(String(describing: Double(r.origin.x))) y=\(String(describing: Double(r.origin.y))) "
                + "w=\(String(describing: Double(r.size.width))) h=\(String(describing: Double(r.size.height)))"
        }
        var lines = ["LAYOUT \(stateName) window \(f(window.frame))"]
        if let snapshot = try? detail.snapshot() {
            func visit(_ node: any XCUIElementSnapshot) {
                switch node.elementType {
                case .table, .tableColumn, .cell, .staticText:
                    var line = "LAYOUT \(stateName) type=\(node.elementType.rawValue) \(f(node.frame))"
                    if node.elementType == .staticText { line += " label=\(node.label) value=\(String(describing: node.value))" }
                    lines.append(line)
                default: break
                }
                node.children.forEach(visit)
            }
            visit(snapshot)
        } else {
            lines.append("LAYOUT \(stateName) no detail snapshot")
        }
        if let root = try? window.snapshot() {
            func visitProbe(_ node: any XCUIElementSnapshot) {
                if node.identifier.hasPrefix("macTableProbe") {
                    lines.append("TABLEPROBE \(stateName) \(node.identifier): \(String(describing: node.value))")
                }
                node.children.forEach(visitProbe)
            }
            visitProbe(root)
        }
        lines.forEach { print($0) }
        let attachment = XCTAttachment(string: lines.joined(separator: "\n"))
        attachment.name = "\(stateName)-layout"
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    /// One snapshot per sample: the detail root, its tables and their columns. A Table re-lays out its columns after the
    /// sidebar width changes, and a screenshot taken meanwhile truncates cells differently from run to run.
    private func detailLayout(_ detail: XCUIElement) -> [CGRect]? {
        guard detail.exists, let snapshot = try? detail.snapshot() else { return nil }
        var frames = [snapshot.frame]
        func visit(_ node: any XCUIElementSnapshot) {
            if node.elementType == .table || node.elementType == .tableColumn { frames.append(node.frame) }
            node.children.forEach(visit)
        }
        snapshot.children.forEach(visit)
        return frames
    }

    /// Waits until two consecutive layouts (0.15 s apart) are identical. On timeout it only records a note; the
    /// geometry assertions still run.
    private func waitForDetailSettled(_ detail: XCUIElement, name: String) {
        let deadline = Date().addingTimeInterval(5)
        var previous = detailLayout(detail)
        while Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.15))
            let current = detailLayout(detail)
            if current != nil && current == previous { return }
            previous = current
        }
        XCTContext.runActivity(named: "\(name): detail layout did not settle within 5 s") { _ in }
        print("\(name): detail layout did not settle within 5 s")
    }

    private func sidebarDiagnostics(_ sidebar: XCUIElement, page: Page, window: XCUIElement) -> String {
        let row = sidebar.descendants(matching: .any)[page.sidebarID].firstMatch
        let selected = sidebar.descendants(matching: .any).matching(NSPredicate(format: "isSelected == true")).allElementsBoundByIndex
        return "row \(page.sidebarID) exists \(row.exists) frame \(row.exists ? "\(row.frame)" : "-") hittable \(row.exists && row.isHittable); "
            + "sidebar scroll view \(sidebar.scrollViews.firstMatch.exists ? "\(sidebar.scrollViews.firstMatch.frame)" : "-"); "
            + "window \(window.frame); selected \(selected.map { "\($0.identifier)@\($0.frame)" })"
    }

    private func waitForReady(_ ready: URL, width: Int, appearance: String, name: String) {
        let available = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            FileManager.default.fileExists(atPath: ready.path)
        }, object: nil)
        guard XCTWaiter.wait(for: [available], timeout: 35) == .completed,
              let data = try? Data(contentsOf: ready),
              let state = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            return XCTFail("\(name): no screenshot readiness state")
        }
        XCTAssertEqual(state["width"] as? Int, width, "\(name): wrong window width")
        XCTAssertEqual(state["appearance"] as? String, appearance, "\(name): wrong window appearance")
        XCTAssertEqual(state["appAppearance"] as? String, appearance, "\(name): wrong app appearance")
        for key in ["sizeOK", "appActive", "keyWindow", "scrollAtRest"] {
            XCTAssertEqual(state[key] as? Bool, true, "\(name): window is not ready (\(key))")
        }
    }

    private func toggleSidebar(in window: XCUIElement, name: String) -> Bool {
        // One query for the title bar buttons that look like the toggle; hit-testing only those few. Enumerating every
        // toolbar button costs ~0.7 s each (one accessibility round trip per element), twice per page.
        let toolbarButtons = window.toolbars.buttons
        let named = toolbarButtons.matching(NSPredicate(
            format: "identifier CONTAINS[c] 'togglesidebar' OR label CONTAINS[c] 'sidebar' OR label CONTAINS '边栏'"
        )).allElementsBoundByIndex
        let candidates = named.filter { $0.isHittable }
        guard candidates.count == 1, let button = candidates.first else {
            let buttons = toolbarButtons.allElementsBoundByIndex
            XCTFail("\(name): expected one native sidebar toggle, toolbar buttons: \(buttons.map { ($0.identifier, $0.label) })")
            return false
        }
        button.click()
        return true
    }

    private func sidebarFrame(_ sidebar: XCUIElement, in window: CGRect) -> CGRect? {
        // One snapshot, not `exists` and then `frame`: the element can leave the accessibility tree between the
        // two while the sidebar collapses, and reading `frame` then throws and aborts the test. A sidebar that
        // cannot be snapshotted is not on screen, which is what a collapsed state expects.
        // `exists` does not retry; `snapshot()` on an absent element retries for ~3.5 s, which made every collapsed
        // state cost ~10 s of polling for an element that was correctly gone.
        guard sidebar.exists, let snapshot = try? sidebar.snapshot() else { return nil }
        let frame = snapshot.frame
        return frame.width > 1 && frame.height > 1 && frame.intersects(window) ? frame : nil
    }

    private func waitForSidebar(_ sidebar: XCUIElement, in window: XCUIElement, shown: Bool, name: String) {
        let deadline = Date().addingTimeInterval(8)
        var previous: CGRect?
        var stableSamples = 0
        repeat {
            let frame = sidebarFrame(sidebar, in: window.frame)
            if (frame != nil) == shown && frame == previous {
                stableSamples += 1
                if stableSamples == 3 { return }
            } else {
                stableSamples = 0
            }
            previous = frame
            RunLoop.current.run(until: Date().addingTimeInterval(0.2))
        } while Date() < deadline
        XCTFail("\(name): sidebar never settled into the expected state, last frame \(String(describing: previous))")
    }

    private func assertGeometry(
        window: XCUIElement, detail: XCUIElement, sidebar: XCUIElement, width: Int, state: SidebarState, name: String
    ) {
        let bounds = window.frame
        XCTAssertEqual(bounds.width, CGFloat(width), accuracy: 0.5, "\(name): wrong window width")
        XCTAssertEqual(bounds.height, 674, accuracy: 0.5, "\(name): wrong window height")
        var edge = bounds.minX
        if state.shown {
            guard let frame = sidebarFrame(sidebar, in: bounds) else {
                return XCTFail("\(name): no sidebar AX frame")
            }
            XCTAssertLessThan(frame.width, bounds.width / 2, "\(name): sidebar AX frame spans the detail column: \(frame)")
            edge = frame.maxX
        } else {
            XCTAssertNil(sidebarFrame(sidebar, in: bounds), "\(name): sidebar still visible")
        }
        guard detail.exists, let snapshot = try? detail.snapshot() else {
            return XCTFail("\(name): no detail page AX snapshot")
        }

        let entries = content(in: snapshot, visibleIn: bounds)
        guard let first = entries.min(by: { ($0.frame.minY, $0.frame.minX) < ($1.frame.minY, $1.frame.minX) }) else {
            return XCTFail("\(name): no visible body content in AX")
        }
        XCTAssertGreaterThanOrEqual(first.frame.minX, edge, "\(name): first element \(first.label) \(first.frame), sidebar edge \(edge)")
        if let covered = entries.first(where: { $0.frame.minX < edge && $0.frame != first.frame }) {
            XCTFail("\(name): covered element \(covered.label) \(covered.frame), sidebar edge \(edge)")
        }
    }

    private func content(in root: any XCUIElementSnapshot, visibleIn window: CGRect) -> [any XCUIElementSnapshot] {
        // 只测正文里的文本和控件。若检查 isHittable，被侧栏遮挡的元素会消失在样本里。
        let types: Set<XCUIElement.ElementType> = [
            .staticText, .button, .checkBox, .switch, .textField, .textView, .popUpButton, .radioButton,
        ]
        var entries: [any XCUIElementSnapshot] = []
        func visit(_ node: any XCUIElementSnapshot, in viewport: CGRect) {
            let frame = node.frame
            let visible = !frame.isEmpty && !frame.isInfinite && frame.intersects(viewport)
            // 概览的状态列和表标题合并为单个无障碍元素，其角色由系统决定。
            let labelledLeaf = node.children.isEmpty && !node.label.isEmpty
            if visible && (types.contains(node.elementType) || labelledLeaf) {
                entries.append(node)
            }
            if node.elementType == .scrollView && !visible { return }
            let childViewport = node.elementType == .scrollView ? viewport.intersection(frame) : viewport
            for child in node.children {
                visit(child, in: childViewport)
            }
        }
        for child in root.children {
            visit(child, in: window)
        }
        return entries
    }
}
