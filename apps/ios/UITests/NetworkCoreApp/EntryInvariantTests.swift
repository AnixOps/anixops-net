import XCTest

/// The entries every page must keep, whatever the navigation becomes (docs/ui-ux.md, 入口不变量). Debug mode once
/// lost its only connection switch on iOS when its overview went away, and a failure caused on another tab showed
/// only on the overview; these checks fail before a change like that ships:
///
/// 1. The connection switch: on the overview in proxy mode, and on every page of debug mode, which has no overview.
///    Exactly one wherever it is.
/// 2. A failure shows on the page the user is on.
///
/// Each case launches the debug build with the demo data (`-AnixOpsDemo YES`, as the screenshots do) on one page.
/// CI installs the app and passes its bundle identifier as `TEST_RUNNER_ANIXOPS_BUNDLE`, and the user agreement's
/// version as `TEST_RUNNER_ANIXOPS_TERMS`, so no case stops at the consent screen.
final class EntryInvariantTests: XCTestCase {
    private static let proxyPages = ["home", "proxies", "rules", "extensions", "settings"]
    private static let debugPages = ["requests", "extensions", "exit", "settings"]
    private static let notice = "UI test notice"

    override func setUp() {
        continueAfterFailure = false
    }

    func testDebugModeHasOneConnectionSwitchOnEveryPage() throws {
        for page in Self.debugPages {
            let app = try launch(mode: "debug", page: page)
            assertOne("connect-switch", in: app, on: "debug \(page)")
            app.terminate()
        }
    }

    func testProxyModeHasTheConnectionSwitchOnTheOverviewOnly() throws {
        for page in Self.proxyPages {
            let app = try launch(mode: "proxy", page: page)
            if page == "home" {
                assertOne("connect-switch", in: app, on: "proxy \(page)")
            } else {
                assertNone("connect-switch", in: app, on: "proxy \(page)")
            }
            app.terminate()
        }
    }

    func testAFailureShowsOnEveryPage() throws {
        for (mode, pages) in [("proxy", Self.proxyPages), ("debug", Self.debugPages)] {
            for page in pages {
                let app = try launch(mode: mode, page: page, notice: Self.notice)
                assertOne("app-notice", in: app, on: "\(mode) \(page)")
                app.terminate()
            }
        }
    }

    /// A language the app is not translated into reads English, as on every client (docs/ui-ux.md, 界面语言), not
    /// the Chinese the catalog is written in (finding ux-i18n-a11y-06).
    func testAnUntranslatedLanguageReadsEnglish() throws {
        let app = try launch(mode: "proxy", page: "home", language: "(ja)")
        XCTAssertTrue(app.tabBars.buttons["Rules"].waitForExistence(timeout: 10), "ja: the Rules tab is not in English")
        XCTAssertFalse(app.tabBars.buttons["规则"].exists, "ja: the tab bar fell back to Chinese")
        app.terminate()
    }

    // MARK: Mesh paths on the phone (custom path editing stays on the phone, net #320)

    /// The phone keeps the editing of custom paths: the add action, and the removal by swipe. Each of the three
    /// audit cases below launches on its own, so one slow audit cannot take another viewport down with it.
    func testMeshPathsKeepEditingOnPhone() throws {
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        let path = revealMeshRow("mesh-custom-path-p-1", in: app)
        for label in ["lon-host", "生效"] {
            XCTAssertTrue(path.label.contains(label), path.label)
        }
        let add = revealMeshRow("mesh-path-add", in: app)
        XCTAssertTrue(add.isEnabled, "The add action is disabled")
        path.swipeLeft()
        XCTAssertTrue(app.buttons["移除"].waitForExistence(timeout: 10), "A custom path has no removal action")
    }

    /// The accessibility audits of the phone's paths page, each in its own launch and its own named activity
    /// (docs/ui-ux.md, iOS 无障碍审计门禁): the policy and links, the custom paths with their add action, and the
    /// sheet of a new path. All three go through `audit(_:named:)`.
    func testPhoneMeshPolicyViewportPassesAccessibilityAudit() throws {
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        _ = revealMeshRow("mesh-path-policy", in: app)
        try audit(app, named: "Mesh policy viewport")
    }

    func testPhoneMeshCustomPathViewportPassesAccessibilityAudit() throws {
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        _ = revealMeshRow("mesh-custom-path-p-1", in: app)
        _ = revealMeshRow("mesh-path-add", in: app)
        try audit(app, named: "custom paths viewport")
    }

    func testPhoneMeshAddPathSheetPassesAccessibilityAudit() throws {
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        revealMeshRow("mesh-path-add", in: app).tap()
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["添加途经点"].waitForExistence(timeout: 10), "The add path sheet did not open")
        try audit(app, named: "add path sheet")
    }

    /// The one audit of the iOS gate (docs/ui-ux.md, iOS 无障碍审计门禁). Every audit type runs except `.contrast`,
    /// which the static colour-token check (`ui_contrast.py`) owns. The one thing dropped is the Dynamic Type issue of
    /// a navigation-bar button, which the system draws at its own size and the app cannot scale; it is dropped only
    /// by the identity of the element and only after the button is proved usable. Anything else, including any other
    /// issue on that button, a Dynamic Type issue on a content button and any issue without an element, fails.
    private func audit(_ app: XCUIApplication, named name: String) throws {
        var navigationBarButtons: [XCUIElement] = []
        try XCTContext.runActivity(named: "Audit: \(name)") { activity in
            let before = XCTAttachment(screenshot: app.screenshot())
            before.name = "audit-before-\(name)"
            before.lifetime = .keepAlways
            activity.add(before)
            try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast)) { issue in
                // Evidence only, never a decision: where the element and the bars are, and what the audit said.
                print("AUDIT-ISSUE \(name) type=\(issue.auditType.rawValue) "
                    + "element=\(issue.element?.label ?? "-") frame=\(issue.element?.frame ?? .null) "
                    + "window=\(app.windows.firstMatch.frame) navbar=\(app.navigationBars.firstMatch.frame) "
                    + "tabbar=\(app.tabBars.firstMatch.frame) "
                    + "compact=\(issue.compactDescription) detail=\(issue.detailedDescription)")
                guard let element = issue.element else {
                    return false
                }
                // Identity, not description or frame: the element is a button and a NavigationBar is among its
                // ancestors. XCUIElement equality does not hold across queries (the Mac audit found the same), so the
                // ancestry is read from the element's own path (`debugDescription`: Application first, the element
                // last), the one place that reports it.
                guard issue.auditType == .dynamicType, Self.isNavigationBarButton(element) else {
                    return false
                }
                navigationBarButtons.append(element)
                return true
            }
        }
        // Prove usable before filtering: each dropped button exists, can be hit and says what it is.
        for button in navigationBarButtons {
            XCTAssertTrue(button.exists, "Navigation bar button vanished: \(name)")
            XCTAssertTrue(button.isHittable, "Navigation bar button not hittable: \(button.label)")
            XCTAssertFalse(button.label.isEmpty, "Navigation bar button without a label: \(button.debugDescription)")
            print("AUDIT-NAVBAR-DYNAMICTYPE \(button.label)")
        }
    }

    /// Whether the element is a button inside a navigation bar, from the path in its `debugDescription`.
    private static func isNavigationBarButton(_ element: XCUIElement) -> Bool {
        let text = element.debugDescription
        guard let start = text.range(of: "Path to element:\n") else {
            return false
        }
        var path = String(text[start.upperBound...])
        if let end = path.range(of: "Query chain") {
            path = String(path[..<end.lowerBound])
        }
        let types = path.split(separator: "\n").map { line -> String in
            let trimmed = line.trimmingCharacters(in: CharacterSet(charactersIn: " →↳"))
            return (trimmed.split(separator: ",").first.map(String.init) ?? trimmed).components(separatedBy: " (").first ?? trimmed
        }
        guard types.count >= 2, types.last == "Button" else {
            return false
        }
        return types.dropLast().contains("NavigationBar")
    }

    /// The paths page of the demo network (`-AnixOpsMeshVariant paths`: links and two custom paths), opened at launch.
    private func launchMeshPathsDemo() throws -> XCUIApplication {
        let app = try AppLaunch.make(mode: "proxy", page: "home")
        app.launchArguments += ["-AnixOpsMesh", "paths", "-AnixOpsMeshVariant", "paths"]
        app.launch()
        return app
    }

    /// Scrolls the row fully into the free area of the page (below the navigation bar, above the floating tab bar) and
    /// returns it. The list is lazy: a row below the fold is not in the accessibility tree until it is scrolled near,
    /// so the page is swiped until the row exists, not waited on. A row half under the tab bar would also fail the
    /// audit's hit area check, which is why "hittable" alone is not enough. A row that never shows fails the case.
    @discardableResult
    private func revealMeshRow(_ identifier: String, in app: XCUIApplication) -> XCUIElement {
        let row = elements(identifier, in: app).firstMatch
        let tabBar = app.tabBars.firstMatch
        let navigationBar = app.navigationBars.firstMatch
        func clear() -> Bool {
            guard row.exists, row.isHittable else {
                return false
            }
            let top = navigationBar.exists ? navigationBar.frame.maxY : 0
            let bottom = tabBar.exists ? tabBar.frame.minY : app.frame.maxY
            return row.frame.minY >= top && row.frame.maxY <= bottom
        }
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 30), "The Mesh page did not open")
        var swipes = 0
        while !clear(), swipes < 10 {
            app.swipeUp()
            swipes += 1
        }
        XCTAssertTrue(row.exists, "Missing Mesh row: \(identifier)")
        XCTAssertTrue(clear(), "Mesh row not fully visible: \(identifier)")
        return row
    }

    private func launch(mode: String, page: String, notice: String? = nil, language: String = "(zh-Hans)") throws -> XCUIApplication {
        let app = try AppLaunch.make(mode: mode, page: page, notice: notice, language: language)
        app.launch()
        // On a cold CI simulator the first launch now and then never brings up the tab bar (the launch is still
        // settling, or it came up without its arguments, on the consent screen). That says nothing about the page:
        // launch it once more, and fail if the second launch does not show it either.
        if !app.tabBars.firstMatch.waitForExistence(timeout: 30) {
            app.terminate()
            app.launch()
        }
        XCTAssertTrue(app.tabBars.firstMatch.waitForExistence(timeout: 30), "\(mode) \(page): the tab bar never appeared")
        return app
    }

    private func elements(_ identifier: String, in app: XCUIApplication) -> XCUIElementQuery {
        app.descendants(matching: .any).matching(identifier: identifier)
    }

    private func assertOne(_ identifier: String, in app: XCUIApplication, on page: String) {
        let query = elements(identifier, in: app)
        XCTAssertTrue(query.firstMatch.waitForExistence(timeout: 10), "\(page): no \(identifier)")
        XCTAssertEqual(query.count, 1, "\(page): \(query.count) × \(identifier)")
    }

    private func assertNone(_ identifier: String, in app: XCUIApplication, on page: String) {
        let query = elements(identifier, in: app)
        XCTAssertFalse(query.firstMatch.waitForExistence(timeout: 3), "\(page): unexpected \(identifier)")
    }
}
