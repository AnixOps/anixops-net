import XCTest

/// One element the audits below register (docs/ui-ux.md, iOS 无障碍审计门禁). Every registration may be absent from a
/// run's report, but its proof must pass in that run: the element exists by default and at AX3, says `label` in both
/// and grows at least 1.5 times; for textClipped also the completeness rule of `DynamicTypeProof.passed`.
private struct PhoneLinkElement {
    var identifier: String
    var label: String
    var issues: [EntryInvariantTests.RegisteredIssue] = [.dynamicType]
    /// A dialog's text: it lies above the app's bars.
    var inDialog = false
    /// The identifier is the picker's, shared by its rows (`DynamicTypeProof.matchLabel`).
    var sharedIdentifier = false
    /// The text has no identifier of its own: it is a child of this switch or row button
    /// (`DynamicTypeProof.inControl`).
    var inControl: String?

    /// The external tools page's texts, from top to bottom, with everything off or with the two computers paired.
    static func page(paired: Bool) -> [PhoneLinkElement] {
        var elements: [PhoneLinkElement] = [
            control("enabled.title", "允许已配对的电脑访问", of: "settings.mcp.enabled"),
            PhoneLinkElement(identifier: "settings.mcp.enabled.footer",
                             label: "仅在应用处于前台且已连接时，接受同一局域网内已配对电脑的请求。"),
            PhoneLinkElement(identifier: "settings.mcp.status", label: paired ? "当前不接受请求。" : "已关闭，电脑无法访问本机。"),
            PhoneLinkElement(identifier: "settings.mcp.permission.header", label: "权限"),
            PhoneLinkElement(identifier: "settings.mcp.read.title", label: "读取状态"),
            PhoneLinkElement(identifier: "settings.mcp.read.hint", label: "连接状态、节点、规则、日志和请求摘要，内容已脱敏。"),
            PhoneLinkElement(identifier: "settings.mcp.act.title", label: "执行操作"),
            PhoneLinkElement(identifier: "settings.mcp.act.hint", label: "每次操作均需在本机确认。须先打开读取状态。"),
            PhoneLinkElement(identifier: "settings.mcp.content", label: "请求内容", sharedIdentifier: true),
            control("content.summary", "仅摘要", of: "settings.mcp.content"),
            control("content.headers", "摘要和请求头", of: "settings.mcp.content"),
            control("content.bodies", "摘要、请求头和正文", of: "settings.mcp.content"),
            PhoneLinkElement(identifier: "settings.mcp.computers.header", label: "已配对的电脑"),
        ]
        if paired {
            for (id, name, fingerprint) in [("q3Zt8mV1aXcD5nRb7kLp", "MacBook Pro", "指纹 q3Zt8mV1aXcD"),
                                            ("Hf9sW2eJ6uYg4TqNc0Ma", "Studio PC", "指纹 Hf9sW2eJ6uYg")] {
                elements.append(PhoneLinkElement(identifier: "settings.mcp.computer.\(id).name", label: name))
                elements.append(PhoneLinkElement(identifier: "settings.mcp.computer.\(id).fingerprint", label: fingerprint))
            }
        }
        elements.append(control("pair.title", "扫码配对", of: "settings.mcp.pair"))
        if !paired {
            // In the footer of the computers' section, above the instruction.
            elements.append(PhoneLinkElement(identifier: "settings.mcp.computers.empty", label: "尚未配对电脑"))
        }
        elements += [
            PhoneLinkElement(identifier: "settings.mcp.computers.footer",
                             label: "在电脑上运行 anixops-mcp pair 后扫描显示的二维码。两台设备须在同一局域网内。"),
            control("log.title", "访问记录", of: "settings.mcp.log"),
        ]
        return elements
    }

    private static func control(_ name: String, _ label: String, of identifier: String) -> PhoneLinkElement {
        PhoneLinkElement(identifier: "settings.mcp.\(name)", label: label, inControl: identifier)
    }

    /// A dialog's wrapped text, registered for both issues.
    private static func dialog(_ identifier: String, _ label: String) -> PhoneLinkElement {
        PhoneLinkElement(identifier: identifier, label: label, issues: [.dynamicType, .textClipped], inDialog: true)
    }

    static let logFootnote = [PhoneLinkElement(identifier: "settings.mcp.log.kept", label: "仅保存在此手机，最多 200 条。")]
    static let emptyLog = [PhoneLinkElement(identifier: "settings.mcp.log.empty", label: "暂无访问记录")] + logFootnote
    static let clearLogDialog = [dialog("phonelink.clear-log.question", "清除 5 条访问记录？")]
    static let pairingDialog = [
        dialog("pairing.confirm.question", "与电脑“ThinkPad”配对？"),
        dialog("pairing.confirm.message", "指纹 B7xKd1oP5vSi。该电脑可按权限设置读取和操作，电脑上也须确认保存。"),
    ]
    static let removalDialog = [dialog("phonelink.removal.question", "移除电脑“MacBook Pro”？")]
    static let confirmation = [
        dialog("computer.confirm.question", "允许电脑“MacBook Pro”执行此操作？"),
        dialog("computer.confirm.action", "切换到订阅“AnixOps”的节点“Tokyo 01”"),
    ]
    /// The single-line body text the wrapped texts of the dialogs are compared with (a card has none of its own).
    static let reference = PhoneLinkElement(identifier: "settings.mcp.read.title", label: "读取状态")
}

/// What one launch measured of one element.
private struct PhoneLinkSample {
    var found = false
    var label = ""
    var frame = CGRect.zero
    var window = CGRect.zero
    var top: CGFloat = 0
    var bottom: CGFloat = 0
}

/// The accessibility audits of 设置 › 高级 › 外部工具访问 in its main states and of the confirmation of a computer's
/// action, through the one audit of the iOS gate (`audit(_:named:proofs:)`, docs/ui-ux.md, iOS 无障碍审计门禁). The only
/// exemptions are the elements of `PhoneLinkElement`, each proven in the same run before the audit. Each audit has a
/// launch of its own, and each proof a launch by default and one at AX3. The states are demo data
/// (`-AnixOpsDemoPhoneLink`, PhoneLinkDemo.swift): nothing listens, asks for the camera or for the local network.
///
/// They run in the `phone-link-audit` part of the iOS UI tests: a new testPhoneLink* method must be listed there and
/// with `!` in the `entry` part (.github/workflows/ci.yml).
extension EntryInvariantTests {
    func testPhoneLinkOffPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools off", PhoneLinkElement.page(paired: false), state: nil)
        let app = try launchPhoneLink(state: nil)
        defer { app.terminate() }
        try audit(app, named: "external tools off", proofs: proofs)
    }

    func testPhoneLinkOffEndOfPagePassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools off, end of page",
                                         PhoneLinkElement.page(paired: false), state: nil)
        let app = try launchPhoneLink(state: nil)
        defer { app.terminate() }
        scrollToTheEnd(of: app)
        try audit(app, named: "external tools off, end of page", proofs: proofs)
    }

    func testPhoneLinkPairedPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools paired", PhoneLinkElement.page(paired: true),
                                         state: "paired")
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        try audit(app, named: "external tools paired", proofs: proofs)
    }

    func testPhoneLinkPairedEndOfPagePassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools paired, end of page",
                                         PhoneLinkElement.page(paired: true), state: "paired")
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        scrollToTheEnd(of: app)
        try audit(app, named: "external tools paired, end of page", proofs: proofs)
    }

    func testPhoneLinkLogPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools log", PhoneLinkElement.logFootnote, state: "paired",
                                         open: openLogForProof)
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        openLog(in: app)
        XCTAssertFalse(app.staticTexts["暂无访问记录"].exists, "The demo log is empty")
        try audit(app, named: "external tools log", proofs: proofs)
    }

    func testPhoneLinkEmptyLogPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools empty log", PhoneLinkElement.emptyLog, state: nil,
                                         open: openLogForProof)
        let app = try launchPhoneLink(state: nil)
        defer { app.terminate() }
        openLog(in: app)
        XCTAssertTrue(app.staticTexts["暂无访问记录"].waitForExistence(timeout: 10), "The log is not empty")
        try audit(app, named: "external tools empty log", proofs: proofs)
    }

    func testPhoneLinkClearLogAlertPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools clear log dialog", PhoneLinkElement.clearLogDialog,
                                         state: "paired", reference: PhoneLinkElement.reference) { app in
            self.openLogForProof(app)
            self.askToClear(app)
        }
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        openLog(in: app)
        askToClear(app)
        try audit(app, named: "external tools clear log dialog", proofs: proofs)
    }

    func testPhoneLinkPairingDialogPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools pairing dialog", PhoneLinkElement.pairingDialog,
                                         state: "pairing", reference: PhoneLinkElement.reference) { app in
            XCTAssertTrue(app.buttons["pairing.confirm.pair"].waitForExistence(timeout: 30), "No pairing to confirm")
        }
        let app = try launchPhoneLink(state: "pairing")
        defer { app.terminate() }
        XCTAssertTrue(app.buttons["pairing.confirm.pair"].waitForExistence(timeout: 30), "No pairing to confirm")
        XCTAssertTrue(app.buttons["pairing.confirm.cancel"].exists, "The pairing cannot be declined")
        try audit(app, named: "external tools pairing dialog", proofs: proofs)
    }

    func testPhoneLinkRemovalAlertPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "external tools removal dialog", PhoneLinkElement.removalDialog,
                                         state: "paired", reference: PhoneLinkElement.reference) { app in
            self.waitForPairedComputersForProof(app)
            let more = app.buttons["电脑“MacBook Pro”的更多操作"]
            self.revealForProof(more, in: app)
            self.askToRemove(more, in: app)
        }
        let app = try launchPhoneLink(state: "paired")
        defer { app.terminate() }
        waitForPairedComputers(in: app)
        let more = app.buttons["电脑“MacBook Pro”的更多操作"]
        for _ in 0..<5 where !more.isHittable { app.swipeUp() }
        askToRemove(more, in: app)
        try audit(app, named: "external tools removal dialog", proofs: proofs)
    }

    func testPhoneLinkConfirmationPassesAccessibilityAudit() throws {
        let proofs = try phoneLinkProofs(forPage: "computer action confirmation", PhoneLinkElement.confirmation,
                                         state: "confirm", reference: PhoneLinkElement.reference) { app in
            XCTAssertTrue(app.buttons["computer.confirm.allow"].waitForExistence(timeout: 30), "No confirmation")
        }
        let app = try launchPhoneLink(state: "confirm")
        defer { app.terminate() }
        let allow = app.buttons["computer.confirm.allow"]
        XCTAssertTrue(allow.waitForExistence(timeout: 30), "No confirmation")
        // 允许 arms a moment after the question appears; audit the dialog as the user reads it.
        let armed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == YES"), object: allow)
        XCTAssertEqual(XCTWaiter.wait(for: [armed], timeout: 10), .completed, "允许 never became available")
        try audit(app, named: "computer action confirmation", proofs: proofs)
    }

    /// The page, opened at launch. A confirmation or a dialog may cover it, so the launch waits for the app's window
    /// content rather than the tab bar.
    private func launchPhoneLink(state: String?, extraArguments: [String] = []) throws -> XCUIApplication {
        let app = try AppLaunch.make(mode: "proxy", page: "settings")
        app.launchArguments += ["-AnixOpsSettingsPage", "computers"] + extraArguments
        if let state {
            app.launchArguments += ["-AnixOpsDemoPhoneLink", state]
        }
        app.launch()
        let enabled = app.descendants(matching: .any).matching(identifier: "settings.mcp.enabled").firstMatch
        let question = app.buttons["computer.confirm.allow"]
        let pairing = app.buttons["pairing.confirm.pair"]
        let shown = { enabled.exists || question.exists || pairing.exists }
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

    private func askToRemove(_ more: XCUIElement, in app: XCUIApplication) {
        XCTAssertTrue(more.isHittable, "No actions of a paired computer")
        more.tap()
        let remove = app.buttons["移除电脑"]
        XCTAssertTrue(remove.waitForExistence(timeout: 10), "No removal action")
        remove.tap()
        XCTAssertTrue(app.buttons["phonelink.removal.confirm"].waitForExistence(timeout: 10), "Removal must ask first")
        XCTAssertTrue(app.buttons["phonelink.removal.cancel"].exists, "The removal cannot be declined")
    }

    private func askToClear(_ app: XCUIApplication) {
        app.buttons["清除记录"].firstMatch.tap()
        XCTAssertTrue(app.buttons["phonelink.clear-log.confirm"].waitForExistence(timeout: 10), "Clearing must ask first")
        XCTAssertTrue(app.buttons["phonelink.clear-log.cancel"].exists, "The clearing cannot be declined")
    }
}

/// The same-run proofs of the registered elements (`PhoneLinkElement`).
extension EntryInvariantTests {
    /// What the two launches of a set of page elements measured, shared by the tests of this run that audit the same
    /// state (the top and the end of a page; the reference of the dialogs).
    private static var measured: [String: [[PhoneLinkSample]]] = [:]

    private func measureOnce(_ elements: [PhoneLinkElement], state: String?) throws -> [[PhoneLinkSample]] {
        let key = ([state ?? "off"] + elements.map(\.identifier)).joined(separator: "|")
        if let samples = Self.measured[key] {
            return samples
        }
        let samples = try measure(elements, state: state, open: nil)
        Self.measured[key] = samples
        return samples
    }

    /// Measures `elements` (top to bottom) by default and at AX3, in the audit's demo state. `open` brings the app
    /// to a sheet, an alert or a sub-page; without it the elements are scrolled to on the external tools page.
    /// `reference` is measured on that page, with everything off, in two launches of its own.
    private func phoneLinkProofs(forPage page: String, _ elements: [PhoneLinkElement], state: String?,
                                 reference: PhoneLinkElement? = nil,
                                 open: ((XCUIApplication) -> Void)? = nil) throws -> [DynamicTypeProof] {
        let referenceSamples = try reference.map { try measureOnce([$0], state: nil) }
        let samples = try open.map { try measure(elements, state: state, open: $0) }
            ?? measureOnce(elements, state: state)
        return elements.enumerated().map { index, element -> DynamicTypeProof in
            let normal = samples[0][index]
            let large = samples[1][index]
            let referenceFound = referenceSamples.map { $0[0][0].found && $0[1][0].found } ?? true
            let proof = DynamicTypeProof(
                page: page, identifier: element.identifier, found: normal.found && large.found && referenceFound,
                labelUnchanged: normal.label == large.label && normal.label == element.label,
                defaultHeight: normal.frame.height, ax3Height: large.frame.height,
                defaultWidth: normal.frame.width, ax3Width: large.frame.width,
                referenceDefaultHeight: referenceSamples?[0][0].frame.height ?? 0,
                referenceAx3Height: referenceSamples?[1][0].frame.height ?? 0,
                issues: element.issues, mayBeAbsent: element.issues, fullLabel: element.label,
                ax3Label: large.label, ax3Frame: large.frame, window: large.window, top: large.top,
                bottom: large.bottom, matchLabel: element.sharedIdentifier ? element.label : nil,
                inControl: element.inControl
            )
            print("DT-PROOF page=\(page) id=\(element.identifier) default=\(proof.defaultHeight) ax3=\(proof.ax3Height) "
                + "ratio=\(proof.ratio) widthRatio=\(proof.widthRatio) referenceRatio=\(proof.referenceRatio) "
                + "found=\(proof.found) passed=\(element.issues.map { "\($0.rawValue)=\(proof.passed($0))" })")
            print("DT-PROOF-NODE page=\(page) id=\(element.identifier) labels=\([normal.label, large.label]) "
                + "frame=\(large.frame) window=\(large.window) top=\(large.top) bottom=\(large.bottom)")
            return proof
        }
    }

    /// One launch by default and one at AX3; the result is indexed by size, then by element.
    private func measure(_ elements: [PhoneLinkElement], state: String?,
                         open: ((XCUIApplication) -> Void)?) throws -> [[PhoneLinkSample]] {
        let sizes: [[String]] = [[], ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"]]
        return try sizes.map { arguments -> [PhoneLinkSample] in
            let app = try launchPhoneLink(state: state, extraArguments: arguments)
            defer { app.terminate() }
            if let open {
                open(app)
            } else if state != nil {
                waitForPairedComputersForProof(app)
                // Back to the top: the rows scrolled past are no longer built, and the reveal below only goes down
                // to a row it cannot see.
                for _ in 0..<6 { app.swipeDown() }
            }
            return elements.map { element -> PhoneLinkSample in
                let query = app.descendants(matching: .any).matching(identifier: element.inControl ?? element.identifier)
                let texts = element.inControl == nil ? query : query.staticTexts
                let node = texts.matching(NSPredicate(format: "label == %@", element.label)).firstMatch
                if open == nil {
                    revealForProof(node, in: app)
                } else {
                    _ = node.waitForExistence(timeout: 10)
                }
                var sample = PhoneLinkSample()
                guard node.exists else {
                    return sample
                }
                sample.found = true
                sample.label = node.label
                sample.frame = node.frame
                sample.window = app.windows.firstMatch.frame
                // A dialog lies above the app's bars; a page lies between them.
                let bars = element.inDialog ? (top: sample.window.minY, bottom: sample.window.maxY) : freeArea(of: app)
                sample.top = bars.top
                sample.bottom = bars.bottom
                return sample
            }
        }
    }

    private func freeArea(of app: XCUIApplication) -> (top: CGFloat, bottom: CGFloat) {
        let window = app.windows.firstMatch.frame
        let navigationBar = app.navigationBars.firstMatch
        let tabBar = app.tabBars.firstMatch
        return (navigationBar.exists ? navigationBar.frame.maxY : window.minY,
                tabBar.exists ? tabBar.frame.minY : window.maxY)
    }

    /// Drags the page until the element is whole between the bars. Short drags, not flings: the text is large and the
    /// list is lazy, so a swipe can pass a row by. An element that never shows stays unfound and its proof fails.
    private func revealForProof(_ element: XCUIElement, in app: XCUIApplication) {
        for _ in 0..<40 {
            let area = freeArea(of: app)
            let exists = element.exists
            if exists, element.frame.minY >= area.top, element.frame.maxY <= area.bottom {
                return
            }
            let back = exists && element.frame.minY < area.top
            let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: back ? 0.45 : 0.65))
            let end = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: back ? 0.65 : 0.45))
            start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .slow, thenHoldForDuration: 0.2)
        }
    }

    /// As `waitForPairedComputers`, by the read switch: at AX3 the content picker is not built yet.
    private func waitForPairedComputersForProof(_ app: XCUIApplication) {
        let read = app.descendants(matching: .any).matching(identifier: "settings.mcp.read").firstMatch
        revealForProof(read, in: app)
        let on = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", "1"), object: read)
        XCTAssertEqual(XCTWaiter.wait(for: [on], timeout: 30), .completed, "The demo computers were not paired")
    }

    /// The access log, opened from the end of the page at whatever text size.
    private func openLogForProof(_ app: XCUIApplication) {
        // With computers paired the log has entries only once the demo is set up.
        if app.launchArguments.contains("-AnixOpsDemoPhoneLink") {
            waitForPairedComputersForProof(app)
        }
        let log = app.descendants(matching: .any).matching(identifier: "settings.mcp.log").firstMatch
        revealForProof(log, in: app)
        XCTAssertTrue(log.exists, "No access log row")
        log.tap()
        XCTAssertTrue(app.navigationBars["访问记录"].waitForExistence(timeout: 10), "The log did not open")
    }
}
