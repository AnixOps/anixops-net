import NetworkCoreBridge
import SwiftUI
#if DEBUG && os(iOS)
import UIKit
#endif

// The mesh (组网) entry on the overview and the mesh page (docs/mesh-ui.md). The rules for grouping, folding,
// searching and the notices are MeshView's (the Swift side of client-view's view.mesh_*); these views only draw
// its answers. Phones are access endpoints: no relay, no advertising, no host mode.

/// The overview's 组网 section: network, state, members online and the join switch, which is independent of the
/// connect switch. Tapping it opens the mesh page. Hidden while the engine has no mesh module.
struct MeshEntryCard: View {
    var tunnel: TunnelController
    var model: MeshModel
    @Environment(\.brand) private var brand

    var body: some View {
        let entry = model.entry
        let state = entry.string("state")
        BrandCard {
            HStack(spacing: 12) {
                NavigationLink {
                    MeshPage(tunnel: tunnel, model: model)
                } label: {
                    HStack(spacing: 12) {
                        BrandIconWell(systemImage: "point.3.connected.trianglepath.dotted")
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Text("组网")
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(brand.text)
                                if entry.bool("attention") {
                                    Circle()
                                        .fill(brand.warning)
                                        .frame(width: 8, height: 8)
                                        .accessibilityLabel("有提示")
                                }
                            }
                            summary(entry, state: state)
                        }
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(brand.text2)
                            .accessibilityHidden(true)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("mesh-entry")
                if model.network != nil {
                    MeshJoinToggle(tunnel: tunnel, model: model)
                }
            }
        }
    }

    @ViewBuilder
    private func summary(_ entry: MeshObject, state: String?) -> some View {
        if let network = entry.string("network") {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    MeshStateDot(state: state)
                    Text("\(network) · \(MeshText.state(state))")
                        .font(.footnote)
                        .foregroundStyle(brand.text2)
                        .lineLimit(1)
                }
                HStack(spacing: 6) {
                    if state == "joined" || state == "partial" {
                        Text("\(entry.int("online") ?? 0)/\(entry.int("total") ?? 0) 台在线")
                            .font(.footnote.monospacedDigit())
                            .foregroundStyle(brand.text2)
                    }
                    MeshSecurityTag(security: entry.string("security"), hideSecure: true)
                }
            }
        } else {
            Text("暂无网络")
                .font(.footnote)
                .foregroundStyle(brand.text2)
        }
    }
}

/// The join switch. Its accessible name is what it controls (加入), not the state.
struct MeshJoinToggle: View {
    var tunnel: TunnelController
    var model: MeshModel

    var body: some View {
        let state = model.network?.string("state")
        let joined = state == "joined" || state == "joining" || state == "partial"
        #if os(macOS)
        // An empty title and an accessibility label, not `.labelsHidden()`: that gives the accessibility audit a
        // "Parent/Child mismatch" with no element (docs/ui-ux.md, U18).
        Toggle(
            "",
            isOn: Binding(
                get: { joined },
                set: { value in
                    Task {
                        await model.setJoined(value, tunnel: tunnel)
                    }
                }
            )
        )
        .accessibilityLabel("加入")
        .toggleStyle(.switch)
        .disabled(model.busy)
        .accessibilityIdentifier("mesh-join")
        // An explicit default action that flips the value: the native switch in a list row reports no press action
        // to the accessibility audit (issue #377).
        .accessibilityAction {
            Task {
                await model.setJoined(!joined, tunnel: tunnel)
            }
        }
        #else
        Toggle(
            "加入",
            isOn: Binding(
                get: { joined },
                set: { value in
                    Task {
                        await model.setJoined(value, tunnel: tunnel)
                    }
                }
            )
        )
        .labelsHidden()
        .toggleStyle(.switch)
        .disabled(model.busy)
        .accessibilityLabel("加入")
        .accessibilityIdentifier("mesh-join")
        #endif
    }
}

struct MeshStateDot: View {
    let state: String?
    @Environment(\.brand) private var brand

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: 8, height: 8)
            .accessibilityHidden(true)
    }

    private var color: Color {
        switch state {
        case "joined", "online":
            return brand.success
        case "joining":
            return brand.info
        case "partial":
            return brand.warning
        case "failed", "unreachable":
            return brand.danger
        default:
            return brand.text3
        }
    }
}

/// The encryption-mode mark: 未加密 in the danger colour, 未启用前向保密 in the warning colour. With `hideSecure`,
/// forward secrecy (the default) shows nothing.
struct MeshSecurityTag: View {
    let security: String?
    var hideSecure = false
    @Environment(\.brand) private var brand

    var body: some View {
        if let label = MeshText.security(security), !(hideSecure && security == "forward_secrecy") {
            MeshTag(text: label, foreground: foreground, background: background)
        }
    }

    private var foreground: Color {
        switch security {
        case "none":
            return brand.danger
        case "standard":
            return brand.amberText
        default:
            return brand.primary
        }
    }

    private var background: Color {
        switch security {
        case "none":
            return brand.dangerSoft
        case "standard":
            return brand.warningSoft
        default:
            return brand.soft
        }
    }
}

struct MeshTag: View {
    let text: String
    let foreground: Color
    let background: Color

    var body: some View {
        Text(text)
            .font(.caption2.weight(.bold))
            .lineLimit(1)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .foregroundStyle(foreground)
            .background(background, in: RoundedRectangle(cornerRadius: BrandRadius.badge, style: .continuous))
    }
}

/// The latency in ms with a dot for its tone (the node list's thresholds, 120 and 250 ms); the number is not
/// coloured. 超时 only when `unreachable`; not measured (a relayed member) is 「—」 without a colour.
struct MeshLatency: View {
    let milliseconds: Int?
    var unreachable = false
    @Environment(\.brand) private var brand

    var body: some View {
        HStack(spacing: 4) {
            Circle()
                .fill(color)
                .frame(width: 6, height: 6)
                .accessibilityHidden(true)
            Text(MeshText.latency(milliseconds, unreachable: unreachable))
                .font(.footnote.monospacedDigit())
                .foregroundStyle(brand.text2)
        }
    }

    private var color: Color {
        switch MeshView.latencyTone(milliseconds, unreachable: unreachable) {
        case "fast":
            return brand.success
        case "medium":
            return brand.warning
        case "slow":
            return brand.danger
        default:
            return brand.text3
        }
    }
}

// MARK: - Page

#if DEBUG && os(iOS)
/// Opens the demo sheet after UIKit finishes presenting the mesh navigation destination.
private struct MeshRegionDemoAppearance: UIViewControllerRepresentable {
    let onAppear: @MainActor () -> Void

    func makeUIViewController(context: Context) -> Controller {
        Controller(onAppear: onAppear)
    }

    func updateUIViewController(_ controller: Controller, context: Context) {
        if controller.onAppear != nil {
            controller.onAppear = onAppear
        }
    }

    final class Controller: UIViewController {
        var onAppear: (@MainActor () -> Void)?

        init(onAppear: @escaping @MainActor () -> Void) {
            self.onAppear = onAppear
            super.init(nibName: nil, bundle: nil)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) {
            fatalError("init(coder:) is unavailable")
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            guard let onAppear else { return }
            self.onAppear = nil
            DispatchQueue.main.async { onAppear() }
        }
    }
}
#endif

/// The mesh page: the status section, the notices, and the segments 成员 · 子网 · 路径.
struct MeshPage: View {
    enum Segment: String, Hashable {
        case members
        case subnets
        case paths
        /// 本机 (the Mac): identity, roles, advertised subnets and how the node runs. Kernel 0.4.
        case own
        /// 概览 (the Mac's sidebar page, `MacMeshOverview`): drawn by the Mac app through `overview`, never a segment.
        case overview

        /// The view the mesh page opens on. CI screenshots open a given one: `-AnixOpsMesh subnets` (debug builds
        /// only); on the iPhone the page is then pushed at launch. `region` opens the members with the region
        /// request sheet over them, `own` the Mac's 本机.
        static var launch: Segment? {
            #if DEBUG
            UserDefaults.standard.string(forKey: "AnixOpsMesh").flatMap { (value: String) -> Segment? in
                value == "region" ? .members : Segment(rawValue: value)
            }
            #else
            nil
            #endif
        }

        /// The sheet CI screenshots open on the Mac (`-AnixOpsMesh network` or `path-add`, debug builds only).
        static var launchSheet: String? {
            #if DEBUG && os(macOS)
            let value = UserDefaults.standard.string(forKey: "AnixOpsMesh")
            return ["network", "path-add"].contains(value) ? value : nil
            #else
            nil
            #endif
        }

        /// Whether the launch argument is `region`: the request sheet is open at launch.
        static var launchRegion: Bool {
            #if DEBUG
            UserDefaults.standard.string(forKey: "AnixOpsMesh") == "region"
            #else
            false
            #endif
        }
    }

    var tunnel: TunnelController
    var model: MeshModel
    /// The Mac's page has the 本机 segment; phones are access endpoints.
    var showsOwn = false
    /// The Mac's sidebar pages: the one page to show (members, subnets, paths, own or overview) in place of the
    /// segments, with no segmented control and no status section. nil on iOS, which keeps the segments.
    var fixed: Segment?
    /// The Mac's overview content, given the action that opens the add-network sheet. Drawn by the Mac app.
    var overview: ((_ addNetwork: @escaping () -> Void) -> AnyView)?
    /// The Mac's window subtitle: the name of the sidebar page.
    var subtitle: LocalizedStringKey?
    /// 成员 on the Mac (a table, `MacMeshMembers`): drawn by the Mac app from the page's own answer. nil on iOS.
    var membersTable: ((_ answer: MeshObject) -> AnyView)?
    /// 子网 on the Mac (a table, `MacMeshSubnets`): the answer, and whether a search narrows it. nil on iOS.
    var subnetsTable: ((_ answer: MeshObject, _ filtered: Bool) -> AnyView)?
    /// The Mac's tables remember their columns under a key each; 更多 offers 恢复默认 for the page's tables (N17).
    /// nil on iOS.
    var tableColumnsKeys: ((_ segment: Segment) -> [String])?
    /// 路径 on the Mac (a grouped form, `MacMeshPaths`): given the action that opens the sheet of a new path; a path
    /// is edited in the inspector. nil on iOS.
    var pathsPage: ((_ addPath: @escaping () -> Void) -> AnyView)?
    @Environment(\.brand) private var brand
    @State private var segment = Segment.launch ?? .members
    @State private var query = ""
    @State private var groupBy = "region"
    @State private var filter = "all"
    @State private var sort = "name"
    /// Groups the user opened or closed, by key; the others follow the answer's `open`.
    @State private var groupOpen: [String: Bool] = [:]
    /// The member whose detail is shown.
    @State private var detail: String?
    @State private var adding = MeshPage.Segment.launchSheet == "network"
    /// The network whose removal waits for confirmation (T1), by name.
    @State private var removing: String?
    /// 添加自定义路径 (a panel on phones).
    @State private var addingPath = MeshPage.Segment.launchSheet == "path-add"
    /// The region request sheet (kernel 0.4), with the region it opens on; nil target is the first one.
    #if os(iOS)
    @State private var requestingRegion = false
    #else
    @State private var requestingRegion = MeshPage.Segment.launchRegion
    #endif
    @State private var regionTarget: String?

    /// Whether the 本机 segment is offered: the Mac, the kernel 0.4 parts on, and a snapshot of this device.
    private var ownShown: Bool {
        showsOwn && MeshSupport.showsV04 && model.own != nil
    }

    private var shownSegment: Segment {
        if let fixed {
            return fixed
        }
        return (segment == .own && !ownShown) || segment == .overview ? .members : segment
    }

    /// Search is for the lists: every iOS segment, and on the Mac the 成员 and 子网 pages.
    private var searchShown: Bool {
        fixed == nil || fixed == .members || fixed == .subnets
    }

    /// Test-only (DEBUG builds, iOS): `-AnixOpsAuditSkipMeshHeader YES` leaves out the page's status and notice sections, so
    /// the add path sheet audit does not audit the page under the sheet's header again; the policy viewport and custom
    /// paths viewport audits cover it. It keeps the audit inside the system's
    /// ~15 s deadline (user decision 2026-12-09 19:52 London, docs/ui-ux.md). Always false in release builds.
    private static var auditSkipsHeader: Bool {
        #if DEBUG && os(iOS)
        UserDefaults.standard.bool(forKey: "AnixOpsAuditSkipMeshHeader")
        #else
        false
        #endif
    }

    private func confirmRemoval() {
        removing = nil
        Task {
            await model.removeNetwork(tunnel: tunnel)
        }
    }

    private func openRegionRequest(_ target: String?) {
        regionTarget = target
        requestingRegion = true
    }

    var body: some View {
        page
            .background(brand.bg.ignoresSafeArea())
            .navigationTitle("组网")
            .inlineNavigationTitle()
            .modifier(MeshSubtitle(text: subtitle))
            .modifier(MeshSearch(enabled: searchShown, text: $query))
            .toolbar {
                if model.network != nil, shownSegment == .members {
                    ToolbarItem(placement: .primaryAction) {
                        memberMenu
                    }
                }
                ToolbarItem(placement: .primaryAction) {
                    moreMenu
                }
            }
        #if DEBUG && os(iOS)
        .background {
            if TunnelController.isDemo && Segment.launchRegion {
                MeshRegionDemoAppearance { openRegionRequest(nil) }
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        #endif
        .sheet(isPresented: $requestingRegion) {
            MeshRegionSheet(tunnel: tunnel, model: model, preselected: regionTarget)
                .meshSheetPalette()
        }
        .sheet(isPresented: $addingPath) {
            MeshPathSheet(status: model.status) { draft in
                await model.addPath(draft, tunnel: tunnel)
            }
            .meshSheetPalette()
        }
        .sheet(isPresented: $adding) {
            MeshNetworkSheet(taken: Set(model.saved.map(\.name))) { network, secret in
                await model.addNetwork(network, secret: secret, tunnel: tunnel)
            }
            .meshSheetPalette()
        }
        .confirmationDialog(
            "移除网络“\(removing ?? "")”？",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible
        ) {
            #if os(macOS)
            // The button names the object and the verb, as the title does.
            Button("移除“\(removing ?? "")”", role: .destructive) {
                confirmRemoval()
            }
            #else
            Button("移除网络", role: .destructive) {
                confirmRemoval()
            }
            #endif
        } message: {
            #if os(macOS)
            Text("本机退出该网络并删除其密钥。此操作无法撤销。")
            #else
            Text("本机退出该网络并删除其密钥。")
            #endif
        }
        .navigationDestination(item: $detail) { id in
            MeshMemberDetail(id: id, tunnel: tunnel, model: model)
        }
        .task(id: tunnel.vpnConnection) {
            await model.poll(tunnel)
        }
        // The extension's refusal of the joined networks arrives after the tunnel stopped: it reaches the page whenever
        // the record changes.
        .onChange(of: tunnel.lastDisconnectError, initial: true) {
            model.noteStop(tunnel)
        }
    }

    /// The overview (Mac) or the form.
    @ViewBuilder
    private var page: some View {
        if fixed == .overview {
            if let overview {
                overview {
                    adding = true
                }
            }
        } else if fixed == .members, model.network != nil, let membersTable {
            membersTable(members)
        } else if fixed == .subnets, model.network != nil, let subnetsTable {
            subnetsTable(MeshObject(MeshView.subnets(status: model.status, query: query)), !query.isEmpty)
        } else if fixed == .paths, model.network != nil, let pathsPage {
            pathsPage {
                addingPath = true
            }
        } else if fixed == nil {
            form.topControlBar(brand) {
                // Opaque: on iOS 26 the bar is translucent and the notice text scrolled under it was audited blurred.
                segmentPicker.background(brand.bg)
            }
        } else {
            form
        }
    }

    private var form: some View {
        // The Mac's pages fill the width the window gives them, with the system's content margins (AnixOps Design, X2);
        // iOS draws a plain list and ignores the width.
        GroupedForm(maxWidth: .infinity) {
            if fixed == nil {
                if !Self.auditSkipsHeader {
                    statusSection
                    noticesSection
                }
            } else {
                refusalSection
            }
            if model.network != nil {
                switch shownSegment {
                case .members:
                    memberSections
                case .subnets:
                    subnetSection
                case .paths:
                    pathSections
                case .own:
                    MeshOwnSections(tunnel: tunnel, model: model, requestRegion: openRegionRequest)
                case .overview:
                    EmptyView()
                }
            } else if fixed != nil {
                emptySection
            }
        }
        .scrollContentBackground(.hidden)
        .meshPageMargins()
    }

    @ViewBuilder
    private var segmentPicker: some View {
        if model.network != nil {
            Picker("视图", selection: Binding(get: { shownSegment }, set: { segment = $0 })) {
                Text("成员").tag(Segment.members)
                Text("子网").tag(Segment.subnets)
                Text("mesh.segment.paths").tag(Segment.paths)
                if ownShown {
                    Text("本机").tag(Segment.own)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, segmentBottomGap)
        }
    }

    /// The space between the segmented control and the first card under it: on the phone more than the 8 pt that
    /// the control is from the bar's top, so the control does not read as part of the card (a dark control and a
    /// dark card are one colour, 7 pt apart).
    private var segmentBottomGap: CGFloat {
        #if os(iOS)
        12
        #else
        8
        #endif
    }

    /// 更多: 添加网络, then 移除网络 after a divider (docs/mesh-ui.md, 入口与导航).
    private var moreMenu: some View {
        Menu {
            Button {
                adding = true
            } label: {
                Label("添加网络", systemImage: "plus")
            }
            if model.network != nil, let keys = tableColumnsKeys?(shownSegment), !keys.isEmpty {
                Button {
                    for key in keys {
                        UserDefaults.standard.removeObject(forKey: key)
                    }
                } label: {
                    Label("恢复默认", systemImage: "arrow.counterclockwise")
                }
            }
            if let network = model.network {
                Divider()
                Button(role: .destructive) {
                    removing = network.string("name") ?? network.string("id")
                } label: {
                    Label("移除网络", systemImage: "trash")
                }
            }
        } label: {
            Label("更多", systemImage: "ellipsis.circle")
        }
        .accessibilityIdentifier("mesh-more")
    }

    // MARK: Status

    @ViewBuilder
    private var statusSection: some View {
        if let network = model.network {
            let state = network.string("state")
            Section {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(network.string("name") ?? network.string("id") ?? "")
                            .font(.headline)
                            .foregroundStyle(brand.text)
                            .uiGeometry(role: .text, name: "name", style: .headline)
                        HStack(spacing: 6) {
                            MeshStateDot(state: state)
                            Text(statusLine(network))
                                .font(.footnote)
                                .foregroundStyle(brand.text2)
                                .uiGeometry(role: .text, name: "status", style: .footnote)
                        }
                    }
                    Spacer(minLength: 8)
                    MeshJoinToggle(tunnel: tunnel, model: model)
                        .switchRowInset()
                }
                .listRowBackground(brand.surface)
                if let security = MeshText.security(network.string("security")) {
                    // Centred: the tag has padding of its own, and a first-baseline row would move the key off the middle.
                    GeoLabeledContent("加密模式", centered: true) {
                        MeshSecurityTag(security: network.string("security"))
                            .accessibilityLabel(security)
                    }
                    .listRowBackground(brand.surface)
                }
                if let own = model.own {
                    if let domain = own.string("domain") {
                        MeshCopyRow(title: "内网域名", value: domain)
                    }
                    if let address = own.string("address") {
                        MeshCopyRow(title: "虚拟地址", value: address)
                    }
                    if let nat = MeshDirect.nat(own: own.raw) {
                        GeoLabeledContent("mesh.nat") {
                            Text(MeshText.nat(nat))
                                .foregroundStyle(brand.text2)
                                .geometryValue()
                                .accessibilityIdentifier("mesh-nat-value")
                        }
                        .accessibilityIdentifier("mesh-nat")
                        .listRowBackground(brand.surface)
                    }
                    if let region = own.string("region") {
                        GeoLabeledContent("地区") {
                            Text(regionLine(own, code: region))
                                .foregroundStyle(brand.text2)
                                .geometryValue()
                        }
                        .listRowBackground(brand.surface)
                        #if !os(iOS)
                        // The Mac has it in 本机, under 身份.
                        if !showsOwn {
                            MeshRegionRows(tunnel: tunnel, model: model, request: openRegionRequest)
                        }
                        #endif
                    }
                }
                if let refusal = model.refusal {
                    MeshNoticeRow(text: MeshText.failure(refusal.code), detail: refusal.detail) {
                        model.clearRefusal()
                    }
                }
            }
            #if os(iOS)
            // The region request is a card of its own, a sentence with its action, not a key-value row of the card
            // above: it is another kind of row, and a group holds rows of one kind (alignment G6, G7).
            let regionRows = MeshRegionRows(tunnel: tunnel, model: model, request: openRegionRequest)
            if !showsOwn, model.own?.string("region") != nil, regionRows.hasRows {
                Section {
                    regionRows
                }
            }
            #endif
        } else {
            emptySection
        }
    }

    /// No network yet: the empty state with 添加网络.
    private var emptySection: some View {
        Section {
            BrandEmptyState(systemImage: "point.3.connected.trianglepath.dotted", title: "暂无网络", message: "加入网络后显示成员与子网。") {
                Button("添加网络") {
                    adding = true
                }
                .buttonStyle(BrandButtonStyle())
                .accessibilityIdentifier("mesh-add")
            }
            .listRowBackground(brand.surface)
        }
    }

    /// A refused command, on every Mac page (iOS shows it in the status section).
    @ViewBuilder
    private var refusalSection: some View {
        if let refusal = model.refusal {
            Section {
                MeshNoticeRow(text: MeshText.failure(refusal.code), detail: refusal.detail) {
                    model.clearRefusal()
                }
            }
        }
    }

    private func statusLine(_ network: MeshObject) -> String {
        let state = network.string("state")
        if state == "joining", let joining = network.object("joining") {
            if joining.string("stage") == "connecting", let peers = joining.int("peersConnected") {
                return String(localized: "正在加入：已连接 \(peers) 个对端")
            }
            if let stage = MeshText.joiningStage(joining.string("stage")) {
                return stage
            }
        }
        if state == "joined" || state == "partial" {
            let entry = model.entry
            return String(localized: "\(MeshText.state(state)) · \(entry.int("online") ?? 0)/\(entry.int("total") ?? 0) 台在线")
        }
        return MeshText.state(state)
    }

    private func regionLine(_ own: MeshObject, code: String) -> String {
        model.regionLine(own, code: code)
    }

    private func regionName(_ code: String?) -> String {
        model.regionName(code)
    }

    /// The notices as banners. The refused request and the suggested move show in the region row, and the 0.4 gate
    /// hides the region ones (the entry's dot does not count them either).
    @ViewBuilder
    private var noticesSection: some View {
        let notices = model.notices.filter {
            !["mesh.notice.region_rejected", "mesh.notice.region_suggestion"].contains($0.string("id") ?? "")
        }
        if !notices.isEmpty {
            Section {
                // Ids of their own: offsets would repeat the members' and subnets' in the other sections, and the
                // Mac's list then draws a notice in place of a row there.
                ForEach(Array(notices.enumerated()), id: \.element.id) { _, notice in
                    MeshNoticeRow(text: MeshText.notice(notice), detail: MeshText.noticeDetail(notice), dismiss: nil)
                }
            }
        }
    }

    // MARK: Members

    private var members: MeshObject {
        #if os(iOS)
        let includesExternalRoutes = true
        #else
        let includesExternalRoutes = false
        #endif
        return MeshObject(MeshView.members(
            status: model.status, groupBy: groupBy, filter: filter, sort: sort, query: query, devices: [],
            includesExternalRoutes: includesExternalRoutes
        ))
    }

    @ViewBuilder
    private var memberSections: some View {
        let answer = members
        let groups = answer.objects("groups")
        if groups.isEmpty {
            Section {
                (query.isEmpty && filter == "all" ? Text("暂无成员") : Text("无匹配的成员"))
                    .font(.subheadline)
                    .foregroundStyle(brand.text2)
                    .listRowBackground(brand.surface)
            }
        }
        ForEach(Array(groups.enumerated()), id: \.offset) { _, group in
            let key = group.string("key") ?? ""
            let open = groupOpen[key] ?? group.bool("open")
            let summary = group.object("summary")
            Section {
                // Another region is one summary row (docs/mesh-ui.md, 其他地区); its ranges and, when the snapshot
                // lists any, its members follow once opened.
                if let summary {
                    MeshRegionSummaryRow(name: regionName(key), summary: summary, open: open) {
                        groupOpen[key] = !open
                    }
                    .listRowBackground(brand.surface)
                }
                if open {
                    if let summary {
                        ForEach(Array(summary.objects("subnets").enumerated()), id: \.offset) { _, subnet in
                            MeshSummaryRangeRow(subnet: subnet)
                                .listRowBackground(brand.surface)
                        }
                    }
                    ForEach(Array(group.objects("rows").enumerated()), id: \.element.id) { _, row in
                        MeshMemberRow(row: row) { id in
                            detail = id
                        }
                            .listRowBackground(brand.surface)
                    }
                }
            } header: {
                if answer.string("groupBy") != "none", summary == nil {
                    Button {
                        groupOpen[key] = !open
                    } label: {
                        groupHeader(group, key: key, by: answer.string("groupBy"), open: open)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private func groupHeader(_ group: MeshObject, key: String, by: String?, open: Bool) -> some View {
        let title = by == "role" ? (MeshText.role(key) ?? key) : regionName(key)
        return HStack(spacing: 6) {
            Image(systemName: open ? "chevron.down" : "chevron.right")
                .font(.meshChevron(ios: .caption.weight(.bold), mac: .footnote.weight(.bold)))
                .accessibilityHidden(true)
            Text(title)
                .font(.footnote.weight(.semibold))
            Text("\(group.int("count") ?? 0) 台")
                .font(.footnote.monospacedDigit())
            if let link = group.object("link") {
                if let via = link.string("via") {
                    Text("经\(regionName(via))")
                        .font(.footnote)
                }
                Text(MeshText.latency(link.int("latencyMs"), unreachable: link.string("state") == "down"))
                    .font(.footnote.monospacedDigit())
            }
            if let worst = group.object("worst") {
                worstText(worst)
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(brand.amberText)
            }
            Spacer(minLength: 0)
        }
        .foregroundStyle(brand.text2)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityValue(open ? Text("已展开") : Text("已折叠"))
    }

    private func worstText(_ worst: MeshObject) -> Text {
        let count = worst.int("count") ?? 0
        if worst.string("state") == "unreachable" {
            return Text("\(count) 台不可达")
        }
        return Text("\(count) 条路径已回落")
    }

    private var memberMenu: some View {
        Menu {
            Picker("分组", selection: $groupBy) {
                Text("按地区").tag("region")
                Text("按角色").tag("role")
                Text("不分组").tag("none")
            }
            Picker("筛选", selection: $filter) {
                Text("全部").tag("all")
                Text("仅在线").tag("online")
                Text("不可达").tag("unreachable")
                Text("网关").tag("gateway")
                Text("宿主").tag("host")
                Text("边界").tag("border")
                Text("有自定义路径").tag("custom_path")
            }
            // The Mac sorts by the table's column headers.
            #if !os(macOS)
            Picker("排序", selection: $sort) {
                Text("名称").tag("name")
                Text("延迟").tag("latency")
                Text("虚拟地址").tag("address")
            }
            #endif
        } label: {
            Label("分组、筛选与排序", systemImage: "line.3.horizontal.decrease.circle")
        }
        .labelStyle(.iconOnly)
    }

    // MARK: Subnets

    @ViewBuilder
    private var subnetSection: some View {
        let answer = MeshObject(MeshView.subnets(status: model.status, query: query))
        let rows = answer.objects("rows")
        #if os(iOS)
        let external = rows.filter { $0.string("kind") == "external" }
        let other = rows.filter { $0.string("kind") != "external" }
        #else
        let external: [MeshObject] = []
        let other = rows
        #endif
        if external.isEmpty || !other.isEmpty {
            Section {
                if other.isEmpty {
                    (query.isEmpty ? Text("暂无子网") : Text("无匹配的子网"))
                        .font(.subheadline)
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                }
                subnetRows(other)
            } footer: {
                refusedSubnets(answer.int("refused") ?? 0)
            }
        }
        if !external.isEmpty {
            Section {
                subnetRows(external, showsKind: false)
            } header: {
                Text("外部网络")
            } footer: {
                if other.isEmpty {
                    refusedSubnets(answer.int("refused") ?? 0)
                }
            }
        }
    }

    private func subnetRows(_ rows: [MeshObject], showsKind: Bool = true) -> some View {
        ForEach(rows, id: \.id) { row in
            MeshSubnetRow(row: row, tunnel: tunnel, model: model, showsKind: showsKind)
                .listRowBackground(brand.surface)
        }
    }

    @ViewBuilder
    private func refusedSubnets(_ count: Int) -> some View {
        if count > 0 {
            Text("已拒绝 \(count) 项公网网段通告。")
        }
    }

    // MARK: Paths

    @ViewBuilder
    private var pathSections: some View {
        let answer = MeshObject(MeshView.paths(status: model.status))
        let note = MeshText.pathsNote(answer.string("note"))
        let managed = note != nil
        // The engine runs the edit commands only when it lists them (capabilities.mesh_commands); otherwise the
        // paths and the policy are shown read-only.
        let canEditPaths = model.region.bool("canEditPaths")
        let canSetPolicy = model.region.bool("canSetPolicy")
        Section {
          if let note {
            // Device-managed or not saved here: the value as plain text and the one note; nothing here changes.
            LabeledContent("选路策略") {
                Text(MeshText.policy(answer.string("policy")))
            }
            .listRowBackground(brand.surface)
            Text(note)
                .font(.subheadline)
                .foregroundStyle(brand.text2)
                .listRowBackground(brand.surface)
          } else if !canSetPolicy {
            LabeledContent("选路策略", value: answer.string("policy") == "hops" ? String(localized: "跳数最低") : String(localized: "延迟最低"))
                .listRowBackground(brand.surface)
          } else {
            Picker("选路策略", selection: Binding(
                get: { answer.string("policy") == "hops" ? "hops" : "latency" },
                set: { policy in
                    guard policy != answer.string("policy") else {
                        return
                    }
                    Task {
                        await model.setPolicy(policy, tunnel: tunnel)
                    }
                }
            )) {
                Text("延迟最低").tag("latency")
                Text("跳数最低").tag("hops")
            }
            .pickerStyle(.segmented)
            .disabled(model.busy)
            .accessibilityIdentifier("mesh-path-policy")
            .listRowBackground(brand.surface)
          }
        } header: {
            Text("默认选路")
                .foregroundStyle(brand.text2)
        }
        if answer.raw["links"] is [Any] {
            Section {
                let links = answer.objects("links")
                if links.isEmpty {
                    Text("暂无跨区链路")
                        .font(.subheadline)
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                }
                ForEach(Array(links.enumerated()), id: \.offset) { _, link in
                    MeshLinkRow(link: link)
                        .listRowBackground(brand.surface)
                }
            } header: {
                Text("跨区链路")
                    .foregroundStyle(brand.text2)
            }
        }
        if answer.raw["custom"] is [Any] {
            Section {
                let paths = answer.objects("custom")
                if paths.isEmpty {
                    Text("暂无自定义路径")
                        .font(.subheadline)
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                }
                if managed {
                    ForEach(Array(paths.enumerated()), id: \.offset) { _, path in
                        MeshCustomPathRow(path: path)
                            .listRowBackground(brand.surface)
                    }
                } else {
                ForEach(Array(paths.enumerated()), id: \.offset) { _, path in
                    MeshCustomPathRow(path: path)
                        .accessibilityIdentifier("mesh-custom-path-\(path.string("id") ?? "")")
                        .listRowBackground(brand.surface)
                    #if os(iOS)
                        .swipeActions {
                            if canEditPaths {
                                Button("移除", role: .destructive) {
                                    Task {
                                        await model.removePath(path.string("id") ?? "", tunnel: tunnel)
                                    }
                                }
                            }
                        }
                    #else
                        .contextMenu {
                            if canEditPaths {
                                Button("移除", role: .destructive) {
                                    Task {
                                        await model.removePath(path.string("id") ?? "", tunnel: tunnel)
                                    }
                                }
                            }
                        }
                    #endif
                }
                if canEditPaths, model.removedPaths != nil {
                    HStack {
                        Text("已移除路径。")
                            .font(.subheadline)
                            .foregroundStyle(brand.text2)
                        Spacer()
                        Button("撤销") {
                            Task {
                                await model.undoPathRemoval(tunnel: tunnel)
                            }
                        }
                        .disabled(model.busy)
                    }
                    .listRowBackground(brand.surface)
                }
                if canEditPaths {
                    Button {
                        addingPath = true
                    } label: {
                        MeshAddRowLabel("添加自定义路径", textIdentifier: "mesh-path-add-label")
                    }
                    .disabled(model.busy)
                    .accessibilityIdentifier("mesh-path-add")
                    .listRowBackground(brand.surface)
                }
                }
            } header: {
                Text("自定义路径")
                    .foregroundStyle(brand.text2)
                    .accessibilityIdentifier("mesh-paths-header")
            }
        }
    }
}

/// The window subtitle of a Mac sidebar page; nothing on iOS and where there is none.
private struct MeshSubtitle: ViewModifier {
    let text: LocalizedStringKey?

    func body(content: Content) -> some View {
        #if os(macOS)
        if let text {
            content.navigationSubtitle(text)
        } else {
            content
        }
        #else
        content
        #endif
    }
}

extension View {
    /// The Mac's mesh pages that are grouped forms (概览, 路径, 本机) take the same content margin as the tables of 成员 and
    /// 子网 (the system's 20 pt), so every page of the sidebar group has one left content edge. iOS: no change.
    @ViewBuilder
    func meshPageMargins() -> some View {
        #if os(macOS)
        contentMargins(.horizontal, 20, for: .scrollContent)
        #else
        self
        #endif
    }
}

/// The search field, only where the page is a list.
private struct MeshSearch: ViewModifier {
    let enabled: Bool
    @Binding var text: String

    func body(content: Content) -> some View {
        if enabled {
            #if os(macOS)
            // In the window toolbar, as the requests page does: with the inspector on the content, the default
            // placement leaves the field out of the toolbar.
            content.searchable(text: $text, placement: .toolbar, prompt: Text("搜索名称、域名、地址或子网"))
            #else
            content.searchable(text: $text, prompt: Text("搜索名称、域名、地址或子网"))
            #endif
        } else {
            content
        }
    }
}

extension Text {
    /// A monospaced value in a key-value row: the Mac sets it at the label's size, so the two share a baseline
    /// (docs/mesh-ui.md); iOS keeps its smaller size.
    func meshValueMonospaced() -> Text {
        #if os(macOS)
        monospaced()
        #else
        font(.subheadline.monospaced())
        #endif
    }
}

/// The 申请变更 and 撤回申请 buttons: bordered on the Mac, text buttons on iOS.
struct MeshActionButtons: ViewModifier {
    func body(content: Content) -> some View {
        #if os(macOS)
        content
            .buttonStyle(.bordered)
            .controlSize(.small)
        #else
        content
            .font(.subheadline.weight(.semibold))
            .buttonStyle(MeshActionTargetStyle())
        #endif
    }
}

#if os(iOS)
/// The borderless text button of a mesh row, its touch target at least 44 pt tall (Apple's minimum; the
/// accessibility audit's hit-area check): the label keeps its size and the row grows around it.
private struct MeshActionTargetStyle: PrimitiveButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button(role: configuration.role, action: configuration.trigger) {
            configuration.label
                .frame(minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
    }
}
#endif

// MARK: - Rows

struct MeshNoticeRow: View {
    let text: String
    let detail: String?
    let dismiss: (() -> Void)?
    @Environment(\.brand) private var brand
    /// The close button's hit frame scales with Dynamic Type like its glyph (28pt at the default size).
    @ScaledMetric(relativeTo: .footnote) private var closeSize: CGFloat = 28

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 10) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .modifier(MeshNoticeIconFont())
                    .foregroundStyle(brand.warning)
                    .uiGeometry(role: .icon, name: "notice-icon")
                    .accessibilityHidden(true)
                Text(text)
                    // On the text node itself, before any frame or geometry wrapper: the system audit reports this node (CI: no
                    // identifier on the audited text when the identifier sat on the synthetic element or after the frame).
                    .accessibilityIdentifier("mesh-notice-text")
                    .font(.meshSecondary(.subheadline))
                    .foregroundStyle(brand.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .uiGeometry(role: .text, name: "notice", style: .subheadline)
                    .modifier(MeshNoticeTextSelection())
                if let dismiss {
                    Button(action: dismiss) {
                        Image(systemName: "xmark")
                            .font(.meshSecondary(.footnote).weight(.semibold))
                            .foregroundStyle(brand.text2)
                            .frame(width: closeSize, height: closeSize)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("关闭提示")
                }
            }
            if let detail {
                DisclosureGroup {
                    Text(detail)
                        .font(.meshSecondary(.caption).monospaced())
                        .foregroundStyle(brand.text2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                } label: {
                    Text("技术详情")
                        .font(.meshSecondary(.footnote).weight(.semibold))
                        .foregroundStyle(brand.text2)
                }
            }
        }
        .listRowBackground(rowBackground)
        // Contain, so the row's identifier does not replace the text's own "mesh-notice-text".
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("mesh-notice")
    }
}

/// The notice sentence is selectable on the Mac only. On iOS `.textSelection` wraps the text in an unlabelled element
/// that takes the identifier, so assistive technologies and the audit's proof see an empty node instead of the
/// sentence (CI: DT-PROOF-NODE type=other label="" value=""); the technical details below stay selectable everywhere.
private struct MeshNoticeTextSelection: ViewModifier {
    func body(content: Content) -> some View {
        #if os(macOS)
        content.textSelection(.enabled)
        #else
        content
        #endif
    }
}

/// The notice icon: the Mac sets it at the line's size and centres it; iOS keeps the default size, top-aligned.
private struct MeshNoticeIconFont: ViewModifier {
    func body(content: Content) -> some View {
        #if os(macOS)
        content.font(.body)
        #else
        content
        #endif
    }
}

extension MeshNoticeRow {
    /// A tinted strip on iOS; on the Mac a normal row, the tone shown by the icon alone.
    fileprivate var rowBackground: Color {
        #if os(macOS)
        brand.surface
        #else
        brand.warningSoft
        #endif
    }
}

/// A value that can be copied: the internal domain name or the virtual address.
struct MeshCopyRow: View {
    let title: LocalizedStringKey
    let value: String
    /// The row's UI-geometry identifier (`row-domain`); none where the page has no gate for it.
    var identifier: String?
    @Environment(\.brand) private var brand
    @Environment(\.inspectorEmbedded) private var embedded

    var body: some View {
        Group {
            if embedded {
                // In the Mac inspector the row is one line when label and value fit together: the label and the
                // value in one regular weight at one size, the value trailing. When they do not, the value goes under
                // the label and the copy button trails, centred on the two lines (G9); the value wraps at its
                // separators when it does not fit beside the button, and is never cut. (A `LabeledContent` would wrap the value under the label.)
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: copySpacing) {
                        keyText
                            .layoutPriority(1)
                            .fixedSize()
                        Spacer(minLength: copySpacing)
                        valueText
                            .fixedSize(horizontal: true, vertical: false)
                        copyButton
                    }
                    HStack(alignment: .center, spacing: copySpacing) {
                        VStack(alignment: .leading, spacing: BrandSpacing.xs) {
                            keyText
                            valueText
                                .fixedSize(horizontal: true, vertical: false)
                        }
                        Spacer(minLength: 0)
                        copyButton
                    }
                    HStack(alignment: .center, spacing: copySpacing) {
                        VStack(alignment: .leading, spacing: BrandSpacing.xs) {
                            keyText
                            // Break opportunities after the dots and slashes: a domain name or an address wraps there
                            // instead of being cut in the middle, and never truncates.
                            styledValue(breaking: true)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 0)
                        copyButton
                    }
                }
            } else {
                #if os(iOS)
                // The key over the value, the copy button trailing and centred on the two: a long domain name does
                // not fit beside its key, so the rows of one kind (the domain, the address) are all two lines
                // instead of the long one wrapping alone (alignment G6, G9).
                HStack(alignment: .center, spacing: copySpacing) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(title)
                            .uiGeometry(role: .text, name: "key", style: .body)
                        valueText
                    }
                    // The value alone (an address such as 10.144.144.5/24, or a domain name) is an element whose label
                    // is only digits and punctuation: the iOS accessibility audit reports it as "Label not
                    // human-readable" (net issue #621, jobs 147585778527 and 147432640697), and VoiceOver read it
                    // without saying what it is. One element named by the key, with the address or domain as its
                    // value; the copy button stays a separate element. Combining the two texts into the label
                    // (net #622) was still reported (main 00f5fd66, job 147940322799: label 「虚拟地址、10.144.144.5/24」
                    // is mostly digits): the label names the row, the data is the value.
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(title))
                    .accessibilityValue(Text(verbatim: value))
                    Spacer(minLength: copySpacing)
                    copyButton
                }
                .accessibilityElement(children: .contain)
                #else
                // The Mac's copy icon is taller than the line of text (17.5 against 16 pt), which made these rows half a
                // point taller than the others and left the text off the row's middle (alignment G6). The button is
                // laid over the end of the value instead, so the line of text alone sets the row's height; an
                // invisible icon of zero height keeps its width free.
                GeoLabeledContent(title) {
                    HStack(alignment: .center, spacing: copySpacing) {
                        valueText
                        copyIcon.hidden().frame(height: 0)
                    }
                    .overlay(alignment: .trailing) {
                        copyButton
                    }
                }
                #endif
            }
        }
        .listRowBackground(brand.surface)
        .meshIdentifier(identifier)
    }

    /// The key: regular weight, in the value's size (a key-value row has one size and one baseline).
    private var keyText: some View {
        Text(title)
            .font(.body)
            .fontWeight(.regular)
            .uiGeometry(role: .text, name: "key", style: .body)
    }

    private var valueText: some View { styledValue(breaking: false) }

    @ViewBuilder
    private func styledValue(breaking: Bool) -> some View {
        if breaking {
            // The wrapping tier: no line limit and no truncation (a `lineLimit(1)` set here would win over one set by
            // the caller and cut the value in the middle again). The zero-width spaces are only for the line
            // breaking, so the help, the accessibility label and the copy button carry the plain value, and the text
            // is not selectable (a selection would copy the spaces).
            Text(Self.breakable(value))
                .meshValueMonospaced()
                .foregroundStyle(brand.text2)
                .lineLimit(nil)
                .help(value)
                .accessibilityLabel(value)
                .uiGeometry(role: .text, name: "value", style: valueStyle)
        } else {
            Text(value)
                .meshValueMonospaced()
                .foregroundStyle(brand.text2)
                .lineLimit(1)
                .truncationMode(.middle)
                .help(value)
                .textSelection(.enabled)
                .uiGeometry(role: .text, name: "value", style: valueStyle)
        }
    }

    /// The text style the value is drawn in: the label's size on the Mac (`meshValueMonospaced`), the smaller one on iOS.
    private var valueStyle: Font.TextStyle {
        #if os(macOS)
        .body
        #else
        .subheadline
        #endif
    }

    private var copyIcon: some View {
        Image(systemName: "doc.on.doc")
            .meshCopyIconSize()
    }

    /// The value with a zero-width space after each separator, so that a long name wraps at them.
    private static func breakable(_ value: String) -> String {
        var out = ""
        for character in value {
            out.append(character)
            if ".-/:".contains(character) {
                out.append("\u{200B}")
            }
        }
        return out
    }

    private var copyButton: some View {
        Button {
            Pasteboard.copy(value)
        } label: {
            copyIcon
                .uiGeometry(role: .icon, name: "copy-icon")
        }
        .buttonStyle(.borderless)
        .accessibilityLabel("复制")
    }
}

extension View {
    /// A key-value row's value on one line in the Mac inspector: cut in the middle, the whole text on hover.
    @ViewBuilder
    func meshSingleLine(_ full: String, when single: Bool) -> some View {
        if single {
            lineLimit(1)
                .truncationMode(.middle)
                .help(full)
        } else {
            self
        }
    }
}

extension MeshCopyRow {
    fileprivate var copySpacing: CGFloat {
        #if os(macOS)
        6
        #else
        8
        #endif
    }
}

extension Font {
    /// The font of secondary text: the one given on iOS, the body size on the Mac, where the smaller styles are 10 or
    /// 11 pt and the least text is 12 pt (density N6); the colour (label-2) tells it from the main text.
    static func meshSecondary(_ ios: Font) -> Font {
        #if os(macOS)
        .body
        #else
        ios
        #endif
    }

    /// A disclosure chevron: the Mac's sizes are one step larger than the iOS ones given.
    static func meshChevron(ios: Font, mac: Font) -> Font {
        #if os(macOS)
        mac
        #else
        ios
        #endif
    }
}

extension View {
    /// The identifier the UI-geometry gate measures by (`section-*`, `row-*`, `badge-*`), where there is one.
    @ViewBuilder
    func meshIdentifier(_ identifier: String?) -> some View {
        if let identifier {
            accessibilityIdentifier(identifier)
        } else {
            self
        }
    }
}

extension Image {
    /// The copy icon follows the text's size on the Mac (no font of its own); iOS keeps its footnote size.
    @ViewBuilder
    fileprivate func meshCopyIconSize() -> some View {
        #if os(macOS)
        self
        #else
        font(.footnote)
        #endif
    }
}

/// A member row (N34 role mark, N30 one level, N31 more than five folded). Phones show two lines: name, role and
/// latency; then the region part of the internal domain name, the connection, the transport and what it contains.
/// The address is in the member detail.
struct MeshMemberRow: View {
    let row: MeshObject
    let showDetail: (String) -> Void
    @Environment(\.brand) private var brand
    @State private var open: Bool?
    @State private var all = false

    var body: some View {
        let children = row.objects("children")
        let isOpen = open ?? row.bool("open")
        VStack(alignment: .leading, spacing: 6) {
            Button {
                if children.isEmpty {
                    showDetail(row.string("id") ?? "")
                } else {
                    open = !isOpen
                }
            } label: {
                summary
            }
            .buttonStyle(.borderless)
            .meshIdentifier(row.string("id").map { "mesh-member-\($0)" })
            .accessibilityValue(children.isEmpty ? Text(verbatim: "") : (isOpen ? Text("已展开") : Text("已折叠")))
            if isOpen, !children.isEmpty {
                let visible = all ? children.count : max(row.int("visibleChildren") ?? children.count, 0)
                ForEach(Array(children.prefix(visible).enumerated()), id: \.offset) { _, child in
                    MeshChildRow(child: child)
                }
                if visible < children.count {
                    Button("另 \(children.count - visible) 项") {
                        all = true
                    }
                    .font(.footnote.weight(.semibold))
                    .buttonStyle(.borderless)
                    .padding(.leading, 18)
                }
            }
            if isOpen, !children.isEmpty {
                Button {
                    showDetail(row.string("id") ?? "")
                } label: {
                    Text("成员详情")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(brand.primary)
                }
                .buttonStyle(.borderless)
                .padding(.leading, 18)
            }
        }
        .padding(.vertical, 4)
        .contextMenu {
            if let domain = row.string("domain") {
                Button("复制内网域名") {
                    Pasteboard.copy(domain)
                }
            }
            if let address = row.string("address") {
                Button("复制虚拟地址") {
                    Pasteboard.copy(address)
                }
            }
        }
    }

    private var summary: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                MeshStateDot(state: row.string("state"))
                Text(row.string("name") ?? "")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                if let role = MeshText.role(row.string("role")) {
                    MeshTag(text: role, foreground: brand.primary, background: brand.soft)
                }
                if row.bool("self") {
                    MeshTag(text: String(localized: "本机"), foreground: brand.text2, background: brand.raised)
                }
                ForEach(row.strings("marks"), id: \.self) { mark in
                    if let label = MeshText.mark(mark) {
                        MeshTag(text: label, foreground: brand.amberText, background: brand.warningSoft)
                    }
                }
                Spacer(minLength: 4)
                if !row.bool("self") {
                    MeshLatency(milliseconds: row.int("latencyMs"), unreachable: MeshText.unreachable(row))
                }
            }
            Text(secondLine)
                .font(.caption)
                .foregroundStyle(brand.text2)
                .lineLimit(1)
                .padding(.leading, 14)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private var secondLine: String {
        var parts: [String] = []
        if let domain = row.string("regionDomain") {
            parts.append(domain)
        }
        parts.append(MeshText.connection(row.string("connection"), hops: row.int("hops") ?? 0))
        if let transport = row.string("transport") {
            parts.append(transport.uppercased())
        }
        if let contains = row.object("contains"), let count = contains.int("count") {
            parts.append(contains.string("noun") == "vms" ? String(localized: "\(count) 台虚拟机") : String(localized: "\(count) 个子网"))
        }
        return parts.joined(separator: " · ")
    }
}

struct MeshChildRow: View {
    let child: MeshObject
    @Environment(\.brand) private var brand

    @ViewBuilder
    var body: some View {
        #if os(macOS)
        macBody
        #else
        phoneBody
        #endif
    }

    /// The Mac: a key-value row like the rest of the form, the icon in the text's font and centred on it, the name
    /// and the address or domain (monospaced) on one baseline at one size.
    private var macBody: some View {
        LabeledContent {
            if let detail = child.string("domain") ?? child.string("address") {
                Text(detail)
                    .monospaced()
                    .foregroundStyle(brand.text2)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        } label: {
            Label(child.string("name") ?? "", systemImage: symbol)
                .fontWeight(child.bool("match") ? .semibold : .regular)
        }
        .accessibilityElement(children: .combine)
    }

    private var phoneBody: some View {
        HStack(spacing: 8) {
            Image(systemName: symbol)
                .font(.meshChevron(ios: .caption, mac: .footnote))
                .foregroundStyle(brand.text2)
                .frame(width: 16)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 6) {
                    Text(child.string("name") ?? "")
                        .font(childNameFont)
                        .foregroundStyle(brand.text)
                    if child.string("kind") == "external" {
                        Text("外部网络")
                            .font(.caption)
                            .foregroundStyle(brand.text2)
                    }
                }
                if let detail = child.string("domain") ?? child.string("address") {
                    Text(detail)
                        .font(child.string("kind") == "external" ? .footnote.monospaced() : .caption2.monospaced())
                        .foregroundStyle(brand.text2)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.leading, 18)
        .accessibilityElement(children: .combine)
    }

    private var childNameFont: Font {
        let font = Font.footnote.weight(child.bool("match") ? .semibold : .regular)
        if child.string("kind") == "external", child.string("address") == nil {
            return font.monospaced()
        }
        return font
    }

    private var symbol: String {
        switch child.string("kind") {
        case "vm":
            return "shippingbox"
        case "device":
            return "printer"
        default:
            return "network"
        }
    }
}

/// One member in full: state, internal domain name and virtual address (both copyable), region and its basis,
/// role, the current path hop by hop, the path state and what the member advertises or hosts.
struct MeshMemberDetail: View {
    let id: String
    var tunnel: TunnelController
    var model: MeshModel
    @Environment(\.brand) private var brand
    @Environment(\.inspectorEmbedded) private var embedded

    var body: some View {
        let status = MeshObject(model.status)
        let own = status.object("self")
        let isSelf = own?.string("id") == id
        let member = isSelf ? own : status.objects("members").first { $0.string("id") == id }
        GroupedForm(maxWidth: embedded ? .infinity : 720) {
            if let member {
                Section {
                    if embedded {
                        GeoLabeledContent("名称") {
                            Text(verbatim: member.string("name") ?? "")
                                .foregroundStyle(brand.text2)
                                .geometryValue()
                                .meshSingleLine(member.string("name") ?? "", when: embedded)
                        }
                        .listRowBackground(brand.surface)
                    }
                    GeoLabeledContent("状态") {
                        HStack(spacing: 6) {
                            let state = isSelf ? "online" : member.string("state")
                            MeshStateDot(state: state)
                            Text(state == "unreachable" ? String(localized: "不可达") : String(localized: "在线"))
                                .foregroundStyle(brand.text2)
                        }
                    }
                    .listRowBackground(brand.surface)
                    if let domain = member.string("domain") {
                        MeshCopyRow(title: "内网域名", value: domain)
                    }
                    if let address = member.string("address") {
                        MeshCopyRow(title: "虚拟地址", value: address)
                    }
                    if let address = member.string("addressV6") {
                        MeshCopyRow(title: "虚拟地址（IPv6）", value: address)
                    }
                    if let role = MeshText.role(member.string("role")) {
                        GeoLabeledContent("角色") {
                            Text(role).foregroundStyle(brand.text2).geometryValue()
                                .meshSingleLine(role, when: embedded)
                        }
                        .listRowBackground(brand.surface)
                    }
                    if let region = member.string("region") {
                        GeoLabeledContent("地区") {
                            Text(regionName(region, status: status)).foregroundStyle(brand.text2).geometryValue()
                                .meshSingleLine(regionName(region, status: status), when: embedded)
                        }
                        .listRowBackground(brand.surface)
                    }
                }
                notes(member, status: status)
                if !isSelf {
                    Section("当前路径") {
                        GeoLabeledContent("连接") {
                            Text(MeshText.connection(member.string("connection"), hops: member.int("hops") ?? 0))
                                .foregroundStyle(brand.text2)
                                .geometryValue()
                                .meshSingleLine(MeshText.connection(member.string("connection"), hops: member.int("hops") ?? 0), when: embedded)
                        }
                        .listRowBackground(brand.surface)
                        let hops = member.strings("path")
                        if !hops.isEmpty {
                            let route = hops.map { name($0, status: status) }.joined(separator: " → ")
                            if embedded {
                                // The inspector's rows all have a key: the hops are 经过, the path state 选路方式.
                                GeoLabeledContent("经过") {
                                    Text(route)
                                        .foregroundStyle(brand.text2)
                                        .geometryValue()
                                }
                                .listRowBackground(brand.surface)
                            } else {
                                Text(route)
                                    .font(.subheadline)
                                    .foregroundStyle(brand.text)
                                    .listRowBackground(brand.surface)
                            }
                        }
                        GeoLabeledContent(pathStateTitle) {
                            Text(MeshText.pathState(member.string("pathState")))
                                .foregroundStyle(brand.text2)
                                .geometryValue()
                        }
                        .listRowBackground(brand.surface)
                        if let direct = MeshDirect.read(member: member.raw), let word = direct.word {
                            GeoLabeledContent("mesh.direct") {
                                Text(MeshText.direct(word))
                                    .foregroundStyle(brand.text2)
                                    .geometryValue()
                                    .accessibilityIdentifier("mesh-direct-value")
                            }
                            .accessibilityIdentifier("mesh-direct")
                            .listRowBackground(brand.surface)
                            if let reason = direct.shownReason {
                                GeoLabeledContent("mesh.direct.reason") {
                                    Text(MeshText.directReason(reason))
                                        .foregroundStyle(brand.text2)
                                        .geometryValue()
                                        .accessibilityIdentifier("mesh-direct-reason-value")
                                }
                                .accessibilityIdentifier("mesh-direct-reason")
                                .listRowBackground(brand.surface)
                            }
                        }
                        GeoLabeledContent("延迟") {
                            latency(member)
                        }
                        .listRowBackground(brand.surface)
                    }
                }
                let subnets = member.strings("subnets")
                if !subnets.isEmpty {
                    Section("通告子网") {
                        ForEach(subnets, id: \.self) { subnet in
                            Text(subnet)
                                .meshValueMonospaced()
                                .listRowBackground(brand.surface)
                        }
                    }
                }
                let vms = member.objects("vms")
                if !vms.isEmpty {
                    Section("虚拟机") {
                        ForEach(Array(vms.enumerated()), id: \.offset) { _, vm in
                            MeshChildRow(child: vm)
                                .listRowBackground(brand.surface)
                        }
                    }
                }
            } else {
                Text("该成员已离开网络。")
                    .foregroundStyle(brand.text2)
                    .listRowBackground(brand.surface)
            }
        }
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
        .pageTitle(member?.string("name") ?? "", embedded: embedded)
        .task(id: tunnel.vpnConnection) {
            // In the Mac inspector the page behind it polls already.
            if !embedded {
                await model.poll(tunnel)
            }
        }
    }

    /// The latency: with its tone dot on the phone; on the Mac the row has the status dot above, so the value is
    /// text in the key-value row's own size.
    @ViewBuilder
    private func latency(_ member: MeshObject) -> some View {
        #if os(macOS)
        Text(verbatim: MeshText.latency(member.int("latencyMs"), unreachable: MeshText.unreachable(member)))
            .monospacedDigit()
            .foregroundStyle(brand.text2)
        #else
        MeshLatency(milliseconds: member.int("latencyMs"), unreachable: MeshText.unreachable(member))
        #endif
    }

    @ViewBuilder
    private func notes(_ member: MeshObject, status: MeshObject) -> some View {
        let duplicates = member.strings("duplicateOf")
        let networks = MeshView.duplicateNetworks(status.raw, member.raw)
        let managedNetwork = status.object("network")?.string("kind") == "managed"
        let unmanaged = MeshView.hasUnmanagedAddress(member.raw, managedNetwork: managedNetwork)
        if !duplicates.isEmpty || !networks.isEmpty || unmanaged {
            Section {
                if !duplicates.isEmpty {
                    let names = duplicates.map { name($0, status: status) }.formatted(.list(type: .and))
                    Text("与 \(names) 重名。")
                        .font(.meshSecondary(.subheadline))
                        .listRowBackground(brand.surface)
                }
                if !networks.isEmpty {
                    let shown = networks.formatted(.list(type: .and))
                    Text("网络 \(shown) 也应答这个名字，域名解析会返回全部地址。")
                        .font(.meshSecondary(.subheadline))
                        .listRowBackground(brand.surface)
                }
                if unmanaged {
                    Text("地址未受管：虚拟地址可能变化，内网域名可能随之失效。")
                        .font(.meshSecondary(.subheadline))
                        .listRowBackground(brand.surface)
                }
            }
        }
    }

    /// 路径 on iOS; in the Mac inspector, under the heading 当前路径, 选路方式 (自动 or 自定义).
    private var pathStateTitle: LocalizedStringKey {
        embedded ? "选路方式" : "路径"
    }

    private func name(_ id: String, status: MeshObject) -> String {
        if status.object("self")?.string("id") == id {
            return status.object("self")?.string("name") ?? id
        }
        return status.objects("members").first { $0.string("id") == id }?.string("name") ?? id
    }

    private func regionName(_ code: String, status: MeshObject) -> String {
        let name = status.objects("regions").first { $0.string("code") == code }?.string("name")
        return MeshText.region(name?.isEmpty == false ? name : code)
    }
}

/// A subnet: the network, who advertises it (使用中 and 备用 when several do), the path, the latency and the marks.
/// A subnet that overlaps this device's network uses the local network unless switched to the mesh.
struct MeshSubnetRow: View {
    let row: MeshObject
    var tunnel: TunnelController
    var model: MeshModel
    let showsKind: Bool
    @Environment(\.brand) private var brand
    @State private var showsVMs = false

    private var kind: String? {
        row.string("kind")
    }

    /// An external network is named by its label first; every other kind by its address text.
    private var title: String {
        let display = row.string("display") ?? row.string("cidr") ?? ""
        if kind == "external", let label = row.string("label"), !label.isEmpty {
            return label
        }
        return display
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                MeshStateDot(state: row.string("state") == "ok" ? "online" : "unreachable")
                Text(title)
                    .font(.subheadline.weight(.semibold).monospaced())
                    .foregroundStyle(brand.text)
                    .lineLimit(1)
                if showsKind, let label = MeshText.subnetKind(kind) {
                    MeshTag(text: label, foreground: brand.primary, background: brand.soft)
                }
                ForEach(row.strings("marks"), id: \.self) { mark in
                    if let label = MeshText.mark(mark) {
                        MeshTag(text: label, foreground: brand.amberText, background: brand.warningSoft)
                    }
                }
                Spacer(minLength: 4)
                if row.string("state") != "refused" {
                    MeshLatency(milliseconds: row.int("latencyMs"), unreachable: row.string("state") == "unreachable")
                }
            }
            Text(detailLine)
                .font(.caption)
                .foregroundStyle(brand.text2)
                .lineLimit(2)
                .padding(.leading, 14)
            if row.object("hostGroup")?.bool("hasBackup") == true {
                Text("已配置备用网关")
                    .font(.caption)
                    .foregroundStyle(brand.text2)
                    .padding(.leading, 14)
            }
            let vms = row.objects("vms")
            if kind == "host_group", !vms.isEmpty {
                Button {
                    showsVMs.toggle()
                } label: {
                    Label("\(vms.count) 台虚拟机", systemImage: showsVMs ? "chevron.down" : "chevron.right")
                        .font(.footnote.weight(.semibold))
                }
                .buttonStyle(.borderless)
                .padding(.leading, 14)
                .accessibilityValue(showsVMs ? Text("已展开") : Text("已折叠"))
                if showsVMs {
                    ForEach(Array(vms.enumerated()), id: \.offset) { _, vm in
                        VStack(alignment: .leading, spacing: 1) {
                            Text(vm.string("name") ?? "")
                                .font(.footnote)
                                .foregroundStyle(brand.text)
                            Text([vm.string("domain"), vm.string("address")].compactMap { $0 }.joined(separator: " · "))
                                .font(.caption2.monospaced())
                                .foregroundStyle(brand.text2)
                        }
                        .padding(.leading, 32)
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            let advertisers = row.objects("advertisers")
            if advertisers.count > 1 {
                ForEach(Array(advertisers.enumerated()), id: \.offset) { _, advertiser in
                    let use = advertiser.bool("inUse") ? String(localized: "使用中") : String(localized: "备用")
                    Text(verbatim: "\(advertiser.string("name") ?? "") · \(use)")
                        .font(.caption)
                        .foregroundStyle(brand.text2)
                        .padding(.leading, 14)
                }
            }
            let overlaps = row.strings("overlaps")
            if !overlaps.isEmpty {
                Text("与 \(overlaps.formatted(.list(type: .and))) 重叠")
                    .font(.caption)
                    .foregroundStyle(brand.amberText)
                    .padding(.leading, 14)
            }
            if row.strings("marks").contains("local_overlap"), let cidr = row.string("cidr") {
                routeToggle(cidr: cidr)
            }
        }
        .padding(.vertical, 4)
    }

    @ViewBuilder
    private func routeToggle(cidr: String) -> some View {
        let isOn = Binding(
            get: { row.string("route") == "mesh" },
            set: { (value: Bool) in
                Task {
                    await model.setRoute(value ? "mesh" : "local", cidr: cidr, tunnel: tunnel)
                }
            }
        )
        #if os(macOS)
        GeoLabeledContent("走组网") {
            Toggle("", isOn: isOn)
                .accessibilityLabel("走组网")
                .toggleStyle(.switch)
        }
        .disabled(model.busy)
        #else
        Toggle("走组网", isOn: isOn)
            .font(.footnote)
            .disabled(model.busy)
            .padding(.leading, 14)
        #endif
    }

    private var detailLine: String {
        if row.string("state") == "refused" {
            return String(localized: "公网网段，未安装路由")
        }
        var parts: [String] = []
        switch kind {
        case "host_group":
            if let gateway = row.object("hostGroup")?.object("gateway")?.string("name") {
                parts.append(String(localized: "网关 \(gateway) 通告的组地址段"))
            }
        case "external":
            if let label = row.string("label"), !label.isEmpty, let display = row.string("display") {
                parts.append(display)
            }
            if let bridge = row.object("bridge")?.string("name") {
                parts.append(String(localized: "经 \(bridge) 桥接"))
            }
        default:
            // For a summary the advertiser is the exit border member.
            if let advertiser = row.string("advertiser") {
                parts.append(advertiser)
            }
        }
        if let region = row.string("regionName") {
            parts.append(MeshText.region(region))
        }
        // A path of one hop is the advertiser already named.
        let path = row.strings("path")
        if path.count > 1 {
            parts.append(path.joined(separator: " → "))
        }
        if row.string("state") == "unreachable" {
            parts.append(String(localized: "不可达"))
        }
        return parts.joined(separator: " · ")
    }
}

/// A pair of regions: the current path (直连 or via a third region), the border members, latency, loss and state.
struct MeshLinkRow: View {
    let link: MeshObject
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                MeshStateDot(state: link.string("state") == "down" ? "unreachable" : (link.string("state") == "detour" ? "partial" : "online"))
                Text("\(MeshText.region(link.string("fromName")))至\(MeshText.region(link.string("toName")))")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(brand.text)
                Spacer(minLength: 4)
                MeshLatency(milliseconds: link.int("latencyMs"), unreachable: link.string("state") == "down")
            }
            Text(detailLine)
                .font(.caption)
                .foregroundStyle(brand.text2)
                .padding(.leading, 14)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var detailLine: String {
        var parts: [String] = []
        switch link.string("state") {
        case "detour":
            parts.append(String(localized: "已自动切换，经\(MeshText.region(link.string("viaName")))"))
        case "down":
            parts.append(String(localized: "中断"))
        default:
            parts.append(String(localized: "mesh.connection.direct"))
        }
        let borders = link.strings("borders")
        if !borders.isEmpty {
            parts.append(borders.formatted(.list(type: .and)))
        }
        if let loss = link.double("loss") {
            let percent = Int((loss * 100).rounded())
            parts.append(String(localized: "丢包 \(percent)%"))
        }
        return parts.joined(separator: " · ")
    }
}

/// A custom path: the target (a member or a subnet, with who advertises it), the waypoints and the state.
struct MeshCustomPathRow: View {
    let path: MeshObject
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text(path.string("targetLabel") ?? "")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(brand.text)
                Spacer(minLength: 4)
                Text(stateText)
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(["active", "pending"].contains(path.string("state")) ? brand.text2 : brand.amberText)
            }
            Text(detailLine)
                .font(.caption)
                .foregroundStyle(brand.text2)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var stateText: String {
        Self.stateText(path)
    }

    static func stateText(_ path: MeshObject) -> String {
        switch path.string("state") {
        case "fallback":
            return String(localized: "已回落")
        case "first_hop_only":
            return String(localized: "仅首跳生效")
        case "pending":
            return String(localized: "待确认")
        default:
            return String(localized: "生效")
        }
    }

    private var detailLine: String {
        var parts: [String] = []
        let via = path.strings("via")
        if !via.isEmpty {
            parts.append(String(localized: "经 \(via.joined(separator: " → "))"))
        }
        if let advertiser = path.string("advertiser") {
            parts.append(String(localized: "由 \(advertiser) 通告"))
        }
        parts.append(contentsOf: Self.reasonParts(path))
        return parts.joined(separator: " · ")
    }

    /// Why the path fell back (`reason`, mesh-status.md): a node that does not forward on this path is not an
    /// unreachable one. Nothing while the path is in effect.
    static func reasonParts(_ path: MeshObject) -> [String] {
        var parts: [String] = []
        let state = path.string("state")
        if state == "fallback" || (state == "first_hop_only" && path.string("reason") != nil) {
            switch path.string("reason") {
            case "no_echo":
                if let node = path.string("unreachable") {
                    parts.append(String(localized: "\(node) 探测无响应"))
                }
            case "pending_timeout":
                if let node = path.string("unreachable") {
                    parts.append(String(localized: "\(node) 确认超时"))
                }
            case "unsupported", "not_relay":
                if let node = path.string("unreachable") {
                    parts.append(String(localized: "\(node) 不支持按此路径转发"))
                }
            case "hop_limit":
                parts.append(String(localized: "跳数超出上限"))
            default:
                if let unreachable = path.string("unreachable") {
                    parts.append(String(localized: "\(unreachable) 不可达"))
                }
            }
        }
        return parts
    }
}

private struct OptionalAccessibilityIdentifier: ViewModifier {
    let identifier: String?

    func body(content: Content) -> some View {
        if let identifier {
            content.accessibilityIdentifier(identifier)
        } else {
            content
        }
    }
}

/// The label of an add row ("+ 添加…"): the symbol and a plain `Text` in an `HStack` instead of a `Label`. The
/// accessibility audit reported the `Label` form of these rows as text that cannot change size (the row's merged node)
/// and, in a `Menu` inside a form, as clipped; the `Text` buttons beside them pass. The text wraps rather than clips.
struct MeshAddRowLabel: View {
    private let title: LocalizedStringKey
    private let textIdentifier: String?

    /// `textIdentifier` names the text itself, for the one add row whose audit issue is registered (docs/ui-ux.md).
    init(_ title: LocalizedStringKey, textIdentifier: String? = nil) {
        self.title = title
        self.textIdentifier = textIdentifier
    }

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "plus")
                .accessibilityHidden(true)
            Text(title)
                .lineLimit(nil)
                .fixedSize(horizontal: false, vertical: true)
                // The text's own frame takes the rest of the row, as the notice and region status texts do: hugging its
                // laid-out width (1 pt under 17 pt per character, 67.67 / 118 pt) the system audit reported it as clipped
                // in nearly every run; texts with room to spare in their own frame are not reported.
                .frame(maxWidth: .infinity, alignment: .leading)
                .modifier(OptionalAccessibilityIdentifier(identifier: textIdentifier))
        }
        .font(.body)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
