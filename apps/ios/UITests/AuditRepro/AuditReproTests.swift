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
        // The switches that decided the question are the status row's forms; the others were audited before and are
        // not run again (they are all still in `Repro.flags`).
        // Controls first (a known positive and a known negative), then each way of writing a field or picker.
        // Toggle layouts (with the accessibility representation), each in the sidebar inset and in a row, then the
        // suspects of the proxy home page, each alone on the form page.
        let layouts = [
            "toggleLabelsHiddenRef", "toggleEmptyTitle", "toggleLabelsHiddenRepresentation",
            "toggleLabelsHiddenRepresentationEmpty",
        ]
        let flags = layouts + layouts.map { $0 + "InRow" } + [
            "progressLinearSmall", "progressLinearNoLabel", "menuPickerFixedSize", "segmentedFixedSize", "toolbarMenuLabel",
            "safeAreaStatusBarText",
        ]
        var variants: [(String, String, String)] = [("baseline", "form", ""), ("baseline", "table", "")]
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
            // The switch's and the whole control's frames, for the layout variants.
            if name.hasPrefix("toggle") {
                for element in app.descendants(matching: .any).matching(identifier: "repro-toggle").allElementsBoundByIndex {
                    print("AUDIT-REPRO-FRAME variant=\(variant) control type=\(element.elementType.rawValue) frame=\(element.frame)")
                }
                for element in app.switches.allElementsBoundByIndex {
                    print("AUDIT-REPRO-FRAME variant=\(variant) switch id='\(element.identifier)' frame=\(element.frame)")
                }
            }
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
