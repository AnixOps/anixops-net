import XCTest

/// The entries every page of the Mac app must keep, whatever the navigation becomes (docs/ui-ux.md, 入口不变量):
///
/// 1. The connection switch at the bottom of the sidebar, on every page of both modes. Exactly one there; the
///    overview's larger switch has its own identifier (`home-connect-switch`).
/// 2. A failure shows on the page the user is on: the overview's notice, or the notice above any other page.
///
/// Each case launches the debug build with the demo data (`-AnixOpsDemo YES`, as the screenshots do) on one page.
/// CI passes the built app's path as `TEST_RUNNER_ANIXOPS_APP`, and the user agreement's version as
/// `TEST_RUNNER_ANIXOPS_TERMS`, so no case stops at the consent screen.
final class MacEntryInvariantTests: XCTestCase {
    private static let proxyPages = ["home", "proxies", "rules", "extensions", "activity", "requests", "settings"]
    private static let debugPages = ["activity", "extensions", "exit", "settings"]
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
        let sideways = table.scrollBars.allElementsBoundByIndex.filter { $0.frame.width > $0.frame.height }
        XCTAssertEqual(sideways.count, 0, "the requests table scrolls sideways")
        app.terminate()
    }

    private func launch(mode: String, page: String, notice: String? = nil) throws -> XCUIApplication {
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
            "-AnixOpsSection", page,
            "-appearance", "light",
            "-AppleLanguages", "(zh-Hans)",
            "-terms-accepted-version", terms,
        ]
        if let notice {
            arguments += ["-AnixOpsNotice", notice]
        }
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
