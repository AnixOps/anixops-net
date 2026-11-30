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
/// (`-AnixOpsGeometrySheet YES`: the import sheet, 添加网络, 添加路径), the window's rectangle on the screen, with the sheet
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
/// read, so they are not written until their views mark them.
///
/// A node the picture cuts (scrolled out under the toolbar, or clipped by a scroll view) is left out, as only what
/// is whole on the picture can be measured; the page content keeps its visible part. The command palette covers the
/// page with a panel, so a palette picture lists no node of the page behind it.
///
/// The file is written again every 2 seconds, so it is the page as it is now; the script waits for the next write
/// after the page has settled and before it takes the picture (`mac-screenshots.sh`). It goes to the app's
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
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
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

    private static func write(name: String, form: Bool, sheet: Bool, settings: Bool, covered: Bool) {
        guard let main = pictureWindow(settings: settings) else {
            return
        }
        var top = main
        if sheet {
            while let attached = top.attachedSheet {
                top = attached
            }
        }
        let scale = main.backingScaleFactor
        let origin = main.frame
        // The title bar and the toolbar, from the top of the window: what lies under them is cut.
        let barHeight = max(origin.height - main.contentLayoutRect.maxY, 0)
        let picture = CGRect(x: 0, y: 0, width: origin.width, height: origin.height)

        func pictureRect(_ view: NSView) -> CGRect {
            let screen = top.convertToScreen(view.convert(view.bounds, to: nil))
            return CGRect(x: screen.minX - origin.minX, y: origin.maxY - screen.maxY, width: screen.width, height: screen.height)
        }
        /// Whole on the picture, clear of the bars, and not clipped by a scroll view's clip view. The clip views are
        /// asked by their own frames: `NSView.visibleRect` also folds in SwiftUI's internal hosting containers,
        /// whose bounds are not the drawn area, and came back empty for every probe.
        func whole(_ view: NSView, _ rect: CGRect) -> Bool {
            guard rect.width > 0, rect.height > 0,
                  picture.insetBy(dx: -cut, dy: -cut).contains(rect),
                  top !== main || rect.minY >= barHeight - cut else {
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
        var probe: [String: Int] = ["registered": 0, "noView": 0, "otherWindow": 0, "hidden": 0, "cut": 0, "kept": 0]

        var items: [Item] = []
        if !covered, let content = top.contentView {
            collectSwitches(in: content, rect: pictureRect, whole: whole, into: &items)
            for box in GeometryRegistry.shared.all {
                probe["registered", default: 0] += 1
                guard let view = box.view else {
                    probe["noView", default: 0] += 1
                    continue
                }
                guard view.window === top else {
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
                    if let first = box.first, let last = box.last {
                        item.firstBaseline = (rect.minY + first) * scale
                        item.baseline = (rect.minY + last) * scale
                        let height = max(font.ascender - font.descender + font.leading, 1)
                        item.lines = Int(((last - first) / height).rounded()) + 1
                    }
                }
                items.append(item)
            }
        }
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
