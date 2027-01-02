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
    /// `extensions` is the 扩展 segment of the 规则 tab, `mesh` the 组网 tab.
    private static let proxyPages = ["home", "proxies", "mesh", "rules", "extensions", "settings"]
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

    /// Proxy mode's tabs: 概览 · 代理 · 组网 · 规则 · 设置; the extensions are a segment of 规则, not a tab.
    func testProxyModeTabs() throws {
        let app = try launch(mode: "proxy", page: "home")
        for tab in ["概览", "代理", "组网", "规则", "设置"] {
            XCTAssertTrue(app.tabBars.buttons[tab].waitForExistence(timeout: 10), "no \(tab) tab")
        }
        XCTAssertFalse(app.tabBars.buttons["扩展"].exists, "the extensions are still a tab")
        app.tabBars.buttons["规则"].tap()
        XCTAssertTrue(app.buttons["扩展"].waitForExistence(timeout: 10), "规则 has no 扩展 segment")
        app.buttons["扩展"].tap()
        XCTAssertTrue(elements("extensions.plugin_import", in: app).firstMatch.waitForExistence(timeout: 10),
                      "the 扩展 segment shows no extensions")
        app.terminate()
    }

    /// 抓包记录 is one tap from the overview in proxy mode and shows on debug mode's request list (#854).
    func testCaptureRecordsEntry() throws {
        for (mode, page) in [("proxy", "home"), ("debug", "requests")] {
            let app = try launch(mode: mode, page: page)
            let entry = elements("capture.records_entry", in: app).firstMatch
            XCTAssertTrue(entry.waitForExistence(timeout: 10), "\(mode) \(page) has no capture records entry")
            entry.tap()
            XCTAssertTrue(elements("capture.records_toggle", in: app).firstMatch.waitForExistence(timeout: 10),
                          "\(mode): the capture records page has no capture switch")
            app.terminate()
        }
    }

    /// The activity page with the tunnel off and a saved last session (the `activity-last-session` picture): its two
    /// cards are there, and the connection switch is still the one entry (docs/ui-ux.md, 入口不变量).
    func testLastSessionCardsShowWhileDisconnected() throws {
        let app = try AppLaunch.make(mode: "proxy", page: "home", session: "last-session")
        app.launchArguments += ["-home-dashboard-layout", "speed,usage,top_hosts,connections,latency,recent"]
        app.launch()
        XCTAssertTrue(app.tabBars.firstMatch.waitForExistence(timeout: 30), "the tab bar never appeared")
        assertOne("connect-switch", in: app, on: "proxy home (last session)")
        assertOne("activity.card.lastSession", in: app, on: "proxy home (last session)")
        assertOne("activity.card.lastSessionHosts", in: app, on: "proxy home (last session)")
        app.terminate()
    }

    /// A language the app is not translated into reads English, as on every client (docs/ui-ux.md, 界面语言), not
    /// the Chinese the catalog is written in (finding ux-i18n-a11y-06).
    func testAnUntranslatedLanguageReadsEnglish() throws {
        let app = try launch(mode: "proxy", page: "home", language: "(ja)")
        XCTAssertTrue(app.tabBars.buttons["Rules"].waitForExistence(timeout: 10), "ja: the Rules tab is not in English")
        XCTAssertFalse(app.tabBars.buttons["规则"].exists, "ja: the tab bar fell back to Chinese")
        app.terminate()
    }

    /// The demo simulates removal without writing VPN preferences.
    func testRemovingVPNConfigurationRequiresConfirmation() throws {
        let app = try launch(mode: "proxy", page: "settings", language: "(en)")
        defer { app.terminate() }
        let advanced = elements("settings.tab.advanced", in: app).firstMatch
        let menu = elements("settings.vpn_configuration_actions", in: app).firstMatch
        let alert = app.alerts.firstMatch

        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 10))
        for _ in 0..<5 where !advanced.isHittable { app.swipeUp() }
        XCTAssertTrue(advanced.isHittable, "No Advanced page in Settings")
        advanced.tap()
        XCTAssertTrue(app.navigationBars["Advanced"].waitForExistence(timeout: 5))
        for _ in 0..<3 where !menu.isHittable { app.swipeUp() }
        XCTAssertTrue(menu.isHittable, "No VPN configuration actions in Advanced settings")

        func openConfirmation() {
            menu.tap()
            let remove = app.descendants(matching: .any).matching(NSPredicate(
                format: "identifier == %@ OR label == %@",
                "settings.remove_vpn_configuration", "Remove VPN configuration"
            )).firstMatch
            XCTAssertTrue(remove.waitForExistence(timeout: 5), "No VPN removal action")
            remove.tap()
            XCTAssertTrue(alert.waitForExistence(timeout: 5), "Removal must ask for confirmation")
            XCTAssertTrue(alert.staticTexts["Remove VPN configuration?"].exists)
        }

        func alertButton(_ identifier: String, label: String) -> XCUIElement {
            alert.buttons.matching(NSPredicate(format: "identifier == %@ OR label == %@", identifier, label)).firstMatch
        }

        openConfirmation()
        alertButton("settings.remove_vpn_configuration.cancel", label: "Cancel").tap()
        let menuReady = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hittable == YES"), object: menu)
        XCTAssertEqual(XCTWaiter.wait(for: [menuReady], timeout: 5), .completed, "Cancelling must keep the configuration")

        openConfirmation()
        alertButton("settings.remove_vpn_configuration.confirm", label: "Remove").tap()
        let removed = app.descendants(matching: .any).matching(NSPredicate(
            format: "identifier == %@ OR label CONTAINS %@ OR value == %@",
            "settings.remove_vpn_configuration.removed", "Removed from system", "Removed from system"
        )).firstMatch
        XCTAssertTrue(removed.waitForExistence(timeout: 5), "The demo should show the configuration was removed")
        XCTAssertFalse(menu.exists)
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
        // The registered exemptions of this page (docs/ui-ux.md) are bound to proofs taken in this same run.
        let proofs = try measureProofs(forPage: Self.policyViewport)
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        _ = revealMeshRow("mesh-path-policy", in: app, centred: true)
        try audit(app, named: Self.policyViewport, proofs: proofs)
    }

    func testPhoneMeshCustomPathViewportPassesAccessibilityAudit() throws {
        // The registered exemptions (docs/ui-ux.md) are bound to proofs taken in this same run, before the audit.
        let proofs = try measureProofs(forPage: Self.customPathsViewport)
        let app = try launchMeshPathsDemo()
        defer { app.terminate() }
        _ = revealMeshRow("mesh-custom-path-p-1", in: app, centred: true)
        // The add row is the last row of the list: a centring drag only overscrolls it and the list springs back
        // while the audit runs, so it is revealed without centring and then left to settle (`revealMeshElement`).
        let add = revealMeshRow("mesh-path-add", in: app)
        print("AUDIT-PRE custom paths viewport id=mesh-path-add frame=\(add.frame)")
        try audit(app, named: Self.customPathsViewport, proofs: proofs)
    }

    func testPhoneMeshAddPathSheetPassesAccessibilityAudit() throws {
        // The 44 pt floor hides the text's default height; the proof launches drop the floor so the measured height is
        // the text's (user decision card 2026-12-08 19:55 London). The audit launch below stays without it.
        let proofs = try measureProofs(forPage: Self.addPathSheet, open: openAddPathSheet,
                                       extraArguments: ["-AnixOpsProofNoMinHeight", "YES"])
        // The page under the sheet leaves out its header: the policy and custom paths viewport audits cover it. A header-less
        // custom paths page left the search field resting at 9.7 pt high ("Hit area is too small", jobs 148627224856,
        // 148656052175), so that audit keeps the header; here the page is under the sheet.
        let app = try launchMeshPathsDemo(extraArguments: Self.auditSkipsHeader)
        defer { app.terminate() }
        openAddPathSheet(app)
        try audit(app, named: Self.addPathSheet, proofs: proofs)
    }

    /// Opens the add path sheet of the paths demo: the add row, the sheet's navigation bar and its first button.
    private func openAddPathSheet(_ app: XCUIApplication) {
        revealMeshRow("mesh-path-add", in: app).tap()
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["添加途经点"].waitForExistence(timeout: 10), "The add path sheet did not open")
    }

    /// Positive proof that the paths page really follows Dynamic Type: at an accessibility size the three section
    /// headers and the add row grow (by at least half), say the same thing, and stay whole between the bars. The audit
    /// cases above only report what is wrong; this one shows the text is scaled and still visible.
    ///
    /// FORENSIC (#470): every measurement is recorded and printed (`DT-MEASURE`) before any assertion runs, with one
    /// screenshot per size, so a failure still carries all the evidence. The raw values are UIKit's
    /// `UIContentSizeCategory` strings: AX1 = ...AccessibilityM, AX3 = ...AccessibilityXL, AX5 = ...AccessibilityXXXL.
    func testPhoneMeshPathsTextGrowsWithDynamicType() throws {
        struct Sample { var size: String; var element: String; var label: String; var frame: CGRect; var found: Bool }
        struct Bars { var window: CGRect; var top: CGFloat; var bottom: CGFloat }
        let sizes: [(name: String, args: [String])] = [
            ("default", []),
            ("AX1", ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityM"]),
            ("AX3", ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"]),
            ("AX5", ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]),
        ]
        let headers = ["默认选路", "跨区链路", "自定义路径"]
        var samples: [Sample] = []
        var bars: [String: Bars] = [:]
        for (size, args) in sizes {
            let app = try launchMeshPathsDemo(extraArguments: args)
            for header in headers {
                // By label: the custom paths header carries the identifier mesh-paths-header, so the subscript would miss it.
                let element = app.staticTexts.matching(NSPredicate(format: "label == %@", header)).firstMatch
                revealMeshElement(element, named: header, in: app, centred: true, requireHittable: false)
                let found = element.exists
                let sample = Sample(size: size, element: header, label: found ? element.label : "", frame: found ? element.frame : .zero, found: found)
                samples.append(sample)
                print("DT-MEASURE size=\(size) element=\(header) height=\(sample.frame.height) frame=\(sample.frame) label=\(sample.label) found=\(found)")
            }
            let add = revealMeshRow("mesh-path-add", in: app, centred: true)
            // The text of the button when it is exposed as its own element, the button itself otherwise.
            let text = add.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "添加自定义路径")).firstMatch
            let target = text.exists ? text : add
            let addSample = Sample(size: size, element: "添加自定义路径", label: target.exists ? target.label : "", frame: target.exists ? target.frame : .zero, found: target.exists)
            samples.append(addSample)
            print("DT-MEASURE size=\(size) element=添加自定义路径 height=\(addSample.frame.height) frame=\(addSample.frame) label=\(addSample.label) found=\(addSample.found)")
            let window = app.windows.firstMatch.frame
            let top = app.navigationBars.firstMatch.exists ? app.navigationBars.firstMatch.frame.maxY : window.minY
            let bottom = app.tabBars.firstMatch.exists ? app.tabBars.firstMatch.frame.minY : window.maxY
            bars[size] = Bars(window: window, top: top, bottom: bottom)
            let shot = XCTAttachment(screenshot: app.screenshot())
            shot.name = "dt-\(size)"
            shot.lifetime = .keepAlways
            self.add(shot)
            app.terminate()
        }
        // Assertions only after all the evidence is recorded.
        func sample(_ size: String, _ element: String) -> Sample? {
            samples.first { $0.size == size && $0.element == element }
        }
        for element in headers + ["添加自定义路径"] {
            for size in sizes.map(\.name) {
                let s = sample(size, element)
                XCTAssertEqual(s?.found, true, "\(size): 找不到「\(element)」")
                XCTAssertTrue(s?.label.contains(element) ?? false, "\(size): 「\(element)」文字变了: \(s?.label ?? "-")")
            }
            if let normal = sample("default", element), let large = sample("AX3", element) {
                XCTAssertGreaterThanOrEqual(large.frame.height, normal.frame.height * 1.5,
                                            "「\(element)」没有随字号放大: 默认 \(normal.frame.height) AX3 \(large.frame.height)")
                if let b = bars["AX3"] {
                    let name = "「\(element)」"
                    XCTAssertTrue(b.window.contains(large.frame), "AX3: \(name) 不在窗口内 frame=\(large.frame) window=\(b.window)")
                    XCTAssertGreaterThanOrEqual(large.frame.minY, b.top, "AX3: \(name) 顶部压到导航栏 frame=\(large.frame) navbarMaxY=\(b.top)")
                    XCTAssertLessThanOrEqual(large.frame.maxY, b.bottom, "AX3: \(name) 底部压到标签栏/窗口底 frame=\(large.frame) bottom=\(b.bottom)")
                }
            }
        }
    }

    /// The one audit of the iOS gate (docs/ui-ux.md, iOS 无障碍审计门禁). Every audit type runs except `.contrast`,
    /// which the static colour-token check (`ui_contrast.py`) owns. The one thing dropped is the Dynamic Type issue of
    /// a navigation-bar button, which the system draws at its own size and the app cannot scale; it is dropped only
    /// by the identity of the element and only after the button is proved usable. Anything else, including any other
    /// issue on that button, a Dynamic Type issue on a content button and any issue without an element, fails.
    ///
    /// The registered exemptions besides that (`Self.registrations`, docs/ui-ux.md): the Dynamic Type issue of the
    /// element with a registered identifier on a registered page, only when its proof (`proofs`, measured in this run)
    /// passed, and exactly once per registration. Zero means the system stopped reporting it: the registration must be
    /// deleted.
    /// Also used by `PhoneLinkAuditTests.swift`.
    func audit(_ app: XCUIApplication, named name: String, proofs: [DynamicTypeProof] = []) throws {
        // Every issue of the page is reported, not only the first: with `continueAfterFailure` off, the first issue
        // that is not filtered ends the test inside the audit, and each further one costs another nightly run.
        let stopsAtFailure = !continueAfterFailure
        continueAfterFailure = true
        defer { continueAfterFailure = !stopsAtFailure }
        var navigationBarButtons: [XCUIElement] = []
        var provenIssues: [String: Int] = [:]
        try XCTContext.runActivity(named: "Audit: \(name)") { activity in
            // The handler decides every issue: fail, filter (navigation-bar button, proven registration) and count.
            var firstIssue: Double?
            let handle: (XCUIAccessibilityAuditIssue) -> Bool = { issue in
                if firstIssue == nil {
                    firstIssue = Date().timeIntervalSince1970
                }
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
                if let kind = RegisteredIssue(issue.auditType),
                   let proof = proofs.first(where: {
                       $0.page == name && $0.covers(kind) && $0.passed(kind) && $0.isProof(of: element)
                   }) {
                    provenIssues["\(proof.identifier)|\(kind.rawValue)", default: 0] += 1
                    print("AUDIT-DYNAMICTYPE-PROVEN page=\(name) id=\(proof.identifier) issue=\(kind.rawValue) "
                        + "heightRatio=\(proof.ratio) default=\(proof.defaultHeight) ax3=\(proof.ax3Height) "
                        + "ax3Frame=\(proof.ax3Frame) ax3Label=\(proof.ax3Label)")
                    return true
                }
                guard issue.auditType == .dynamicType, Self.isNavigationBarButton(element) else {
                    return false
                }
                navigationBarButtons.append(element)
                return true
            }
            // One call of every type except `.contrast`. PR #541 split it into a dynamicType pass and a rest pass; that
            // did not remove the Code=-56 timeouts (the dynamicType pass alone took 15.6 s and timed out, job
            // 147384698983) and it made the second pass report issues without their element: the first pass's handler
            // queries the app (window, bars, identifier, debugDescription) before the second audit starts, the same
            // effect as the pre-audit queries of PR #538 (job 146783262811). Element-less "Text clipped" on the custom
            // paths viewport in jobs 147189302697 and 147431133624, both in the rest pass after the dynamicType pass had
            // reported issues. One call again, as before #541; the timing line stays.
            //
            // Code=-56 ("Audit failed to complete in time") is the system's own deadline (about 15 s) on hosted
            // macos-26: the audit takes 7-17 s here, following the runner's speed, and six probes found no app-side
            // cause (docs/ui-ux.md). User decision card 2026-12-09 (evening, London): on -56 only, with no issue
            // reported yet (`firstIssue` stays nil, so an issue in any attempt ends the retries), the audit runs again,
            // at most two re-audits (three attempts in all). Any reported issue fails as always; a third -56 fails.
            let maxAttempts = 3
            for attempt in 1...maxAttempts {
                let passStart = Date().timeIntervalSince1970
                var failure: Error?
                do {
                    try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast), handle)
                } catch {
                    failure = error
                }
                print("AUDIT-TIMING page=\(name) pass=all attempt=\(attempt) start=\(passStart) "
                    + "firstIssue=\(firstIssue.map { "\($0)" } ?? "-") end=\(Date().timeIntervalSince1970)")
                guard let failure else {
                    break
                }
                let code = failure as NSError
                if attempt < maxAttempts, firstIssue == nil, code.domain == "com.apple.xcode.xctest.accessibilityAudit", code.code == -56 {
                    print("AUDIT-RETRY-56 page=\(name): the system audit timed out before reporting anything; running it again (attempt \(attempt + 1) of \(maxAttempts))")
                    // The timed-out audit keeps running inside testmanagerd after XCTest gives up on it. Starting the
                    // next one at once made testmanagerd abort (job 148790544054: SIGABRT, NSDictionary nil value in
                    // AXMAXElementDetectorNode _screenEquivalenceToken, the element-detection pass, 30 s into the
                    // re-audit), which restarts the whole test run. Let the abandoned scan finish first: one full
                    // deadline of idle time, with no queries of the app.
                    let settle = expectation(description: "abandoned audit settles")
                    settle.isInverted = true
                    self.wait(for: [settle], timeout: 15)
                    continue
                }
                throw failure
            }
            // Diagnostics only after the audit: queries or snapshots taken before an audit changed its results
            // (PR #538 first run, job 146783262811).
            let after = XCTAttachment(screenshot: app.screenshot())
            after.name = "audit-after-\(name)"
            after.lifetime = .keepAlways
            activity.add(after)
        }
        // Evidence only, never a decision, and only AFTER the audit: is each registered element on screen. Taken before
        // the audit (query plus `debugDescription` snapshot, PR #538 first run, job 146783262811) the audit reported the
        // custom paths Dynamic Type issue without its element, which no registration can match; no earlier run did.
        for proof in proofs where proof.page == name {
            let probe = app.descendants(matching: .any).matching(identifier: proof.identifier).firstMatch
            print("AUDIT-POST page=\(name) id=\(proof.identifier) exists=\(probe.exists) "
                + "frame=\(probe.exists ? probe.frame : .null) hittable=\(probe.exists ? probe.isHittable : false)")
        }
        // Prove usable before filtering: each dropped button exists, can be hit and says what it is.
        for button in navigationBarButtons {
            XCTAssertTrue(button.exists, "Navigation bar button vanished: \(name)")
            XCTAssertTrue(button.isHittable, "Navigation bar button not hittable: \(button.label)")
            XCTAssertFalse(button.label.isEmpty, "Navigation bar button without a label: \(button.debugDescription)")
            print("AUDIT-NAVBAR-DYNAMICTYPE \(button.label)")
        }
        for proof in proofs {
            for kind in proof.issues {
                // A registration is only valid with a passing proof from this same run, whether or not the audit
                // reported the issue: a failed proof or a missing element fails the run.
                if !proof.found || !proof.passed(kind) {
                    XCTFail("\(name): 登记的证明未通过（无论审计是否报告）：page=\(proof.page) id=\(proof.identifier) type=\(kind.rawValue) "
                        + "found=\(proof.found) labelUnchanged=\(proof.labelUnchanged) default=\(proof.defaultHeight) ax3=\(proof.ax3Height) "
                        + "heightRatio=\(proof.ratio) widthRatio=\(proof.widthRatio) referenceRatio=\(proof.referenceRatio) "
                        + "ax3Frame=\(proof.ax3Frame) window=\(proof.window)")
                    continue
                }
                // Exactly the registered count unless the entry may be absent: more than one always fails.
                let count = provenIssues["\(proof.identifier)|\(kind.rawValue)", default: 0]
                if count == 0 && proof.mayBeAbsent.contains(kind) {
                    print("AUDIT-REGISTERED-NOT-REPORTED page=\(name) id=\(proof.identifier) issue=\(kind.rawValue)")
                } else if count == 0 {
                    XCTFail("\(name): 登记的问题已不再出现，请删除这条登记（docs/ui-ux.md 和审计辅助）：\(proof.identifier) \(kind.rawValue)")
                } else if count > 1 {
                    XCTFail("\(name): \(proof.identifier) \(kind.rawValue) 被报告了 \(count) 次，只登记了 1 次")
                }
            }
        }
    }

    /// Launch flag of the add path sheet audit: the page under the sheet leaves out its header (DEBUG, iOS).
    private static let auditSkipsHeader = ["-AnixOpsAuditSkipMeshHeader", "YES"]

    private static let policyViewport = "Mesh policy viewport"
    private static let customPathsViewport = "custom paths viewport"
    private static let addPathSheet = "add path sheet"

    /// The only audit issue types a registration can cover.
    enum RegisteredIssue: String {
        case dynamicType
        case textClipped

        init?(_ type: XCUIAccessibilityAuditType) {
            switch type {
            case .dynamicType: self = .dynamicType
            case .textClipped: self = .textClipped
            default: return nil
            }
        }
    }

    /// One registered exemption: the listed issue types of the element with this identifier on this audit page.
    struct Registration {
        var page: String
        var identifier: String
        /// The full label of the element: at AX3 it must read exactly this (no truncation).
        var label: String
        var issues: [RegisteredIssue] = [.dynamicType]
        /// Issue types the system audit reports in some runs and not in others for an unchanged layout (user decision
        /// 2026-12-07, docs/ui-ux.md). When reported, the same run's proof must pass, as for every registration; a run
        /// without the report passes too. `mesh-path-add-label` textClipped is listed, and
        /// so is the policy viewport `mesh-region-status-text` dynamicType: user decision 2026-12-07 15:54 (London),
        /// "Allow, proof still required". Job 146725131061 (main b47c3f26, run 47844566751) did not report it while the
        /// same test's AX3 proof passed (height 18 -> 129); job 146662390681 reported it. A count above 1 still fails.
        var mayBeAbsent: [RegisteredIssue] = []
    }

    /// The whole registry (docs/ui-ux.md). Each entry needs a passing proof measured in the same run; nothing else is
    /// ever filtered by identifier.
    private static let registrations: [Registration] = [
        Registration(page: policyViewport, identifier: "mesh-paths-header", label: "自定义路径",
                     mayBeAbsent: [.dynamicType]),
        Registration(page: customPathsViewport, identifier: "mesh-paths-header", label: "自定义路径",
                     mayBeAbsent: [.dynamicType]),
        Registration(page: customPathsViewport, identifier: "mesh-path-add-label", label: "添加自定义路径",
                     issues: [.dynamicType, .textClipped], mayBeAbsent: [.dynamicType, .textClipped]),
        Registration(page: policyViewport, identifier: "mesh-region-status-text", label: "至亚太的延迟持续较低，可申请变更至亚太。",
                     mayBeAbsent: [.dynamicType]),
        Registration(page: policyViewport, identifier: "mesh-notice-text", label: "至中国大陆的跨区链路中断：中国大陆的成员与子网暂不可达。",
                     mayBeAbsent: [.dynamicType]),
        // The custom paths viewport audit sometimes sees the page scrolled back up (main ff9f06c, run 48022505702,
        // job 147335112590: mesh-paths-header at y=770, region status text at y=289 inside the viewport), so these two
        // texts of the policy section can enter that viewport. Per the user's general rule of 2026-12-07 15:54 London
        // they are registered there as may-be-absent, with the same-run AX3 proof.
        Registration(page: customPathsViewport, identifier: "mesh-region-status-text", label: "至亚太的延迟持续较低，可申请变更至亚太。",
                     mayBeAbsent: [.dynamicType]),
        Registration(page: customPathsViewport, identifier: "mesh-notice-text", label: "至中国大陆的跨区链路中断：中国大陆的成员与子网暂不可达。",
                     mayBeAbsent: [.dynamicType]),
        // The add path sheet's bottom 保存 button (`BrandButtonStyle`, `.headline` text style, scales): the same false
        // positive; job 147704578576 (net #590) reported it, four other recent runs did not. Per the user's general
        // rule of 2026-12-07 15:54 London it is registered as may-be-absent, with the same-run AX3 proof.
        Registration(page: addPathSheet, identifier: "mesh-path-save", label: "保存",
                     mayBeAbsent: [.dynamicType]),
    ]

    /// What the same run measured of a registered element: its height by default and at AX3.
    struct DynamicTypeProof {
        var page: String
        var identifier: String
        var found: Bool
        var labelUnchanged: Bool
        var defaultHeight: CGFloat
        var ax3Height: CGFloat
        var defaultWidth: CGFloat = 0
        var ax3Width: CGFloat = 0
        /// Height of a single-line reference text (the `mesh-paths-header` title) in the same two launches; 0 if absent.
        var referenceDefaultHeight: CGFloat = 0
        var referenceAx3Height: CGFloat = 0
        var issues: [RegisteredIssue]
        var mayBeAbsent: [RegisteredIssue] = []
        var fullLabel: String
        var ax3Label: String
        var ax3Frame: CGRect
        var window: CGRect
        var top: CGFloat
        var bottom: CGFloat
        /// Set when the identifier is shared with other elements (a picker's rows): the label must match too.
        var matchLabel: String? = nil
        /// The identifier of the control (switch, row button) the text is a child of, for a text without an identifier
        /// of its own: matched by its full label, as that child text or as the control. `identifier` then only names
        /// the registration.
        var inControl: String? = nil
        func isProof(of element: XCUIElement) -> Bool {
            if let inControl {
                return element.label == fullLabel
                    && (element.identifier == inControl || element.identifier.isEmpty && element.elementType == .staticText)
            }
            return !element.identifier.isEmpty && element.identifier == identifier
                && (matchLabel == nil || element.label == matchLabel)
        }
        var ratio: CGFloat { defaultHeight > 0 ? ax3Height / defaultHeight : 0 }
        var widthRatio: CGFloat { defaultWidth > 0 ? ax3Width / defaultWidth : 0 }
        var referenceRatio: CGFloat { referenceDefaultHeight > 0 ? referenceAx3Height / referenceDefaultHeight : 0 }
        func covers(_ kind: RegisteredIssue) -> Bool { issues.contains(kind) }
        /// dynamicType: the element grows to at least 1.5 times at AX3 with its text unchanged.
        ///
        /// textClipped additionally proves the text is drawn in full. The accessibility label is the whole string even
        /// when the drawing is truncated, so it proves nothing; only frames do. Text that is not truncated scales with
        /// the type size, truncated text does not. Pass if either:
        ///  (a) single line, scaled fully: widthRatio >= 0.85 * heightRatio (a truncated "..." line is capped by the
        ///      row width, so its width cannot follow the height), or
        ///  (b) wrapped: heightRatio >= 1.8 * the height ratio of a single-line reference text (same run, same text
        ///      style scale), i.e. more than one line's worth of growth, with the right edge inside the window.
        /// In both cases the frame must also lie inside the window, below the navigation bar, above the tab bar.
        func passed(_ kind: RegisteredIssue) -> Bool {
            guard covers(kind), found, labelUnchanged, ratio >= 1.5 else {
                return false
            }
            switch kind {
            case .dynamicType:
                return true
            case .textClipped:
                let singleLine = widthRatio >= 0.85 * ratio
                let wrapped = referenceRatio > 0 && ratio >= 1.8 * referenceRatio && ax3Frame.maxX <= window.maxX
                return (singleLine || wrapped)
                    && window.contains(ax3Frame) && ax3Frame.minY >= top && ax3Frame.maxY <= bottom
            }
        }
    }

    /// Identifiers of the paths page from top to bottom. `revealMeshElement` only scrolls up to a row that is already
    /// built (the lazy list has not built rows above the viewport), so one launch must measure from the top down.
    private static let pageOrder = ["mesh-region-status-text", "mesh-notice-text", "mesh-paths-header", "mesh-path-add-label",
        // The add path sheet's own button (page `addPathSheet`); the sheet is measured without revealing.
        "mesh-path-save"]

    /// Measures every registration of the page. Each size (default and AX3,
    /// `UICTContentSizeCategoryAccessibilityXL`) is launched once per page and every registered element is revealed and
    /// measured in that launch (before: one launch pair per element, up to 8 launches; the entry job hit its 40-minute
    /// limit, job 147625040516). The registrations are measured top to bottom in `pageOrder`, so each element is below
    /// the previous one. With `open` (a sheet), the app is brought to the sheet after launch and the elements are not
    /// revealed (they sit below the tab bar's frame, in the sheet's safe-area inset): they must exist there.
    private func measureProofs(forPage page: String, open: ((XCUIApplication) -> Void)? = nil,
                               extraArguments: [String] = []) throws -> [DynamicTypeProof] {
        /// Measurements of one registration, accumulated across the two launches.
        struct Measurement {
            var heights: [CGFloat] = []
            var widths: [CGFloat] = []
            var referenceHeights: [CGFloat] = []
            var labels: [String] = []
            var found = true
            var ax3Frame = CGRect.null
            var window = CGRect.null
            var top: CGFloat = 0
            var bottom: CGFloat = 0
        }
        let pageRegistrations = Self.registrations.filter { $0.page == page }
        let unknown = pageRegistrations.map(\.identifier).filter { !Self.pageOrder.contains($0) }
        XCTAssert(unknown.isEmpty, "Identifiers missing from pageOrder (add them in their top-to-bottom position): \(unknown)")
        // Stable sort by position on the page; unknown identifiers go last, in registry order.
        let registrations = pageRegistrations.enumerated().sorted { lhs, rhs in
            let l = Self.pageOrder.firstIndex(of: lhs.element.identifier) ?? Self.pageOrder.count
            let r = Self.pageOrder.firstIndex(of: rhs.element.identifier) ?? Self.pageOrder.count
            return l != r ? l < r : lhs.offset < rhs.offset
        }.map(\.element)
        var measurements = Array(repeating: Measurement(), count: registrations.count)
        let sizes: [[String]] = [[], ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL"]]
        for args in sizes {
            let app = try launchMeshPathsDemo(extraArguments: args + extraArguments)
            open?(app)
            for (index, registration) in registrations.enumerated() {
                let element = app.descendants(matching: .any).matching(identifier: registration.identifier).firstMatch
                if open != nil {
                    XCTAssertTrue(element.waitForExistence(timeout: 10), "\(registration.identifier) did not appear on \(page)")
                } else {
                    revealMeshElement(element, named: registration.identifier, in: app, centred: true, requireHittable: false)
                }
                measurements[index].found = measurements[index].found && element.exists
                measurements[index].heights.append(element.exists ? element.frame.height : 0)
                measurements[index].widths.append(element.exists ? element.frame.width : 0)
                let reference = app.descendants(matching: .any).matching(identifier: "mesh-paths-header").firstMatch
                measurements[index].referenceHeights.append(reference.exists ? reference.frame.height : 0)
                // A selectable text (`.textSelection`) is exposed as a text view: its words are its value, its label is
                // empty. Read the words from whichever carries them; the comparison below is unchanged.
                let words = !element.exists ? ""
                    : element.label.isEmpty && element.elementType == .textView ? (element.value as? String ?? "") : element.label
                measurements[index].labels.append(words)
                print("DT-PROOF-NODE page=\(page) id=\(registration.identifier) type=\(element.exists ? String(element.elementType.rawValue) : "-") label=\(element.exists ? element.label : "-") value=\(element.exists ? String(describing: element.value ?? "nil") : "-")")
                if !args.isEmpty, element.exists {
                    measurements[index].ax3Frame = element.frame
                    measurements[index].window = app.windows.firstMatch.frame
                    measurements[index].top = app.navigationBars.firstMatch.exists ? app.navigationBars.firstMatch.frame.maxY : 0
                    measurements[index].bottom = app.tabBars.firstMatch.exists
                        ? app.tabBars.firstMatch.frame.minY : measurements[index].window.maxY
                }
            }
            app.terminate()
        }
        var proofs: [DynamicTypeProof] = []
        for (registration, m) in zip(registrations, measurements) {
            let proof = DynamicTypeProof(page: page, identifier: registration.identifier, found: m.found,
                                         labelUnchanged: m.labels[0] == m.labels[1] && m.labels[0].contains(registration.label),
                                         defaultHeight: m.heights[0], ax3Height: m.heights[1],
                                         defaultWidth: m.widths[0], ax3Width: m.widths[1],
                                         referenceDefaultHeight: m.referenceHeights[0], referenceAx3Height: m.referenceHeights[1],
                                         issues: registration.issues, mayBeAbsent: registration.mayBeAbsent,
                                         fullLabel: registration.label, ax3Label: m.labels[1], ax3Frame: m.ax3Frame,
                                         window: m.window, top: m.top, bottom: m.bottom)
            print("DT-PROOF page=\(page) id=\(registration.identifier) default=\(proof.defaultHeight) ax3=\(proof.ax3Height) "
                + "ratio=\(proof.ratio) widthRatio=\(proof.widthRatio) referenceRatio=\(proof.referenceRatio) labels=\(m.labels) frame=\(m.ax3Frame) window=\(m.window) top=\(m.top) bottom=\(m.bottom) "
                + "passed=\(registration.issues.map { "\($0.rawValue)=\(proof.passed($0))" })")
            proofs.append(proof)
        }
        return proofs
    }

    /// Whether the element is a button inside a navigation bar, from the path in its `debugDescription`.
    private static func isNavigationBarButton(_ element: XCUIElement) -> Bool {
        let types = pathTypes(of: element)
        guard types.count >= 2, types.last == "Button" else {
            return false
        }
        return types.dropLast().contains("NavigationBar")
    }

    /// The element types from the application down to the element, from its `debugDescription`; empty without a path.
    private static func pathTypes(of element: XCUIElement) -> [String] {
        let text = element.debugDescription
        guard let start = text.range(of: "Path to element:\n") else {
            return []
        }
        var path = String(text[start.upperBound...])
        if let end = path.range(of: "Query chain") {
            path = String(path[..<end.lowerBound])
        }
        return path.split(separator: "\n").map { line -> String in
            let trimmed = line.trimmingCharacters(in: CharacterSet(charactersIn: " →↳"))
            return (trimmed.split(separator: ",").first.map(String.init) ?? trimmed).components(separatedBy: " (").first ?? trimmed
        }
    }

    /// The paths page of the demo network (`-AnixOpsMeshVariant paths`: links and two custom paths), opened at launch.
    private func launchMeshPathsDemo(extraArguments: [String] = []) throws -> XCUIApplication {
        let app = try AppLaunch.make(mode: "proxy", page: "home")
        app.launchArguments += ["-AnixOpsMesh", "paths", "-AnixOpsMeshVariant", "paths"] + extraArguments
        app.launch()
        return app
    }

    /// Scrolls the row fully into the free area of the page (below the navigation bar, above the floating tab bar) and
    /// returns it. The list is lazy: a row below the fold is not in the accessibility tree until it is scrolled near,
    /// so the page is swiped until the row exists, not waited on. A row half under the tab bar would also fail the
    /// audit's hit area check, which is why "hittable" alone is not enough. A row that never shows fails the case.
    ///
    /// With `centred` the row is then moved to the middle third of the free area. The audit enlarges the text and the
    /// list relayouts; an element left at the bottom edge is pushed out of view and the audit blames whichever
    /// element that was. Only the viewport audits ask for it; a row to tap keeps the plain reveal.
    @discardableResult
    private func revealMeshRow(_ identifier: String, in app: XCUIApplication, centred: Bool = false) -> XCUIElement {
        let row = elements(identifier, in: app).firstMatch
        revealMeshElement(row, named: identifier, in: app, centred: centred)
        return row
    }

    private func revealMeshElement(_ row: XCUIElement, named identifier: String, in app: XCUIApplication, centred: Bool = false,
                                   requireHittable: Bool = true) {
        let tabBar = app.tabBars.firstMatch
        let navigationBar = app.navigationBars.firstMatch
        func area() -> (top: CGFloat, bottom: CGFloat) {
            (navigationBar.exists ? navigationBar.frame.maxY : 0, tabBar.exists ? tabBar.frame.minY : app.frame.maxY)
        }
        func clear() -> Bool {
            // Rows to tap or audit must be hittable. A measured text need not be: a selectable text (`.textSelection`)
            // is exposed as an element that is never hittable, and a proof only needs it whole between the bars.
            guard row.exists, row.isHittable || !requireHittable else {
                return false
            }
            let (top, bottom) = area()
            return row.frame.minY >= top && row.frame.maxY <= bottom
        }
        XCTAssertTrue(app.navigationBars.firstMatch.waitForExistence(timeout: 30), "The Mesh page did not open")
        var swipes = 0
        while !clear(), swipes < 10 {
            // A row above the free area (near the top of the page, as the notice is once the text is large) is
            // brought down; anything else, still below or not yet built by the lazy list, is brought up.
            if row.exists, row.frame.minY < area().top {
                app.swipeDown()
            } else {
                app.swipeUp()
            }
            swipes += 1
        }
        XCTAssertTrue(row.exists, "Missing Mesh row: \(identifier)")
        XCTAssertTrue(clear(), "Mesh row not fully visible: \(identifier) frame=\(row.frame) area=\(area()) hittable=\(row.exists && row.isHittable)")
        // Centred or not, the row is left still: the audit must not start while the list is scrolling or springing back.
        defer { settleMeshElement(row, named: identifier) }
        guard centred else {
            return
        }
        // Short drags (not swipes, which fling) until the row's middle is in the middle third of the free area. A drag
        // moves the content about as far as the finger; at the end of the list the row stops moving and we proceed.
        let window = app.windows.firstMatch.frame
        var steps = 0
        while steps < 8 {
            let (top, bottom) = area()
            let middle = (top + bottom) / 2
            let offset = row.frame.midY - middle
            if abs(offset) <= (bottom - top) / 6 {
                break
            }
            let before = row.frame.midY
            // Content moves up (finger up) when the row is below the middle. At most 150 pt a step.
            let distance = max(-150, min(150, offset))
            let startY = middle + distance / 2
            let endY = middle - distance / 2
            let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: startY / window.height))
            let end = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: endY / window.height))
            start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .slow, thenHoldForDuration: 0.2)
            steps += 1
            if abs(row.frame.midY - before) < 1 {
                break
            }
        }
        XCTAssertTrue(row.exists, "Mesh row lost while centring: \(identifier)")
    }

    /// Waits until the row's frame is the same in two reads 0.4 s apart (at most 12 reads). A row that never settles is
    /// a real failure, not a reason to retry.
    private func settleMeshElement(_ row: XCUIElement, named identifier: String) {
        var frames: [CGRect] = []
        while frames.count < 12 {
            frames.append(row.frame)
            if frames.count >= 2, frames[frames.count - 1] == frames[frames.count - 2] {
                return
            }
            Thread.sleep(forTimeInterval: 0.4)
        }
        XCTFail("\(identifier) still moving: \(frames)")
    }

    private func launch(mode: String, page: String, notice: String? = nil, language: String = "(zh-Hans)", session: String? = nil) throws -> XCUIApplication {
        let app = try AppLaunch.make(mode: mode, page: page, notice: notice, language: language, session: session)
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
