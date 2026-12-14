import NetworkCoreBridge
import SwiftUI

/// The main window, laid out like Mail and Finder (macos-structure.md X1): a sidebar of plain symbols listing the
/// objects (subscriptions, policy groups, rule pages) with the connection switch at its foot, native tables in the
/// content and the selected object's details in an inspector. Import sits in the sidebar's toolbar; a page's toolbar
/// holds only that page's own actions.
struct MacRootView: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @AppStorage(TermsConsent.storageKey) private var acceptedTerms = ""
    @Environment(\.colorScheme) private var colorScheme
    /// The sidebar folders that are open: 代理, 组网, 规则, and in debug mode 出口 (which holds the first two there).
    @State private var expanded: Set<MacSection>

    init(tunnel: TunnelController, state: MacAppState) {
        self.tunnel = tunnel
        self.state = state
        // The folder of the opening page is open from the first frame. Opening it afterwards (an `onChange` after
        // the first layout) inserts the rows with an animation and scrolls the list to reveal the selected child,
        // and whether the title bar then shows its scroll-edge effect depends on when that settled.
        var open: Set<MacSection> = []
        if let section = state.section, [.mesh, .proxies, .rules, .extensions, .exit].contains(section) {
            open.insert(section)
        }
        _expanded = State(initialValue: open)
    }

    var body: some View {
        let brand = BrandPalette.resolve(appearance: appearance, scheme: colorScheme)
        Group {
            // Nothing else is usable until the user agreement is accepted (`TermsConsent`).
            if TermsConsent.needsConsent(accepted: acceptedTerms) {
                TermsConsentView {
                    acceptedTerms = TermsConsent.version
                }
                .frame(minWidth: 520, minHeight: 600)
            } else if tunnel.loaded, tunnel.appMode == nil {
                ModeChoiceView { mode in
                    Task {
                        await tunnel.setAppMode(mode)
                    }
                }
                .frame(minWidth: 520, minHeight: 600)
            } else {
                NavigationSplitView {
                    sidebar
                } detail: {
                    detail
                }
                // Let the split view resize its detail when the sidebar is shown.
                .navigationSplitViewStyle(.balanced)
                // Never smaller than the window's minimum (X10); the inspector gives way first, then the columns.
                .frame(minWidth: 900, minHeight: 560)
                .overlay {
                    if state.showsPalette {
                        MacCommandPalette(tunnel: tunnel, state: state)
                    }
                }
                .sheet(isPresented: $state.showsShortcuts) {
                    MacShortcutList(mode: tunnel.appMode)
                        .brandSheet()
                }
            }
        }
        .environment(\.brand, brand)
        // The window's root content, labelled, so the audit finds no anonymous container under the window.
        .accessibilityElement(children: .contain)
        .accessibilityLabel("主窗口")
        // Every way of starting HTTPS decryption asks here first (`TunnelController.requireDecryptionConsent()`).
        .decryptionConsentAlert(tunnel)
        .onChange(of: tunnel.appMode, initial: true) { _, mode in
            // Each mode opens on its first section: the overview, or the requests in debug mode. Before the mode
            // has been read there is nothing to check against: resetting then would drop a section that only
            // debug mode has (the CI screenshot of "exit" showed the requests because of it).
            guard mode != nil else {
                return
            }
            let sections = MacSection.reachable(in: mode)
            if !sections.contains(state.section ?? .home) {
                state.section = MacSection.sections(for: mode).first
            }
        }
        .sheet(isPresented: $state.importing) {
            ImportView(tunnel: tunnel)
                .brandSheet()
                .environment(\.brand, brand)
        }
    }

    /// The page on screen: the chosen section, or the mode's first one before a choice.
    private var currentSection: MacSection {
        state.section ?? MacSection.sections(for: tunnel.appMode)[0]
    }

    private var detail: some View {
        // The stack hosts each page's toolbar and the pushed pages that capture lists and tables open (the saved
        // sessions, `activity.sessions`); without it those entries disappear, and the extension tables lose the
        // title bar inset they scroll under (the screenshot never came to rest at the top).
        // The width is taken outside the stack: accept the column width even when a page's minimum content width
        // exceeds it, and align leading so wide content cannot extend back into the sidebar.
        NavigationStack {
            page
                .frame(minWidth: 0, maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                // A labelled container, so the accessibility audit finds no anonymous group.
                .accessibilityElement(children: .contain)
                .accessibilityLabel("内容")
                .accessibilityIdentifier("detail-page-\(detailPageName)")
                .navigationTitle(windowTitle)
        }
        .frame(minWidth: 0, maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        // The overview shows notices in its own place; every other page, and all of debug mode, which has no
        // overview, shows them above the page, so a failure is told where it happened.
        .safeAreaInset(edge: .top, spacing: 0) {
            if currentSection != .home, let message = tunnel.message {
                MacNotice(text: message) {
                    tunnel.clearMessage()
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 10)
            }
        }
    }

    private var detailPageName: String {
        switch currentSection {
        case .proxies where state.proxiesItem == .policyGroups:
            return "proxies-groups"
        case .mesh:
            return "mesh-\(state.meshSection.rawValue)"
        case .rules:
            return "rules-\(state.rulesItem.rawValue)"
        case .extensions:
            return "extensions-\(state.extensionsItem.rawValue)"
        default:
            return currentSection.rawValue
        }
    }

    /// A row of the sidebar: a section, or a child of 代理, 组网 or 规则.
    private enum SidebarItem: Hashable {
        case section(MacSection)
        case proxies(MacProxiesItem)
        case mesh(MacMeshSection)
        case rules(MacRulesItem)
        case extensions(MacExtensionsItem)
    }

    /// The window title (X5): the name of the object the sidebar has chosen.
    private var windowTitle: LocalizedStringKey {
        switch currentSection {
        case .proxies:
            switch MacProxiesItem.resolve(state.proxiesItem, in: tunnel.subscriptions) {
            case let .subscription(id)?:
                if let name = tunnel.subscriptions.group(id: id)?.name {
                    return "\(name)"
                }
            case .policyGroups?:
                return "策略组"
            case nil:
                break
            }
        case .rules:
            return state.rulesItem.title
        case .extensions:
            return state.extensionsItem.title
        default:
            break
        }
        return currentSection.title(in: tunnel.appMode)
    }

    /// The chosen row. A folder shows as the page it opens (组网 as 概览, 代理 as its first subscription, 规则 as 我的规则),
    /// never as the parent row.
    private var sidebarSelection: Binding<SidebarItem?> {
        Binding(
            get: {
                guard let section = state.section else {
                    return nil
                }
                switch section {
                case .mesh:
                    return .mesh(state.meshSection)
                case .proxies:
                    return MacProxiesItem.resolve(state.proxiesItem, in: tunnel.subscriptions).map { .proxies($0) }
                        ?? .section(.proxies)
                case .rules:
                    return .rules(state.rulesItem)
                case .extensions:
                    return .extensions(state.extensionsItem)
                default:
                    return .section(section)
                }
            },
            set: { item in
                switch item {
                case .section(let section):
                    state.section = section
                    switch section {
                    case .mesh:
                        state.meshSection = .overview
                    case .proxies:
                        state.proxiesItem = nil
                    case .rules:
                        state.rulesItem = .mine
                    case .extensions:
                        state.extensionsItem = .plugins
                    default:
                        break
                    }
                case .proxies(let child):
                    if state.section != .proxies {
                        state.section = .proxies
                    }
                    state.proxiesItem = child
                case .mesh(let page):
                    if state.section != .mesh {
                        state.section = .mesh
                    }
                    state.meshSection = page
                case .rules(let child):
                    if state.section != .rules {
                        state.section = .rules
                    }
                    state.rulesItem = child
                case .extensions(let child):
                    if state.section != .extensions {
                        state.section = .extensions
                    }
                    state.extensionsItem = child
                case nil:
                    break
                }
            }
        )
    }

    private func folder(_ section: MacSection) -> Binding<Bool> {
        Binding(
            get: { expanded.contains(section) },
            set: { open in
                if open {
                    expanded.insert(section)
                } else {
                    expanded.remove(section)
                }
            }
        )
    }

    /// 代理's children: one row per subscription, then the policy groups.
    @ViewBuilder
    private var proxiesChildren: some View {
        ForEach(tunnel.subscriptions.groups) { group in
            Label(group.name, systemImage: "link")
                .tag(SidebarItem.proxies(.subscription(group.id)))
                .accessibilityIdentifier("sidebar-proxies-subscription")
        }
        Label("策略组", systemImage: "rectangle.3.group")
            .tag(SidebarItem.proxies(.policyGroups))
            .accessibilityIdentifier("sidebar-proxies-groups")
    }

    @ViewBuilder
    private var rulesChildren: some View {
        ForEach(MacRulesItem.allCases) { item in
            Label(item.title, systemImage: item.systemImage)
                .tag(SidebarItem.rules(item))
                .accessibilityIdentifier(item.sidebarIdentifier)
        }
    }

    @ViewBuilder
    private var extensionsChildren: some View {
        ForEach(MacExtensionsItem.allCases) { item in
            Label(item.title, systemImage: item.systemImage)
                .tag(SidebarItem.extensions(item))
                .accessibilityIdentifier(item.sidebarIdentifier)
        }
    }

    private func sidebarLabel(_ section: MacSection) -> some View {
        Label(section.title(in: tunnel.appMode), systemImage: section.systemImage)
            .tag(SidebarItem.section(section))
    }

    /// A row of the sidebar's first group: a folder with its children, or a plain row.
    @ViewBuilder
    private func sidebarRow(_ section: MacSection) -> some View {
        switch section {
        case .proxies:
            DisclosureGroup(isExpanded: folder(.proxies)) {
                proxiesChildren
            } label: {
                sidebarLabel(section)
                    .accessibilityIdentifier("sidebar-proxies")
            }
        case .mesh:
            // Like a mailbox with its folders: the pages of 组网 fold under it.
            DisclosureGroup(isExpanded: folder(.mesh)) {
                ForEach(MacMeshSection.children()) { page in
                    Label(page.title, systemImage: page.systemImage)
                        .tag(SidebarItem.mesh(page))
                        .accessibilityIdentifier(page.sidebarIdentifier)
                }
            } label: {
                sidebarLabel(section)
                    .accessibilityIdentifier("sidebar-mesh")
            }
        case .rules:
            DisclosureGroup(isExpanded: folder(.rules)) {
                rulesChildren
            } label: {
                sidebarLabel(section)
                    .accessibilityIdentifier("sidebar-rules")
            }
        case .extensions:
            DisclosureGroup(isExpanded: folder(.extensions)) {
                extensionsChildren
            } label: {
                sidebarLabel(section)
                    .accessibilityIdentifier("sidebar-extensions")
            }
        case .exit:
            // Debug mode keeps the proxies and the rules under 出口, where plan G2 puts them.
            DisclosureGroup(isExpanded: folder(.exit)) {
                proxiesChildren
                rulesChildren
            } label: {
                sidebarLabel(section)
                    .accessibilityIdentifier("sidebar-\(section.rawValue)")
            }
        default:
            sidebarLabel(section)
                .accessibilityIdentifier("sidebar-\(section.rawValue)")
        }
    }

    private var sidebar: some View {
        List(selection: sidebarSelection) {
            let sections = MacSection.sections(for: tunnel.appMode)
            // Debug mode has no 观察 group: its first page is the capture list, `.activity`.
            let grouped = tunnel.appMode != .debug
            // The first group has no heading, so it is plain rows: a `Section` without a header made the sidebar's
            // outline start with an empty row of zero height (accessibility audit, issue #377).
            ForEach(sections.filter { !(grouped && MacSection.observed.contains($0)) }) { section in
                sidebarRow(section)
            }
            // 观察 (live-data.md L1): the activity and the requests, in proxy mode, under their own heading.
            if grouped {
                Section {
                    ForEach(sections.filter { MacSection.observed.contains($0) }) { section in
                        sidebarLabel(section)
                            .accessibilityIdentifier("sidebar-\(section.rawValue)")
                    }
                } header: {
                    // One labelled element for the heading, not an anonymous container around its text.
                    Text("观察")
                        .accessibilityElement(children: .combine)
                        .accessibilityAddTraits(.isHeader)
                }
            }
        }
        .listStyle(.sidebar)
        .accessibilityLabel("页面")
        // Going to a folder by the palette, a menu or a link opens it, so the chosen page is in view.
        .onChange(of: state.section, initial: true) { _, section in
            guard let section else {
                return
            }
            var open = expanded
            if section == .mesh || section == .proxies || section == .rules || section == .extensions {
                let underExit = tunnel.appMode == .debug && (section == .proxies || section == .rules)
                open.insert(underExit ? .exit : section)
            } else if section == .exit {
                open.insert(.exit)
            }
            // Already open (the initial value): no state change, so no animation or reveal.
            if open != expanded {
                expanded = open
            }
        }
        .safeAreaInset(edge: .bottom) {
            MacSidebarStatus(tunnel: tunnel, state: state)
        }
        // Import changes the whole client, so it sits with the sidebar on every page and never among a page's own
        // toolbar buttons (AnixOps Design, actions S1).
        .toolbar {
            ToolbarItem {
                Button {
                    state.importing = true
                } label: {
                    Label("导入节点", systemImage: "plus")
                }
                .help("导入节点（⌘I）")
                .accessibilityIdentifier("proxies.import")
            }
        }
        .navigationSplitViewColumnWidth(min: 200, ideal: 220, max: 260)
        // The column's root: the page list and the connection status in one labelled container.
        .accessibilityElement(children: .contain)
        .accessibilityLabel("侧边栏")
        .accessibilityIdentifier("sidebar-column")
    }

    @ViewBuilder
    private var page: some View {
        switch currentSection {
        case .home:
            MacHomePage(tunnel: tunnel, state: state)
        case .proxies:
            MacProxiesPage(tunnel: tunnel, state: state)
        case .mesh:
            MacMeshPage(tunnel: tunnel, state: state)
        case .rules:
            MacRulesPage(tunnel: tunnel, state: state)
        case .extensions:
            MacExtensionsPage(tunnel: tunnel, state: state)
        case .activity:
            if tunnel.appMode == .debug {
                MacActivityPage(tunnel: tunnel)
            } else {
                MacActivityDashboardPage(tunnel: tunnel, state: state)
            }
        case .requests:
            MacRequestsPage(tunnel: tunnel, state: state)
        case .exit:
            MacExitPage(tunnel: tunnel, state: state)
        }
    }
}

/// A white SF Symbol (`Brand.onTile`) on a small rounded colored square (`MacTileColor`).
struct MacTile: View {
    let systemImage: String
    let color: Color
    var size: CGFloat = 20

    var body: some View {
        // The glyph is a share of the tile, not a point size of its own: it is resized with the tile.
        Image(systemName: systemImage)
            .resizable()
            .scaledToFit()
            .fontWeight(.semibold)
            .frame(width: size * 0.55, height: size * 0.55)
            .foregroundStyle(Brand.onTile)
            .frame(width: size, height: size)
            .background(color.gradient, in: RoundedRectangle(cornerRadius: size * 0.26, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// A form row label with a colored tile, for the rows that lead somewhere or switch something.
struct MacTileLabel: View {
    let title: LocalizedStringKey
    let systemImage: String
    let color: Color

    var body: some View {
        Label {
            Text(title)
        } icon: {
            MacTile(systemImage: systemImage, color: color)
        }
    }
}

/// The connection at the foot of the sidebar, on every page: the state, the node and a switch.
private struct MacSidebarStatus: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState

    /// The node, or in debug mode where the traffic goes out: the direct exit needs no node, so "no nodes yet"
    /// would read as if the switch could not connect.
    private var caption: String {
        if tunnel.appMode == .debug {
            return tunnel.debugExitSummary
        }
        return tunnel.nodeName ?? String(localized: "暂无节点")
    }

    private var captionRepeatsTitle: Bool {
        guard tunnel.appMode != .debug, tunnel.nodeName == nil else { return false }
        if case .unconfigured = tunnel.phase { return true }
        return false
    }

    var body: some View {
        VStack(spacing: 0) {
            Divider()
            HStack(spacing: 10) {
                Circle()
                    .fill(tunnel.phase.dotColor)
                    .frame(width: 8, height: 8)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(tunnel.phase.title)
                        .font(.callout.weight(.semibold))
                    // With nothing imported the state already reads 暂无节点; the same words again below it add nothing.
                    if !captionRepeatsTitle {
                        Text(caption)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture {
                    state.section = MacSection.sections(for: tunnel.appMode).first
                }
                MacConnectSwitch(tunnel: tunnel, controlSize: .small)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
        }
        // A labelled container, so the accessibility audit finds no anonymous group at the sidebar's foot.
        .accessibilityElement(children: .contain)
        .accessibilityLabel("连接状态")
    }
}

/// The connect switch: on while connected or connecting; turning it on or off starts the change.
struct MacConnectSwitch: View {
    var tunnel: TunnelController
    var controlSize: ControlSize = .regular
    /// The sidebar's switch is `connect-switch`, on every page in both modes (docs/ui-ux.md, 入口不变量); the
    /// overview's larger copy has its own identifier, so the UI tests can tell them apart.
    var identifier = "connect-switch"
    @Environment(\.brand) private var brand

    var body: some View {
        // An empty title and an accessibility label: a switch with `.labelsHidden()` gives the accessibility audit a
        // "Parent/Child mismatch" with no element (docs/ui-ux.md, U18).
        Toggle("", isOn: Binding(
            get: { tunnel.isConnected },
            set: { on in
                if on != tunnel.isConnected {
                    tunnel.toggle()
                }
            }
        ))
        .toggleStyle(.switch)
        .accessibilityLabel(tunnel.toggleTitle)
        .controlSize(controlSize)
        .disabled(tunnel.phase == .unconfigured || tunnel.phase == .disconnecting)
        .help("连接或断开（⇧⌘C）")
        .accessibilityIdentifier(identifier)
    }
}

extension ConnectPhase {
    /// The status dot: green when connected, amber while it changes, gray otherwise.
    var dotColor: Color {
        switch self {
        case .on:
            return .green
        case .connecting, .reasserting, .disconnecting:
            return .orange
        case .off, .unconfigured:
            return Color.secondary
        }
    }
}
