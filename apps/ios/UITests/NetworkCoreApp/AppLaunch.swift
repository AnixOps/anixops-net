import XCTest

/// How every UI test launches the installed demo app: the debug build with the demo data (`-AnixOpsDemo YES`, as the
/// screenshots do), the user agreement accepted, on one page. CI installs the app and passes its bundle identifier as
/// `TEST_RUNNER_ANIXOPS_BUNDLE` and the agreement's version as `TEST_RUNNER_ANIXOPS_TERMS`. The warm-up test and the
/// entry tests share this, so the warm-up takes exactly the launch path the tests take.
enum AppLaunch {
    static func make(mode: String, page: String, notice: String? = nil, language: String = "(zh-Hans)", session: String? = nil, subpage: String? = nil) throws -> XCUIApplication {
        let terms = try XCTUnwrap(
            ProcessInfo.processInfo.environment["ANIXOPS_TERMS"],
            "set TEST_RUNNER_ANIXOPS_TERMS to the user agreement's version"
        )
        let bundle = try XCTUnwrap(
            ProcessInfo.processInfo.environment["ANIXOPS_BUNDLE"],
            "set TEST_RUNNER_ANIXOPS_BUNDLE to the installed app's bundle identifier"
        )
        let app = XCUIApplication(bundleIdentifier: bundle)
        var arguments = [
            "-AnixOpsDemo", "YES",
            "-AnixOpsMode", mode,
            "-AnixOpsSection", page,
            "-AppleLanguages", language,
            "-terms-accepted-version", terms,
        ]
        if let notice {
            arguments += ["-AnixOpsNotice", notice]
        }
        // `last-session`: the tunnel is off and the activity page shows the saved last session (as the screenshot does).
        if let session {
            arguments += ["-AnixOpsDemoSession", session]
        }
        // `groups|mine|sets|dns|tools`: the demo's subscription has rules and policy groups (TunnelController.loadDemo).
        if let subpage {
            arguments += ["-AnixOpsSubpage", subpage]
        }
        app.launchArguments = arguments
        return app
    }
}
