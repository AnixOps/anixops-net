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
        var unfiltered = 0
        // Toolbar menus the filter dropped; each is then proven to open (below).
        var toolbarMenus = Set<String>()
        let toolbarKeys = toolbarMenuKeys(app)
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
                // No element: nothing identifies what the issue is about, so it is never filtered.
                guard let element else {
                    unfiltered += 1
                    return false
                }
                if isSystemElement(element, in: app) {
                    return true
                }
                // Only the Action type, and only on a toolbar menu button (`toolbarMenuKey`): a missing label, hit
                // region or description on the same button is the app's own and fails.
                if issue.auditType == .action, let key = toolbarMenuKey(of: element, among: toolbarKeys) {
                    toolbarMenus.insert(key)
                    return true
                }
                unfiltered += 1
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
        for key in toolbarMenus.sorted() {
            if let problem = verifyToolbarMenuOpens(key, in: app) {
                failures.append("\(state): toolbar menu \(key) \(problem)")
            }
        }
    }

    // MARK: - Identity filter (elements the app does not own)

    /// 1. The window's traffic lights (`_XCUI:CloseWindow`, `_XCUI:MinimizeWindow`, `_XCUI:FullScreenWindow`,
    ///    `_XCUI:ZoomWindow`) and everything inside them. They are drawn by AppKit's title bar (NSThemeFrame); SwiftUI
    ///    cannot attach a label to them, and the full-screen button holds a nested Group (issue #377 item 8) that
    ///    the audit reports as Parent/Child mismatch.
    /// 2. The Touch Bar and everything inside it: a system surface of the Mac (issue #377 item 5, "Element has no
    ///    description" on frame (80, 0, 685, 30)), whose items the app does not provide.
    ///
    /// The test is by the element's identifier, its type and its ancestry (a descendant of one of these elements);
    /// never by the issue's description or the element's frame (the toolbar menus are further limited to the Action issue type).
    private func isSystemElement(_ element: XCUIElement, in app: XCUIApplication) -> Bool {
        if Self.trafficLightIdentifiers.contains(element.identifier) {
            return true
        }
        if element.elementType == .touchBar {
            return true
        }
        for identifier in Self.trafficLightIdentifiers {
            let light = app.windows.descendants(matching: .any).matching(identifier: identifier)
            if light.descendants(matching: element.elementType).allElementsBoundByIndex.contains(element) {
                return true
            }
        }
        return app.touchBars.descendants(matching: element.elementType).allElementsBoundByIndex.contains(element)
    }

    // MARK: - Toolbar menus (verified, not blind)

    /// 3. The Action issue (`.action`) of a MenuButton in the window's toolbar with an identifier or a title, and
    ///    only that issue type: every other issue on the same button (label, hit region, description) is the
    ///    app's own and still fails. SwiftUI's toolbar `Menu` becomes an
    ///    AppKit menu toolbar item, whose accessibility element is a MenuButton that carries no press action, so the
    ///    audit reports "Action is missing" (issue #377 items 2 and 3: `mesh-more` and
    ///    `line.3.horizontal.decrease.circle`; the report persists with `.menuStyle(.borderlessButton)`; path
    ///    Window(main) → Toolbar → Group → MenuButton). Dropping the record is allowed only for a control that
    ///    works, so for every element this class drops on a page the test clicks it and requires a menu with at
    ///    least one item (`verifyToolbarMenuOpens`), then dismisses it with Escape; a menu that does not open fails.
    private func toolbarMenuKeys(_ app: XCUIApplication) -> [String] {
        let toolbar = app.windows.firstMatch.toolbars.firstMatch
        guard toolbar.exists else {
            return []
        }
        return toolbar.descendants(matching: .menuButton).allElementsBoundByIndex.compactMap { button in
            let key = button.identifier.isEmpty ? button.title : button.identifier
            return key.isEmpty ? nil : key
        }
    }

    private func toolbarMenuKey(of element: XCUIElement, among keys: [String]) -> String? {
        guard element.elementType == .menuButton else {
            return nil
        }
        let key = element.identifier.isEmpty ? element.title : element.identifier
        return !key.isEmpty && keys.contains(key) ? key : nil
    }

    private func toolbarMenuButton(_ key: String, in app: XCUIApplication) -> XCUIElement {
        let buttons = app.windows.firstMatch.toolbars.firstMatch.descendants(matching: .menuButton)
        let byIdentifier = buttons.matching(identifier: key).firstMatch
        return byIdentifier.exists ? byIdentifier : buttons.matching(NSPredicate(format: "title == %@", key)).firstMatch
    }

    /// Returns nil when the menu opens with items, else what went wrong.
    private func verifyToolbarMenuOpens(_ key: String, in app: XCUIApplication) -> String? {
        let button = toolbarMenuButton(key, in: app)
        guard button.exists else {
            return "is gone before it could be opened"
        }
        button.click()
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
