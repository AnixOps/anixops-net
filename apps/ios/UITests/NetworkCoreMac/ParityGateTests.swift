import XCTest

/// The feature-parity gate on the Mac app (docs/release-gate-parity.md); the walk is in Shared/ParityGate.swift.
/// Run on its own by CI (`apple-mac-parity`): mac-ui-shards.sh leaves it out of the shards, mac-ui-tests.sh skips it
/// unless it is asked for by name.
final class ParityGateTests: XCTestCase {
    override func setUp() {
        // A failure inside the walk must not end the test: the report is what carries it.
        continueAfterFailure = true
    }

    func testWalkTheManifest() throws {
        let gate = ParityGate(platform: "macos") { mode, route, session, extra in
            guard let terms = ProcessInfo.processInfo.environment["ANIXOPS_TERMS"] else {
                throw ParityLaunchError("set TEST_RUNNER_ANIXOPS_TERMS")
            }
            guard let path = ProcessInfo.processInfo.environment["ANIXOPS_APP"] else {
                throw ParityLaunchError("set TEST_RUNNER_ANIXOPS_APP")
            }
            // `section` or `section:subpage` (-AnixOpsSection / -AnixOpsSubpage). Settings is its own window, opened
            // with the keyboard from the overview.
            let parts = route.split(separator: ":").map(String.init)
            let section = parts[0] == "settings" ? "home" : parts[0]
            let app = XCUIApplication(url: URL(fileURLWithPath: path))
            app.launchArguments = [
                "-AnixOpsDemo", "YES",
                "-AnixOpsMode", mode,
                "-AnixOpsSection", section,
                "-AnixOpsSubpage", parts.count > 1 ? parts[1] : "",
                "-appearance", "light",
                "-AppleLanguages", "(zh-Hans)",
                "-terms-accepted-version", terms,
            ]
            if let session {
                app.launchArguments += ["-AnixOpsDemoSession", session]
            }
            app.launchArguments += extra
            app.launch()
            guard app.windows.firstMatch.waitForExistence(timeout: 30) else {
                throw ParityLaunchError("\(mode) \(route): no window appeared")
            }
            if parts[0] == "settings" {
                app.typeKey(",", modifierFlags: .command)
                Thread.sleep(forTimeInterval: 1)
            }
            return app
        }
        let report = gate.run(planJSON: ProcessInfo.processInfo.environment["ANIXOPS_PARITY_PLAN"])
        attachParityReport(report)
    }
}
