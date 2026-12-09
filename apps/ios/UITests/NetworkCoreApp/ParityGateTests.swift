import XCTest

/// The feature-parity gate on the iPhone app (docs/release-gate-parity.md); the walk is in Shared/ParityGate.swift.
/// Run on its own by CI (`apple-ios-parity`), not with the entry checks.
final class ParityGateTests: XCTestCase {
    override func setUp() {
        // A failure inside the walk must not end the test: the report is what carries it.
        continueAfterFailure = true
    }

    func testWalkTheManifest() throws {
        let gate = ParityGate(platform: "ios") { mode, route, session, extra in
            // `section` or `section:subpage` (-AnixOpsSection / -AnixOpsSubpage).
            let parts = route.split(separator: ":").map(String.init)
            let app = try AppLaunch.make(mode: mode, page: parts[0], session: session, subpage: parts.count > 1 ? parts[1] : nil)
            // Developer mode on, as seven taps on the version would turn it on: its page holds the runtime status (A1).
            app.launchArguments += ["-developerModeEnabled", "YES"] + extra
            app.launch()
            if !app.tabBars.firstMatch.waitForExistence(timeout: 30) {
                app.terminate()
                app.launch()
            }
            guard app.tabBars.firstMatch.waitForExistence(timeout: 30) else {
                throw ParityLaunchError("\(mode) \(route): the tab bar never appeared")
            }
            return app
        }
        let report = gate.run(planJSON: ProcessInfo.processInfo.environment["ANIXOPS_PARITY_PLAN"])
        attachParityReport(report)
    }
}
