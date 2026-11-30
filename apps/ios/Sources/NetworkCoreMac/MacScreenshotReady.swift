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

    static func run() async {
        guard let path else {
            return
        }
        try? FileManager.default.removeItem(atPath: path)
        var stableSince: Date?
        var previousOffsets: [CGFloat]?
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
            // The sidebar and the page are at rest: every scroll view at its top inset and none moving between polls.
            let scroll = scrollState(of: window)
            let moving = previousOffsets != nil && previousOffsets != scroll.offsets
            previousOffsets = scroll.offsets
            last = [
                "appActive": true, "keyWindow": true, "scrollAtRest": false,
                "scrollOffsets": scroll.offsets.map { Double($0) }, "scrollViews": scroll.details,
                "width": Int(window.frame.width),
                "height": Int(window.frame.height),
            ]
            guard scroll.atRest, !moving else {
                stableSince = nil
                continue
            }
            // The state has to hold for a second (scroll-edge and title-bar effects finish) before it counts.
            let since = stableSince ?? Date()
            stableSince = since
            guard Date().timeIntervalSince(since) >= 1 else {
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
                "sheet": window.attachedSheet != nil,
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
