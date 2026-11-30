import XCTest

/// The accessibility audit gate of the Mac app (docs/ui-ux.md, accessibility#testing): `performAccessibilityAudit`
/// over every page of the main window, the Settings window's tabs and the overlays, each with the inspector open
/// where the page has one. Any issue fails the test; there is no allow list.
///
/// Contrast is not audited here: XCUI measures it from rendered pixels, which is unreliable under vibrancy and
/// selection, and the static colour-token contrast check owns it. Every other audit type runs.
///
/// An issue is dropped only by the identity of its element, for elements the app does not own (`isSystemElement`,
/// and the Action issue of a verified toolbar menu); never by description text or frame. An issue with no element is not
/// filtered: it fails the test.
///
/// The pages are those of `.github/scripts/mac-screenshots.sh`, launched with the same arguments (`-AnixOpsDemo YES`).
/// One appearance (light) and one language (zh-Hans) are audited: with contrast out, the audited types do not depend
/// on either.
final class MacAccessibilityAuditTests: XCTestCase {
    /// Same page list as `MacEntryInvariantTests` ("section" or "section:subpage"); `home` is the overview, whose
    /// notice area and charts are on the page.
    private static let proxyPages = [
        "home", "proxies", "proxies:groups", "rules:mine", "rules:sets", "rules:dns", "extensions:plugin", "extensions:mappings",
        "extensions:decryption", "activity", "requests",
    ]
    private static let debugPages = ["activity", "extensions", "exit"]

    /// 组网: each page, with a row selected where the page has an inspector (members, subnets, paths), plus the variants
    /// and sheets the screenshots show. (name, arguments after `-AnixOpsMesh <page>`)
    private static let meshPages: [(String, String, [String])] = [
        ("overview", "overview", []),
        ("members", "members", []),
        ("members+inspector", "members", ["-AnixOpsMeshSelect", "ams-gw"]),
        ("members unmanaged", "members", ["-AnixOpsMeshVariant", "unmanaged"]),
        ("subnets", "subnets", []),
        ("subnets+inspector", "subnets", ["-AnixOpsMeshSelect", "192.168.20.0/24"]),
        ("paths", "paths", []),
        ("paths+editor", "paths", ["-AnixOpsMeshSelect", "lon-host"]),
        ("own", "own", []),
        ("own rejected", "own", ["-AnixOpsMeshVariant", "rejected"]),
        ("region sheet", "region", []),
        ("network sheet", "network", []),
        ("path-add sheet", "path-add", []),
    ]

    private static let settingsTabs = ["general", "connection", "appearance", "notifications", "privacy", "advanced"]

    /// The window's traffic lights, which AppKit draws and the app cannot label.
    private static let trafficLightIdentifiers: Set<String> = [
        "_XCUI:CloseWindow", "_XCUI:MinimizeWindow", "_XCUI:FullScreenWindow", "_XCUI:ZoomWindow",
    ]

    override func setUp() {
        // An issue must not stop the test: every page is audited and dumped, the final XCTFail fails it.
        continueAfterFailure = true
    }

    func testMainWindowPagesPassTheAccessibilityAudit() throws {
        var failures: [String] = []
        for (mode, pages) in [("proxy", Self.proxyPages), ("debug", Self.debugPages)] {
            for page in pages {
                let app = try launch(mode: mode, page: page)
                audit(app, state: "\(mode) \(page)", failures: &failures)
                app.terminate()
            }
        }
        finish(failures)
    }

    func testMeshPagesPassTheAccessibilityAudit() throws {
        var failures: [String] = []
        for (name, page, extra) in Self.meshPages {
            let app = try launch(mode: "proxy", page: "mesh", extra: ["-AnixOpsMesh", page, "-AnixOpsSubpage", page] + extra)
            audit(app, state: "mesh \(name)", failures: &failures)
            app.terminate()
        }
        finish(failures)
    }

    /// The Settings window (opened at launch beside the main window by `-AnixOpsSettingsTab`), the overlays over the
    /// overview, and the screens before the main window (consent, mode choice).
    func testSettingsAndOverlaysPassTheAccessibilityAudit() throws {
        var failures: [String] = []
        for tab in Self.settingsTabs {
            let app = try launch(mode: "proxy", page: "home", extra: ["-AnixOpsSettingsTab", tab])
            audit(app, state: "settings \(tab)", failures: &failures)
            app.terminate()
        }
        let debugSettings = try launch(mode: "debug", page: "activity", extra: ["-AnixOpsSettingsTab", "general"])
        audit(debugSettings, state: "settings debug", failures: &failures)
        debugSettings.terminate()
        for (name, arguments) in [("palette", ["-AnixOpsPalette", "YES"]), ("import sheet", ["-AnixOpsImport", "YES"])] {
            let app = try launch(mode: "proxy", page: "home", extra: arguments)
            audit(app, state: name, failures: &failures)
            app.terminate()
        }
        let choose = try launch(mode: "choose", page: "home")
        audit(choose, state: "mode choice", failures: &failures)
        choose.terminate()
        let terms = try launch(mode: "proxy", page: "home", accepted: "none")
        audit(terms, state: "terms", failures: &failures)
        terms.terminate()
        finish(failures)
    }

    // MARK: - Audit

    private func finish(_ failures: [String]) {
        if !failures.isEmpty {
            XCTFail("accessibility audit failed:\n" + failures.joined(separator: "\n"))
        }
    }

    private func audit(_ app: XCUIApplication, state: String, failures: inout [String]) {
        var found = 0
        // Toolbar menus whose Action issue the filter dropped; each is then proven to open (below).
        var menus: [(String, XCUIElement)] = []
        do {
            // Contrast is out (class comment); every other type is audited.
            try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast)) { [self] issue in
                found += 1
                let element = issue.element
                let text = [
                    "page: \(state)",
                    "auditType: \(issue.auditType)",
                    "compactDescription: \(issue.compactDescription)",
                    "detailedDescription: \(issue.detailedDescription)",
                    "element: \(element?.debugDescription ?? "nil")",
                    "elementType: \(element.map { String(describing: $0.elementType) } ?? "nil")",
                    "frame: \(element.map { String(describing: $0.frame) } ?? "nil")",
                    "identifier: \(element?.identifier ?? "nil")",
                    "label: \(element?.label ?? "nil")",
                ].joined(separator: "\n")
                let attachment = XCTAttachment(string: text)
                attachment.name = "audit-\(state)-\(issue.compactDescription)"
                attachment.lifetime = .keepAlways
                add(attachment)
                // The job log carries every issue's identity too, so a failure can be read without the attachments.
                let path = Self.lineage(of: element).map { "\($0.type)#\($0.identifier)" }.joined(separator: " > ")
                print("AUDIT-ISSUE page=\(state) type=\(issue.auditType) \"\(issue.compactDescription)\" detail=\"\(issue.detailedDescription)\" path=\(path)")
                // No element: nothing identifies what the issue is about, so it is never filtered.
                guard let element else {
                    return false
                }
                let lineage = Self.lineage(of: element)
                if Self.isSystemElement(lineage) {
                    return true
                }
                if Self.isToolbarMenuAction(issue, element, lineage) {
                    menus.append((state, element))
                    return true
                }
                return false
            }
        } catch {
            failures.append("\(state): \(error)")
        }
        if found > 0 {
            let dump = XCTAttachment(string: String(app.debugDescription.prefix(80000)))
            dump.name = "audit-\(state)-app-dump"
            dump.lifetime = .keepAlways
            add(dump)
        }
        // A toolbar menu is dropped from the audit only when it works: clicking it opens a menu with items.
        for (state, element) in menus {
            if let problem = verifyMenuOpens(element, in: app) {
                failures.append("\(state): menu control \(element.identifier) \(element.title) \(problem)")
            }
        }
    }

    // MARK: - Identity filter (elements the app does not own)

    /// One step of an element's ancestry: its type and identifier, read from the "Path to element" section of
    /// `XCUIElement.debugDescription` (Application first, the element itself last). XCUIElement equality is not
    /// reliable across queries, and the path is the one place the ancestors are reported.
    private struct Step {
        let type: String
        let identifier: String
    }

    private static func lineage(of element: XCUIElement?) -> [Step] {
        guard let description = element?.debugDescription,
              let start = description.range(of: "Path to element:\n") else {
            return []
        }
        var path = String(description[start.upperBound...])
        if let end = path.range(of: "Query chain") {
            path = String(path[..<end.lowerBound])
        }
        return path.split(separator: "\n").map { line in
            let text = line.trimmingCharacters(in: CharacterSet(charactersIn: " →↳"))
            // "Window (Main), 0x…, {{…}}, identifier: 'main', …": the type is the part before the first comma, without
            // a parenthesised qualifier.
            let type = (text.split(separator: ",").first.map(String.init) ?? text)
                .components(separatedBy: " (").first ?? text
            var identifier = ""
            if let range = text.range(of: "identifier: '") {
                identifier = String(text[range.upperBound...].prefix { $0 != "'" })
            }
            return Step(type: type, identifier: identifier)
        }
    }

    /// 1. The window's traffic lights (`_XCUI:CloseWindow`, `_XCUI:MinimizeWindow`, `_XCUI:FullScreenWindow`,
    ///    `_XCUI:ZoomWindow`) and everything inside them. Evidence (run 46496815792): the path to the reported
    ///    element is `Window > Button#_XCUI:FullScreenWindow > Group` (a nested 14 × 14 Group, issue #377 item 8),
    ///    on the main window and on the Settings window (`Button#_XCUI:ZoomWindow > Group`); AppKit draws the title
    ///    bar and the app has no hook to label or restructure it. That Group lies off the screen when the window is
    ///    wider than the display, and XCTest's own failure screenshot of it ("Image creation failed") aborted the
    ///    test: the cause was an issue that was not recognised as the traffic light's (the ancestry was compared
    ///    with `XCUIElement` equality, which does not hold across queries), not the screenshot.
    /// 2. The Touch Bar and everything inside it (issue #377 item 5): path `TouchBar`, a system surface whose items
    ///    the app does not provide.
    private static func isSystemElement(_ lineage: [Step]) -> Bool {
        lineage.contains { trafficLightIdentifiers.contains($0.identifier) || $0.type == "TouchBar" }
    }

    /// 3. The Action issue (`.action`) of a MenuButton in the window's toolbar or of a PopUpButton, and only that
    ///    issue type: every other issue on the same control (label, hit region, description) is the app's own and
    ///    fails. A PopUpButton is an NSPopUpButton (a SwiftUI menu `Picker`; Settings › 通用), the same AppKit menu
    ///    mechanism as the toolbar's menus. SwiftUI's
    ///    toolbar `Menu` becomes an AppKit menu toolbar item whose accessibility element carries no press action
    ///    (issue #377 items 2 and 3: `mesh-more` and `line.3.horizontal.decrease.circle`; the record persists with
    ///    `.menuStyle(.borderlessButton)`; path `Window > Toolbar > Group > MenuButton`). The button is dropped from
    ///    the audit only when it works: for every element this class drops, the test clicks it afterwards, requires
    ///    a menu with at least one item, and dismisses it with Escape (`verifyMenuOpens`); a button that does not
    ///    open fails.
    private static func isToolbarMenuAction(_ issue: XCUIAccessibilityAuditIssue, _ element: XCUIElement, _ lineage: [Step]) -> Bool {
        guard issue.auditType == .action else {
            return false
        }
        switch element.elementType {
        case .menuButton:
            return lineage.dropLast().contains { $0.type == "Toolbar" }
        case .popUpButton:
            return true
        default:
            return false
        }
    }

    /// Returns nil when the menu opens with items, else what went wrong.
    private func verifyMenuOpens(_ element: XCUIElement, in app: XCUIApplication) -> String? {
        guard element.exists else {
            return "is gone before it could be opened"
        }
        // The window of a page with an inspector is wider than a small display (run 46504278526: x -108, width 1240 on
        // a 1024 pt screen), so a toolbar button at its right edge is not hittable and the click would fail the test
        // at once. The window is dragged left by its title bar until the button is on screen.
        var drags = 0
        while !element.isHittable, drags < 6 {
            let window = app.windows.firstMatch
            let start = window.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 600 - window.frame.minX, dy: 8))
            let end = window.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 450 - window.frame.minX, dy: 8))
            start.press(forDuration: 0.1, thenDragTo: end)
            drags += 1
        }
        guard element.isHittable else {
            return "is not on screen and could not be brought on screen"
        }
        element.click()
        let menu = app.menus.firstMatch
        var problem: String?
        if !menu.waitForExistence(timeout: 5) {
            problem = "did not open a menu"
        } else if !menu.menuItems.firstMatch.waitForExistence(timeout: 5) {
            problem = "opened a menu with no items"
        }
        app.typeKey(.escape, modifierFlags: [])
        return problem
    }

    // MARK: - Launch

    private func launch(mode: String, page: String, accepted: String? = nil, extra: [String] = []) throws -> XCUIApplication {
        let parts = page.split(separator: ":").map(String.init)
        let terms = try XCTUnwrap(
            ProcessInfo.processInfo.environment["ANIXOPS_TERMS"],
            "set TEST_RUNNER_ANIXOPS_TERMS to the user agreement's version"
        )
        let path = try XCTUnwrap(
            ProcessInfo.processInfo.environment["ANIXOPS_APP"],
            "set TEST_RUNNER_ANIXOPS_APP to the built app's path"
        )
        let app = XCUIApplication(url: URL(fileURLWithPath: path))
        app.launchArguments = [
            "-AnixOpsDemo", "YES",
            "-AnixOpsMode", mode,
            "-AnixOpsSection", parts[0],
            "-AnixOpsSubpage", parts.count > 1 ? parts[1] : "",
            "-appearance", "light",
            "-AppleLanguages", "(zh-Hans)",
            "-terms-accepted-version", accepted ?? terms,
        ] + extra
        app.launch()
        XCTAssertTrue(app.windows.firstMatch.waitForExistence(timeout: 30), "\(mode) \(page): no window appeared")
        return app
    }
}
