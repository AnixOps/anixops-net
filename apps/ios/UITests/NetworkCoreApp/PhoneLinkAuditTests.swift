import XCTest

/// The accessibility audits of 设置 › 高级 › 外部工具访问 in its main states and of the confirmation of a computer's
/// action, through the one audit of the iOS gate (`audit(_:named:)`, docs/ui-ux.md, iOS 无障碍审计门禁), with no
/// registered exemption. Each audit has a launch of its own. The states are demo data
/// (`-AnixOpsDemoPhoneLink`, PhoneLinkDemo.swift): nothing listens, asks for the camera or for the local network.
///
/// They run in the `phone-link-audit` part of the iOS UI tests: a new testPhoneLink* method must be listed there and
/// with `!` in the `entry` part (.github/workflows/ci.yml).
extension EntryInvariantTests {
    func testPhoneLinkOffPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: nil)
        defer { app.terminate() }
        try audit(app, named: "external tools off")
    }

    func testPhoneLinkOffEndOfPagePassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: nil)
        defer { app.terminate() }
        scrollToTheEnd(of: app)
        try audit(app, named: "external tools off, end of page")
    }

    func testPhoneLinkPairedPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        try audit(app, named: "external tools paired")
    }

    func testPhoneLinkPairedEndOfPagePassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        scrollToTheEnd(of: app)
        try audit(app, named: "external tools paired, end of page")
    }

    func testPhoneLinkLogPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        openLog(in: app)
        XCTAssertFalse(app.staticTexts["暂无访问记录"].exists, "The demo log is empty")
        try audit(app, named: "external tools log")
    }

    func testPhoneLinkEmptyLogPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: nil)
        defer { app.terminate() }
        openLog(in: app)
        XCTAssertTrue(app.staticTexts["暂无访问记录"].waitForExistence(timeout: 10), "The log is not empty")
        try audit(app, named: "external tools empty log")
    }

    func testPhoneLinkClearLogAlertPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        openLog(in: app)
        app.buttons["清除记录"].firstMatch.tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 10), "Clearing must ask first")
        try audit(app, named: "external tools clear log alert")
    }

    func testPhoneLinkPairingAlertPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: "pairing")
        defer { app.terminate() }
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 30), "No pairing to confirm")
        XCTAssertTrue(app.alerts.buttons["配对"].exists, "The alert is not the pairing's")
        try audit(app, named: "external tools pairing alert")
    }

    func testPhoneLinkRemovalAlertPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        let more = app.buttons["电脑“MacBook Pro”的更多操作"]
        for _ in 0..<5 where !more.isHittable { app.swipeUp() }
        XCTAssertTrue(more.isHittable, "No actions of a paired computer")
        more.tap()
        let remove = app.buttons["移除电脑"]
        XCTAssertTrue(remove.waitForExistence(timeout: 10), "No removal action")
        remove.tap()
        XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 10), "Removal must ask first")
        try audit(app, named: "external tools removal alert")
    }

    func testPhoneLinkConfirmationPassesAccessibilityAudit() throws {
        let app = try launchPhoneLink(state: "confirm")
        defer { app.terminate() }
        let allow = app.buttons["computer.confirm.allow"]
        XCTAssertTrue(allow.waitForExistence(timeout: 30), "No confirmation")
        // 允许 arms a moment after the question appears; audit the dialog as the user reads it.
        let armed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == YES"), object: allow)
        XCTAssertEqual(XCTWaiter.wait(for: [armed], timeout: 10), .completed, "允许 never became available")
        try audit(app, named: "computer action confirmation")
    }

    /// The page, opened at launch. A confirmation or an alert may cover it, so the launch waits for the app's window
    /// content rather than the tab bar.
    private func launchPhoneLink(state: String?) throws -> XCUIApplication {
        let app = try AppLaunch.make(mode: "proxy", page: "settings")
        app.launchArguments += ["-AnixOpsSettingsPage", "computers"]
        if let state {
            app.launchArguments += ["-AnixOpsDemoPhoneLink", state]
        }
        app.launch()
        let enabled = app.descendants(matching: .any).matching(identifier: "settings.mcp.enabled").firstMatch
        let question = app.buttons["computer.confirm.allow"]
        let shown = { enabled.exists || question.exists || app.alerts.firstMatch.exists }
        // As `launch(mode:page:)`: a cold simulator's first launch may come up without its arguments.
        if !enabled.waitForExistence(timeout: 30), !shown() {
            app.terminate()
            app.launch()
            _ = enabled.waitForExistence(timeout: 30)
        }
        XCTAssertTrue(shown(), "The external tools page did not open")
        return app
    }

    /// The demo pairs its computers after the page appears; the permissions are set right after them.
    private func waitForPairedComputers(in app: XCUIApplication) {
        let picker = app.descendants(matching: .any).matching(identifier: "settings.mcp.content").firstMatch
        let ready = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == YES"), object: picker)
        XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 30), .completed, "The demo computers were not paired")
    }

    /// The last row of the page, the access log. The list is lazy, so it is swiped to, not waited for.
    private func scrollToTheEnd(of app: XCUIApplication) {
        let log = app.descendants(matching: .any).matching(identifier: "settings.mcp.log").firstMatch
        for _ in 0..<5 where !log.isHittable { app.swipeUp() }
        // Once more, so that the list rests at its end and no row is left half under the tab bar.
        app.swipeUp()
        XCTAssertTrue(log.isHittable, "No access log row")
    }

    private func openLog(in app: XCUIApplication) {
        scrollToTheEnd(of: app)
        app.descendants(matching: .any).matching(identifier: "settings.mcp.log").firstMatch.tap()
        XCTAssertTrue(app.navigationBars["访问记录"].waitForExistence(timeout: 10), "The log did not open")
    }
}
