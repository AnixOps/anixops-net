import XCTest

/// The entries every page of the Mac app must keep, whatever the navigation becomes (docs/ui-ux.md, 入口不变量):
///
/// 1. The connection switch at the bottom of the sidebar, on every page of both modes. Exactly one there; the
///    overview has no second switch.
/// 2. A failure shows on the page the user is on: the overview's notice, or the notice above any other page.
///
/// Settings is its own window with no sidebar (`MacSettingsView`), so it is not one of the pages here.
///
/// Each case launches the debug build with the demo data (`-AnixOpsDemo YES`, as the screenshots do) on one page.
/// CI passes the built app's path as `TEST_RUNNER_ANIXOPS_APP`, and the user agreement's version as
/// `TEST_RUNNER_ANIXOPS_TERMS`, so no case stops at the consent screen.
final class MacEntryInvariantTests: XCTestCase {
    /// A page is a section, or a section and the child of its sidebar folder (`-AnixOpsSubpage`): 代理 › 策略组 and the
    /// three pages of 规则 (macos-structure.md X1).
    private static let proxyPages = [
        "home", "proxies", "proxies:groups", "rules:mine", "rules:sets", "rules:dns", "extensions:plugin", "extensions:mappings",
        "extensions:decryption", "activity", "requests",
    ]
    private static let debugPages = ["activity", "extensions", "exit"]
    private static let notice = "UI test notice"

    override func setUp() {
        continueAfterFailure = false
    }

    func testEveryPageHasOneSidebarConnectionSwitch() throws {
        for (mode, pages) in [("proxy", Self.proxyPages), ("debug", Self.debugPages)] {
            for page in pages {
                let app = try launch(mode: mode, page: page)
                assertOne("connect-switch", in: app, on: "\(mode) \(page)")
                app.terminate()
            }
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

    /// The sidebar lists the objects: every subscription and 策略组 under 代理, 我的规则, 规则集 and DNS under 规则.
    func testSidebarListsTheObjects() throws {
        let proxies = try launch(mode: "proxy", page: "proxies")
        for identifier in ["sidebar-proxies", "sidebar-proxies-subscription", "sidebar-proxies-groups"] {
            assertOne(identifier, in: proxies, on: "proxy proxies")
        }
        proxies.terminate()
        let rules = try launch(mode: "proxy", page: "rules:mine")
        for identifier in ["sidebar-rules", "sidebar-rules-mine", "sidebar-rules-sets", "sidebar-rules-dns"] {
            assertOne(identifier, in: rules, on: "proxy rules")
        }
        rules.terminate()
        let extensions = try launch(mode: "proxy", page: "extensions:plugin")
        for identifier in [
            "sidebar-extensions", "sidebar-extensions-plugins", "sidebar-extensions-mappings", "sidebar-extensions-decryption",
        ] {
            assertOne(identifier, in: extensions, on: "proxy extensions")
        }
        extensions.terminate()
    }

    /// The always-shown columns of the requests list (live-data.md L17): with the inspector open the policy and the
    /// bytes still sit inside the table, so the list never scrolls sideways.
    func testTheRequestsTableKeepsPolicyAndBytesInView() throws {
        let app = try launch(mode: "proxy", page: "requests")
        let window = app.windows.firstMatch
        let table = window.descendants(matching: .any).matching(identifier: "requests.table").firstMatch
        XCTAssertTrue(table.waitForExistence(timeout: 10), "no requests table")
        XCTAssertTrue(
            window.descendants(matching: .any).matching(identifier: "requests.inspector").firstMatch.waitForExistence(timeout: 10),
            "the demo opens the inspector"
        )
        for identifier in ["requests.cell.policy", "requests.cell.bytes"] {
            let cell = window.descendants(matching: .any).matching(identifier: identifier).firstMatch
            XCTAssertTrue(cell.waitForExistence(timeout: 10), "no \(identifier)")
            XCTAssertLessThanOrEqual(cell.frame.maxX, table.frame.maxX + 1, "\(identifier) is past the table's right edge")
            XCTAssertGreaterThanOrEqual(cell.frame.minX, table.frame.minX, "\(identifier) is before the table's left edge")
        }
        // Rows are 28 pt high (macos-structure X11).
        // A SwiftUI Table is an outline on macOS: its rows are outline rows (table rows on other builds). When neither
        // type is exposed, the pitch between consecutive cells of one column is the row height.
        var rows: [XCUIElement] = Array(table.descendants(matching: .outlineRow).allElementsBoundByIndex.prefix(3))
        if rows.isEmpty { rows = Array(table.descendants(matching: .tableRow).allElementsBoundByIndex.prefix(3)) }
        if rows.isEmpty {
            let cells = window.descendants(matching: .any).matching(identifier: "requests.cell.bytes").allElementsBoundByIndex
                .map { $0.frame }.sorted { $0.minY < $1.minY }
            XCTAssertGreaterThanOrEqual(cells.count, 2, "fewer than two rows in the requests table")
            for (upper, lower) in zip(cells, cells.dropFirst()).prefix(3) {
                XCTAssertEqual(lower.minY - upper.minY, 28, accuracy: 1, "a requests row is not 28 pt high")
            }
        }
        for row in rows {
            XCTAssertEqual(row.frame.height, 28, accuracy: 0.5, "a requests row is not 28 pt high")
        }
        let sideways = table.scrollBars.allElementsBoundByIndex.filter { $0.frame.width > $0.frame.height }
        XCTAssertEqual(sideways.count, 0, "the requests table scrolls sideways")
        app.terminate()
    }


    /// The accessibility audit over the tables of 组网 (docs/ui-ux.md, accessibility#testing): 成员 and 子网, each
    /// with a row selected (table and inspector on screen) and without (table only), one launch per state.
    func testMeshTablesPassTheAccessibilityAudit() throws {
        // A recorded audit issue must not stop the test: every state is audited and dumped, the final XCTFail fails it.
        continueAfterFailure = true
        var failures: [String] = []
        for (subpage, row) in [("members", "ams-gw"), ("subnets", "192.168.20.0/24")] {
            for selected in [true, false] {
                let state = selected ? "\(subpage)+inspector" : subpage
                let extra = ["-AnixOpsMesh", subpage] + (selected ? ["-AnixOpsMeshSelect", row] : [])
                let app = try launch(mode: "proxy", page: "mesh", extra: extra)
                assertOne("list-\(subpage)", in: app, on: "mesh \(state)")
                var found = 0
                // Scope (gate owner's rule 1): an issue fails the test only if its element lies inside the mesh list
                // (`list-<subpage>`) or inside the inspector (`mesh-inspector`, on the inspector's content, below the
                // window toolbar), frame containment with 1 pt tolerance. Every issue is attached; one outside both
                // returns true (not failed): it is tracked in issue #377 and becomes a failure
                // when the app-wide audit gate lands. This is not an exemption.
                let listFrame = app.descendants(matching: .any).matching(identifier: "list-\(subpage)").firstMatch.frame
                let inspector = app.descendants(matching: .any).matching(identifier: "mesh-inspector").firstMatch
                let scopes = [listFrame] + (inspector.exists ? [inspector.frame] : [])
                func inScope(_ frame: CGRect) -> Bool {
                    scopes.contains { $0.insetBy(dx: -1, dy: -1).contains(frame) }
                }
                // A thrown audit error is collected so the other states are still audited.
                do {
                    // Contrast is not judged here: XCUI measures it from the rendered pixels, which is unreliable under
                    // vibrancy and selection; the static colour-token contrast check owns it.
                    try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast)) { [self] issue in
                        found += 1
                        let element = issue.element
                        let text = [
                            "page: mesh \(state)",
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
                        // Scope first (issue #377 tracks what lies outside): an issue whose element is outside both the
                        // list and the inspector, such as the window's full-screen traffic-light button, passes whatever
                        // its type.
                        if let element, !inScope(element.frame) {
                            return true
                        }
                        // In scope, exactly two records are filtered; every other issue fails (no count thresholds),
                        // including Action is missing, zero height and a missing description.
                        // (b) Parent/Child mismatch with no element at all.
                        if issue.auditType == .parentChild {
                            return element == nil
                        }
                        // Without an element nothing places any other issue in a scope, so it fails.
                        guard let element else {
                            return false
                        }
                        // (a) "Element has no description" on a Group that is not interactive (Disabled, group only),
                        // with at least one child, every child having a non-empty label or a non-empty value.
                        if issue.auditType == .sufficientElementDescription, element.elementType == .group, !element.isEnabled {
                            let children = element.children(matching: .any).allElementsBoundByIndex
                            return !children.isEmpty && children.allSatisfy { child in
                                !child.label.isEmpty || !((child.value as? String) ?? "").isEmpty
                            }
                        }
                        return false
                    }
                } catch {
                    failures.append("mesh \(state): \(error)")
                }
                if found > 0 {
                    let dump = XCTAttachment(string: String(app.windows.firstMatch.debugDescription.prefix(60000)))
                    dump.name = "audit-\(state)-window-dump"
                    dump.lifetime = .keepAlways
                    add(dump)
                }
                app.terminate()
            }
        }
        if !failures.isEmpty {
            XCTFail("accessibility audit failed:\n" + failures.joined(separator: "\n"))
        }
    }

    private func launch(mode: String, page: String, notice: String? = nil, extra: [String] = []) throws -> XCUIApplication {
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
        var arguments = [
            // Every case launches the app many times in a row. Without these, a relaunch restores the windows and
            // state the previous launch saved, as the screenshots' launches do not (mac-screenshots.sh).
            "-ApplePersistenceIgnoreState", "YES",
            "-NSQuitAlwaysKeepsWindows", "NO",
            "-AnixOpsDemo", "YES",
            "-AnixOpsMode", mode,
            "-AnixOpsSection", parts[0],
            "-AnixOpsSubpage", parts.count > 1 ? parts[1] : "",
            "-appearance", "light",
            "-AppleLanguages", "(zh-Hans)",
            "-terms-accepted-version", terms,
        ]
        if let notice {
            arguments += ["-AnixOpsNotice", notice]
        }
        arguments += extra
        app.launchArguments = arguments
        app.launch()
        XCTAssertTrue(app.windows.firstMatch.waitForExistence(timeout: 30), "\(mode) \(page): no window appeared")
        return app
    }

    private func assertOne(_ identifier: String, in app: XCUIApplication, on page: String) {
        let query = app.windows.firstMatch.descendants(matching: .any).matching(identifier: identifier)
        XCTAssertTrue(query.firstMatch.waitForExistence(timeout: 10), "\(page): no \(identifier)")
        XCTAssertEqual(query.count, 1, "\(page): \(query.count) × \(identifier)")
    }
}
