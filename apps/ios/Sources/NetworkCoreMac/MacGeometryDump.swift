#if DEBUG
import AppKit
import SwiftUI

/// Writes the geometry of the page on screen as `<name>.layout.json` for `.github/scripts/ui_geometry.py`
/// (docs/ui-ux.md, "截图几何检查"). Debug builds with demo data only, and only when `mac-screenshots.sh` launches the
/// app with `-AnixOpsGeometry <picture name>`; a release build has none of this. The Mac counterpart of the iOS
/// `UIGeometryDump` (NetworkCoreAppHost, which is not part of this target): the same file format, the same roles.
///
/// Which window and which pixels. The script's picture is the window itself (`screencapture -o -l <id>`: the whole
/// window with its title bar and without its shadow), or, for the sheets it pictures over the window
/// (`-AnixOpsGeometrySheet YES`: the import sheet, 添加网络, 添加自定义路径), the window's rectangle on the screen, with the sheet
/// lying over it. Either way the picture's origin is the top left of the main window's frame and its size is the
/// frame's size times `backingScaleFactor`, so a view's frame is
///
///     x = (screen x of the view - window frame minX) * scale
///     y = (window frame maxY - screen maxY of the view) * scale     (the screen's y runs up, the picture's down)
///
/// It goes through `convertToScreen`, which is why a sheet (a window of its own) lands in the right place on the
/// picture of the window it hangs from. The window is the Settings window (a width of 400 to 800 pt, as the script's
/// window finder tells it) when the launch opens one (`-AnixOpsSettingsTab`), otherwise the front window that is
/// wider than 600 pt.
///
/// Where the elements come from: an element marked with `.uiGeometry(role:)` (UIGeometry.swift) is what its role
/// says (the cards, the icons, the badges, the texts with their baselines, font size and line count), and an
/// `NSSwitch` is a `switch`. SwiftUI's grouped `Form` draws its sections and rows itself, with no view of their own to
/// read, so they come from the `NSTableView` behind it (see "Grouped forms and tables" below, and docs/ui-ux.md).
///
/// A node the picture cuts (scrolled out under the toolbar, or clipped by a scroll view) is left out, as only what
/// is whole on the picture can be measured; the page content keeps its visible part. The command palette covers the
/// page with a panel, so a palette picture lists no node of the page behind it.
///
/// The file is written again every 2 seconds, so it is the page as it is now. In a screenshot run (`-AnixOpsReadyFile`)
/// it is written only after the page is at rest and carries `readyToken`, the token of the ready file; the script waits
/// for a layout with the current token and only then takes the picture (`mac-screenshots.sh`). There it is written
/// once per token and the loop then idles: a free-running 2 s loop reading the window re-rendered the glass of the
/// sidebar and the toolbar between the frames of the picture. It goes to the app's
/// temporary folder (`NSTemporaryDirectory()`, which is inside the container of a sandboxed app).
@MainActor
enum UIGeometryDump {
    private static var task: Task<Void, Never>?
    private static let cut: CGFloat = 0.5

    /// Starts the dump when the launch asks for one. Call it from the demo branch of the app's start.
    static func startIfRequested() {
        guard TunnelController.isDemo, task == nil,
              let name = UserDefaults.standard.string(forKey: "AnixOpsGeometry"), !name.isEmpty else {
            return
        }
        let defaults = UserDefaults.standard
        let form = defaults.bool(forKey: "AnixOpsGeometryForm")
        let sheet = defaults.bool(forKey: "AnixOpsGeometrySheet")
        let settings = defaults.string(forKey: "AnixOpsSettingsTab").map { $0 != "none" && !$0.isEmpty } ?? false
        let covered = defaults.bool(forKey: "AnixOpsPalette")
        task = Task { @MainActor in
            var writtenToken: String?
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                // Screenshot run: the layout of the current ready token is written once; a new token gets a new one.
                if MacScreenshotReady.path != nil {
                    guard let token = MacScreenshotReady.token, token != writtenToken else {
                        continue
                    }
                    writtenToken = token
                }
                write(name: name, form: form, sheet: sheet, settings: settings, covered: covered)
            }
        }
    }

    private struct Item {
        var role: UIGeometryRole
        var name: String
        var label: String
        /// In points, from the picture's top left.
        var frame: CGRect
        var fontPx: CGFloat?
        var baseline: CGFloat?
        var firstBaseline: CGFloat?
        var lines = 1
        /// `"grouped-form"` for a section the system lays out as a grouped form's card (its inset is the platform's).
        var system: String?
    /// The frame (on the picture) of what a system section sits in: a sheet is a window of its own, so its form's
    /// inset is from the sheet's edges, not the picture's.
    var container: CGRect?
        /// What the container is: `settings`, `sheet`, `detail` or `inspector` (the checker holds the Settings window's and
        /// a sheet's form to the system's inset exactly, and a column's form to being centred in the column).
        var containerKind: String?
        /// A row that is a stretch of card no focus ring covers: kept only when something is inside it.
        var gap = false
        /// The views a row's control is looked for in (see `classifyRows`).
        var scan: [NSView] = []
    }

    /// The window the picture is of: the Settings window, or the front one that is wide enough to be the main window.
    private static func pictureWindow(settings: Bool) -> NSWindow? {
        NSApp.orderedWindows.first { window in
            guard window.isVisible, window.sheetParent == nil, !(window is NSPanel) else {
                return false
            }
            let frame = window.frame
            if settings {
                return frame.height > 100 && frame.width > 400 && frame.width < 800
            }
            return frame.height > 200 && frame.width > 600
        }
    }

    /// A window that is on screen: visible, not transparent, and over a screen. SwiftUI keeps invisible sheet windows
    /// around (the mesh network page has two), which would put the marks of a page nobody sees on the picture.
    private static func shown(_ window: NSWindow) -> Bool {
        window.isVisible && window.alphaValue > 0.01 && NSScreen.screens.contains { $0.frame.intersects(window.frame) }
    }

    private static func write(name: String, form: Bool, sheet: Bool, settings: Bool, covered: Bool) {
        // With a ready file (the screenshot run) no layout is written before the page is at rest, and every layout
        // carries the ready file's token: the script takes the picture once a layout with that token exists.
        var readyToken: String?
        if MacScreenshotReady.path != nil {
            guard let token = MacScreenshotReady.token else {
                return
            }
            readyToken = token
        }
        guard let main = pictureWindow(settings: settings) else {
            return
        }
        var top = main
        if sheet {
            while let attached = top.attachedSheet {
                top = attached
            }
        }
        // The windows of a sheet picture: the sheet hung from the main window (and a sheet hung from that), plus any
        // other visible window over the main window's rectangle (a child window), whichever way SwiftUI presents it.
        // Their marks are on the picture; the main window's own marks behind the sheet are not.
        var layers: [NSWindow] = []
        if sheet {
            var chain = main
            while let attached = chain.attachedSheet {
                layers.append(attached)
                chain = attached
            }
            for window in NSApp.windows where window !== main && shown(window) && !layers.contains(window)
                && !window.isKind(of: NSPanel.self) && window.frame.intersects(main.frame) {
                layers.append(window)
            }
            for window in main.childWindows ?? [] where shown(window) && !layers.contains(window) {
                layers.append(window)
            }
            // The window a mark lives in, when it is a visible window over the main window that the lists above missed
            // (a sheet window SwiftUI presents some other way): its marks are on the picture too. Invisible stale sheet
            // windows fail `shown`, so they stay out.
            for box in GeometryRegistry.shared.all {
                if let owner = box.view?.window, owner !== main, shown(owner), !layers.contains(where: { $0 === owner }),
                   owner.frame.intersects(main.frame) {
                    layers.append(owner)
                }
            }
        }
        let scale = main.backingScaleFactor
        let origin = main.frame
        // The title bar and the toolbar, from the top of the window: what lies under them is cut.
        let barHeight = max(origin.height - main.contentLayoutRect.maxY, 0)
        let picture = CGRect(x: 0, y: 0, width: origin.width, height: origin.height)

        /// A rectangle in a view's own coordinates, on the picture.
        func pictureRectOf(_ rect: CGRect, in view: NSView) -> CGRect {
            let screen = (view.window ?? top).convertToScreen(view.convert(rect, to: nil))
            return CGRect(x: screen.minX - origin.minX, y: origin.maxY - screen.maxY, width: screen.width, height: screen.height)
        }
        func pictureRect(_ view: NSView) -> CGRect {
            pictureRectOf(view.bounds, in: view)
        }
        /// Whole on the picture, clear of the bars, and not clipped by a scroll view's clip view. The clip views are
        /// asked by their own frames: `NSView.visibleRect` also folds in SwiftUI's internal hosting containers,
        /// whose bounds are not the drawn area, and came back empty for every probe.
        func whole(_ view: NSView, _ rect: CGRect) -> Bool {
            guard rect.width > 0, rect.height > 0,
                  picture.insetBy(dx: -cut, dy: -cut).contains(rect),
                  (view.window ?? top) !== main || rect.minY >= barHeight - cut else {
                return false
            }
            var ancestor = view.superview
            while let node = ancestor {
                if node is NSClipView {
                    let clip = pictureRect(node)
                    if !clip.insetBy(dx: -cut, dy: -cut).contains(rect) {
                        return false
                    }
                }
                ancestor = node.superview
            }
            return true
        }
        // What became of the marked views, written beside the nodes (`probe`): a page without nodes says why.
        var probe: [String: Int] = [
            "registered": 0, "noView": 0, "otherWindow": 0, "hidden": 0, "cut": 0, "kept": 0,
            "layers": layers.count, "tables": 0, "tableRows": 0, "forms": 0, "formRows": 0, "formCards": 0, "formCut": 0, "formNoCard": 0,
            "groups": 0, "groupRows": 0, "groupCards": 0, "groupContainers": 0,
            "tableSeen": 0, "tableSkipHidden": 0, "tableSkipSidebar": 0, "tableSkipSourceList": 0, "tableSkipNarrow": 0,
            "tableSkipEmpty": 0, "tableSkipNoRows": 0,
        ]

        var items: [Item] = []
        var groupTree: [[String: Any]] = []
        var tableDiag: [[String: Any]] = []
        if !covered, let content = top.contentView {
            for root in layers.isEmpty ? [content] : layers.compactMap({ $0.contentView }) {
                collectSwitches(in: root, rect: pictureRect, whole: whole, into: &items)
                collectTables(in: root, rect: pictureRectOf, whole: whole, probe: &probe, diag: &tableDiag, into: &items)
                // A `Form` without a table is a group container wherever it is: the settings window, a sheet, or a page
                // of the main window (组网 概览, a `GroupedForm` that holds more than plain rows).
                collectGroups(
                    in: root, windowKind: sheet ? "sheet" : (settings ? "settings" : "detail"),
                    rect: pictureRect, whole: whole, probe: &probe, into: &items, tree: &groupTree
                )
            }
            for box in GeometryRegistry.shared.all {
                probe["registered", default: 0] += 1
                guard let view = box.view else {
                    probe["noView", default: 0] += 1
                    continue
                }
                guard let owner = view.window, layers.isEmpty ? owner === top : layers.contains(where: { $0 === owner }) else {
                    probe["otherWindow", default: 0] += 1
                    continue
                }
                guard !isHidden(view) else {
                    probe["hidden", default: 0] += 1
                    continue
                }
                let rect = pictureRect(view)
                if box.role == .pageContent {
                    let kept = rect.intersection(picture).intersection(CGRect(x: 0, y: barHeight, width: origin.width, height: origin.height))
                    if kept.width > 0, kept.height > 0 {
                        items.append(Item(role: .pageContent, name: box.name, label: box.label, frame: kept))
                    }
                    continue
                }
                guard whole(view, rect) else {
                    probe["cut", default: 0] += 1
                    continue
                }
                probe["kept", default: 0] += 1
                var item = Item(role: box.role, name: box.name, label: box.label, frame: rect)
                if let style = box.style {
                    let font = NSFont.preferredFont(forTextStyle: textStyle(style))
                    item.fontPx = font.pointSize * scale
                    if case let (first, last)? = box.baselines(height: rect.height) {
                        item.firstBaseline = (rect.minY + first) * scale
                        item.baseline = (rect.minY + last) * scale
                        let height = max(font.ascender - font.descender + font.leading, 1)
                        item.lines = Int(((last - first) / height).rounded()) + 1
                    }
                }
                items.append(item)
            }
        }
        classifyRows(&items, rect: pictureRect)
        items.sort { ($0.frame.minY, $0.frame.minX) < ($1.frame.minY, $1.frame.minX) }

        var nodes: [[String: Any]] = []
        for (index, item) in items.enumerated() {
            var node: [String: Any] = [
                "id": "n\(index)",
                "parent": parent(of: index, in: items).map { "n\($0)" } ?? NSNull(),
                "role": item.role.rawValue,
                "name": item.name,
                "label": item.label,
                "frame": [
                    Double(item.frame.minX * scale), Double(item.frame.minY * scale),
                    Double(item.frame.width * scale), Double(item.frame.height * scale),
                ],
            ]
            if let system = item.system {
                node["system"] = system
                if let container = item.container {
                    node["container"] = [
                        Double(container.minX * scale), Double(container.minY * scale),
                        Double(container.width * scale), Double(container.height * scale),
                    ]
                    if let kind = item.containerKind {
                        node["containerKind"] = kind
                    }
                }
            }
            if item.role == .text {
                if let fontPx = item.fontPx {
                    node["fontPx"] = Double(fontPx)
                }
                if let baseline = item.baseline, let first = item.firstBaseline {
                    node["baselinePx"] = Double(baseline)
                    node["firstBaselinePx"] = Double(first)
                    node["lines"] = item.lines
                }
            }
            nodes.append(node)
        }
        let dark = main.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        var document: [String: Any] = [
            "schema": 1,
            "platform": "macos",
            "page": name,
            "theme": dark ? "dark" : "light",
            "language": Locale.preferredLanguages.first ?? "",
            "scale": Double(scale),
            "size": [Int((origin.width * scale).rounded()), Int((origin.height * scale).rounded())],
            "form": form,
            "nodes": nodes,
            "probe": probe,
        ]
        if let readyToken {
            document["readyToken"] = readyToken
        }
        if !groupTree.isEmpty {
            document["groupTree"] = groupTree
        }
        if !tableDiag.isEmpty {
            document["tableDiag"] = tableDiag
        }
        if covered {
            // The palette's panel covers the page: no node of the page behind it, and the gate is told why.
            document["empty"] = "the command palette covers the page"
        }
        guard let data = try? JSONSerialization.data(withJSONObject: document) else {
            return
        }
        let url = URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true).appendingPathComponent("\(name).layout.json")
        try? data.write(to: url, options: .atomic)
    }

    /// The smallest node of a higher rank that holds the node (the checker reads `parent` to find a node's row and section).
    private static func parent(of index: Int, in items: [Item]) -> Int? {
        let item = items[index]
        var best: Int?
        var bestArea = CGFloat.greatestFiniteMagnitude
        for (other, candidate) in items.enumerated() where other != index && candidate.role.rank > item.role.rank {
            let frame = candidate.frame.insetBy(dx: -cut, dy: -cut)
            guard frame.contains(item.frame) else {
                continue
            }
            let area = candidate.frame.width * candidate.frame.height
            if area < bestArea || (area == bestArea && best.map { candidate.role.rank < items[$0].role.rank } == true) {
                best = other
                bestArea = area
            }
        }
        return best
    }

    /// Names each derived grouped-form row by what is in it, since the system gives a row the height of its control
    /// (a switch, a popup, a field, a wrapped paragraph): `form-row-<control>-<lines>`, the control being `switch`,
    /// `popup`, `segmented`, `field`, `button` or `text` (none), and `lines` the number of text bands (the marked texts
    /// in the row, merged where their vertical extents overlap, each counting its own line count). The checker compares
    /// the heights of rows of one name only. A stretch of card with nothing in it (padding) is not a row and is dropped.
    private static func classifyRows(_ items: inout [Item], rect: (NSView) -> CGRect) {
        func control(of view: NSView) -> Int? {
            let name = String(describing: type(of: view))
            if name.contains("FocusRing") {
                return nil
            }
            if view is NSSwitch {
                return 0
            }
            if view is NSPopUpButton || name.lowercased().contains("popup") {
                return 1
            }
            if view is NSSegmentedControl || name.contains("Segmented") {
                return 2
            }
            if (view as? NSTextField)?.isEditable == true || (view as? NSTextView)?.isEditable == true
                || name.contains("SecureTextField") {
                return 3
            }
            if view is NSButton {
                return 4
            }
            return nil
        }
        // A table inside the card (the grouped form holds a table page's own table) is not a text row either: its rows
        // are the table's own (`table-row` nodes), so a stretch that holds some is named `table`.
        let names = ["switch", "popup", "segmented", "field", "button", "table"]
        var drop = Set<Int>()
        for index in items.indices where items[index].role == .row && items[index].name == "form-row" {
            let row = items[index]
            let area = row.frame.insetBy(dx: -cut, dy: -cut)
            var best: Int?
            func walk(_ view: NSView, depth: Int) {
                guard depth <= 14, !view.isHidden else {
                    return
                }
                let frame = rect(view)
                if frame.width > 0, frame.height > 0, area.contains(CGPoint(x: frame.midX, y: frame.midY)),
                   let kind = control(of: view) {
                    best = min(best ?? kind, kind)
                }
                for child in view.subviews {
                    walk(child, depth: depth + 1)
                }
            }
            for root in row.scan {
                walk(root, depth: 0)
            }
            for other in items where other.role == .switch && area.contains(CGPoint(x: other.frame.midX, y: other.frame.midY)) {
                best = 0
            }
            // A marked button (SwiftUI draws a bordered button without an `NSButton` the scan above could find) is a control.
            for other in items where other.role == .button && area.contains(CGPoint(x: other.frame.midX, y: other.frame.midY)) {
                best = min(best ?? 4, 4)
            }
            if best == nil, items.contains(where: {
                ($0.role == .row && $0.name == "table-row" || $0.role == .table)
                    && area.contains(CGPoint(x: $0.frame.midX, y: $0.frame.midY))
            }) {
                best = 5
            }
            var bands: [(low: CGFloat, high: CGFloat, lines: Int)] = []
            var others = 0
            for other in items where other.role != .row && other.role != .section && other.role != .pageContent
                && other.role != .separator && area.contains(CGPoint(x: other.frame.midX, y: other.frame.midY)) {
                if other.role == .text {
                    bands.append((other.frame.minY, other.frame.maxY, other.lines))
                } else {
                    others += 1
                }
            }
            bands.sort { $0.low < $1.low }
            var merged: [(low: CGFloat, high: CGFloat, lines: Int)] = []
            for band in bands {
                if let last = merged.last, band.low < last.high {
                    merged[merged.count - 1] = (last.low, max(last.high, band.high), max(last.lines, band.lines))
                } else {
                    merged.append(band)
                }
            }
            let lines = merged.reduce(0) { $0 + $1.lines }
            if row.gap, best == nil, merged.isEmpty, others == 0 {
                drop.insert(index)
                continue
            }
            items[index].name = "form-row-\(best.map { names[$0] } ?? "text")-\(lines)"
        }
        items = items.enumerated().filter { !drop.contains($0.offset) }.map { $0.element }
    }

    private static func isHidden(_ view: NSView) -> Bool {
        var current: NSView? = view
        while let node = current {
            if node.isHidden || node.alphaValue < 0.01 {
                return true
            }
            current = node.superview
        }
        return false
    }

    private static func collectSwitches(
        in view: NSView, rect: (NSView) -> CGRect, whole: (NSView, CGRect) -> Bool, into items: inout [Item]
    ) {
        if view.isHidden {
            return
        }
        if view is NSSwitch {
            let frame = rect(view)
            if !isHidden(view), whole(view, frame) {
                items.append(Item(role: .switch, name: "switch", label: "", frame: frame))
            }
            return
        }
        for child in view.subviews {
            collectSwitches(in: child, rect: rect, whole: whole, into: &items)
        }
    }

    // MARK: Grouped forms and tables

    /// A bitmap of a view as AppKit draws it now (`cacheDisplay`), read in pixels from the view's top left. The
    /// grouped `Form`'s cards are painted by SwiftUI inside the table's row views, so their extent is read from this
    /// drawing of the table itself, not from the screenshot.
    private struct Raster {
        let rep: NSBitmapImageRep
        let view: NSView
        let scale: CGFloat

        init?(_ view: NSView) {
            let bounds = view.bounds
            guard bounds.width > 0, bounds.height > 0, let rep = view.bitmapImageRepForCachingDisplay(in: bounds) else {
                return nil
            }
            view.cacheDisplay(in: bounds, to: rep)
            self.rep = rep
            self.view = view
            self.scale = CGFloat(rep.pixelsWide) / bounds.width
        }

        /// A rectangle in the view's coordinates as pixels, `y` running down.
        func pixels(_ rect: CGRect) -> (x0: Int, y0: Int, x1: Int, y1: Int) {
            let bounds = view.bounds
            let x0 = (rect.minX - bounds.minX) * scale
            let x1 = (rect.maxX - bounds.minX) * scale
            let y0 = view.isFlipped ? (rect.minY - bounds.minY) * scale : (bounds.maxY - rect.maxY) * scale
            let y1 = view.isFlipped ? (rect.maxY - bounds.minY) * scale : (bounds.maxY - rect.minY) * scale
            return (Int(x0.rounded()), Int(y0.rounded()), Int(x1.rounded()), Int(y1.rounded()))
        }

        /// Pixels back to a rectangle in the view's coordinates.
        func rect(x0: Int, y0: Int, x1: Int, y1: Int) -> CGRect {
            let bounds = view.bounds
            let width = CGFloat(x1 - x0) / scale
            let height = CGFloat(y1 - y0) / scale
            let y = view.isFlipped ? bounds.minY + CGFloat(y0) / scale : bounds.maxY - CGFloat(y1) / scale
            return CGRect(x: bounds.minX + CGFloat(x0) / scale, y: y, width: width, height: height)
        }

        func color(_ x: Int, _ y: Int) -> [CGFloat]? {
            guard x >= 0, y >= 0, x < rep.pixelsWide, y < rep.pixelsHigh,
                  let color = rep.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else {
                return nil
            }
            return [color.redComponent, color.greenComponent, color.blueComponent, color.alphaComponent]
        }

        /// Whether two pixels are not the same colour (more than about 3 of 255 apart on a channel).
        func differs(_ a: [CGFloat]?, _ b: [CGFloat]?) -> Bool {
            guard let a, let b else {
                return false
            }
            return zip(a, b).contains { abs($0 - $1) > 0.012 }
        }
    }

    private struct FormRow {
        var index: Int
        var x0: Int
        var y0: Int
        var x1: Int
        var y1: Int
    }

    /// The tables on the page. A SwiftUI `Table` is an `NSTableView` with a header; a grouped `Form` is an
    /// `NSTableView` without one, whose cards the row views paint; the sidebar is an outline or a source list and is
    /// window chrome, left out.
    private static func collectTables(
        in root: NSView, rect: (CGRect, NSView) -> CGRect, whole: (NSView, CGRect) -> Bool,
        probe: inout [String: Int], diag: inout [[String: Any]], into items: inout [Item]
    ) {
        var found: [NSTableView] = []
        findTables(in: root, into: &found)
        var raster: Raster?
        // The sidebar is the source-list styled outline (`SwiftUIOutlineListView`); the content tables are the others.
        // On this macOS the content's scroll view spans the whole window, so a split item says nothing. What a content
        // table shows is what lies to the right of the sidebar's right edge.
        var sidebarMaxX: CGFloat = 0
        for table in found where table.selectionHighlightStyle == .sourceList && !isHidden(table) {
            sidebarMaxX = max(sidebarMaxX, rect(table.bounds, table).maxX)
        }
        /// What became of each table and how it measured (class, the table's and its scroll view's frames on the
        /// picture, row counts), so a rejected table shows in the log with the numbers it was rejected on.
        func note(_ table: NSTableView, _ verdict: String) {
            guard diag.count < 12 else {
                return
            }
            func box(_ frame: CGRect) -> [Int] {
                [Int(frame.minX), Int(frame.minY), Int(frame.width), Int(frame.height)]
            }
            var entry: [String: Any] = [
                "class": String(String(describing: type(of: table)).prefix(100)), "verdict": verdict,
                "table": box(rect(table.bounds, table)), "rows": table.numberOfRows,
                "header": table.headerView != nil, "style": table.selectionHighlightStyle.rawValue,
            ]
            if let scroll = table.enclosingScrollView {
                entry["scroll"] = box(rect(scroll.bounds, scroll))
                entry["scrollFrameWidth"] = Int(scroll.frame.width)
            }
            diag.append(entry)
        }
        for table in found {
            probe["tableSeen", default: 0] += 1
            guard !isHidden(table) else {
                probe["tableSkipHidden", default: 0] += 1
                note(table, "hidden")
                continue
            }
            if table.selectionHighlightStyle == .sourceList {
                probe["tableSkipSourceList", default: 0] += 1
                probe["tableSkipSidebar", default: 0] += 1
                note(table, "sidebar")
                continue
            }
            // As wide as it is drawn on the picture (the table's own bounds, and its scroll view's): a scroll view's
            // `frame` is in its superview's coordinates and SwiftUI's wrappers around it are not the drawn area.
            let drawnWidth = max(rect(table.bounds, table).width, table.enclosingScrollView.map { rect($0.bounds, $0).width } ?? 0)
            guard drawnWidth >= 280 else {
                probe["tableSkipNarrow", default: 0] += 1
                note(table, "narrow")
                continue
            }
            guard table.numberOfRows > 0 else {
                probe["tableSkipEmpty", default: 0] += 1
                note(table, "empty")
                continue
            }
            probe["tables", default: 0] += 1
            let shown = table.rows(in: table.visibleRect)
            guard shown.length > 0 else {
                probe["tableSkipNoRows", default: 0] += 1
                note(table, "noRows")
                continue
            }
            note(table, "read")
            if table.headerView != nil {
                // A table: every row that is whole on the picture is a `row`. A table is one list, not a card, so
                // there is no `section`; its row heights and, once its cells are marked, its texts are measured.
                for index in shown.location ..< shown.location + shown.length {
                    var frame = rect(table.rect(ofRow: index), table)
                    // Only what is right of the sidebar is the table's.
                    if frame.minX < sidebarMaxX, frame.maxX > sidebarMaxX {
                        frame = CGRect(x: sidebarMaxX, y: frame.minY, width: frame.maxX - sidebarMaxX, height: frame.height)
                    }
                    if whole(table, frame) {
                        items.append(Item(role: .row, name: "table-row", label: "", frame: frame))
                        probe["tableRows", default: 0] += 1
                    }
                }
                // The table's own region (its scroll view, from the sidebar's right edge): inside a grouped card its
                // header and row rules are the table's, not the card's separators.
                var region = rect(table.enclosingScrollView?.bounds ?? table.bounds, table.enclosingScrollView ?? table)
                if region.minX < sidebarMaxX, region.maxX > sidebarMaxX {
                    region = CGRect(x: sidebarMaxX, y: region.minY, width: region.maxX - sidebarMaxX, height: region.height)
                }
                if whole(table, region) {
                    items.append(Item(role: .table, name: "table", label: "", frame: region))
                }
                continue
            }
            if raster == nil {
                raster = Raster(root)
            }
            guard let raster else {
                continue
            }
            probe["forms", default: 0] += 1
            collectForm(
                table: table, shown: shown, raster: raster, root: root, rect: rect, whole: whole, probe: &probe, into: &items
            )
        }
    }

    /// A `Form` without a table (the settings window's, the sheets', a main-window page's): its `HostingScrollView` holds a
    /// `PlatformGroupContainer` that spans the whole content, which is not a section. The cards are its `_NSGraphicsView`
    /// children (one per grouped section, repeated with the same frame once per layer, so deduplicated by frame); each is
    /// a `section` (`form-section`). Its rows are the `_FocusRingView` frames inside it that are as wide as the card, plus
    /// one row for each stretch of the card they leave uncovered (a row without a focus ring), or the card itself when
    /// it has no ring. `groupTree` keeps the first card's descendants (class, frame, depth) for a log.
    private static func collectGroups(
        in root: NSView, windowKind: String, rect: (NSView) -> CGRect, whole: (NSView, CGRect) -> Bool,
        probe: inout [String: Int], into items: inout [Item], tree: inout [[String: Any]]
    ) {
        /// The frame the form lives in and what it is. In the main window that is the column of the split view the form
        /// sits in (the nearest ancestor that is an arranged subview of an `NSSplitView`: the detail column, or the
        /// inspector); a form with no split view around it is measured from its own scroll view. The Settings window's
        /// and a sheet's form is measured from the window's content (`windowKind`).
        func column(of view: NSView) -> (CGRect, String) {
            if windowKind != "detail" {
                return (rect(root), windowKind)
            }
            var node: NSView? = view
            while let current = node {
                if let split = current.superview as? NSSplitView, split.arrangedSubviews.contains(where: { $0 === current }) {
                    var kind = "detail"
                    if let controller = split.delegate as? NSSplitViewController,
                       let item = controller.splitViewItems.first(where: { $0.viewController.view === current }) {
                        kind = item.behavior == .inspector ? "inspector" : "detail"
                    } else if split.arrangedSubviews.count >= 3, split.arrangedSubviews.last === current {
                        kind = "inspector"
                    }
                    return (visibleColumn(rect(current), kind: kind, split: split, of: current), kind)
                }
                node = current.superview
            }
            var scroll: NSView? = view
            while let current = scroll, !(current is NSScrollView) {
                scroll = current.superview
            }
            return (rect(scroll ?? root), "detail")
        }
        /// On macOS 26 a split item extends under the floating sidebar (and the detail under an open inspector), so
        /// the item's frame is wider than the column the person sees. The visible column starts at the sidebar's right
        /// edge and, for the detail, ends where the inspector starts; the inspector never reaches under the sidebar.
        func visibleColumn(_ frame: CGRect, kind: String, split: NSSplitView, of arranged: NSView) -> CGRect {
            var minX = frame.minX
            var maxX = frame.maxX
            var tables: [NSTableView] = []
            findTables(in: root, into: &tables)
            for table in tables where table.selectionHighlightStyle == .sourceList && !isHidden(table) {
                var edge = rect(table).maxX
                if let scroll = table.enclosingScrollView {
                    edge = max(edge, rect(scroll).maxX)
                }
                if edge < frame.maxX {
                    minX = max(minX, edge)
                }
            }
            if kind == "detail" {
                for other in split.arrangedSubviews where other !== arranged && !other.isHidden && other.frame.width > 1 {
                    var isInspector = false
                    if let controller = split.delegate as? NSSplitViewController,
                       let item = controller.splitViewItems.first(where: { $0.viewController.view === other }) {
                        isInspector = item.behavior == .inspector
                    } else if split.arrangedSubviews.count >= 3, split.arrangedSubviews.last === other {
                        isInspector = true
                    }
                    let box = rect(other)
                    let left = box.minX
                    // An item that lies over the right part of this one is the inspector too, whichever way the split
                    // view controller names it.
                    if !isInspector, left > minX, box.maxX >= frame.maxX - 1 {
                        isInspector = true
                    }
                    if isInspector, left > minX, left < maxX {
                        maxX = left
                    }
                }
            }
            return CGRect(x: minX, y: frame.minY, width: max(maxX - minX, 0), height: frame.height)
        }
        func isGroup(_ view: NSView) -> Bool {
            String(describing: type(of: view)).contains("PlatformGroupContainer")
        }
        func hasGroup(below view: NSView) -> Bool {
            view.subviews.contains { isGroup($0) || hasGroup(below: $0) }
        }
        func visibleChildren(_ view: NSView) -> [NSView] {
            view.subviews.filter { !$0.isHidden && $0.alphaValue > 0.01 && $0.frame.height > 1 && $0.frame.width > 1 }
        }
        func describe(_ view: NSView, depth: Int) {
            guard depth <= 5, tree.count < 70 else {
                return
            }
            for child in view.subviews {
                let frame = rect(child)
                tree.append([
                    "class": String(String(describing: type(of: child)).prefix(100)), "depth": depth,
                    "frame": [Int(frame.minX), Int(frame.minY), Int(frame.width), Int(frame.height)],
                ])
                describe(child, depth: depth + 1)
            }
        }
        func rings(in view: NSView, into found: inout [NSView]) {
            for child in view.subviews {
                if String(describing: type(of: child)).contains("FocusRingView") {
                    found.append(child)
                } else {
                    rings(in: child, into: &found)
                }
            }
        }
        func key(_ frame: CGRect) -> String {
            "\(Int(frame.minX.rounded())),\(Int(frame.minY.rounded())),\(Int(frame.width.rounded())),\(Int(frame.height.rounded()))"
        }
        func collect(_ container: NSView) {
            let whole0 = rect(container)
            probe["groupContainers", default: 0] += 1
            var holder = container
            while true {
                let children = visibleChildren(holder)
                if children.count == 1, let only = children.first, !String(describing: type(of: only)).contains("GraphicsView") {
                    holder = only
                } else {
                    break
                }
            }
            var order: [String] = []
            var views: [String: [NSView]] = [:]
            var frames: [String: CGRect] = [:]
            if tree.isEmpty {
                // The first container's subtree, for the log (what a page with no card is made of).
                describe(holder, depth: 0)
            }
            func add(_ child: NSView) {
                let frame = rect(child)
                guard frame.width >= 200, frame.height >= 20,
                      whole0.insetBy(dx: -cut, dy: -cut).contains(frame) else {
                    return
                }
                let id = key(frame)
                if views[id] == nil {
                    order.append(id)
                    frames[id] = frame
                }
                views[id, default: []].append(child)
            }
            for child in visibleChildren(holder) where String(describing: type(of: child)).contains("GraphicsView") {
                add(child)
            }
            if order.isEmpty {
                // No `_NSGraphicsView` among the direct children (the import sheet): the cards are the backgrounds
                // somewhere below, whichever class paints them: a graphics view or a layer with rounded corners that is
                // narrower than the container by an inset on each side (not the container's own full-bleed
                // background, and not a focus ring). The outermost such view of a branch is the card.
                func search(_ view: NSView, depth: Int) {
                    guard depth <= 6 else {
                        return
                    }
                    for child in visibleChildren(view) {
                        let name = String(describing: type(of: child))
                        let frame = rect(child)
                        let paints = name.contains("GraphicsView") || (child.layer?.cornerRadius ?? 0) >= 4
                        if paints, !name.contains("FocusRing"), frame.width >= whole0.width * 0.6,
                           frame.width <= whole0.width - 24 {
                            add(child)
                        } else {
                            search(child, depth: depth + 1)
                        }
                    }
                }
                search(holder, depth: 0)
            }
            for id in order {
                guard let card = frames[id], let layers = views[id], let first = layers.first,
                      !isHidden(first), whole(first, card) else {
                    continue
                }
                probe["groups", default: 0] += 1
                probe["groupCards", default: 0] += 1
                var section = Item(role: .section, name: "form-section", label: "", frame: card)
                section.system = "grouped-form"
                let home = column(of: first)
                section.container = home.0
                section.containerKind = home.1
                items.append(section)
                var found: [NSView] = []
                for layer in layers {
                    rings(in: layer, into: &found)
                }
                var bands: [(CGFloat, CGFloat)] = []
                var seen = Set<String>()
                for ring in found {
                    let frame = rect(ring)
                    guard frame.width >= card.width * 0.8, frame.height >= 20,
                          card.insetBy(dx: -cut, dy: -cut).contains(frame), seen.insert(key(frame)).inserted else {
                        continue
                    }
                    bands.append((frame.minY, frame.maxY))
                    var item = Item(role: .row, name: "form-row", label: "", frame: frame)
                    item.scan = [holder]
                    items.append(item)
                    probe["groupRows", default: 0] += 1
                }
                // The stretches of the card no ring covers are rows of their own.
                bands.sort { $0.0 < $1.0 }
                var cursor = card.minY
                var gaps: [(CGFloat, CGFloat)] = []
                for band in bands {
                    if band.0 - cursor >= 20 {
                        gaps.append((cursor, band.0))
                    }
                    cursor = max(cursor, band.1)
                }
                if card.maxY - cursor >= 20 {
                    gaps.append((cursor, card.maxY))
                }
                for gap in gaps {
                    var item = Item(
                        role: .row, name: "form-row", label: "",
                        frame: CGRect(x: card.minX, y: gap.0, width: card.width, height: gap.1 - gap.0)
                    )
                    item.gap = true
                    item.scan = [holder]
                    items.append(item)
                }
            }
        }
        func walk(_ view: NSView) {
            if view.isHidden {
                return
            }
            if isGroup(view), !hasGroup(below: view) {
                collect(view)
                return
            }
            for child in view.subviews {
                walk(child)
            }
        }
        walk(root)
    }

    private static func findTables(in view: NSView, into found: inout [NSTableView]) {
        if view.isHidden {
            return
        }
        if let table = view as? NSTableView {
            found.append(table)
            return
        }
        for child in view.subviews {
            findTables(in: child, into: &found)
        }
    }

    /// The sections and rows of a grouped `Form`, from its table. The rows come from the table (`rect(ofRow:)`, one
    /// per row of every section, plus the header rows); the card is what the row views paint, found in a drawing of
    /// the table (`Raster`), as the SwiftUI form has no view per section to read:
    ///
    /// - a row is in a card when most of the pixels along its middle differ from the table's background (a header row
    ///   has only its text there);
    /// - a run of such rows is one section, split where the pixels just above and below a row boundary are both the
    ///   background (the gap between two cards);
    /// - the card's left and right edges are the first and last pixel that differs from the background on the first
    ///   row's middle line, its top and bottom edges the first background pixel above and below the run on the
    ///   card's centre line; the section is that rectangle and each row is its table row cut to it.
    ///
    /// A run that is as wide as the table (a plain list, not a card) is not a section. A section the picture cuts is
    /// left out whole.
    private static func collectForm(
        table: NSTableView, shown: NSRange, raster: Raster, root: NSView,
        rect: (CGRect, NSView) -> CGRect, whole: (NSView, CGRect) -> Bool,
        probe: inout [String: Int], into items: inout [Item]
    ) {
        let visible = raster.pixels(root.convert(table.visibleRect, from: table))
        let width = visible.x1 - visible.x0
        guard width > 40 else {
            return
        }
        let fractions: [CGFloat] = [0.2, 0.35, 0.5, 0.65, 0.8]
        func background(_ y: Int) -> [CGFloat]? {
            raster.color(visible.x0 + 2, y)
        }
        func sample(_ fraction: CGFloat) -> Int {
            visible.x0 + Int(CGFloat(width) * fraction)
        }

        var rows: [FormRow] = []
        for index in shown.location ..< shown.location + shown.length {
            let pixels = raster.pixels(root.convert(table.rect(ofRow: index), from: table))
            rows.append(FormRow(index: index, x0: pixels.x0, y0: pixels.y0, x1: pixels.x1, y1: pixels.y1))
        }
        func inCard(_ row: FormRow) -> Bool {
            let middle = (row.y0 + row.y1) / 2
            let ground = background(middle)
            let marked = fractions.filter { raster.differs(raster.color(sample($0), middle), ground) }.count
            return marked >= 3
        }
        func gap(between upper: FormRow, and lower: FormRow) -> Bool {
            let boundary = lower.y0
            let ground = background((upper.y0 + upper.y1) / 2)
            let empty = [0.3, 0.5, 0.7].filter {
                !raster.differs(raster.color(sample($0), boundary - 1), ground)
                    && !raster.differs(raster.color(sample($0), boundary + 1), ground)
            }.count
            return empty >= 2
        }

        var runs: [[FormRow]] = []
        var run: [FormRow] = []
        for row in rows {
            if inCard(row) {
                if let last = run.last, gap(between: last, and: row) {
                    runs.append(run)
                    run = []
                }
                run.append(row)
            } else if !run.isEmpty {
                runs.append(run)
                run = []
            }
        }
        if !run.isEmpty {
            runs.append(run)
        }

        for run in runs {
            guard let first = run.first, let last = run.last else {
                continue
            }
            let firstMiddle = (first.y0 + first.y1) / 2
            let ground = background(firstMiddle)
            // Left and right edge: the first and last two pixels in a row that differ from the background.
            var left: Int?
            var right: Int?
            var x = visible.x0 + 2
            while x < visible.x1 - 1 {
                if raster.differs(raster.color(x, firstMiddle), ground), raster.differs(raster.color(x + 1, firstMiddle), ground) {
                    left = left ?? x
                    right = x + 1
                }
                x += 1
            }
            guard let cardLeft = left, let cardRight = right,
                  cardRight - cardLeft > width / 3,
                  cardLeft - visible.x0 >= 2 || visible.x1 - cardRight >= 2 else {
                probe["formNoCard", default: 0] += 1
                continue
            }
            let centre = (cardLeft + cardRight) / 2
            func edge(from start: Int, step: Int, limit: Int) -> Int {
                var y = start
                while step < 0 ? y > limit : y < limit {
                    let next = y + step
                    if !raster.differs(raster.color(centre, next), ground),
                       !raster.differs(raster.color(centre, next + step), ground) {
                        return y
                    }
                    y = next
                }
                return y
            }
            let cardTop = edge(from: firstMiddle, step: -1, limit: max(visible.y0, 0))
            let cardBottom = edge(from: (last.y0 + last.y1) / 2, step: 1, limit: min(visible.y1, raster.rep.pixelsHigh - 1)) + 1
            guard cardBottom > cardTop else {
                continue
            }
            let section = rect(raster.rect(x0: cardLeft, y0: cardTop, x1: cardRight + 1, y1: cardBottom), root)
            guard whole(table, section) else {
                probe["formCut", default: 0] += 1
                continue
            }
            probe["formCards", default: 0] += 1
            items.append(Item(role: .section, name: "form-section", label: "", frame: section))
            for row in run {
                let top = max(row.y0, cardTop)
                let bottom = min(row.y1, cardBottom)
                guard bottom > top else {
                    continue
                }
                let frame = rect(raster.rect(x0: cardLeft, y0: top, x1: cardRight + 1, y1: bottom), root)
                var item = Item(role: .row, name: "form-row", label: "", frame: frame)
                if let view = table.rowView(atRow: row.index, makeIfNecessary: false) {
                    item.scan = [view]
                }
                items.append(item)
                probe["formRows", default: 0] += 1
            }
        }
    }

    private static func textStyle(_ style: Font.TextStyle) -> NSFont.TextStyle {
        switch style {
        case .largeTitle:
            return .largeTitle
        case .title:
            return .title1
        case .title2:
            return .title2
        case .title3:
            return .title3
        case .headline:
            return .headline
        case .subheadline:
            return .subheadline
        case .callout:
            return .callout
        case .footnote:
            return .footnote
        case .caption:
            return .caption1
        case .caption2:
            return .caption2
        default:
            return .body
        }
    }
}
#endif
