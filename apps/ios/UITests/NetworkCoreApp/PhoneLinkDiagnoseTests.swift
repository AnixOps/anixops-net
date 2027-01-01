import XCTest

// TODO(kalijerry, remove once the element-less audit issue is located): this file, PhoneLinkAuditDiag.swift and the
// `phone-link-diagnose-*` parts of ci.yml.

/// One-night diagnosis of "Dynamic Type font sizes are unsupported" without an element, which the audit of 外部工具访问
/// with two paired computers, scrolled to its end, reports (PhoneLinkAuditTests,
/// testPhoneLinkPairedEndOfPagePassesAccessibilityAudit). It is not a gate and replaces none: it opens the same page in
/// the same demo state with one part hidden from accessibility (`-AnixOpsAuditHide`, layout unchanged) or left out
/// (`-AnixOpsAuditCut`), audits it as the gate does, ignores every issue and prints what it saw. It fails only when the
/// app does not launch or the page is not reached.
///
/// Read the log: `AUDIT-DIAG variant=… elementless=…` once per run of a variant, `AUDIT-DIAG-SUMMARY` after each round.
/// `control` is the unchanged page (first and last of round 1); a part is the source when its variants report none
/// while `control` does. Rounds 2 and 3 repeat only `control` and the variants without one.
final class PhoneLinkDiagnoseTests: XCTestCase {
    private struct Variant {
        var name: String
        var hide: [String] = []
        var cut: [String] = []
        /// One launch at AX3 first, as the gate's proofs make before their audit.
        var afterAX3 = false

        func drops(_ part: String) -> Bool { hide.contains(part) || cut.contains(part) }
    }

    private struct Outcome {
        var status = "ok"
        var issues = 0
        var elementless = 0
        var logRowHittable = false
    }

    private static let top: [String] = [
        "enabledToggle", "enabledFooter", "status", "permissionHeader", "toggles", "picker",
    ]
    private static let bottom: [String] = [
        "computersHeader", "computerTexts", "computerMenus", "pair", "computersFooter", "logCount", "logRow",
    ]

    /// The layout stays as it is. The halves come first, then the parts that differ from the page with everything off.
    private static func hideVariants() -> [Variant] {
        var variants: [Variant] = [Variant(name: "control")]
        variants.append(Variant(name: "hide-all", hide: top + bottom))
        variants.append(Variant(name: "hide-top", hide: top))
        variants.append(Variant(name: "hide-bottom", hide: bottom))
        let parts: [String] = [
            "computerMenus", "computerTexts", "logCount", "toggles", "picker", "status", "pair", "computersFooter",
            "computersHeader", "logRow", "enabledToggle", "enabledFooter", "permissionHeader",
        ]
        for part in parts {
            variants.append(Variant(name: "hide-" + part, hide: [part]))
        }
        variants.append(Variant(name: "control"))
        return variants
    }

    /// The part is not built: for an issue of a view that stays in the audit although hidden from accessibility.
    private static func cutVariants() -> [Variant] {
        var variants: [Variant] = [Variant(name: "control")]
        variants.append(Variant(name: "control-after-ax3", afterAX3: true))
        let parts: [String] = [
            "computerSection", "permissionSection", "computerRows", "computerMenus", "logCount", "logRow", "toggles",
            "picker", "status", "pair", "computersFooter", "enabledSection", "computersHeader",
        ]
        for part in parts {
            variants.append(Variant(name: "cut-" + part, cut: [part]))
        }
        variants.append(Variant(name: "control"))
        return variants
    }

    /// No run starts after this long, so that the job ends within its 40 minutes.
    private static let budget: TimeInterval = 26 * 60
    private static let rounds = 3

    override func setUp() {
        continueAfterFailure = true
    }

    func testHideParts() throws {
        try diagnose(Self.hideVariants())
    }

    func testCutParts() throws {
        try diagnose(Self.cutVariants())
    }

    private func diagnose(_ variants: [Variant]) throws {
        let started = Date()
        var tally: [String: (runs: Int, audited: Int, elementlessRuns: Int)] = [:]
        for round in 1...Self.rounds {
            // The later rounds confirm the suspects (never an issue without an element) beside the control.
            let again = variants.filter { $0.name == "control" || tally[$0.name]?.elementlessRuns == 0 }
            for variant in round == 1 ? variants : again {
                let elapsed = Date().timeIntervalSince(started)
                guard elapsed < Self.budget else {
                    print("AUDIT-DIAG-SKIPPED variant=\(variant.name) round=\(round): out of time")
                    continue
                }
                let outcome = try diagnoseOnce(variant, round: round)
                var count = tally[variant.name] ?? (runs: 0, audited: 0, elementlessRuns: 0)
                count.runs += 1
                count.audited += outcome.status == "ok" || outcome.issues > 0 ? 1 : 0
                count.elementlessRuns += outcome.elementless > 0 ? 1 : 0
                tally[variant.name] = count
                let seconds = Int(Date().timeIntervalSince(started) - elapsed)
                print("AUDIT-DIAG variant=\(variant.name) round=\(round) elementless=\(outcome.elementless) "
                    + "issues=\(outcome.issues) status=\(outcome.status) logRowHittable=\(outcome.logRowHittable) "
                    + "seconds=\(seconds)")
            }
            // Without the second control at the end of the list.
            for variant in variants.dropLast() {
                guard let count = tally[variant.name] else { continue }
                print("AUDIT-DIAG-SUMMARY round=\(round) variant=\(variant.name) runs=\(count.runs) "
                    + "audited=\(count.audited) runsWithElementless=\(count.elementlessRuns)")
            }
            guard Date().timeIntervalSince(started) < Self.budget else { break }
        }
    }

    /// One launch, scrolled to the end as the gate's test is, and one audit.
    private func diagnoseOnce(_ variant: Variant, round: Int) throws -> Outcome {
        if variant.afterAX3 {
            let large = try launch(variant, extraArguments: [
                "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXL",
            ])
            settle(8)
            large.terminate()
        }
        let app = try launch(variant)
        defer { app.terminate() }
        var outcome = Outcome()
        guard app.navigationBars["外部工具访问"].exists else {
            XCTFail("\(variant.name): the external tools page did not open")
            outcome.status = "no-page"
            return outcome
        }
        guard waitForPairing(in: app, variant) else {
            outcome.status = "not-paired"
            return outcome
        }
        let logRowHittable = scrollToTheEnd(of: app, variant)
        outcome = audit(app, named: "\(variant.name) round=\(round)")
        outcome.logRowHittable = logRowHittable
        // Only after the audit: queries before it change what it reports.
        if variant.name == "control", round == 1 {
            print("AUDIT-DIAG-TREE-BEGIN\n\(app.debugDescription)\nAUDIT-DIAG-TREE-END")
        }
        return outcome
    }

    /// As the gate's `launchPhoneLink`, with the variant's arguments.
    private func launch(_ variant: Variant, extraArguments: [String] = []) throws -> XCUIApplication {
        let app = try AppLaunch.make(mode: "proxy", page: "settings")
        app.launchArguments += ["-AnixOpsSettingsPage", "computers"] + extraArguments
        app.launchArguments += ["-AnixOpsDemoPhoneLink", "paired"]
        if !variant.hide.isEmpty {
            app.launchArguments += ["-AnixOpsAuditHide", variant.hide.joined(separator: ",")]
        }
        if !variant.cut.isEmpty {
            app.launchArguments += ["-AnixOpsAuditCut", variant.cut.joined(separator: ",")]
        }
        app.launch()
        let toggle = app.descendants(matching: .any).matching(identifier: "settings.mcp.enabled").firstMatch
        let noToggle = variant.drops("enabledToggle") || variant.drops("enabledSection")
        let anchor = noToggle ? app.navigationBars["外部工具访问"] : toggle
        // A cold simulator's first launch may come up without its arguments.
        if !anchor.waitForExistence(timeout: 30), !anchor.exists {
            app.terminate()
            app.launch()
            _ = anchor.waitForExistence(timeout: 30)
        }
        return app
    }

    /// The demo pairs its computers after the page appears. The gate waits for the content picker; a variant without
    /// it waits for a computer's name, and one without both just waits.
    private func waitForPairing(in app: XCUIApplication, _ variant: Variant) -> Bool {
        let noPicker = variant.drops("picker") || variant.drops("permissionSection")
        let noName = variant.drops("computerTexts") || variant.drops("computerRows") || variant.drops("computerSection")
        if !noPicker {
            let picker = app.descendants(matching: .any).matching(identifier: "settings.mcp.content").firstMatch
            let ready = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == YES"), object: picker)
            return XCTWaiter.wait(for: [ready], timeout: 30) == .completed
        }
        if !noName {
            let found = app.staticTexts["MacBook Pro"].waitForExistence(timeout: 30)
            settle(3)
            return found
        }
        settle(12)
        return true
    }

    /// The swipes of the gate's `scrollToTheEnd`. Without the log row there is nothing to stop at: all the swipes, which
    /// leave the list at its end.
    private func scrollToTheEnd(of app: XCUIApplication, _ variant: Variant) -> Bool {
        if variant.drops("logRow") {
            for _ in 0..<6 { app.swipeUp() }
            return false
        }
        let log = app.descendants(matching: .any).matching(identifier: "settings.mcp.log").firstMatch
        for _ in 0..<5 where !log.isHittable { app.swipeUp() }
        app.swipeUp()
        return log.isHittable
    }

    /// The audit of the gate (`audit(_:named:proofs:)`: every type but contrast, the same queries for each issue, the
    /// same re-runs after a timeout), ignoring every issue.
    private func audit(_ app: XCUIApplication, named name: String) -> Outcome {
        var outcome = Outcome()
        let handle: (XCUIAccessibilityAuditIssue) -> Bool = { issue in
            outcome.issues += 1
            print("AUDIT-DIAG-ISSUE \(name) type=\(issue.auditType.rawValue) "
                + "element=\(issue.element?.label ?? "-") frame=\(issue.element?.frame ?? .null) "
                + "window=\(app.windows.firstMatch.frame) navbar=\(app.navigationBars.firstMatch.frame) "
                + "tabbar=\(app.tabBars.firstMatch.frame) "
                + "compact=\(issue.compactDescription) detail=\(issue.detailedDescription)")
            if issue.element == nil {
                if issue.auditType == .dynamicType {
                    outcome.elementless += 1
                }
                print("AUDIT-DIAG-ELEMENTLESS \(name) \(String(reflecting: issue))")
            }
            return true
        }
        for attempt in 1...3 {
            do {
                try app.performAccessibilityAudit(for: XCUIAccessibilityAuditType.all.subtracting(.contrast), handle)
                outcome.status = "ok"
                break
            } catch {
                let code = error as NSError
                outcome.status = "audit-error-\(code.code)"
                print("AUDIT-DIAG-ERROR \(name) attempt=\(attempt) \(code.domain) \(code.code)")
                guard code.code == -56 else { break }
                // The abandoned audit keeps running; the next one, or the next launch, waits for it.
                settle(15)
                if outcome.issues > 0 { break }
            }
        }
        return outcome
    }

    private func settle(_ seconds: TimeInterval) {
        let idle = expectation(description: "settle")
        idle.isInverted = true
        wait(for: [idle], timeout: seconds)
    }
}
