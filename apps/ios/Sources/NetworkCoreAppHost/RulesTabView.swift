#if os(iOS)
import SwiftUI

/// The segments of the 规则 tab in proxy mode: 分流 (the rules) and 扩展 (plugins, mappings, HTTPS decryption).
enum RulesSegment: Hashable {
    case rules
    case extensions

    /// The segment at launch: `-AnixOpsSection extensions` opens 扩展 (debug builds only).
    static var launch: RulesSegment {
        #if DEBUG
        UserDefaults.standard.string(forKey: "AnixOpsSection") == "extensions" ? .extensions : .rules
        #else
        .rules
        #endif
    }
}

/// Proxy mode's 规则 tab: a native segmented control over the rules page and the extensions page.
struct RulesTabView: View {
    var tunnel: TunnelController
    @Binding var segment: RulesSegment
    @Environment(\.brand) private var brand

    var body: some View {
        NavigationStack {
            page
                .topControlBar(brand) {
                    picker.background(brand.bg)
                }
        }
    }

    @ViewBuilder
    private var page: some View {
        switch segment {
        case .rules:
            RulesView(tunnel: tunnel, embedded: true)
        case .extensions:
            ExtensionsView(tunnel: tunnel, embedded: true)
        }
    }

    private var picker: some View {
        Picker("视图", selection: $segment) {
            Text("分流").tag(RulesSegment.rules)
            Text("扩展").tag(RulesSegment.extensions)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .uiGeometry(role: .other, name: "segment-rules")
    }
}
#endif
