import XCTest

/// Forensics for issue #377: the audit of the product's pages reports "Parent/Child mismatch" with no element, and no
/// element tree explains it. This audits a minimal app with none of the product's code (`Sources/AuditRepro`), page by
/// page and then each feature of the product's structure on its own and all together (`Repro.flags`), and prints `AUDIT-REPRO variant=… parentChildNoElement=… total=…`. It never
/// fails: it is evidence, not a gate.
final class AuditReproTests: XCTestCase {
    func testAuditReproVariants() throws {
        let product = try XCTUnwrap(ProcessInfo.processInfo.environment["ANIXOPS_APP"], "set TEST_RUNNER_ANIXOPS_APP")
        // The repro app is built beside the product's app.
        let path = URL(fileURLWithPath: product).deletingLastPathComponent().appendingPathComponent("AuditRepro.app").path
        let flags = [
            "settings", "window2", "singleWindow", "commands", "menuExtraMenu", "touchBarOff", "statusInset", "searchable",
            "subtitle", "labeledContainer", "toggleSwitch", "colorScheme", "minFrame", "sheets", "overlay", "sidebarToolbar",
            "toolbarMenu", "toolbarPicker", "disclosure", "cellContain",
        ]
        // The bare app first, then the pages with everything on, then each switch alone on the form page.
        var variants: [(String, String, String)] = [("baseline", "form", ""), ("baseline", "table", "")]
        for page in ["form", "table", "toolbar"] {
            variants.append(("all", page, flags.joined(separator: ",")))
        }
        for flag in flags {
            variants.append((flag, "form", flag))
        }
        for (name, page, enabled) in variants {
            let app = XCUIApplication(url: URL(fileURLWithPath: path))
            app.launchArguments = ["-ReproPage", page, "-ReproFlags", enabled, "-AppleLanguages", "(en)"]
            app.launch()
            let variant = "\(name):\(page)"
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
