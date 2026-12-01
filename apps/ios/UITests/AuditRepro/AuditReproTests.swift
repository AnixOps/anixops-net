import XCTest

/// Forensics for issue #377: the audit of the product's pages reports "Parent/Child mismatch" with no element, and no
/// element tree explains it. This audits a minimal app with none of the product's code (`Sources/AuditRepro`), page by
/// page, with and without a menu bar item, and prints `AUDIT-REPRO variant=… parentChildNoElement=… total=…`. It never
/// fails: it is evidence, not a gate.
final class AuditReproTests: XCTestCase {
    func testAuditReproVariants() throws {
        let product = try XCTUnwrap(ProcessInfo.processInfo.environment["ANIXOPS_APP"], "set TEST_RUNNER_ANIXOPS_APP")
        // The repro app is built beside the product's app.
        let path = URL(fileURLWithPath: product).deletingLastPathComponent().appendingPathComponent("AuditRepro.app").path
        for menuBar in [false, true] {
            for page in ["form", "table", "toolbar"] {
                let app = XCUIApplication(url: URL(fileURLWithPath: path))
                app.launchArguments = ["-ReproPage", page, "-ReproMenuBar", menuBar ? "YES" : "NO", "-AppleLanguages", "(en)"]
                app.launch()
                let variant = "\(page)\(menuBar ? "+menubar" : "")"
                guard app.windows.firstMatch.waitForExistence(timeout: 30) else {
                    print("AUDIT-REPRO variant=\(variant) no window")
                    app.terminate()
                    continue
                }
                Thread.sleep(forTimeInterval: 2)
                var total = 0
                var mismatch = 0
                var noElement = 0
                do {
                    try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast)) { issue in
                        total += 1
                        if issue.element == nil {
                            noElement += 1
                            if issue.compactDescription.contains("Parent/Child mismatch") {
                                mismatch += 1
                            }
                        }
                        print("AUDIT-REPRO variant=\(variant) issue=\(issue.compactDescription) element=\(issue.element == nil ? "nil" : "set")")
                        return true
                    }
                } catch {
                    print("AUDIT-REPRO variant=\(variant) error=\(error)")
                }
                print("AUDIT-REPRO variant=\(variant) parentChildNoElement=\(mismatch) noElement=\(noElement) total=\(total)")
                app.terminate()
            }
        }
    }
}
