#if DEBUG && os(iOS)
import SwiftUI
import UIKit

private extension CGRect {
    /// `[x, y, width, height]` in points, unrounded.
    var diagnostic: [Double] {
        [Double(minX), Double(minY), Double(width), Double(height)]
    }
}

/// Writes the geometry of the page on screen as `<name>.layout.json` in the app's Documents folder, for
/// `.github/scripts/ui_geometry.py` (docs/ui-ux.md, "截图几何检查"). Debug builds with demo data only, and only when
/// the screenshot script launches the app with `-AnixOpsGeometry <picture name>`; a release build has none of this.
///
/// Where the elements come from, all in picture pixels with the origin at the picture's top left (a window point
/// times the display scale; the window is the screen):
/// - the cells of the lists and forms (UICollectionView and UITableView, which is what a SwiftUI `List` and `Form`
///   are on iOS) are the `row`s, and the cells of one section together are the `section`, when every cell of the
///   section is whole on the screen. The native list draws its cells and cards; SwiftUI cannot hand their frames
///   out, so they are read from UIKit;
/// - a `UISwitch` is a `switch`;
/// - an element marked with `.uiGeometry(role:)` (UIGeometry.swift) is what its role says: the cards, the icons, the
///   badges, the page content, and the texts with their baselines, font size and line count.
///
/// A node the picture cuts (scrolled out, under the navigation bar or the tab bar) is left out, as only what is
/// whole on the picture can be measured; the page content keeps its visible part. The nodes of the page under a
/// sheet are left out: only the topmost presented view controller is dumped.
///
/// The file is written again every 2 seconds, so it is the page as it is now; the screenshot script copies it
/// after the picture has settled (`ios-screenshots.sh`).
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
        let form = UserDefaults.standard.bool(forKey: "AnixOpsGeometryForm")
        task = Task { @MainActor in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                write(name: name, form: form)
            }
        }
    }

    private struct Item {
        var role: UIGeometryRole
        var name: String
        var label: String
        var frame: CGRect
        var fontPx: CGFloat?
        var baseline: CGFloat?
        var firstBaseline: CGFloat?
        var lines = 1
    }

    private static func keyWindow() -> UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first { $0.isKeyWindow }
    }

    private static func write(name: String, form: Bool) {
        guard let window = keyWindow() else {
            return
        }
        var top = window.rootViewController
        while let presented = top?.presentedViewController {
            top = presented
        }
        guard let topView = top?.view else {
            return
        }
        let scale = window.traitCollection.displayScale
        let screen = window.bounds
        let visible = topView.convert(topView.bounds, to: nil).intersection(screen)

        var bars: [CGRect] = []
        collectBars(in: topView, into: &bars)
        func whole(_ rect: CGRect) -> Bool {
            guard rect.width > 0, rect.height > 0,
                  visible.insetBy(dx: -cut, dy: -cut).contains(rect) else {
                return false
            }
            return !bars.contains { $0.intersection(rect).height > cut && $0.intersection(rect).width > cut }
        }

        var items: [Item] = []
        var cellDiagnostics: [[String: Any]] = []
        collectLists(in: topView, whole: whole, into: &items, diagnostics: &cellDiagnostics)
        collectSwitches(in: topView, whole: whole, into: &items)
        for box in GeometryRegistry.shared.all {
            guard let view = box.view, view.window === window, view.isDescendant(of: topView), !isHidden(view) else {
                continue
            }
            let rect = view.convert(view.bounds, to: nil)
            if box.role == .pageContent {
                let kept = rect.intersection(visible)
                if kept.width > 0, kept.height > 0 {
                    items.append(Item(role: .pageContent, name: box.name, label: box.label, frame: kept))
                }
                continue
            }
            guard whole(rect) else {
                continue
            }
            var item = Item(role: box.role, name: box.name, label: box.label, frame: rect)
            if let style = box.style {
                let font = UIFont.preferredFont(forTextStyle: textStyle(style))
                item.fontPx = font.pointSize * scale
                if let first = box.first, let last = box.last {
                    item.firstBaseline = (rect.minY + first) * scale
                    item.baseline = (rect.minY + last) * scale
                    let height = max(font.lineHeight, 1)
                    item.lines = Int(((last - first) / height).rounded()) + 1
                }
            }
            items.append(item)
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
        let document: [String: Any] = [
            "schema": 1,
            "platform": "ios",
            "page": name,
            "theme": window.traitCollection.userInterfaceStyle == .dark ? "dark" : "light",
            "language": Locale.preferredLanguages.first ?? "",
            "scale": Double(scale),
            "size": [Int((screen.width * scale).rounded()), Int((screen.height * scale).rounded())],
            "form": form,
            "nodes": nodes,
            // Not read by ui_geometry.py: what UIKit says about each list cell, in points, to tell a layout seam (the
            // layout leaves a gap between two cells) from a rendering one (the cells touch, the picture snaps them).
            "cellDiagnostics": cellDiagnostics,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: document),
              let folder = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first else {
            return
        }
        try? data.write(to: folder.appendingPathComponent("\(name).layout.json"), options: .atomic)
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

    private static func isHidden(_ view: UIView) -> Bool {
        var current: UIView? = view
        while let node = current {
            if node.isHidden || node.alpha < 0.01 {
                return true
            }
            current = node.superview
        }
        return false
    }

    private static func collectBars(in view: UIView, into bars: inout [CGRect]) {
        if view is UINavigationBar || view is UITabBar || view is UIToolbar, !isHidden(view) {
            bars.append(view.convert(view.bounds, to: nil))
        }
        for child in view.subviews {
            collectBars(in: child, into: &bars)
        }
    }

    /// The rows and the sections of the lists: one entry per cell, with its section index and the section's size.
    private static func collectLists(
        in view: UIView, whole: (CGRect) -> Bool, into items: inout [Item], diagnostics: inout [[String: Any]]
    ) {
        if isHidden(view) {
            return
        }
        var cells: [(section: Int, count: Int, rect: CGRect)] = []
        if let collection = view as? UICollectionView {
            for cell in collection.visibleCells {
                if let path = collection.indexPath(for: cell) {
                    cells.append((path.section, collection.numberOfItems(inSection: path.section), cell.convert(cell.bounds, to: nil)))
                    let attributes = collection.layoutAttributesForItem(at: path)?.frame
                    let fitted = cell.systemLayoutSizeFitting(
                        CGSize(width: cell.bounds.width, height: UIView.layoutFittingCompressedSize.height),
                        withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel
                    )
                    diagnostics.append([
                        "section": path.section, "item": path.item, "cell": cell.frame.diagnostic,
                        "layout": attributes?.diagnostic ?? NSNull(), "fittedHeight": Double(fitted.height),
                        "contentOffsetY": Double(collection.contentOffset.y),
                        "adjustedInsetTop": Double(collection.adjustedContentInset.top),
                        "animating": cell.layer.animationKeys() ?? [],
                    ])
                }
            }
        } else if let table = view as? UITableView {
            for cell in table.visibleCells {
                if let path = table.indexPath(for: cell) {
                    cells.append((path.section, table.numberOfRows(inSection: path.section), cell.convert(cell.bounds, to: nil)))
                }
            }
        }
        if !cells.isEmpty {
            var kept: [Int: [CGRect]] = [:]
            var counts: [Int: Int] = [:]
            for cell in cells {
                counts[cell.section] = cell.count
                if whole(cell.rect) {
                    kept[cell.section, default: []].append(cell.rect)
                    items.append(Item(role: .row, name: "row-\(cell.section)", label: "", frame: cell.rect))
                }
            }
            for (section, rects) in kept where rects.count == counts[section] {
                let frame = rects.dropFirst().reduce(rects[0]) { $0.union($1) }
                items.append(Item(role: .section, name: "section-\(section)", label: "", frame: frame))
            }
            return
        }
        for child in view.subviews {
            collectLists(in: child, whole: whole, into: &items, diagnostics: &diagnostics)
        }
    }

    private static func collectSwitches(in view: UIView, whole: (CGRect) -> Bool, into items: inout [Item]) {
        if isHidden(view) {
            return
        }
        if view is UISwitch {
            let rect = view.convert(view.bounds, to: nil)
            if whole(rect) {
                items.append(Item(role: .switch, name: "switch", label: "", frame: rect))
            }
            return
        }
        for child in view.subviews {
            collectSwitches(in: child, whole: whole, into: &items)
        }
    }

    private static func textStyle(_ style: Font.TextStyle) -> UIFont.TextStyle {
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
