import XCTest

/// Evidence for issue #377 and the guard of its registration (docs/ui-ux.md, 无障碍审计门禁, rule 7). The product's audit
/// reports "Parent/Child mismatch" with no element for a few constructs; a minimal app with none of the product's code
/// (`Sources/AuditRepro`) shows which, and this test asserts it:
///   - the baseline and the negative controls give 0;
///   - the positive controls give exactly 1;
///   - the combined text-and-bar variant is printed only.
/// A positive control that stops giving 1 means the system defect is fixed: the registration in
/// `MacAccessibilityAuditTests.registeredNoElementMismatches` has to go.
final class AuditReproTests: XCTestCase {
    /// (name, page, expected count, or nil to only print it)
    private static let variants: [(String, String, Int?)] = [
        ("baseline", "form", 0),
        ("baseline", "table", 0),
        ("toggleLabelsHiddenRef", "form", 1), // a switch with its label hidden (the old form)
        ("toggleEmptyTitle", "form", 0), // an empty title with an accessibility label (the form the app uses)
        ("textFieldPlainStyleFocused", "form", 1), // a focused text input field: the registered defect
        ("buttonFocused", "form", 0), // a focused button is not the cause
        ("progressLinearNoLabel", "form", 1), // a linear ProgressView
        ("progressLinearHidden", "form", 0), // the bar hidden from accessibility (the form the app uses)
        ("progressLinearCombined", "form", nil),
    ]

    func testAuditReproVariants() throws {
        let product = try XCTUnwrap(ProcessInfo.processInfo.environment["ANIXOPS_APP"], "set TEST_RUNNER_ANIXOPS_APP")
        // The repro app is built beside the product's app.
        let path = URL(fileURLWithPath: product).deletingLastPathComponent().appendingPathComponent("AuditRepro.app").path
        for (name, page, expected) in Self.variants {
            let app = XCUIApplication(url: URL(fileURLWithPath: path))
            app.launchArguments = ["-ReproPage", page, "-ReproFlags", name == "baseline" ? "" : name, "-AppleLanguages", "(en)"]
            app.launch()
            let variant = "\(name):\(page)"
            guard app.windows.firstMatch.waitForExistence(timeout: 30) else {
                XCTFail("\(variant): no window")
                app.terminate()
                continue
            }
            Thread.sleep(forTimeInterval: 2)
            var mismatch = 0
            var total = 0
            do {
                try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast)) { issue in
                    total += 1
                    if issue.element == nil, issue.compactDescription.contains("Parent/Child mismatch") {
                        mismatch += 1
                    }
                    return true
                }
            } catch {
                XCTFail("\(variant): \(error)")
            }
            print("AUDIT-REPRO variant=\(variant) parentChildNoElement=\(mismatch) total=\(total)")
            app.terminate()
            guard let expected else {
                continue
            }
            if mismatch != expected {
                if expected == 1 && mismatch == 0 {
                    XCTFail("\(variant): 系统缺陷已修复，请删除登记 (the system defect no longer reproduces; remove the registration)")
                } else {
                    XCTFail("\(variant): expected exactly \(expected) \"Parent/Child mismatch\" with no element, got \(mismatch)")
                }
            }
        }
    }
}
