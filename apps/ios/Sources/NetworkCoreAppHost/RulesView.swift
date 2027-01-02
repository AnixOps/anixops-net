import NetworkCoreBridge
import SwiftUI

/// Rules: the proxy mode (rules, global or direct), the local rules, the subscription's rule sets and the DNS
/// settings. A node list without rules of its own routes by the user's own rules and sends the rest through the
/// selected node. The policy groups are on the proxies page (`PolicyGroupsList`).
struct RulesView: View {
    var tunnel: TunnelController
    /// Pushed from another page (debug mode's exit settings) instead of being a tab's root.
    var embedded = false
    @Environment(\.brand) private var brand
    /// Whether the running tunnel took the rules (`RoutingState`); nil while disconnected.
    @State private var routingState: RoutingState?

    var body: some View {
        NavigationContainer(embedded: embedded) {
            Group {
                if let library = tunnel.library, let routing = library.routing {
                    rules(library, routing)
                } else if tunnel.nodeName != nil {
                    List {
                        modeSection(hasRules: tunnel.library != nil)
                        routingNote
                        if tunnel.library != nil {
                            LocalRulesSection(tunnel: tunnel, hasSubscriptionRules: false)
                            ruleTools
                        }
                        DnsSection(tunnel: tunnel)
                        RedirectSection(tunnel: tunnel)
                    }
                    .scrollContentBackground(.hidden)
                } else {
                    ScrollView {
                        BrandEmptyState(
                            systemImage: "arrow.triangle.branch",
                            title: "规则与分流",
                            message: "导入订阅或节点后，可在此选择规则、全局或直连模式。规则模式按自定义规则分流，含规则和策略组的订阅按订阅规则分流。"
                        )
                        .padding(.top, 80)
                    }
                }
            }
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("规则")
            .brandBars(brand)
            .task(id: tunnel.connection) {
                while !Task.isCancelled, tunnel.connection == .connected {
                    routingState = await tunnel.routingState()
                    try? await Task.sleep(for: .seconds(5))
                }
                routingState = nil
            }
        }
    }

    private func rules(_ library: NodeLibrary, _ routing: NativeImportReport.Routing) -> some View {
        List {
            modeSection(hasRules: true)

            routingNote

            LocalRulesSection(tunnel: tunnel, hasSubscriptionRules: true)

            RuleSetsSection(tunnel: tunnel, rules: routing.rules, defined: routing.ruleSets,
                            warnings: library.routingWarnings)

            if RuleSetCatalog.hasProcessRules(routing.rules) {
                ProcessRulesNote()
            }
            #if os(iOS)
            if RuleSetCatalog.hasRules(of: "DEVICE-NAME", in: routing.rules) {
                RuleNote(text: String(localized: "订阅含 DEVICE-NAME 规则，iPhone 和 iPad 不支持，规则不生效。"))
            }
            #endif

            ruleTools

            DnsSection(tunnel: tunnel)

            RedirectSection(tunnel: tunnel)
        }
        .scrollContentBackground(.hidden)
    }

    /// Why the running tunnel does not route by every rule: the rules were too large or refused and it runs the
    /// selected node alone, or rule sets over the engine's limit were left out.
    @ViewBuilder
    private var routingNote: some View {
        if tunnel.connection == .connected, let text = routingState?.notice {
            RuleNote(text: text)
        }
    }

    /// The rule test and hit counts while connected, then the GEOIP / IP-ASN data lists.
    @ViewBuilder
    private var ruleTools: some View {
        if tunnel.connection == .connected {
            RuleTestSection(tunnel: tunnel)
        }
        RuleHitsSection(tunnel: tunnel)
        DataListsSection(tunnel: tunnel)
    }

    private func modeSection(hasRules: Bool) -> some View {
        Section {
            Picker("代理模式", selection: Binding(
                get: { tunnel.mode },
                set: { mode in
                    Task {
                        await tunnel.setMode(mode)
                    }
                }
            )) {
                if hasRules {
                    Text("规则").tag(ProxyMode.rule)
                }
                Text("全局").tag(ProxyMode.global)
                Text("直连").tag(ProxyMode.direct)
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("rules.routing_mode")
            .wholePointHeight()
            .listRowBackground(brand.surface)
        } header: {
            Text("代理模式")
                .wholePointHeight()
                .brandChromeText()
        } footer: {
            Text(ProxyModeText.footer(tunnel.mode))
                .wholePointHeight()
                .brandChromeText()
        }
    }
}
