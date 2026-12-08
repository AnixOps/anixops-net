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
    /// Launches the app on a mode and a route (the `-AnixOpsSection` value, `section:subpage` on the Mac).
    let launch: (_ mode: String, _ route: String) throws -> XCUIApplication

    private var results: [ParityResult] = []

    init(platform: String, launch: @escaping (_ mode: String, _ route: String) throws -> XCUIApplication) {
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

    private func walk(_ entries: [ParityEntry]) {
        var groups: [String: [ParityEntry]] = [:]
        var order: [String] = []
        for entry in entries {
            let key = [entry.mode ?? "proxy", entry.route ?? "home", (entry.open ?? []).joined(separator: ",")].joined(separator: "|")
            if groups[key] == nil { order.append(key) }
            groups[key, default: []].append(entry)
        }
        for key in order {
            let members = groups[key] ?? []
            guard let first = members.first else { continue }
            var app: XCUIApplication?
            var stopped: String?
            do {
                let launched = try launch(first.mode ?? "proxy", first.route ?? "home")
                app = launched
                for step in first.open ?? [] {
                    let control = element(step, in: launched)
                    guard control.waitForExistence(timeout: 20) else {
                        stopped = "the step '\(step)' that opens the entries could not be taken"
                        break
                    }
                    guard control.exists else {
                        stopped = "the step '\(step)' that opens the entries could not be taken: the control vanished"
                        break
                    }
                    press(control)
                    Thread.sleep(forTimeInterval: 0.8)
                }
            } catch {
                stopped = "the page could not be reached: \(error)"
            }
            for entry in members {
                var problems: [String]
                if let stopped {
                    problems = [stopped]
                } else if let app {
                    problems = probe(entry, in: app)
                } else {
                    problems = ["the app did not start"]
                }
                results.append(ParityResult(feature: entry.feature, locator: entry.locator, result: problems.isEmpty ? "pass" : "fail", problems: problems))
            }
            app?.terminate()
        }
    }

    private func element(_ identifier: String, in app: XCUIApplication) -> XCUIElement {
        let byIdentifier = app.descendants(matching: .any).matching(identifier: identifier).firstMatch
        #if os(macOS)
        // The Settings window's tabs are radio buttons of a tab group, which AppKit may not give the identifier set on
        // the tab item; they are then found by their title (`MacSettingsTab`), still by the step's name.
        if let title = Self.settingsTabTitles[identifier], !byIdentifier.exists {
            let tab = app.tabGroups.radioButtons[title].firstMatch
            if tab.exists { return tab }
        }
        #endif
        return byIdentifier
    }

    private static let settingsTabTitles = [
        "settings.tab.general": "通用",
        "settings.tab.connection": "连接",
        "settings.tab.appearance": "外观",
        "settings.tab.notifications": "通知",
        "settings.tab.privacy": "隐私",
        "settings.tab.advanced": "高级",
    ]

    private func press(_ element: XCUIElement) {
        #if os(macOS)
        element.click()
        #else
        element.tap()
        #endif
    }

    private func probe(_ entry: ParityEntry, in app: XCUIApplication) -> [String] {
        let isSystemSearch = entry.search == "system"
        let control = isSystemSearch ? app.searchFields.firstMatch : element(entry.locator, in: app)
        guard control.waitForExistence(timeout: 3) else {
            if isSystemSearch {
                return ["no search field (the system's .searchable) on the '\(entry.route ?? "home")' page for '\(entry.locator)'"]
            }
            return ["no control with the accessibility identifier '\(entry.locator)' on the '\(entry.route ?? "home")' page"]
        }
        guard control.exists else { return ["the control '\(entry.locator)' vanished while it was probed"] }
        var problems: [String] = []
        let operable = ["button", "switch", "field", "choice", "link", "shortcut"].contains(entry.kind)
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
        return (element.value as? String) ?? ""
    }

    /// The switch flips to what the app reports, and flips back. (Persistence over a restart is not checked.)
    private func ackToggle(_ control: XCUIElement) -> String? {
        guard let before = stateValue(of: control) else { return "the switch is gone before it could be operated" }
        press(control)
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
        press(control)
        let watched = element(target, in: app)
        let seen = waitFor(timeout: 30) { text(of: watched)?.localizedCaseInsensitiveContains(expected) ?? false }
        if !seen {
            if !watched.exists {
                return "the app did not answer the command: no element with the accessibility identifier '\(target)' to watch"
            }
            return "the app did not answer the command: '\(target)' never said '\(expected)'"
        }
        if control.exists { press(control) }
        return nil
    }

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
