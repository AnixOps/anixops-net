import AppKit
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
        "home", "proxies", "proxies:groups", "rules:mine", "rules:sets", "rules:dns", "rules:tools", "extensions:plugin", "extensions:mappings",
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

    /// The one registered system defect, per page, in exact counts (docs/ui-ux.md, 无障碍审计门禁, rule 7): a focused text
    /// input field makes the audit report one "Parent/Child mismatch" with no element, in a bare SwiftUI app with none
    /// of this app's code. `AuditReproTests` proves each entry and fails when the defect stops reproducing:
    ///   `textFieldPlainStyleFocused`, `secureFieldFocused`, `textFieldRoundedFocusedInSheet` give exactly 1;
    ///   `buttonFocused` and `listFocused` give 0 (a focused button or list is not the cause);
///   `progressLinearNoLabel` gives 1 (a linear determinate ProgressView).
    /// Every page not listed expects 0. The test fails on a count above or below the expected one. Only this issue type
    /// is counted here; a mismatch that names an element, and every other issue, is never registered.
    private static let registeredNoElementMismatches: [String: Int] = [
        "proxy home": 1, // the linear ProgressView of the allowance bar (`progressLinearNoLabel` = 1; hiding it, combining it
        // with its text and a Gauge were tried: hidden 1, combined 1, the Gauge adds an "Unknown role" element)
        "palette": 2, // the focused search field (`textFieldPlainStyleFocused`) and the home page's bar underneath
        "mesh region sheet": 1, // the focused 申请理由 field (`textFieldRoundedFocusedInSheet`)
        "mesh network sheet": 1, // the focused 名称 field (`textFieldRoundedFocusedInSheet`)
        "proxy rules:tools": 1, // the focused 域名或 IP field (`textFieldPlainStyleFocused`): the page is opened by launch
        // argument, so the sidebar never takes focus and AppKit makes the first text field of the Form first responder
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

    /// The overview with nothing configured (`-AnixOpsDemoVariant unconfigured`, screenshot `home-empty-*`): the system
    /// empty state and the status bar's "暂无订阅" line.
    func testEmptyOverviewPassesTheAccessibilityAudit() throws {
        var failures: [String] = []
        let app = try launch(mode: "proxy", page: "home", extra: ["-AnixOpsDemoVariant", "unconfigured"])
        XCTAssertTrue(app.buttons["导入节点"].waitForExistence(timeout: 5), "proxy home empty: no 导入节点 button")
        audit(app, state: "proxy home empty", failures: &failures)
        app.terminate()
        finish(failures)
    }

    func testMeshPagesPassTheAccessibilityAudit() throws {
        var failures: [String] = []
        for (name, page, extra) in Self.meshPages {
            let app = try launch(mode: "proxy", page: "mesh", extra: ["-AnixOpsMesh", page, "-AnixOpsSubpage", page] + extra)
            // The search field is in the window toolbar on both lists (docs/mesh-ui.md).
            if page == "members" || page == "subnets" {
                XCTAssertTrue(app.toolbars.searchFields.firstMatch.waitForExistence(timeout: 5), "mesh \(name): no search field in the window toolbar")
            }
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

    /// What the audit reported about one element, read once: the issue and the element's path.
    private struct Finding {
        let description: String
        let detail: String
        let path: String
        /// The head of the element's own description (type, frame, label, value, subtree), for attributing it.
        var snippet = ""
    }

    private func audit(_ app: XCUIApplication, state: String, failures: inout [String]) {
        // The pointer rests over no control: one that sits on a control shows its tooltip, which is a window of its own
        // (HelpTag) and is then audited. It goes to the title bar, and the tooltip gets time to close.
        let window = app.windows.firstMatch
        window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0)).withOffset(CGVector(dx: 0, dy: 4)).hover()
        Thread.sleep(forTimeInterval: 1.5)
        print("AUDIT-WINDOW page=\(state) frame=\(window.frame)")
        // How many sheets are open at each step: only the failure messages of the menu checks print them.
        let sheetsOpen = app.sheets.count
        // What the Touch Bar holds on this page, to attribute the issues that name no element.
        print("AUDIT-TOUCHBAR page=\(state) count=\(app.touchBars.count)\n\(String(app.touchBars.firstMatch.debugDescription.prefix(3000)))")
        var found = 0
        var findings: [Finding] = []
        var noElement: [Finding] = []
        // "Parent/Child mismatch" records with no element: counted against `registeredNoElementMismatches`.
        var mismatches = 0
        // Hosting containers the identity rule passed (`isHostingGroup`); each is then checked for content (below).
        var hosting: [(String, XCUIElement)] = []
        // Menu controls whose Action issue the filter dropped; each is then proven to open (below).
        var menus: [(path: String, element: XCUIElement, identifier: String, lineage: [Step])] = []
        var touchBarIssues: [String] = []
        // The handler stays cheap: one read of the element's description per issue, no attachment, no screenshot and no
        // further query of the app. Everything is judged from the issue and that path, and the page fails once, at the
        // end, with the whole list.
        do {
            // Contrast is out (class comment); every other type is audited.
            try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast)) { issue in
                found += 1
                // No element: nothing identifies what the issue is about, so it is never filtered.
                guard let element = issue.element else {
                    let finding = Finding(description: issue.compactDescription, detail: issue.detailedDescription, path: "(no element)")
                    noElement.append(finding)
                    if issue.compactDescription.contains("Parent/Child mismatch") {
                        mismatches += 1
                    } else {
                        findings.append(finding)
                    }
                    return true
                }
                let text = element.debugDescription
                let lineage = Self.lineage(fromDescription: text)
                let path = lineage.map { $0.identifier.isEmpty ? $0.type : "\($0.type)#\($0.identifier)" }.joined(separator: " > ")
                if Self.isSystemElement(lineage) {
                    if lineage.contains(where: { $0.type == "TouchBar" }) {
                        touchBarIssues.append("\(issue.compactDescription) | \(path)")
                    }
                    return true
                }
                if Self.isHostingGroup(issue, lineage) {
                    hosting.append((path, element))
                    return true
                }
                if Self.isMenuControlAction(issue, lineage) {
                    menus.append((path, element, lineage.last?.identifier ?? "", lineage))
                    return true
                }
                findings.append(Finding(description: issue.compactDescription, detail: issue.detailedDescription, path: path,
                                        snippet: String(text.prefix(700))))
                return true
            }
        } catch {
            failures.append("\(state): \(error)")
        }
        let sheetsAfterAudit = app.sheets.count
        // Content check of every hosting container: it must hold an accessible element with a label or a value, and a
        // table cell's table must still expose its columns' identifiers. One query per container.
        var hostingPassed = 0
        var hostingPaths: [String: Int] = [:]
        var columnsExposed: Bool?
        for (path, element) in hosting {
            var verified = element.descendants(matching: .any)
                .matching(NSPredicate(format: "label != '' OR value != nil")).firstMatch.exists
            if verified, path.contains("Cell") {
                if columnsExposed == nil {
                    columnsExposed = app.descendants(matching: .tableColumn)
                        .matching(NSPredicate(format: "identifier != ''")).firstMatch.exists
                }
                verified = columnsExposed ?? false
            }
            if verified {
                hostingPassed += 1
                hostingPaths[path, default: 0] += 1
            } else {
                findings.append(Finding(description: "Element has no description (hosting container without accessible content)", detail: "", path: path))
            }
        }
        print("AUDIT-HOSTING page=\(state) passed=\(hostingPassed) of \(hosting.count)")
        for (path, count) in hostingPaths.sorted(by: { $0.key < $1.key }) {
            print("AUDIT-HOSTING page=\(state) \(count) × \(path)")
        }
        print("AUDIT-TOUCHBAR-ISSUES page=\(state) \(touchBarIssues)")
        if !noElement.isEmpty {
            // Which element a record without one is about (the Touch Bar, an app-level element or something else): what
            // the issue itself says, and what the app has at its top level.
            print("AUDIT-NO-ELEMENT page=\(state) count=\(noElement.count) touchBars=\(app.touchBars.count) windows=\(app.windows.count)")
            for finding in noElement {
                print("AUDIT-NO-ELEMENT page=\(state) compactDescription=\"\(finding.description)\" detailedDescription=\"\(finding.detail)\" element=nil")
            }
        }
        let expectedMismatches = Self.registeredNoElementMismatches[state] ?? 0
        if mismatches != expectedMismatches {
            failures.append("\(state): \(mismatches) \"Parent/Child mismatch\" issue(s) with no element, expected exactly \(expectedMismatches)"
                + (mismatches < expectedMismatches ? " (fewer: if the system defect is fixed, remove the registration)" : ""))
        }
        if !findings.isEmpty {
            var counts: [String: Int] = [:]
            for finding in findings {
                counts["\(finding.description) | \(finding.path)", default: 0] += 1
            }
            // Every failing issue, one line each: the issue, the path and the element's own attributes.
            for finding in findings {
                let attributes = finding.snippet.split(separator: "\n").first.map(String.init) ?? ""
                print("AUDIT-FAIL page=\(state) \(finding.description) | \(finding.path) | \(attributes)")
            }
            var shown = Set<String>()
            for finding in findings where !finding.snippet.isEmpty && shown.insert("\(finding.description) | \(finding.path)").inserted {
                print("AUDIT-DETAIL page=\(state) \(finding.description) | \(finding.path)\n\(finding.snippet)")
            }
            let lines = counts.sorted { $0.key < $1.key }.map { "  \($0.value) × \($0.key)" }
            let summary = lines.joined(separator: "\n")
            print("AUDIT-ISSUES page=\(state) total=\(found) failing=\(findings.count) hosting-identity-passed=\(hostingPassed)\n\(summary)")
            let attachment = XCTAttachment(string: summary)
            attachment.name = "audit-\(state)-issues"
            attachment.lifetime = .keepAlways
            add(attachment)
            failures.append("\(state): \(findings.count) issue(s)\n\(summary)")
        }
        // A menu control is dropped from the audit only when it works: clicking it opens a menu with items.
        // Menus are verified in the frontmost interactive context only (docs/ui-ux.md, audit gate, rule 4). With a sheet
        // open that is the sheet: a click on a control behind a modal sheet dismisses it. Otherwise it is the window the
        // page belongs to (the Settings window on the settings pages, the main window on the others): a control of a
        // window behind another is not hittable. The others are verified on their own pages.
        let sheetsNow = app.sheets.count
        let counts = "sheets: opened \(sheetsOpen), after audit \(sheetsAfterAudit), before verification \(sheetsNow)"
        for menu in menus {
            let inSheet = menu.lineage.contains { $0.type == "Sheet" }
            let window = menu.lineage.first { $0.type == "Window" }
            let inFront: Bool
            if sheetsNow > 0 {
                inFront = inSheet
            } else if state.hasPrefix("settings") {
                inFront = window?.identifier != "main"
            } else {
                inFront = window?.identifier == "main"
            }
            guard inFront else {
                print("AUDIT-MENU-BACKGROUND page=\(state) control=\(menu.path)")
                continue
            }
            if let problem = verifyMenuOpens(menu.element, identifier: menu.identifier, in: app) {
                failures.append("\(state): menu control \(menu.path) \(problem) [\(counts)]")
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
        let label: String
    }

    private static func lineage(fromDescription description: String) -> [Step] {
        guard let start = description.range(of: "Path to element:\n") else {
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
            var label = ""
            if let range = text.range(of: "label: '") {
                label = String(text[range.upperBound...].prefix { $0 != "'" })
            }
            return Step(type: type, identifier: identifier, label: label)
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

    /// 3. (Decision of 2026-11-30, 22:09Z, on issue #377.) The "no description" issue (`.sufficientElementDescription`)
    ///    of a plain Group (no identifier, no label) whose parent is `Cell` (in `OutlineRow > Cell > Group`), `Window`
    ///    (the main window and the Settings window), `SplitGroup` or `Sheet` (the content view of a sheet, added on
    ///    2026-11-30 under the same rule: run 46524481755 shows `Window > Sheet > Group` on the import, region, network
    ///    and path-add sheets). Evidence (runs 46504278526 and 46509500060): these
    ///    are the hosting views AppKit and SwiftUI put around the app's views, which the app cannot label: every cell of
    ///    every Table and List is `Outline > OutlineRow > Cell > Group` even for a plain `Text`; `.combine` did not
    ///    remove it; the window's content view and the split view's column views are `Window > Group` and
    ///    `SplitGroup > Group`, with the app's own labelled containers (主窗口, 侧边栏, 内容) below them. The identity
    ///    rule is not enough: each such container is also checked for content, at least one descendant with a label
    ///    or a value, and for a cell the table must still expose its column identifiers; a container without
    ///    content fails. Every other issue type on these elements fails, and the number passed is printed per page.
    private static func isHostingGroup(_ issue: XCUIAccessibilityAuditIssue, _ lineage: [Step]) -> Bool {
        guard issue.auditType == .sufficientElementDescription, lineage.count >= 3,
              let group = lineage.last, group.type == "Group", group.identifier.isEmpty, group.label.isEmpty else {
            return false
        }
        let parent = lineage[lineage.count - 2]
        switch parent.type {
        case "Window", "SplitGroup", "Sheet":
            return true
        case "Cell":
            return lineage[lineage.count - 3].type == "OutlineRow"
        default:
            return false
        }
    }

    /// 4. The Action issue (`.action`) of a MenuButton or a PopUpButton, anywhere, and only that issue type: every
    ///    other issue on the same control (label, hit region, description) is the app's own and fails. These are
    ///    AppKit menu controls: SwiftUI's toolbar `Menu` becomes a menu toolbar item (issue #377 items 2 and 3:
    ///    `mesh-more`, `line.3.horizontal.decrease.circle`; the record persists with `.menuStyle(.borderlessButton)`),
    ///    a menu `Picker` an NSPopUpButton, and their accessibility elements carry no press action. A control is
    ///    dropped from the audit only when it works: for every element this class drops, the test clicks it afterwards,
    ///    requires a menu with at least one item, and dismisses it with Escape (`verifyMenuOpens`); a control that does
    ///    not open fails.
    private static func isMenuControlAction(_ issue: XCUIAccessibilityAuditIssue, _ lineage: [Step]) -> Bool {
        issue.auditType == .action && ["MenuButton", "PopUpButton"].contains(lineage.last?.type ?? "")
    }

    /// Returns nil when the menu opens with items, else what went wrong. The control is found again by its identifier
    /// when it has one: the element the audit reported is a handle from the audit's own snapshot, and it can stop
    /// resolving once the audit is over although the control is still on screen. Escape closes only a menu that opened:
    /// with none open it would close the sheet the control is in, and the next control would be gone.
    private func verifyMenuOpens(_ reported: XCUIElement, identifier: String, in app: XCUIApplication) -> String? {
        var element = reported
        if !identifier.isEmpty {
            let found = app.descendants(matching: .any).matching(identifier: identifier).firstMatch
            if found.waitForExistence(timeout: 5) {
                element = found
            }
        }
        guard element.exists else {
            return "is gone before it could be opened (identifier '\(identifier)', windows \(app.windows.count), sheets \(app.sheets.count))"
        }
        // The app runs with `-AnixOpsFitScreen YES` (`launch`), so the window is inside the display and a toolbar
        // button is hittable; one that is not fails here with its numbers instead of a click failing the whole test.
        guard element.isHittable else {
            return "is not hittable (window \(app.windows.firstMatch.frame))"
        }
        element.click()
        let menu = app.menus.firstMatch
        var problem: String?
        if !menu.waitForExistence(timeout: 5) {
            problem = "did not open a menu"
        } else if !menu.menuItems.firstMatch.waitForExistence(timeout: 5) {
            problem = "opened a menu with no items"
        }
        if menu.exists {
            app.typeKey(.escape, modifierFlags: [])
        }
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
            "-AnixOpsFitScreen", "YES",
            // Each page starts clean, as `mac-screenshots.sh` does: the audit checks pages, not window restoration
            // (MacEntryInvariantTests restore like a user on purpose). A restored main + Settings pair relaunched
            // 1 s after the last one crashed in run 47964347628 (Settings.body recursion, #419).
            "-ApplePersistenceIgnoreState", "YES",
            "-NSQuitAlwaysKeepsWindows", "NO",
        ] + extra
        app.launch()
        XCTAssertTrue(app.windows.firstMatch.waitForExistence(timeout: 30), "\(mode) \(page): no window appeared")
        return app
    }
}
