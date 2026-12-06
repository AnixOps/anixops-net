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

    /// The accessibility audits of the phone's paths page, unfiltered and in full, each in its own launch and its own
    /// named activity (docs/ui-ux.md, 无障碍审计门禁): the policy and links, the custom paths with their add action, and
    /// the sheet of a new path.
    func testPhoneMeshPolicyViewportPassesFullAccessibilityAudit() throws {
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        _ = revealMeshRow("mesh-path-policy", in: app)
        try XCTContext.runActivity(named: "Full audit: Mesh policy viewport") { _ in
            try app.performAccessibilityAudit()
        }
    }

    func testPhoneMeshCustomPathViewportPassesFullAccessibilityAudit() throws {
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        _ = revealMeshRow("mesh-custom-path-p-1", in: app)
        _ = revealMeshRow("mesh-path-add", in: app)
        try XCTContext.runActivity(named: "Full audit: custom paths viewport") { _ in
            try app.performAccessibilityAudit()
        }
    }

    func testPhoneMeshAddPathSheetPassesFullAccessibilityAudit() throws {
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        revealMeshRow("mesh-path-add", in: app).tap()
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["添加途经点"].waitForExistence(timeout: 10), "The add path sheet did not open")
        try XCTContext.runActivity(named: "Full audit: add path sheet") { _ in
            try app.performAccessibilityAudit()
        }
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
