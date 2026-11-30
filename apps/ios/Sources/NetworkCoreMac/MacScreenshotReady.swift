import AppKit
import SwiftUI

#if DEBUG
/// CI screenshots: the window is in the same state in every run before the picture is taken.
///
/// A window that is not the key window of an active app draws its title bar, traffic lights and sidebar material
/// in the inactive state (a lighter or darker band; grey dots), and the toolbar's separator and the table header's
/// line differ by a level as well. Whether `open` leaves the window key depends on what the machine was doing, so two
/// runs gave different pictures of the same page. With `-AnixOpsReadyFile <path>` the app activates itself, makes the
/// window key and writes the state to that file once it holds; `mac-screenshots.sh` waits for the file and fails
/// when it does not come, instead of taking whatever frame is on the screen.
@MainActor
enum MacScreenshotReady {
    static var path: String? {
        UserDefaults.standard.string(forKey: "AnixOpsReadyFile")
    }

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

    static func run() async {
        guard let path else {
            return
        }
        try? FileManager.default.removeItem(atPath: path)
        var stableSince: Date?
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
            // The state has to hold for a second (scroll-edge and title-bar effects finish) before it counts.
            let since = stableSince ?? Date()
            stableSince = since
            guard Date().timeIntervalSince(since) >= 1 else {
                continue
            }
            let state: [String: Any] = [
                "appActive": NSApp.isActive,
                "keyWindow": isKey,
                "mainWindow": window.isMainWindow,
                "sheet": window.attachedSheet != nil,
                "firstResponder": window.firstResponder.map { String(describing: type(of: $0)) } ?? "none",
                "width": Int(window.frame.width),
                "height": Int(window.frame.height),
            ]
            if let data = try? JSONSerialization.data(withJSONObject: state, options: [.sortedKeys]) {
                try? data.write(to: URL(fileURLWithPath: path))
            }
            return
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
