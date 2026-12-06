import SwiftUI

/// Diagnostic for the scroll-edge pocket probe workflow (`.github/workflows/mac-pocket-probe.yml`), not for shipping.
/// With `-AnixOpsHideScrollEdge YES` (debug builds only) the sidebar list and the detail content draw no scroll-edge
/// effect at their top edge, which removes the pockets (`NSScrollPocket`) behind the title bar. Without the argument,
/// and in every release build, the modifier changes nothing.
extension View {
    func pocketProbeHidden() -> some View {
        #if DEBUG
        modifier(PocketProbeHidden())
        #else
        self
        #endif
    }
}

#if DEBUG
private struct PocketProbeHidden: ViewModifier {
    private static let enabled = UserDefaults.standard.bool(forKey: "AnixOpsHideScrollEdge")

    @ViewBuilder
    func body(content: Content) -> some View {
        if Self.enabled, #available(macOS 26.0, *) {
            content.scrollEdgeEffectHidden(true, for: .top)
        } else {
            content
        }
    }
}
#endif
