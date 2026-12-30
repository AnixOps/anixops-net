import Foundation
import SwiftUI

/// The role of an element in the screenshot geometry check (`.github/scripts/ui_geometry.py`, docs/ui-ux.md, "截图几何检查").
/// The names are the checker's. A role is written where the element is made (`.uiGeometry(role:)`), never guessed
/// from the picture.
enum UIGeometryRole: String {
    case pageContent = "page-content"
    case section
    case row
    case text
    case icon
    case `switch`
    case badge
    case separator
    /// A drawn chart: its gridlines and baselines are the chart's own, not row separators, so the pixel scan skips it.
    case chart
    /// A table drawn inside a grouped card (the Mac's `Table`): its header rule and row rules run inset by the table's
    /// own cell padding, not at the card's separators, so the pixel scan skips it as it skips a chart.
    case table
    /// A control with a label of its own (the Mac's bordered button): the texts and icons inside it belong to it, not
    /// to the row.
    case button
    case other

    /// Who may be inside whom: a node's parent is the smallest node of a higher rank that holds it.
    var rank: Int {
        switch self {
        case .pageContent:
            return 4
        case .section:
            return 3
        case .row:
            return 2
        case .button:
            return 1
        default:
            return 0
        }
    }
}

#if DEBUG && (canImport(UIKit) || canImport(AppKit))
#if canImport(UIKit)
import UIKit
/// The platform's view class that the probes are made of.
typealias GeometryPlatformView = UIView
#else
import AppKit
typealias GeometryPlatformView = NSView
#endif

/// What one marked element tells the dump. The frame is not stored: the probe view that sits behind the element
/// has the element's frame, and the dump asks it for the frame in window coordinates when it writes, so a scrolled
/// page is always measured where it is.
final class GeometryBox: @unchecked Sendable {
    var role: UIGeometryRole = .other
    var name = ""
    var label = ""
    var style: Font.TextStyle?
    weak var view: GeometryPlatformView?

    func configure(role: UIGeometryRole, name: String, label: String, style: Font.TextStyle?) {
        self.role = role
        self.name = name
        self.label = label
        self.style = style
    }

    /// The baselines in points from the top of the element, as the alignment guides of a text report them, by the
    /// height the text had when it was asked. SwiftUI asks for the guides at every size it tries, not only the one it
    /// draws: a toggle's subtitle is also measured on one line, and keeping the last answer gave that line's baseline
    /// for a sentence drawn on two (G6, G9 on 外部工具访问).
    private var measured: [Int: (height: CGFloat, first: CGFloat?, last: CGFloat?)] = [:]
    private let lock = NSLock()

    func record(height: CGFloat, first: CGFloat? = nil, last: CGFloat? = nil) {
        lock.lock()
        defer { lock.unlock() }
        let key = Int((height * 6).rounded())
        var entry = measured[key] ?? (height: height, first: nil, last: nil)
        entry.first = first ?? entry.first
        entry.last = last ?? entry.last
        measured[key] = entry
    }

    /// The first and last baselines measured at the height nearest to `height`, the one the element is drawn with.
    func baselines(height: CGFloat) -> (first: CGFloat, last: CGFloat)? {
        lock.lock()
        defer { lock.unlock() }
        let complete = measured.values.compactMap { entry -> (off: CGFloat, first: CGFloat, last: CGFloat)? in
            guard let first = entry.first, let last = entry.last else { return nil }
            return (abs(entry.height - height), first, last)
        }
        return complete.min { $0.off < $1.off }.map { ($0.first, $0.last) }
    }
}

/// The marked elements that are on screen now. Weak: an element that leaves the screen leaves the registry.
final class GeometryRegistry: @unchecked Sendable {
    static let shared = GeometryRegistry()
    private let boxes = NSHashTable<GeometryBox>.weakObjects()

    func add(_ box: GeometryBox) {
        boxes.add(box)
    }

    var all: [GeometryBox] {
        boxes.allObjects
    }
}

#if canImport(UIKit)
final class GeometryProbeView: UIView {}

/// A clear view behind the marked element, the same size, that the dump measures.
private struct GeometryProbe: UIViewRepresentable {
    let box: GeometryBox

    func makeUIView(context: Context) -> GeometryProbeView {
        let view = GeometryProbeView()
        view.isUserInteractionEnabled = false
        view.backgroundColor = .clear
        box.view = view
        GeometryRegistry.shared.add(box)
        return view
    }

    func updateUIView(_ view: GeometryProbeView, context: Context) {
        box.view = view
    }
}
#else
/// Never takes a click: the element in front of it does.
final class GeometryProbeView: NSView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// The Mac probe: a clear `NSView` behind the marked element, the same size, that `UIGeometryDump` (NetworkCoreMac)
/// measures in window coordinates.
private struct GeometryProbe: NSViewRepresentable {
    let box: GeometryBox

    func makeNSView(context: Context) -> GeometryProbeView {
        let view = GeometryProbeView()
        box.view = view
        GeometryRegistry.shared.add(box)
        return view
    }

    func updateNSView(_ view: GeometryProbeView, context: Context) {
        box.view = view
    }
}
#endif

private struct GeometryModifier: ViewModifier {
    let role: UIGeometryRole
    let name: String
    let label: String
    let style: Font.TextStyle?
    @State private var box = GeometryBox()

    @ViewBuilder
    func body(content: Content) -> some View {
        let _ = box.configure(role: role, name: name, label: label, style: style)
        if style != nil {
            // A text reports its baselines through the alignment guides. A guide is only asked for when something
            // aligns on it, so a zero-sized background and overlay align on the first and the last baseline.
            content
                .alignmentGuide(.firstTextBaseline) { dimensions in
                    box.record(height: dimensions.height, first: dimensions[.firstTextBaseline])
                    return dimensions[.firstTextBaseline]
                }
                .alignmentGuide(.lastTextBaseline) { dimensions in
                    box.record(height: dimensions.height, last: dimensions[.lastTextBaseline])
                    return dimensions[.lastTextBaseline]
                }
                .background(alignment: .leadingFirstTextBaseline) { Color.clear.frame(width: 0, height: 0) }
                .overlay(alignment: .leadingLastTextBaseline) { Color.clear.frame(width: 0, height: 0) }
                .background { GeometryProbe(box: box) }
        } else {
            content.background { GeometryProbe(box: box) }
        }
    }
}

extension View {
    /// Marks the element for the screenshot geometry dump (debug builds, demo data, `-AnixOpsGeometry`). Put it
    /// after the element's background and padding, so the frame is the one that is drawn. `style` is the font a
    /// text uses (`.font(.footnote)`), which gives the dump the font size and the line height.
    func uiGeometry(role: UIGeometryRole, name: String = "", label: String = "", style: Font.TextStyle? = nil) -> some View {
        modifier(GeometryModifier(role: role, name: name, label: label, style: style))
    }
}
#else
extension View {
    /// Release builds: no change.
    @inline(__always)
    func uiGeometry(role: UIGeometryRole, name: String = "", label: String = "", style: Font.TextStyle? = nil) -> some View {
        self
    }
}
#endif

/// `LabeledContent` with its key marked for the geometry check: the key is a `text` with its baselines (G6, G8), as
/// the value should be (`.geometryValue()`). Same look as `LabeledContent("title") { value }`.
///
/// `centered` (iOS) draws the row as one line with the key and the value centred on the row's middle. A
/// `LabeledContent` aligns the key and the value on their first baselines, so a value taller than the key's text (a
/// tag with its own padding) pushes the key off the row's middle; a centred row keeps it there.
struct GeoLabeledContent<Value: View>: View {
    let title: LocalizedStringKey
    let value: Value
    let centered: Bool

    init(_ title: LocalizedStringKey, centered: Bool = false, @ViewBuilder value: () -> Value) {
        self.title = title
        self.centered = centered
        self.value = value()
    }

    var body: some View {
        #if os(iOS)
        if centered {
            HStack(alignment: .center, spacing: 8) {
                key
                Spacer(minLength: 8)
                value
            }
            .accessibilityElement(children: .combine)
        } else {
            labeled
        }
        #else
        labeled
        #endif
    }

    private var key: some View {
        #if os(macOS)
        // Regular weight on the Mac: a key in a grouped form must not read heavier than the overview's keys.
        Text(title).fontWeight(.regular).uiGeometry(role: .text, name: "key", style: .body)
        #else
        Text(title).uiGeometry(role: .text, name: "key", style: .body)
        #endif
    }

    private var labeled: some View {
        LabeledContent {
            value
        } label: {
            key
        }
    }
}

extension View {
    /// A native switch in a list row on iOS ends 2 pt short of the row's content edge (14 pt from the card's edge
    /// where the text starts 16 pt in, and where the separators and a segmented control end), so it sticks out past
    /// the separators. The trailing padding brings its edge to the content edge. No change on the Mac.
    @ViewBuilder
    func switchRowInset() -> some View {
        #if os(iOS)
        padding(.trailing, 2)
        #else
        self
        #endif
    }
}

#if os(iOS)
/// Rounds the height of what it wraps up to a whole point, the content centred in it. UIKit's list layout ceils each
/// cell's origin to the pixel grid; when headers, footers and rows above are a third of a point tall, float error in
/// the sum sometimes moves a cell a whole pixel down and leaves a 1 px gap where the grouped background shows
/// (rules-light, G5). With every element a whole number of points, every origin is exact.
struct WholePointHeight: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let size = child.sizeThatFits(proposal)
        return CGSize(width: size.width, height: max(0, (size.height - 0.001).rounded(.up)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let child = subviews.first else { return }
        child.place(at: CGPoint(x: bounds.minX, y: bounds.midY), anchor: .leading,
                    proposal: ProposedViewSize(width: bounds.width, height: nil))
    }
}
#endif

extension View {
    /// See `WholePointHeight`. A no-op off iOS.
    @ViewBuilder
    func wholePointHeight() -> some View {
        #if os(iOS)
        WholePointHeight { self }
        #else
        self
        #endif
    }
}

extension View {
    /// A bordered button of the Mac, marked as a button: its label is the control's own text (the small control size
    /// draws it smaller than the row's text), not a key or a value of the row. Not marked off the Mac, where the label
    /// is a text of the row.
    @ViewBuilder
    func geometryButton(name: String = "action") -> some View {
        #if os(macOS)
        uiGeometry(role: .button, name: name)
        #else
        self
        #endif
    }
}

extension View {
    /// The label of a full-width action row, marked as the row's text off the Mac (the phone draws the row's text
    /// itself); on the Mac the button is marked instead (`geometryButton`) and its label is the control's own text.
    @ViewBuilder
    func phoneGeometryText() -> some View {
        #if os(macOS)
        self
        #else
        uiGeometry(role: .text, name: "key", style: .body)
        #endif
    }
}

extension View {
    /// `uiGeometry` on the Mac only: for an element a shared view marks on the Mac while the phone's dump has not
    /// been taught to read it yet.
    @ViewBuilder
    func macGeometry(role: UIGeometryRole, name: String = "", label: String = "", style: Font.TextStyle? = nil) -> some View {
        #if os(macOS)
        uiGeometry(role: role, name: name, label: label, style: style)
        #else
        self
        #endif
    }
}

extension Text {
    /// A text that is the value of a key-value row; `style` is the font the row gives it.
    func geometryValue(style: Font.TextStyle = .body) -> some View {
        uiGeometry(role: .text, name: "value", style: style)
    }
}

/// A settings row's label with its icon and text marked for the geometry check (G6, G9).
struct GeoLabel: View {
    let title: LocalizedStringKey
    let systemImage: String

    var body: some View {
        Label {
            Text(title).uiGeometry(role: .text, name: "key", style: .body)
        } icon: {
            Image(systemName: systemImage).uiGeometry(role: .icon, name: "row-icon")
        }
    }
}

extension View {
    /// The accessibility identifier, only when there is one: a view shared by several pages names its controls for
    /// the parity gate on one page and leaves them unnamed on another.
    @ViewBuilder
    func accessibilityID(_ identifier: String?) -> some View {
        if let identifier {
            accessibilityIdentifier(identifier)
        } else {
            self
        }
    }
}
