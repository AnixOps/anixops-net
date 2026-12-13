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
    /// four pages of 规则 (macos-structure.md X1).
    private static let proxyPages = [
        "home", "proxies", "proxies:groups", "rules:mine", "rules:sets", "rules:dns", "rules:tools", "extensions:plugin", "extensions:mappings",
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

    func testMeshSyncFailureOffersRetryBeforeStartOnly() throws {
        let app = try launch(mode: "proxy", page: "home", extra: ["-AnixOpsDemoVariant", "mesh-sync-failed"])
        let banner = app.windows.firstMatch.descendants(matching: .any).matching(identifier: "app-notice").firstMatch
        XCTAssertTrue(banner.waitForExistence(timeout: 10))
        let text = banner.label + (banner.value as? String ?? "")
        XCTAssertTrue(text.contains("连接未启动"))
        XCTAssertTrue(text.contains("请检查 VPN 配置后重试"))
        let retry = app.buttons["mesh-start-retry"]
        XCTAssertTrue(retry.isHittable)
        retry.click()
        let dismissed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: retry)
        wait(for: [dismissed], timeout: 5)
        app.terminate()
        let saved = try launch(mode: "proxy", page: "home", extra: ["-AnixOpsDemoVariant", "mesh-write-failed"])
        assertOne("app-notice", in: saved, on: "home")
        let write = saved.windows.firstMatch.descendants(matching: .any).matching(identifier: "app-notice").firstMatch
        XCTAssertTrue((write.label + (write.value as? String ?? "")).contains("组网设置未能写入 VPN 配置"))
        XCTAssertFalse(saved.buttons["mesh-start-retry"].exists)
        saved.terminate()
    }

    /// The demo simulates removal without writing VPN preferences.
    func testRemovingVPNConfigurationRequiresConfirmation() throws {
        let app = try launch(mode: "proxy", page: "home", extra: ["-AnixOpsSettingsTab", "connection"])
        defer { app.terminate() }
        let menu = app.descendants(matching: .any).matching(identifier: "settings.vpn_configuration_actions").firstMatch
        XCTAssertTrue(menu.waitForExistence(timeout: 10), "No VPN configuration actions in Connection settings")

        func openConfirmation() {
            menu.click()
            let remove = app.menuItems.matching(NSPredicate(
                format: "identifier == %@ OR label == %@", "settings.remove_vpn_configuration", "移除 VPN 配置"
            )).firstMatch
            XCTAssertTrue(remove.waitForExistence(timeout: 5), "No VPN removal action")
            remove.click()
        }

        func alertButton(_ identifier: String, label: String) -> XCUIElement {
            app.buttons.matching(NSPredicate(format: "identifier == %@ OR label == %@", identifier, label)).firstMatch
        }

        openConfirmation()
        let cancel = alertButton("settings.remove_vpn_configuration.cancel", label: "取消")
        XCTAssertTrue(cancel.waitForExistence(timeout: 5), "Removal must ask for confirmation")
        cancel.click()
        let menuReady = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hittable == YES"), object: menu)
        XCTAssertEqual(XCTWaiter.wait(for: [menuReady], timeout: 5), .completed, "Cancelling must keep the configuration")

        openConfirmation()
        let confirm = alertButton("settings.remove_vpn_configuration.confirm", label: "移除")
        XCTAssertTrue(confirm.waitForExistence(timeout: 5), "No destructive confirmation button")
        confirm.click()
        let removed = app.descendants(matching: .any).matching(NSPredicate(
            format: "identifier == %@ OR label CONTAINS %@ OR value == %@",
            "settings.remove_vpn_configuration.removed", "已从系统移除", "已从系统移除"
        )).firstMatch
        XCTAssertTrue(removed.waitForExistence(timeout: 5), "The demo should show the configuration was removed")
        XCTAssertFalse(menu.exists)
    }

    /// The sidebar lists the objects: every subscription and 策略组 under 代理, 我的规则, 规则集, DNS and 规则工具 under 规则.
    func testSidebarListsTheObjects() throws {
        let proxies = try launch(mode: "proxy", page: "proxies")
        for identifier in ["sidebar-proxies", "sidebar-proxies-subscription", "sidebar-proxies-groups"] {
            assertOne(identifier, in: proxies, on: "proxy proxies")
        }
        proxies.terminate()
        let rules = try launch(mode: "proxy", page: "rules:mine")
        for identifier in ["sidebar-rules", "sidebar-rules-mine", "sidebar-rules-sets", "sidebar-rules-dns", "sidebar-rules-tools"] {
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


    // The accessibility audit of every page, 成员 and 子网 with and without a selected row included, is
    // MacAccessibilityAuditTests.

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
