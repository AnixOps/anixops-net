import XCTest

/// The feature-parity gate on the iPhone app (docs/release-gate-parity.md); the walk is in Shared/ParityGate.swift.
/// Run on its own by CI (`apple-ios-parity`), not with the entry checks.
final class ParityGateTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testWalkTheManifest() throws {
        let gate = ParityGate(platform: "ios") { mode, route in
            let app = try AppLaunch.make(mode: mode, page: route)
            app.launch()
            if !app.tabBars.firstMatch.waitForExistence(timeout: 30) {
                app.terminate()
                app.launch()
            }
            XCTAssertTrue(app.tabBars.firstMatch.waitForExistence(timeout: 30), "\(mode) \(route): the tab bar never appeared")
            return app
        }
        let report = gate.run(planJSON: ProcessInfo.processInfo.environment["ANIXOPS_PARITY_PLAN"])
        attachParityReport(report)
    }
}
