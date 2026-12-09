import XCTest

/// The feature-parity gate on iOS and macOS (docs/release-gate-parity.md). Walks the runtime entries of the platform
/// in docs/parity/features.json, as `parity_gate.py plan` writes them: the control whose accessibilityIdentifier is the
/// entry's locator is on its page, is enabled and can be operated, and for a switch or the connection control the app
/// answered (the state comes back from the app, not from the test). The result is a JSON report of the same shape as
/// the desktops', attached to the test as `parity-report.json`; CI exports the attachment and `parity_gate.py evaluate`
/// judges it. A missing entry is not a test failure, because a missing entry is what the report is for; the test fails
/// only when the walk cannot run. An element that is not there is a `fail` row with its reason, never a pass or a
/// skip, and it is never read (reading the label or value of a missing element makes XCTest record a failure and
/// end the test before the report is attached): every read goes through a check that the element exists.
///
/// The plan arrives in the environment (`TEST_RUNNER_ANIXOPS_PARITY_PLAN`, the JSON itself), so the test process
/// reads and writes no file. The apps run on the demo data (`-AnixOpsDemo YES`), as every UI test does, so what an
/// entry `needs` is there; the result is what the interface shows, not what a real core answers.
struct ParityEntry: Decodable {
    struct Ack: Decodable {
        let type: String
        let target: String?
        let expectAfter: String?
    }

    let feature: String
    let locator: String
    let kind: String
    let page: String
    let route: String?
    let mode: String?
    let open: [String]?
    let enabled: String?
    let ack: Ack?
    let accelerator: String?
    /// `system` for a field that is the system's `.searchable` (SwiftUI cannot give it an identifier): the runner finds
    /// it by its type, the search field on the page, instead of by the locator.
    let search: String?
}

struct ParityResult: Encodable {
    let feature: String
    let locator: String
    let result: String
    let problems: [String]
}

private struct ParityPlan: Decodable {
    let entries: [ParityEntry]
}

private struct ParityReport: Encodable {
    let platform: String
    let results: [ParityResult]
    let placeholderHits: [String]
    let harnessError: String?

    enum CodingKeys: String, CodingKey {
        case platform, results
        case placeholderHits = "placeholder_hits"
        case harnessError = "harness_error"
    }
}

/// Why a launch could not be done; thrown (not asserted) so that the walk goes on and the entry fails with it.
struct ParityLaunchError: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

final class ParityGate {
    let platform: String
    /// Launches the app on a mode and a route (the `-AnixOpsSection` value, `section:subpage` with the subpage as
    /// `-AnixOpsSubpage`), with the demo's session when the entry needs it (`last-session`: the tunnel is off).
    let launch: (_ mode: String, _ route: String, _ session: String?) throws -> XCUIApplication

    private var results: [ParityResult] = []

    init(platform: String, launch: @escaping (_ mode: String, _ route: String, _ session: String?) throws -> XCUIApplication) {
        self.platform = platform
        self.launch = launch
    }

    /// Walks the plan and returns the report as JSON. Never throws for an entry; `harness` says why the walk stopped.
    func run(planJSON: String?) -> Data {
        var harness: String?
        do {
            guard let text = planJSON else {
                throw ParityLaunchError("set TEST_RUNNER_ANIXOPS_PARITY_PLAN to the plan of parity_gate.py plan")
            }
            let plan = try JSONDecoder.snake.decode(ParityPlan.self, from: Data(text.utf8))
            walk(plan.entries)
        } catch {
            harness = "\(error)"
        }
        let report = ParityReport(platform: platform, results: results, placeholderHits: [], harnessError: harness)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return (try? encoder.encode(report)) ?? Data("{\"platform\":\"\(platform)\",\"results\":[],\"harness_error\":\"the report could not be encoded\"}".utf8)
    }

    /// The demo is connected when it starts; the entry that connects needs it off, so pressing it has something to do.
    private func session(for entry: ParityEntry) -> String? {
        entry.ack?.type == "watch" && entry.ack?.expectAfter == "connected" ? "last-session" : nil
    }

    private func walk(_ entries: [ParityEntry]) {
        var groups: [String: [ParityEntry]] = [:]
        var order: [String] = []
        for entry in entries {
            let key = [entry.mode ?? "proxy", entry.route ?? "home", (entry.open ?? []).joined(separator: ","), session(for: entry) ?? ""].joined(separator: "|")
            if groups[key] == nil { order.append(key) }
            groups[key, default: []].append(entry)
        }
        for key in order {
            let members = groups[key] ?? []
            guard let first = members.first else { continue }
            var app: XCUIApplication?
            var stopped: String?
            do {
                let launched = try launch(first.mode ?? "proxy", first.route ?? "home", session(for: first))
                app = launched
                for step in first.open ?? [] {
                    if let target = step.split(separator: ":", maxSplits: 1).last.map(String.init), step.hasPrefix("context:") {
                        // `context:<identifier>`: the context menu of the first row of that table (the Mac).
                        guard openContextMenu(of: target, in: launched) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken"
                            break
                        }
                        Thread.sleep(forTimeInterval: 0.8)
                        continue
                    }
                    if step.hasPrefix("context-empty:") {
                        // `context-empty:<identifier>`: the context menu of the empty part of that table (the Mac).
                        let table = element(String(step.dropFirst("context-empty:".count)), in: launched)
                        guard table.waitForExistence(timeout: 20) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken"
                            break
                        }
                        #if os(macOS)
                        guard table.isHittable else {
                            stopped = "the step '\(step)' that opens the entries could not be taken: it cannot be hit"
                            break
                        }
                        table.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.96)).rightClick()
                        #endif
                        Thread.sleep(forTimeInterval: 0.8)
                        continue
                    }
                    if step.hasPrefix("select:") {
                        // `select:<identifier>`: the first row of that list or table is opened (tapped, or clicked).
                        guard selectFirstRow(of: String(step.dropFirst("select:".count)), in: launched) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken"
                            break
                        }
                        Thread.sleep(forTimeInterval: 1)
                        continue
                    }
                    if step.hasPrefix("type:") {
                        // `type:<identifier>=<text>`: the text is typed into that field.
                        let body = String(step.dropFirst("type:".count))
                        let parts = body.split(separator: "=", maxSplits: 1).map(String.init)
                        guard parts.count == 2, let field = findStep(parts[0], in: launched) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken"
                            break
                        }
                        guard press(field) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken: the field cannot be hit"
                            break
                        }
                        field.typeText(parts[1])
                        Thread.sleep(forTimeInterval: 0.8)
                        continue
                    }
                    guard let control = findStep(step, in: launched) else {
                        stopped = "the step '\(step)' that opens the entries could not be taken"
                        break
                    }
                    guard press(control) else {
                        stopped = "the step '\(step)' that opens the entries could not be taken: it cannot be hit"
                        break
                    }
                    Thread.sleep(forTimeInterval: 0.8)
                }
            } catch {
                stopped = "the page could not be reached: \(error)"
            }
            if let stopped {
                for entry in members {
                    results.append(ParityResult(feature: entry.feature, locator: entry.locator, result: "fail", problems: [stopped]))
                }
            } else if let app {
                walkPage(members, in: app)
            } else {
                for entry in members {
                    results.append(ParityResult(feature: entry.feature, locator: entry.locator, result: "fail", problems: ["the app did not start"]))
                }
            }
            app?.terminate()
        }
    }

    /// How many screens down a page is looked through for an entry that is not on the first one. A list that is longer
    /// than the window keeps the rows outside it out of the accessibility tree, so an entry below the fold is found
    /// only after the page is scrolled to it.
    private static let scrollSteps = 8

    /// Probes the entries of one page: the ones in the window now, then, scrolling down a screen at a time, the ones
    /// that were below it. What is still not there after the last screen fails with that reason.
    private func walkPage(_ members: [ParityEntry], in app: XCUIApplication) {
        var pending = members
        var step = 0
        while !pending.isEmpty {
            let last = step == Self.scrollSteps
            var waiting: [ParityEntry] = []
            for entry in pending {
                let control = locate(entry, in: app)
                // The first screen gets a moment to settle; below it, an element is there or it is not.
                let there = step == 0 && entry.locator == members.first?.locator
                    ? control.waitForExistence(timeout: 5)
                    : control.exists
                if there && (last || isReady(control, entry)) {
                    record(entry, probe(entry, control: control, in: app))
                } else if last {
                    record(entry, [missingReason(entry)])
                } else {
                    waiting.append(entry)
                }
            }
            pending = waiting
            if pending.isEmpty { break }
            scrollDown(app)
            step += 1
        }
    }

    private func record(_ entry: ParityEntry, _ problems: [String]) {
        results.append(ParityResult(feature: entry.feature, locator: entry.locator, result: problems.isEmpty ? "pass" : "fail", problems: problems))
    }

    private func missingReason(_ entry: ParityEntry) -> String {
        if entry.search == "system" {
            return "no search field (the system's .searchable) on the '\(entry.route ?? "home")' page for '\(entry.locator)'"
        }
        return "no control with the accessibility identifier '\(entry.locator)' on the '\(entry.route ?? "home")' page"
    }

    /// An element that is there is looked at once it can be hit, or at once when it is disabled or not operable (the
    /// probe says why); one that is there but covered or outside the window waits for the next screen.
    private func isReady(_ control: XCUIElement, _ entry: ParityEntry) -> Bool {
        guard control.exists else { return false }
        guard Self.operableKinds.contains(entry.kind), entry.kind != "shortcut", control.isEnabled else { return true }
        return control.isHittable
    }

    private static let operableKinds = ["button", "switch", "field", "choice", "link", "shortcut"]

    private func scrollDown(_ app: XCUIApplication) {
        #if os(macOS)
        let window = app.windows.firstMatch
        if window.exists { window.scroll(byDeltaX: 0, deltaY: -420) }
        #else
        app.swipeUp(velocity: .slow)
        #endif
    }

    /// Taps or clicks the first row of the list or table with that identifier.
    private func selectFirstRow(of identifier: String, in app: XCUIApplication) -> Bool {
        let list = element(identifier, in: app)
        guard list.waitForExistence(timeout: 20) else { return false }
        #if os(macOS)
        let row = list.tableRows.firstMatch
        guard row.waitForExistence(timeout: 5), row.isHittable else { return false }
        row.click()
        #else
        let row = list.cells.firstMatch
        guard row.waitForExistence(timeout: 5), row.isHittable else { return false }
        row.tap()
        #endif
        return true
    }

    /// Opens the context menu of the first row of the list or table with that identifier, or of the element itself.
    private func openContextMenu(of identifier: String, in app: XCUIApplication) -> Bool {
        let list = element(identifier, in: app)
        guard list.waitForExistence(timeout: 20) else { return false }
        #if os(macOS)
        let row = list.tableRows.firstMatch
        let target = row.exists ? row : list
        guard target.isHittable else { return false }
        target.rightClick()
        return true
        #else
        guard list.isHittable else { return false }
        list.press(forDuration: 1)
        return true
        #endif
    }

    /// Finds an entry that opens the others (a row, a tab): on the first screen, which gets a few seconds to settle, or
    /// below it.
    private func findStep(_ step: String, in app: XCUIApplication) -> XCUIElement? {
        let settle = Date().addingTimeInterval(15)
        var screen = 0
        while true {
            let candidates = stepCandidates(step, in: app)
            for candidate in candidates where candidate.exists && candidate.isHittable {
                return candidate
            }
            if screen == 0, Date() < settle {
                Thread.sleep(forTimeInterval: 0.5)
                continue
            }
            if screen >= Self.scrollSteps { return nil }
            scrollDown(app)
            screen += 1
        }
    }

    private func element(_ identifier: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    /// The control a step names: by its identifier, or, when the app gives none, by its visible name.
    private func stepCandidates(_ step: String, in app: XCUIApplication) -> [XCUIElement] {
        var candidates = [element(step, in: app)]
        // A field with no identifier of its own is found by its name or its hint.
        candidates.append(app.textFields[step].firstMatch)
        candidates.append(app.secureTextFields[step].firstMatch)
        #if os(macOS)
        // The Settings window's tabs are items of its toolbar (or radio buttons of a tab group), which AppKit may not
        // give the identifier set on the tab item; they are then found by their title (`MacSettingsTab`), still by the
        // step's name.
        if let title = Self.settingsTabTitles[step] {
            candidates.append(app.toolbars.buttons[title].firstMatch)
            candidates.append(app.tabGroups.radioButtons[title].firstMatch)
            candidates.append(app.radioButtons[title].firstMatch)
            candidates.append(app.buttons[title].firstMatch)
        }
        // A button, a menu button or an item of a menu, found by its visible name.
        candidates.append(app.buttons[step].firstMatch)
        candidates.append(app.menuButtons[step].firstMatch)
        candidates.append(app.popUpButtons[step].firstMatch)
        candidates.append(app.menuItems[step].firstMatch)
        candidates.append(app.tableRows.containing(.staticText, identifier: step).firstMatch)
        #else
        // A row of a list has no identifier of its own: it is found by its visible name.
        candidates.append(app.buttons[step].firstMatch)
        candidates.append(app.cells.containing(.staticText, identifier: step).firstMatch)
        candidates.append(app.staticTexts[step].firstMatch)
        #endif
        return candidates
    }

    private static let settingsTabTitles = [
        "settings.tab.general": "通用",
        "settings.tab.connection": "连接",
        "settings.tab.appearance": "外观",
        "settings.tab.notifications": "通知",
        "settings.tab.privacy": "隐私",
        "settings.tab.advanced": "高级",
    ]

    /// The control an entry names: the system's search field by its type, anything else by its identifier.
    private func locate(_ entry: ParityEntry, in app: XCUIApplication) -> XCUIElement {
        entry.search == "system" ? app.searchFields.firstMatch : element(entry.locator, in: app)
    }

    /// Presses a control that can be hit; false when it is not there or cannot be hit (XCTest ends the whole test on
    /// a press that cannot be done, and the report with it).
    @discardableResult
    private func press(_ element: XCUIElement) -> Bool {
        guard element.exists, element.isHittable else { return false }
        #if os(macOS)
        element.click()
        #else
        // A switch's element is its whole row, and a tap in the middle of it is on the label, which does not flip it:
        // the tap is at the switch, at the row's trailing end.
        if element.elementType == .switch {
            element.coordinate(withNormalizedOffset: CGVector(dx: 0.93, dy: 0.5)).tap()
        } else {
            element.tap()
        }
        #endif
        return true
    }

    private func probe(_ entry: ParityEntry, control: XCUIElement, in app: XCUIApplication) -> [String] {
        guard control.exists else { return ["the control '\(entry.locator)' vanished while it was probed"] }
        var problems: [String] = []
        let operable = Self.operableKinds.contains(entry.kind)
        if operable && !control.isEnabled && entry.enabled != "conditional" {
            problems.append("it is disabled")
        }
        if operable && control.isEnabled && entry.kind != "shortcut" && !control.isHittable {
            problems.append("it cannot be hit: it is covered or outside the window")
        }
        if operable && control.label.isEmpty && control.title.isEmpty && control.value == nil {
            problems.append("it has no name")
        }
        if problems.isEmpty, control.isEnabled, let ack = entry.ack {
            switch ack.type {
            case "toggle":
                if let problem = ackToggle(control) { problems.append(problem) }
            case "watch":
                if let problem = ackWatch(control, ack: ack, in: app) { problems.append(problem) }
            default:
                break
            }
        }
        return problems
    }

    /// What the element says, or nil when it is not there (it is never read when missing).
    private func text(of element: XCUIElement) -> String? {
        guard element.exists else { return nil }
        let value = (element.value as? String) ?? ""
        return [element.label, value].joined(separator: " ")
    }

    private func stateValue(of element: XCUIElement) -> String? {
        guard element.exists else { return nil }
        // A switch says "0" or "1" as a string on iOS and as a number on the Mac.
        if let number = element.value as? NSNumber { return number.stringValue }
        return (element.value as? String) ?? ""
    }

    /// The switch flips to what the app reports, and flips back. (Persistence over a restart is not checked.)
    private func ackToggle(_ control: XCUIElement) -> String? {
        guard let before = stateValue(of: control) else { return "the switch is gone before it could be operated" }
        guard press(control) else { return "it cannot be hit: it is covered or outside the window" }
        let flipped = waitFor(timeout: 10) {
            guard let now = stateValue(of: control) else { return false }
            return now != before
        }
        if !flipped {
            return control.exists
                ? "the app did not answer the toggle: the state stayed '\(before)'"
                : "the switch vanished after it was operated"
        }
        if control.exists { press(control) }
        return nil
    }

    /// After pressing it, the target element says what the app answered.
    private func ackWatch(_ control: XCUIElement, ack: ParityEntry.Ack, in app: XCUIApplication) -> String? {
        guard let target = ack.target, let expected = ack.expectAfter else { return "the entry has no target to watch" }
        guard control.exists else { return "the control is gone before it could be operated" }
        guard press(control) else { return "it cannot be hit: it is covered or outside the window" }
        let watched = element(target, in: app)
        // The manifest names the state, the app says it in the language the walk runs in.
        let said = Self.stateWords[expected] ?? expected
        let seen = waitFor(timeout: 30) { text(of: watched)?.localizedCaseInsensitiveContains(said) ?? false }
        if !seen {
            if !watched.exists {
                return "the app did not answer the command: no element with the accessibility identifier '\(target)' to watch"
            }
            return "the app did not answer the command: '\(target)' never said '\(expected)'"
        }
        if control.exists { press(control) }
        return nil
    }

    private static let stateWords = ["connected": "已连接", "disconnected": "未连接"]

    private func waitFor(timeout: TimeInterval, _ condition: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if condition() { return true }
            Thread.sleep(forTimeInterval: 0.5)
        }
        return condition()
    }
}

private extension JSONDecoder {
    static var snake: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }
}

extension XCTestCase {
    /// Attaches the report the way CI picks it up (`xcresulttool export attachments`, then `parity_gate.py collect`).
    func attachParityReport(_ data: Data) {
        let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
        attachment.name = "parity-report.json"
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
