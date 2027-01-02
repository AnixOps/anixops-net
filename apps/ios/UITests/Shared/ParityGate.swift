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
    /// What the demo must have for the entry (`nodes`, `connected`, `disconnected`, ...). Most are what the demo has by
    /// default; the ones that change how the app is launched are in `ParityGate.launchArguments(for:)`.
    let needs: [String]?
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
    /// `extra` holds the launch arguments an entry's `needs` ask for (`launchArguments(for:)`).
    let launch: (_ mode: String, _ route: String, _ session: String?, _ extra: [String]) throws -> XCUIApplication

    private var results: [ParityResult] = []

    init(platform: String, launch: @escaping (_ mode: String, _ route: String, _ session: String?, _ extra: [String]) throws -> XCUIApplication) {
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

    /// The demo is connected when it starts; the entry that connects needs it off, so pressing it has something to do,
    /// and so does an entry that is only there while nothing is connected (`needs: disconnected`).
    private func session(for entry: ParityEntry) -> String? {
        if entry.needs?.contains("disconnected") == true {
            return "last-session"
        }
        return entry.ack?.type == "watch" && entry.ack?.expectAfter == "connected" ? "last-session" : nil
    }

    /// The launch arguments that the demo's data needs where it is not the default: the home page's exit address card
    /// (and on iPhone the 流量去向 card) is one the user adds in the edit sheet, so the demo is launched with a layout
    /// that shows it.
    static func launchArguments(for needs: [String]?) -> [String] {
        var arguments: [String] = []
        for need in needs ?? [] {
            if need == "exit_ip_card" {
                arguments += ["-home-dashboard-layout", "speed,usage,latency,connections,recent,top_hosts,rules,events,exit_ip,-network,-dns,-groups"]
            }
            if need == "top_hosts_card" {
                // 流量去向 is a card the iPhone's user adds in the edit sheet.
                arguments += ["-home-dashboard-layout", "speed,usage,top_hosts,connections,latency,recent,-rules,-events,-exit_ip,-network,-dns,-groups"]
            }
            if need == "mesh_page" {
                // The 组网 page opens at launch; the demo has a network that can be edited.
                arguments += ["-AnixOpsMesh", "members"]
            }
            if need == "mesh_edit" {
                // The Mac opens the edit sheet of the demo's network at launch (the sheet's controls are the entries).
                arguments += ["-AnixOpsMesh", "edit", "-AnixOpsSubpage", "edit"]
            }
        }
        return arguments
    }

    private func walk(_ entries: [ParityEntry]) {
        var groups: [String: [ParityEntry]] = [:]
        var order: [String] = []
        for entry in entries {
            let key = [
                entry.mode ?? "proxy", entry.route ?? "home", (entry.open ?? []).joined(separator: ","), session(for: entry) ?? "",
                Self.launchArguments(for: entry.needs).joined(separator: " "),
            ].joined(separator: "|")
            if groups[key] == nil { order.append(key) }
            groups[key, default: []].append(entry)
        }
        for key in order {
            let members = groups[key] ?? []
            guard let first = members.first else { continue }
            var app: XCUIApplication?
            var stopped: String?
            do {
                let launched = try launch(first.mode ?? "proxy", first.route ?? "home", session(for: first), Self.launchArguments(for: first.needs))
                app = launched
                for (stepIndex, step) in (first.open ?? []).enumerated() {
                    if let target = step.split(separator: ":", maxSplits: 1).last.map(String.init), step.hasPrefix("context:") {
                        // `context:<identifier>`: the context menu of the first row of that table (the Mac).
                        guard openContextMenu(of: target, in: launched) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken" + stepNote(launched)
                            break
                        }
                        Thread.sleep(forTimeInterval: 0.8)
                        continue
                    }
                    if step.hasPrefix("context-empty:") {
                        // `context-empty:<identifier>`: the context menu of the empty part of that table (the Mac).
                        let table = element(String(step.dropFirst("context-empty:".count)), in: launched)
                        guard table.waitForExistence(timeout: 20) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken" + stepNote(launched)
                            break
                        }
                        #if os(macOS)
                        guard table.isHittable else {
                            stopped = "the step '\(step)' that opens the entries could not be taken: it cannot be hit" + stepNote(launched)
                            break
                        }
                        table.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.96)).rightClick()
                        #endif
                        Thread.sleep(forTimeInterval: 0.8)
                        continue
                    }
                    if step.hasPrefix("select:") {
                        // `select:<identifier>`: the first row of that list or table is opened (tapped, or clicked);
                        // `select:<identifier>=<text>`: the row that says that text.
                        let body = String(step.dropFirst("select:".count))
                        let parts = body.split(separator: "=", maxSplits: 1).map(String.init)
                        guard let list = parts.first, selectRow(of: list, containing: parts.count == 2 ? parts[1] : nil, in: launched) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken" + stepNote(launched)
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
                            stopped = "the step '\(step)' that opens the entries could not be taken" + stepNote(launched)
                            break
                        }
                        guard press(field) else {
                            stopped = "the step '\(step)' that opens the entries could not be taken: the field cannot be hit" + stepNote(launched)
                            break
                        }
                        field.typeText(parts[1])
                        Thread.sleep(forTimeInterval: 0.8)
                        continue
                    }
                    if step.hasPrefix("lead:") {
                        // `lead:<identifier>`: a menu in a list row, whose element is the whole row but whose label is only
                        // at its leading end; a tap in the middle of the row misses it and opens nothing.
                        let name = String(step.dropFirst("lead:".count))
                        guard let row = findStep(name, in: launched), row.isHittable else {
                            stopped = "the step '\(step)' that opens the entries could not be taken" + stepNote(launched)
                            break
                        }
                        #if os(iOS)
                        row.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.5)).tap()
                        #else
                        row.click()
                        #endif
                        Thread.sleep(forTimeInterval: 0.8)
                        continue
                    }
                    guard let control = findStep(step, in: launched) else {
                        stopped = "the step '\(step)' that opens the entries could not be taken" + stepNote(launched)
                        break
                    }
                    guard press(control) else {
                        stopped = "the step '\(step)' that opens the entries could not be taken: it cannot be hit" + stepNote(launched)
                        break
                    }
                    Thread.sleep(forTimeInterval: 0.8)
                    #if os(iOS)
                    // An item of a menu that has just opened can lose its tap (parity run 48386960848, P7: the menu was
                    // still open with its items listed and the sheet it opens never came). A tapped item closes the menu, so
                    // an item that is still there under the menu's backdrop was not tapped; it is pressed once more, only
                    // then. The page still has to show what the item opens.
                    if stepIndex > 0, control.exists, control.isHittable, launched.otherElements["AdditionalDimmingOverlay"].exists {
                        _ = press(control)
                        Thread.sleep(forTimeInterval: 0.8)
                    }
                    #endif
                }
            } catch {
                stopped = "the page could not be reached: \(error)"
            }
            if let stopped {
                for entry in members {
                    results.append(ParityResult(feature: entry.feature, locator: entry.locator, result: "fail", problems: [stopped]))
                }
            } else if let app {
                screenNote = nil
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
        // The entries that operate their control (a switch that is flipped, the connect button) come last: pressing
        // one can close the menu or page the others are in.
        var pending = members.filter { $0.ack == nil } + members.filter { $0.ack != nil }
        let firstLocator = pending.first?.locator
        var step = 0
        #if os(macOS)
        // A search field the toolbar folded away comes back with the Find shortcut.
        if members.contains(where: { $0.search == "system" }), !app.searchFields.firstMatch.exists {
            app.typeKey("f", modifierFlags: .command)
            if !app.searchFields.firstMatch.waitForExistence(timeout: 4) {
                // A window too narrow for the field shows it as a button of the toolbar; the button opens it.
                let says = NSPredicate(format: "label CONTAINS[c] '搜索' OR label CONTAINS[c] 'search' OR identifier CONTAINS[c] 'search'")
                let button = app.toolbars.buttons.matching(says).firstMatch
                if button.exists, button.isHittable {
                    button.click()
                    _ = app.searchFields.firstMatch.waitForExistence(timeout: 4)
                }
            }
        }
        #endif
        while !pending.isEmpty {
            let last = step == Self.scrollSteps
            var waiting: [ParityEntry] = []
            for entry in pending {
                let control = locate(entry, in: app)
                // At the last screen, a control that is there but cannot be hit is scrolled to by itself (it can be on
                // the other side of the window from where the others were).
                if last {
                    for _ in 0..<10 where control.exists && !control.isHittable && Self.operableKinds.contains(entry.kind) {
                        scrollToward(control, in: app)
                    }
                }
                // The first screen gets a moment to settle; below it, an element is there or it is not.
                let there = step == 0 && entry.locator == firstLocator
                    ? control.waitForExistence(timeout: 5)
                    : control.exists
                if there && (last || isReady(control, entry)) {
                    record(entry, probe(entry, control: control, in: app))
                } else if last {
                    record(entry, [missingReason(entry) + onScreen(app)])
                } else {
                    waiting.append(entry)
                }
            }
            pending = waiting
            if pending.isEmpty { break }
            // Toward the first entry that is there but cannot be hit; else down, to what is not there yet.
            let stuck = pending.map { locate($0, in: app) }.first { $0.exists }
            scrollToward(stuck, in: app)
            step += 1
        }
    }

    /// What the page had when an entry was not there: the identifiers on screen, for the report's reader (a failure
    /// that says only "missing" cannot be told from a page that never opened). Read once per page.
    private var screenNote: String?

    private func onScreen(_ app: XCUIApplication) -> String {
        if let screenNote { return screenNote }
        let text = app.debugDescription
        var seen: [String] = []
        if let pattern = try? NSRegularExpression(pattern: "identifier: '([^']+)'") {
            let whole = NSRange(text.startIndex..., in: text)
            for match in pattern.matches(in: text, range: whole) {
                guard match.numberOfRanges > 1, let range = Range(match.range(at: 1), in: text) else { continue }
                let name = String(text[range])
                // The system's own items (`_XCUI:…`, `_…Requested:`) and generated ones (UUIDs) say nothing.
                if name.hasPrefix("_") || UUID(uuidString: name) != nil { continue }
                if !seen.contains(name) { seen.append(name) }
                if seen.count >= 80 { break }
            }
        }
        // What has no identifier is told by its label (the rows and menu items of a page).
        var labels: [String] = []
        if let pattern = try? NSRegularExpression(pattern: "label: '([^']+)'") {
            let whole = NSRange(text.startIndex..., in: text)
            for match in pattern.matches(in: text, range: whole) {
                guard match.numberOfRanges > 1, let range = Range(match.range(at: 1), in: text) else { continue }
                let name = String(text[range])
                if !labels.contains(name) && !seen.contains(name) { labels.append(name) }
                if labels.count >= 40 { break }
            }
        }
        let named = labels.isEmpty ? "" : "; labels: \(labels.joined(separator: " | "))"
        let note = seen.isEmpty ? " (nothing with an identifier is on screen\(named))" : " (on screen: \(seen.joined(separator: ", "))\(named))"
        screenNote = note
        return note
    }

    /// What was on screen when a step could not be taken, read fresh.
    private func stepNote(_ app: XCUIApplication) -> String {
        screenNote = nil
        return onScreen(app)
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

    /// Which way a mouse-wheel delta of the Mac's `scroll(byDeltaX:deltaY:)` moves the content; learnt in the walk, from
    /// a control that does not move when scrolled (the first guess is the usual one: negative shows what is below).
    private var macScrollSign: CGFloat = -1

    private func scrollDown(_ app: XCUIApplication) {
        scroll(app, down: true)
    }

    private func scroll(_ app: XCUIApplication, down: Bool) {
        #if os(macOS)
        // The Settings window is its own window; scroll that one when it is open, else the first.
        let settings = app.windows.matching(identifier: "com_apple_SwiftUI_Settings_window").firstMatch
        let window = settings.exists ? settings : app.windows.firstMatch
        guard window.exists else { return }
        // The Settings window moves and resizes itself a moment after a switch changes the page's height; a wheel sent
        // to a scroll view that is still moving ends the whole test ("unable to find hit point"). Wait for the frame to
        // hold still first.
        var last = window.frame
        for _ in 0..<10 {
            Thread.sleep(forTimeInterval: 0.3)
            let now = window.frame
            if now == last { break }
            last = now
        }
        // The wheel goes to a scroll area: the biggest one of the window (the page, not the sidebar) is the one scrolled;
        // a window without one takes it itself.
        var target = window
        var area: CGFloat = 0
        for view in window.scrollViews.allElementsBoundByIndex where view.exists {
            // What of it is in the window (a form laid out taller than the window is clipped to it); of equals the first,
            // the outermost, is kept: a scroll view inside another one does not scroll the page.
            let shown = view.frame.intersection(window.frame)
            let size = shown.isNull ? 0 : shown.width * shown.height
            if size > area + 1 {
                area = size
                target = view
            }
        }
        // XCTest ends the test when the element has no hit point; a scroll area that cannot be hit hands the wheel to
        // the window, and a window that cannot be hit is not scrolled.
        if !target.isHittable { target = window }
        guard target.isHittable else { return }
        target.scroll(byDeltaX: 0, deltaY: (down ? 1 : -1) * macScrollSign * 420)
        #else
        if down {
            app.swipeUp(velocity: .slow)
        } else {
            // Back up a page that went down far (the connect switch at the top of the home page, after the walk below
            // it): a slow swipe moves it a little, the usual one by a screen.
            app.swipeDown()
        }
        #endif
    }

    /// Scrolls the page toward a control that exists but cannot be hit: up when it is above the window (a page that an
    /// earlier entry scrolled down), else down. The Mac learns the wheel's direction when a scroll moves nothing.
    private func scrollToward(_ control: XCUIElement?, in app: XCUIApplication) {
        guard let control, control.exists else {
            scrollDown(app)
            return
        }
        let window = app.windows.firstMatch.frame
        let before = control.frame
        let above = before.maxY <= window.minY + 1
        #if os(iOS)
        // A tap on the status bar scrolls the page to its top.
        if above, app.statusBars.firstMatch.exists {
            app.statusBars.firstMatch.tap()
            Thread.sleep(forTimeInterval: 0.6)
            if control.isHittable { return }
        }
        #endif
        scroll(app, down: !above)
        #if os(iOS)
        if above, control.exists, control.frame == before {
            // A page with no bar to tap and a swipe that did not move it (it started on a card that takes the drag): a
            // drag that starts at the top of the window, over the page's first rows, is a scroll.
            let top = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.12))
            top.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.92)))
        }
        #endif
        #if os(macOS)
        Thread.sleep(forTimeInterval: 0.4)
        if control.exists, control.frame == before {
            macScrollSign = -macScrollSign
            scroll(app, down: !above)
            Thread.sleep(forTimeInterval: 0.4)
        }
        if control.exists, control.frame == before {
            // The wheel moved nothing either way: the page keys scroll the focused scroll area by a page.
            let window = app.windows.matching(identifier: "com_apple_SwiftUI_Settings_window").firstMatch
            let key: XCUIKeyboardKey = above ? .pageUp : .pageDown
            if window.exists, window.isHittable {
                window.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).hover()
            }
            app.typeKey(key, modifierFlags: [])
            Thread.sleep(forTimeInterval: 0.4)
        }
        #endif
    }

    /// Taps or clicks a row of the list or table with that identifier: the first one, or the one that says `text`.
    private func selectRow(of identifier: String, containing text: String?, in app: XCUIApplication) -> Bool {
        let list = element(identifier, in: app)
        guard list.waitForExistence(timeout: 20) else { return false }
        var candidates: [XCUIElement] = []
        if let text {
            let says = NSPredicate(format: "label CONTAINS %@", text)
            candidates.append(list.descendants(matching: .any).matching(says).firstMatch)
            // A cell of the Mac's table says its text as its value, not as its label.
            let valued = NSPredicate(format: "value CONTAINS %@", text)
            candidates.append(list.staticTexts.matching(valued).firstMatch)
        } else {
            #if os(macOS)
            candidates.append(list.tableRows.firstMatch)
            candidates.append(list.outlineRows.firstMatch)
            candidates.append(list.cells.firstMatch)
            #else
            candidates.append(list.cells.firstMatch)
            // An identifier on a list can land on its rows too: then the match is a row, or the page's first row is it.
            if list.elementType == .cell { candidates.append(list) }
            candidates.append(app.cells.firstMatch)
            #endif
        }
        if text == nil {
            // The list shows one row that says it is empty until the first read answers: the first real row is not
            // there before that.
            _ = waitFor(timeout: 15) { list.cells.count + list.tableRows.count >= 2 }
        }
        let deadline = Date().addingTimeInterval(8)
        while Date() < deadline {
            for row in candidates where row.exists && row.isHittable {
                #if os(macOS)
                row.click()
                #else
                row.tap()
                #endif
                return true
            }
            Thread.sleep(forTimeInterval: 0.5)
        }
        return false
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
            scrollToward(candidates.first { $0.exists }, in: app)
            screen += 1
        }
    }

    /// The element with that identifier. Two elements can carry one (the connect switch in the home page's card and the
    /// copy in its top bar, shown while the card is scrolled away): the one that can be hit is the one that is meant.
    private func element(_ identifier: String, in app: XCUIApplication) -> XCUIElement {
        let matches = app.descendants(matching: .any).matching(identifier: identifier)
        if matches.count > 1 {
            let all = matches.allElementsBoundByIndex.filter { $0.exists }
            // A container and the control inside it can both carry it (a menu item and the view around it): the one
            // that can be used is the one that is meant.
            if let usable = all.first(where: { $0.isHittable && $0.isEnabled }) { return usable }
            if let hit = all.first(where: { $0.isHittable }) { return hit }
            if let enabled = all.first(where: { $0.isEnabled }) { return enabled }
        }
        return matches.firstMatch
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
        // A segment of a segmented control (the inspector's tabs).
        candidates.append(app.radioButtons[step].firstMatch)
        candidates.append(app.segmentedControls.buttons[step].firstMatch)
        candidates.append(app.tableRows.containing(.staticText, identifier: step).firstMatch)
        #else
        // A row of a list has no identifier of its own: it is found by its visible name.
        candidates.append(app.buttons[step].firstMatch)
        // An item of an open menu (a menu's items are buttons or menu items, by the system's version).
        candidates.append(app.menuItems[step].firstMatch)
        candidates.append(app.cells.containing(.staticText, identifier: step).firstMatch)
        candidates.append(app.staticTexts[step].firstMatch)
        #endif
        // A row that says its value after its name ("WebSocket 消息, 3") is found by the name it starts with.
        let starts = NSPredicate(format: "label BEGINSWITH %@", step)
        candidates.append(app.buttons.matching(starts).firstMatch)
        candidates.append(app.links.matching(starts).firstMatch)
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
        guard entry.search == "system" else { return element(entry.locator, in: app) }
        let field = app.searchFields.firstMatch
        if field.exists { return field }
        // A search field with filter tokens can be reported as a text field; it is the one that says the search hint.
        let hinted = app.textFields.matching(NSPredicate(format: "placeholderValue CONTAINS '搜索' OR placeholderValue CONTAINS '筛选'")).firstMatch
        return hinted.exists ? hinted : field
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
        } else if element.identifier == "connect-switch" {
            // The connect button is a circle inside a larger frame. The point the interface offers for a tap on it was
            // seen at the frame's lower left corner (parity run 48365642515: {41.2, 118.8} in {{32, 36}, {92, 92}}), which
            // is outside the circle, and two taps there did nothing. The middle of the button is the button.
            element.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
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
            problems.append("it is disabled (\(control.elementType.rawValue), \(control.identifier))")
        }
        if operable && control.isEnabled && entry.kind != "shortcut" && !control.isHittable {
            problems.append("it cannot be hit: it is covered or outside the window (frame \(control.frame), window \(app.windows.firstMatch.frame))")
        }
        if operable && control.label.isEmpty && control.title.isEmpty && control.value == nil {
            problems.append("it has no name")
        }
        if problems.isEmpty, control.isEnabled, let ack = entry.ack {
            switch ack.type {
            case "toggle":
                if let problem = ackToggle(control, entry: entry, in: app) { problems.append(problem) }
            case "watch":
                if let problem = ackWatch(control, ack: ack, in: app) { problems.append(problem) }
            default:
                break
            }
        }
        return problems
    }

    #if os(iOS)
    /// Brings the page to its top, where the home page's connect button is below the top bar. A page that an earlier
    /// swipe left part way (parity run 48386960848: the button's frame was {{32, 46}, {92, 92}}, its middle under the top
    /// bar, while the passing run had it at y 134) takes a press on the bar and not on the button. The status bar scrolls a
    /// page to the top; a swipe down follows while the control still moves.
    private func scrollPageToTop(_ app: XCUIApplication, keeping control: XCUIElement) {
        if app.statusBars.firstMatch.exists {
            app.statusBars.firstMatch.tap()
            Thread.sleep(forTimeInterval: 0.8)
        }
        for _ in 0..<4 {
            settle(control)
            let before = control.exists ? control.frame : .zero
            app.swipeDown()
            settle(control)
            if !control.exists || control.frame == before { break }
        }
    }
    #endif

    /// Waits until the element's frame has not moved for half a second (at most four seconds).
    private func settle(_ element: XCUIElement) {
        var last = element.exists ? element.frame : .zero
        var still = 0
        let deadline = Date().addingTimeInterval(4)
        while still < 2, Date() < deadline {
            Thread.sleep(forTimeInterval: 0.25)
            let now = element.exists ? element.frame : .zero
            still = now == last ? still + 1 : 0
            last = now
        }
    }

    /// What the element says, or nil when it is not there (it is never read when missing).
    private func text(of element: XCUIElement) -> String? {
        guard element.exists else { return nil }
        let value = (element.value as? String) ?? ""
        return [element.label, value].joined(separator: " ")
    }

    private func stateValue(of element: XCUIElement) -> String? {
        guard element.exists else { return nil }
        // A switch says "0" or "1" as a string on iOS and as a number on the Mac; an item of a menu says it with its
        // check mark, which is its selected state.
        let state = element.isSelected ? "#selected" : ""
        if let number = element.value as? NSNumber { return number.stringValue + state }
        return ((element.value as? String) ?? "") + state
    }

    /// The switch flips to what the app reports, and flips back. (Persistence over a restart is not checked.) A switch in
    /// a menu closes the menu when it is pressed: the menu is opened again by the entry's last step, and the switch is
    /// read there.
    private func ackToggle(_ control: XCUIElement, entry: ParityEntry, in app: XCUIApplication) -> String? {
        guard let before = stateValue(of: control) else { return "the switch is gone before it could be operated" }
        #if os(iOS)
        // A page that was just scrolled to the switch is still moving: a tap on a moving list only stops it (the
        // settings run on 2a0ade4a lost its first tap this way). The switch is pressed once its frame stands still.
        settle(control)
        #endif
        guard press(control) else { return "it cannot be hit: it is covered or outside the window" }
        var changed = false
        var answered = waitFor(timeout: 8) {
            guard let now = stateValue(of: control) else { return true }
            changed = now != before
            return changed
        }
        #if os(iOS)
        // A tap at the row's trailing end can miss the switch (where the row's frame is wider than the switch's
        // surroundings) or be lost on the first tap of a freshly launched page. The state is read again after a tap on
        // the element's own hit point, which for a switch is the switch itself; the app still has to answer.
        // The tap is at the switch again, not in the middle of the row (that is the label, which does not flip it).
        // It is pressed again only while the switch still says what it said before: a switch that has flipped (late)
        // is never pressed back by the retry.
        if !answered || !changed, control.exists, control.isHittable, stateValue(of: control) == before {
            press(control)
            answered = waitFor(timeout: 8) {
                guard let now = stateValue(of: control) else { return true }
                changed = now != before
                return changed
            }
        }
        #endif
        if answered && changed {
            if control.exists { press(control) }
            return nil
        }
        if !control.exists {
            // It was in a menu: open the menu again and read it there.
            guard let step = entry.open?.last, let opener = findStep(step, in: app), press(opener) else {
                return "the switch vanished after it was operated"
            }
            Thread.sleep(forTimeInterval: 0.8)
            let again = element(entry.locator, in: app)
            guard again.waitForExistence(timeout: 5), let now = stateValue(of: again) else {
                return "the switch vanished after it was operated"
            }
            if now == before {
                return "the app did not answer the toggle: the state stayed '\(before)'"
            }
            press(again)
            return nil
        }
        let alert = app.alerts.firstMatch.exists ? " (an alert is open: \(app.alerts.firstMatch.label))" : ""
        return "the app did not answer the toggle: the state stayed '\(before)'\(alert)"
    }

    /// After pressing it, the target element says what the app answered.
    private func ackWatch(_ control: XCUIElement, ack: ParityEntry.Ack, in app: XCUIApplication) -> String? {
        guard let target = ack.target, let expected = ack.expectAfter else { return "the entry has no target to watch" }
        guard control.exists else { return "the control is gone before it could be operated" }
        #if os(iOS)
        if control.identifier == "connect-switch" { scrollPageToTop(app, keeping: control) }
        settle(control)
        #endif
        let watched = element(target, in: app)
        // The manifest names the state, the app says it in the language the walk runs in.
        let said = Self.stateWords[expected] ?? expected
        // What the control and the target say before the press: a toggle-type control pressed twice goes back.
        let before = text(of: watched)
        let controlBefore = text(of: control)
        guard press(control) else { return "it cannot be hit: it is covered or outside the window" }
        var seen = waitFor(timeout: 10) { text(of: watched)?.localizedCaseInsensitiveContains(said) ?? false }
        #if os(iOS)
        // The first tap of a freshly launched page can be lost (as `ackToggle` allows for). The control is pressed once
        // more only when nothing answered the first press: the target still says what it said before and the control
        // still says what it said before (a connect button says "connecting" once the press landed). A press that
        // landed and is slow is waited for below; a second press of it would turn the connection off again.
        if !seen, text(of: watched) == before, text(of: control) == controlBefore, control.exists, control.isHittable {
            press(control)
        }
        #endif
        seen = seen || waitFor(timeout: 30) { text(of: watched)?.localizedCaseInsensitiveContains(said) ?? false }
        if !seen {
            if !watched.exists {
                return "the app did not answer the command: no element with the accessibility identifier '\(target)' to watch"
            }
            return "the app did not answer the command: '\(target)' never said '\(expected)'"
        }
        if control.exists { press(control) }
        return nil
    }

    private static let stateWords = ["connected": "已连接", "disconnected": "未连接", "capture_off": "抓包未开启"]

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
