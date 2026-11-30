import XCTest

/// The first launch under XCTest on a freshly booted CI simulator pays one-time costs that nothing else warms up:
/// installing the test runner, opening the automation session, connecting accessibility (the first accessibility
/// snapshot alone took about 27 s on a cold macos-26 VM). They fall on whichever test runs first and used to push its
/// first launch past XCTest's limit. CI therefore runs this class alone, first, in its own xcodebuild invocation
/// (.github/scripts/ios-ui-tests.sh); the entry tests then start on a warm simulator.
///
/// It is a real test, not a retry: it launches the app once, exactly as the entry tests do, and fails if the first
/// screen does not appear, which means the app cannot launch under XCTest at all.
final class WarmUpTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testTheAppLaunchesUnderXCTest() throws {
        let app = try AppLaunch.make(mode: "proxy", page: "home")
        app.launch()
        // The one place that waits longer than the entry tests (30 s): this launch absorbs the cold-start costs
        // above, so the tests that follow can keep their tight limits.
        XCTAssertTrue(
            app.tabBars.firstMatch.waitForExistence(timeout: 90),
            "the app cannot launch under XCTest: the tab bar never appeared after the first launch on a fresh simulator"
        )
        app.terminate()
    }
}
