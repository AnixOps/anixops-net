import AppKit
import SwiftUI

#if DEBUG
/// The accessibility audit (`MacAccessibilityAuditTests`) launches with `-AnixOpsFitScreen YES`: the main window is
/// kept inside the screen's visible frame, because a page with an inspector is wider than a small CI display and its
/// toolbar buttons would lie off the screen, out of reach of a click. The window's own minimum size still holds: when a
/// page's minimum is wider than the screen, the window keeps that width, is left-aligned, and the width goes to the log
/// (`AnixOps fit-screen`).
@MainActor
enum MacFitScreen {
    private static var observer: NSObjectProtocol?

    static var enabled: Bool {
        UserDefaults.standard.bool(forKey: "AnixOpsFitScreen")
    }

    static func start() {
        guard enabled, observer == nil else {
            return
        }
        observer = NotificationCenter.default.addObserver(forName: NSWindow.didResizeNotification, object: nil, queue: .main) { note in
            MainActor.assumeIsolated {
                if let window = note.object as? NSWindow {
                    fit(window)
                }
            }
        }
        for window in NSApp.windows {
            fit(window)
        }
    }

    private static func fit(_ window: NSWindow) {
        guard window.identifier?.rawValue == MacAppState.mainWindowID,
              let visible = (window.screen ?? NSScreen.main)?.visibleFrame else {
            return
        }
        var frame = window.frame
        frame.size.width = max(min(frame.width, visible.width), window.minSize.width)
        frame.size.height = max(min(frame.height, visible.height), window.minSize.height)
        frame.origin.x = frame.width > visible.width ? visible.minX : min(max(frame.minX, visible.minX), visible.maxX - frame.width)
        frame.origin.y = min(max(frame.minY, visible.minY), max(visible.maxY - frame.height, visible.minY))
        if frame.width > visible.width {
            NSLog("AnixOps fit-screen: window minimum width %.0f is wider than the screen's visible %.0f", window.minSize.width, visible.width)
        }
        if frame != window.frame {
            window.setFrame(frame, display: true)
        }
    }
}

extension View {
    /// Keeps the main window on the screen with `-AnixOpsFitScreen YES`; a no-op without it.
    func fitsScreen() -> some View {
        task {
            MacFitScreen.start()
        }
    }
}
#else
extension View {
    func fitsScreen() -> some View {
        self
    }
}
#endif
