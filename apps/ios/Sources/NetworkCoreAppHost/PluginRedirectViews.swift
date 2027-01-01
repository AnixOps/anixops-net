import NetworkCoreBridge
import SwiftUI

/// The question before a plugin's `[Redirect]` rules apply: every "match -> new destination" line, to allow or not.
struct PluginRedirectReview: Identifiable {
    /// The plugin's.
    let id: UUID
    let name: String
    let rules: [MitmPluginInspection.Redirect]
    /// The plugin is off and the answer turns it on; otherwise it is on already.
    let enabling: Bool

    init(plugin: MitmPlugin, enabling: Bool) {
        id = plugin.id
        name = plugin.name
        rules = plugin.redirects
        self.enabling = enabling
    }
}

private struct PluginRedirectReviewSheet: View {
    let review: PluginRedirectReview
    let answer: (Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.brand) private var brand
    @State private var showsAll = false

    /// How many rules show before the rest fold behind "显示全部".
    private static let collapsedCount = 5

    private var folds: Bool {
        review.rules.count > Self.collapsedCount
    }

    private var shown: [MitmPluginInspection.Redirect] {
        showsAll ? review.rules : Array(review.rules.prefix(Self.collapsedCount))
    }

    /// Nothing is allowed unseen: a folded list has to be opened first.
    private var hasHiddenRules: Bool {
        folds && !showsAll
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(shown, id: \.line) { rule in
                        Text(verbatim: "\(rule.match) -> \(rule.to)")
                            .font(.footnote.monospaced())
                            .textSelection(.enabled)
                            .listRowBackground(brand.surface)
                    }
                    if folds {
                        Button {
                            showsAll.toggle()
                        } label: {
                            if showsAll {
                                Text("收起")
                            } else {
                                Text("显示全部 \(review.rules.count) 条")
                            }
                        }
                        .accessibilityIdentifier("extensions.plugin_redirects_all")
                        .listRowBackground(brand.surface)
                    }
                } header: {
                    Text("允许插件“\(review.name)”重定向流量？")
                        .brandChromeText()
                } footer: {
                    Text("允许后，匹配以下条件的连接将改发至新目标。未获允许时，插件的其他部分仍然生效。")
                        .brandChromeText()
                }
                Section {
                    Button("允许重定向") {
                        answer(true)
                        dismiss()
                    }
                    .disabled(hasHiddenRules)
                    .accessibilityIdentifier("extensions.plugin_redirects_allow")
                    .listRowBackground(brand.surface)
                    Button {
                        answer(false)
                        dismiss()
                    } label: {
                        if review.enabling {
                            Text("启用但不重定向")
                        } else {
                            Text("不重定向")
                        }
                    }
                    .listRowBackground(brand.surface)
                } footer: {
                    if hasHiddenRules {
                        Text("显示全部条目后才能允许重定向。")
                            .brandChromeText()
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("重定向的流量")
            .inlineNavigationTitle()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") {
                        dismiss()
                    }
                }
            }
        }
    }
}

private struct PluginRedirectReviewPresenter: ViewModifier {
    @ObservedObject var model: PluginsModel
    var tunnel: TunnelController
    @Environment(\.brand) private var brand

    func body(content: Content) -> some View {
        content.sheet(item: $model.redirectReview) { review in
            PluginRedirectReviewSheet(review: review) { allow in
                Task {
                    await model.answer(review, allow: allow, tunnel: tunnel)
                }
            }
            .formSheetFrame()
            .brandSheet()
            .environment(\.brand, brand)
        }
    }
}

extension View {
    /// Shows the redirect question whenever the plugin list asks it.
    func pluginRedirectReview(_ model: PluginsModel, tunnel: TunnelController) -> some View {
        modifier(PluginRedirectReviewPresenter(model: model, tunnel: tunnel))
    }
}

/// The switch that applies one plugin's redirects; turning it on shows the rules first.
struct PluginRedirectToggle: View {
    var tunnel: TunnelController
    @ObservedObject var model: PluginsModel
    let plugin: MitmPlugin

    var body: some View {
        Toggle(isOn: Binding(
            get: { plugin.redirectsApproved },
            set: { allowed in Task { await model.setRedirectsAllowed(allowed, for: plugin.id, tunnel: tunnel) } }
        )) {
            Text("应用此插件的重定向")
        }
        .toggleStyle(.switch)
    }
}
