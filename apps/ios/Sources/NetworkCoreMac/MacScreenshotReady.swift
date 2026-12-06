import AppKit
import SwiftUI

#if DEBUG
/// CI screenshots: the window is in the same state in every run before the picture is taken.
///
/// A window that is not the key window of an active app draws its title bar, traffic lights and sidebar material
/// in the inactive state (a lighter or darker band; grey dots), and the toolbar's separator and the table header's
/// line differ by a level as well. Whether `open` leaves the window key depends on what the machine was doing, so two
/// runs gave different pictures of the same page. With `-AnixOpsReadyFile <path>` the app activates itself, makes the
/// window key, waits until the scroll views are at rest and writes the state to that file once it holds; `mac-screenshots.sh` waits for the file and fails
/// when it does not come, instead of taking whatever frame is on the screen.
@MainActor
enum MacScreenshotReady {
    static var path: String? {
        UserDefaults.standard.string(forKey: "AnixOpsReadyFile")
    }

    /// The size of the main window in every picture (points). The window opens at its default size clamped to what the
    /// screen leaves it (1240 x 800 on the 1024 x 768 runner), and while the screen settles the clamp came out a few
    /// points off (mesh-overview-dark was 1024 x 677). The size is set here and the picture waits for it.
    static let windowSize = CGSize(width: 1024, height: 674)

    /// `light` or `dark`: the appearance a window or the app is drawn in, from `effectiveAppearance`.
    private static func name(of appearance: NSAppearance) -> String {
        switch appearance.bestMatch(from: [.aqua, .darkAqua]) {
        case .aqua?:
            return "light"
        case .darkAqua?:
            return "dark"
        default:
            return "other"
        }
    }

    /// The appearance the picture is requested in (`-appearance`, the app's stored choice); nil follows the system,
    /// which no screenshot asks for.
    private static var expectedAppearance: String? {
        switch MacAppAppearance.stored.normalized {
        case .system:
            return nil
        case .light:
            return "light"
        case .dark, .oled:
            return "dark"
        }
    }

    /// `NSColor.controlAccentColor` as `RRGGBB` (upper case sRGB), resolved in the window's own appearance. The
    /// picture's accent elements draw it; `mac-screenshots.sh` compares it with the AccentColor asset.
    private static func accentHex(in appearance: NSAppearance) -> String {
        var hex = "none"
        appearance.performAsCurrentDrawingAppearance {
            if let color = NSColor.controlAccentColor.usingColorSpace(.sRGB) {
                func byte(_ value: CGFloat) -> Int { Int((value * 255).rounded()) }
                hex = String(format: "%02X%02X%02X", byte(color.redComponent), byte(color.greenComponent), byte(color.blueComponent))
            }
        }
        return hex
    }

    /// Set once, when the ready file is written with the page at rest. The geometry dump writes no layout before it is
    /// set and puts it in every layout (`readyToken`), so a layout that carries the token of the ready file is the
    /// page as it was at rest, and the script takes the picture only after such a layout exists.
    static var token: String?

    /// The window the picture is of: the Settings window (narrow) for a Settings tab, else the main window.
    private static func target() -> NSWindow? {
        let wantsSettings = MacSettingsTab.launch != nil
        return NSApp.windows.first { window in
            guard window.isVisible, !(window is NSPanel), window.sheetParent == nil else {
                return false
            }
            let width = window.frame.width
            return wantsSettings ? (width > 400 && width < 800) : width >= 800
        }
    }

    /// One scroll view's vertical position: the clip view's bounds origin, where the top is, and whether it is there.
    /// The top is where the document's top edge sits under the effective top content inset (the toolbar's, which the
    /// system adds to the clip view's `contentInsets` while `automaticallyAdjustsContentInsets` is true):
    /// - flipped document view: `bounds.origin.y == documentFrame.minY - inset`;
    /// - non-flipped one: `bounds.origin.y == documentFrame.maxY - bounds.height + inset`.
    /// Within 0.5 pt. The inset is the larger of the clip view's and the scroll view's `contentInsets.top`.
    private static func scrollInfo(of scroll: NSScrollView) -> (origin: CGFloat, top: CGFloat, atTop: Bool, info: [String: Any]) {
        let clip = scroll.contentView
        let inset = max(clip.contentInsets.top, scroll.contentInsets.top)
        let frame = scroll.documentView?.frame ?? .zero
        let origin = clip.bounds.origin.y
        let top = (scroll.documentView?.isFlipped ?? clip.isFlipped)
            ? frame.minY - inset
            : frame.maxY - clip.bounds.height + inset
        let atTop = abs(origin - top) <= 0.5
        let info: [String: Any] = [
            "origin": Double(origin), "expectedTop": Double(top), "atTop": atTop,
            "clipInset": Double(clip.contentInsets.top), "scrollInset": Double(scroll.contentInsets.top),
            "flipped": scroll.documentView?.isFlipped ?? false,
        ]
        return (origin, top, atTop, info)
    }

    /// Every scroll view of the window with its vertical position and whether it is at the top. macOS 26 draws the
    /// scroll-edge effect under the title bar only for content scrolled under it, so a list that is not at rest
    /// gives a different band than one that is.
    private static func scrollState(of window: NSWindow) -> (atRest: Bool, offsets: [CGFloat], details: [[String: Any]]) {
        var atRest = true
        var offsets: [CGFloat] = []
        var details: [[String: Any]] = []
        func visit(_ view: NSView) {
            if let scroll = view as? NSScrollView, !scroll.isHiddenOrHasHiddenAncestor, scroll.documentView != nil {
                let state = scrollInfo(of: scroll)
                offsets.append(state.origin)
                details.append(state.info)
                if !state.atTop {
                    atRest = false
                }
            }
            for sub in view.subviews {
                visit(sub)
            }
        }
        if let root = window.contentView?.superview ?? window.contentView {
            visit(root)
        }
        return (atRest, offsets, details)
    }


    /// The views of the title bar strip of the sidebar column (top 60 pt, left 280 pt): class, frame in the window
    /// (from the top), hidden, alpha and, for a visual effect view, material, state and blending. The band behind the
    /// traffic lights is drawn by one of them, and two runs of the same page drew it differently with the window key,
    /// main, in the same appearance and every scroll view at rest, so what the window reports (`keyWindow`,
    /// `mainWindow`) does not tell the two apart. Read only; at most 160 entries, deep enough to reach the views inside the sidebar list.
    ///
    /// For every view inside an `NSScrollPocket` and every view whose class name contains `Luminance`, `Backdrop` or
    /// `Pocket` the line also carries the layer's filters (with the input values that read back), compositing filter,
    /// background colour, whether it has contents and its sublayer count (`layerDetails`).
    private static func titlebarStrip(of window: NSWindow) -> [String] {
        guard let root = window.contentView?.superview ?? window.contentView else {
            return []
        }
        let top = window.frame.height
        var lines: [String] = []
        func visit(_ view: NSView, depth: Int, inPocket: Bool) {
            guard lines.count < 160, depth <= 18 else {
                return
            }
            let className = String(describing: type(of: view))
            let isPocket = className.contains("ScrollPocket")
            let inPocket = inPocket || isPocket
            let rect = view.convert(view.bounds, to: nil)
            let y = top - rect.maxY
            if rect.minX < 280, y < 60, rect.width > 1, rect.height > 1 {
                var line = "\(depth) \(String(describing: type(of: view))) [\(Int(rect.minX)),\(Int(y)),\(Int(rect.width)),\(Int(rect.height))]"
                if view.isHidden {
                    line += " hidden"
                }
                if view.alphaValue < 1 {
                    line += " alpha=\(view.alphaValue)"
                }
                if let effect = view as? NSVisualEffectView {
                    line += " material=\(effect.material.rawValue) state=\(effect.state.rawValue) blending=\(effect.blendingMode.rawValue) emphasized=\(effect.isEmphasized) appearance=\(effect.effectiveAppearance.name.rawValue)"
                }
                if let layer = view.layer, layer.opacity < 1 {
                    line += " layerOpacity=\(layer.opacity)"
                }
                if let layer = view.layer, layer.isHidden {
                    line += " layerHidden"
                }
                if let scroll = view as? NSScrollView {
                    line += " insetTop=\(Int(scroll.contentInsets.top)) visibleY=\(Int(scroll.documentVisibleRect.minY)) drawsBackground=\(scroll.drawsBackground)"
                }
                if inPocket || ["Luminance", "Backdrop", "Pocket"].contains(where: { className.contains($0) }) {
                    line += " " + layerDetails(of: view)
                }
                lines.append(line)
            }
            for sub in view.subviews {
                visit(sub, depth: depth + 1, inPocket: inPocket)
            }
        }
        visit(root, depth: 0, inPocket: false)
        return lines
    }

    /// Read-only dump of a view's layer for the pocket diagnostic. Defensive: only selectors the object responds to are
    /// called, every value goes through `String(describing:)`, and the output is cut to a bounded length.
    private static func layerDetails(of view: NSView) -> String {
        guard let layer = view.layer else {
            return "layer=none"
        }
        var parts: [String] = []
        let filters = layer.filters ?? []
        var filterTexts: [String] = []
        for filter in filters.prefix(6) {
            var text = String(describing: filter)
            if let object = filter as? NSObject {
                if object.responds(to: NSSelectorFromString("name")), let name = object.value(forKey: "name") {
                    text = "\(name)"
                }
                let keysSelector = NSSelectorFromString("inputKeys")
                if object.responds(to: keysSelector),
                   let keys = object.perform(keysSelector)?.takeUnretainedValue() as? [String] {
                    var inputs: [String] = []
                    for key in keys.prefix(12) where object.responds(to: NSSelectorFromString(key)) {
                        inputs.append("\(key)=\(object.value(forKey: key).map { String(describing: $0) } ?? "nil")")
                    }
                    text += "(" + inputs.joined(separator: ",") + ")"
                }
            }
            filterTexts.append(text)
        }
        parts.append("filters=[\(filterTexts.joined(separator: "; "))]")
        if let compositing = layer.compositingFilter {
            parts.append("compositingFilter=\(String(describing: compositing))")
        }
        if let color = layer.backgroundColor {
            parts.append("bg=\(color.components?.map { String(format: "%.3f", Double($0)) } ?? [])")
        }
        parts.append("contents=\(layer.contents != nil)")
        parts.append("sublayers=\(layer.sublayers?.count ?? 0)")
        return String(parts.joined(separator: " ").prefix(600))
    }

    /// Whether `view` is or contains an `NSScrollPocket`.
    private static func containsPocket(_ view: NSView) -> Bool {
        if String(describing: type(of: view)).contains("ScrollPocket") {
            return true
        }
        return view.subviews.contains { containsPocket($0) }
    }

    /// Every visible scroll view of the window that has a scroll pocket (`NSScrollPocket` in its subtree); when the
    /// window has a pocket but none sits under a scroll view, every visible scroll view with a document.
    private static func pocketScrollViews(of window: NSWindow) -> [NSScrollView] {
        guard let root = window.contentView?.superview ?? window.contentView else {
            return []
        }
        var all: [NSScrollView] = []
        func visit(_ view: NSView) {
            if let scroll = view as? NSScrollView, !scroll.isHiddenOrHasHiddenAncestor, scroll.documentView != nil {
                all.append(scroll)
            }
            view.subviews.forEach(visit)
        }
        visit(root)
        let own = all.filter { containsPocket($0) }
        return own.isEmpty && containsPocket(root) ? all : own
    }

    /// Scrolls each given scroll view's clip view by +1 pt and back to the exact original origin. Returns the scroll
    /// views whose origin is not exactly restored.
    private static func nudge(_ scrolls: [NSScrollView]) -> [String] {
        var failures: [String] = []
        for scroll in scrolls {
            let clip = scroll.contentView
            let original = clip.bounds.origin
            clip.scroll(to: NSPoint(x: original.x, y: original.y + 1))
            scroll.reflectScrolledClipView(clip)
            clip.scroll(to: original)
            scroll.reflectScrolledClipView(clip)
            if clip.bounds.origin != original {
                failures.append("\(original) -> \(clip.bounds.origin)")
            }
        }
        return failures
    }

    /// Settling the scroll pocket (the nudge in `run`).
    ///
    /// Evidence: the 52 pt band at the top of the sidebar (x 8..228, y 8..52) is not drawn by the sidebar but by the
    /// content column's scroll view, which spans the whole window; its hard scroll-edge pocket (`NSScrollPocket`) holds
    /// a `LuminanceAdjustment` over a `BackdropView` (alpha 0.85). In some launches the band was gray 30, in others 20
    /// (flush) on the same commit, while the whole `titlebarStrip` (classes, frames, hidden, alpha, layer opacity,
    /// insets, window title bar style, key/main, appearance) was identical in both. So the view and layer tree is the
    /// same and the difference is what the luminance-adjusting backdrop renders: its adaptive luminance sampling of the
    /// content behind it is decided once early in the launch and not re-evaluated while the page stays at rest.
    /// Scrolling the clip view by 1 pt and back to the exact origin makes AppKit re-evaluate the pocket after the
    /// content is drawn, so every launch is pictured in the settled state a user sees after any scroll. The strip and
    /// filters are recorded before (`titlebarStripBeforeNudge`) and after (`titlebarStrip`) so the CI logs show whether
    /// the nudge changes the pocket state. If the origin is not restored exactly the window is reported not ready
    /// instead of being captured scrolled.
    private static let nudgeSettle: Duration = .milliseconds(400)

    static func run() async {
        guard let path else {
            return
        }
        try? FileManager.default.removeItem(atPath: path)
        var nudged = false
        var stripBeforeNudge: [String] = []
        var nudgedCount = 0
        var stableSince: Date?
        var previousSignature: String?
        var last: [String: Any]?
        // Up to 30 s: the window and, for a Settings tab or a sheet, the second window are opened by other tasks.
        for _ in 0..<150 {
            try? await Task.sleep(for: .milliseconds(200))
            guard let window = target() else {
                continue
            }
            NSApp.activate(ignoringOtherApps: true)
            // A sheet over the page is the key window; keep it, it belongs to the picture.
            (window.attachedSheet ?? window).makeKeyAndOrderFront(nil)
            let key = NSApp.keyWindow
            let isKey = key === window || key === window.attachedSheet
            guard NSApp.isActive, isKey else {
                stableSince = nil
                continue
            }
            // The main window has the one size of every picture (the Settings window sizes itself to its tab).
            let wantsSettings = MacSettingsTab.launch != nil
            if !wantsSettings, window.frame.size != windowSize {
                var frame = window.frame
                frame.origin.y += frame.height - windowSize.height
                frame.size = windowSize
                window.setFrame(frame, display: true)
                stableSince = nil
                previousSignature = nil
                last = [
                    "appActive": true, "keyWindow": true, "scrollAtRest": false, "sizeOK": false,
                    "appearance": name(of: window.effectiveAppearance),
                    "appAppearance": name(of: NSApp.effectiveAppearance),
                    "accent": accentHex(in: window.effectiveAppearance),
                    "width": Int(window.frame.width), "height": Int(window.frame.height),
                ]
                continue
            }
            let sizeOK = wantsSettings || window.frame.size == windowSize
            // The appearance of the window and of the app is the requested one: a window that has not taken it yet
            // draws its title bar and sidebar material in the other one.
            let windowAppearance = name(of: window.effectiveAppearance)
            let appAppearance = name(of: NSApp.effectiveAppearance)
            let appearanceOK = expectedAppearance.map { $0 == windowAppearance && $0 == appAppearance } ?? true
            // The sidebar and the page are at rest: every scroll view at its top inset. Nothing moves between
            // polls: neither the scroll offsets nor the appearance nor the window's frame.
            let scroll = scrollState(of: window)
            let accent = accentHex(in: window.effectiveAppearance)
            let signature = "\(windowAppearance)|\(appAppearance)|\(accent)|\(window.frame)|\(scroll.offsets)"
            let moving = previousSignature != nil && previousSignature != signature
            previousSignature = signature
            last = [
                "appActive": true, "keyWindow": true, "scrollAtRest": false, "sizeOK": sizeOK,
                "appearance": windowAppearance, "appAppearance": appAppearance,
                "accent": accent,
                "scrollOffsets": scroll.offsets.map { Double($0) }, "scrollViews": scroll.details,
                "width": Int(window.frame.width),
                "height": Int(window.frame.height),
            ]
            guard scroll.atRest, sizeOK, appearanceOK, !moving else {
                stableSince = nil
                continue
            }
            // The state has to hold for a second (scroll-edge, appearance and title-bar effects finish) before it counts.
            let since = stableSince ?? Date()
            stableSince = since
            guard Date().timeIntervalSince(since) >= 1 else {
                continue
            }
            // Once, with the page at rest: settle the pocket, then require the at-rest checks to hold again.
            if !nudged {
                nudged = true
                stripBeforeNudge = titlebarStrip(of: window)
                let scrolls = pocketScrollViews(of: window)
                nudgedCount = scrolls.count
                let failures = nudge(scrolls)
                if !failures.isEmpty {
                    last?["nudgeFailed"] = failures
                    break
                }
                try? await Task.sleep(for: nudgeSettle)
                window.displayIfNeeded()
                stableSince = nil
                previousSignature = nil
                continue
            }
            let token = UUID().uuidString
            let state: [String: Any] = [
                "token": token,
                "appActive": NSApp.isActive,
                "keyWindow": isKey,
                "scrollAtRest": true,
                "scrollOffsets": scroll.offsets.map { Double($0) },
                "scrollViews": scroll.details,
                "mainWindow": window.isMainWindow,
                "sizeOK": sizeOK,
                "appearance": windowAppearance,
                "appAppearance": appAppearance,
                "accent": accent,
                "sheet": window.attachedSheet != nil,
                "titlebarStripBeforeNudge": stripBeforeNudge,
                "titlebarStrip": titlebarStrip(of: window),
                "nudgedScrollViews": nudgedCount,
                "titlebar": "transparent=\(window.titlebarAppearsTransparent) separator=\(window.titlebarSeparatorStyle.rawValue) toolbarStyle=\(window.toolbarStyle.rawValue) fullSizeContent=\(window.styleMask.contains(.fullSizeContentView))",
                "firstResponder": window.firstResponder.map { String(describing: type(of: $0)) } ?? "none",
                "width": Int(window.frame.width),
                "height": Int(window.frame.height),
            ]
            if let data = try? JSONSerialization.data(withJSONObject: state, options: [.sortedKeys]) {
                try? data.write(to: URL(fileURLWithPath: path))
                Self.token = token
            }
            return
        }
        // Never held: write what was seen last, so the script fails with the reason instead of waiting for nothing.
        if let last, let data = try? JSONSerialization.data(withJSONObject: last, options: [.sortedKeys]) {
            try? data.write(to: URL(fileURLWithPath: path))
        }
    }
}

extension View {
    /// Runs `MacScreenshotReady` when the window appears; a no-op without `-AnixOpsReadyFile`.
    func screenshotReady() -> some View {
        task { await MacScreenshotReady.run() }
    }
}
#else
extension View {
    func screenshotReady() -> some View {
        self
    }
}
#endif
