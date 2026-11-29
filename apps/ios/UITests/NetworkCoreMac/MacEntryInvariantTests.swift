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

    private func launch(mode: String, page: String, notice: String? = nil) throws -> XCUIApplication {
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
