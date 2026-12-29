import NetworkCoreBridge
import SwiftUI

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
    /// Offers 扫描子网 and 命名 on the unfolded children; nil where the row only lists them.
    var scanning: MeshScanContext?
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
                    childRows(child)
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

    @ViewBuilder
    private func childRows(_ child: MeshObject) -> some View {
        if let scanning, child.string("kind") == "device" {
            MeshDeviceRow(child: child, context: scanning)
        } else {
            MeshChildRow(child: child)
        }
        if let scanning, child.string("kind") == "subnet", let subnet = child.string("name") {
            MeshSubnetScanRow(subnet: subnet, context: scanning)
                .padding(.leading, 42)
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
            if let detail {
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
                if let detail {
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

    /// The domain or address beside the name, and for a scanned device whether it answered. A device without a name
    /// is called by its address, which is not said twice.
    private var detail: String? {
        var parts: [String] = []
        if !child.bool("unnamed"), let place = child.string("domain") ?? child.string("address") {
            parts.append(place)
        }
        if child.raw["online"] != nil {
            parts.append(child.bool("online") ? String(localized: "在线") : String(localized: "离线"))
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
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
                    Section {
                        GeoLabeledContent("连接") {
                            Text(MeshText.connection(member.string("connection"), hops: member.int("hops") ?? 0))
                                .foregroundStyle(brand.text2).geometryValue()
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
                                .foregroundStyle(brand.text2).geometryValue()
                        }
                        .listRowBackground(brand.surface)
                        MeshDirectRows(member: member)
                        GeoLabeledContent("延迟") {
                            latency(member)
                        }
                        .listRowBackground(brand.surface)
                    } header: {
                        Text("当前路径")
                            .brandChromeText()
                    }
                }
                let subnets = member.strings("subnets")
                if !subnets.isEmpty {
                    Section {
                        ForEach(subnets, id: \.self) { subnet in
                            Text(subnet)
                                .meshValueMonospaced()
                                .listRowBackground(brand.surface)
                            #if os(macOS)
                            // The Mac's member table lists no children, so the inspector has the scan and the devices.
                            MeshSubnetScanRow(subnet: subnet, context: MeshScanContext(tunnel: tunnel, model: model))
                                .listRowBackground(brand.surface)
                            #endif
                        }
                        #if os(macOS)
                        ForEach(model.scan.devices(of: id, status: model.status), id: \.meshAddress) { child in
                            MeshDeviceRow(child: child, context: MeshScanContext(tunnel: tunnel, model: model))
                                .listRowBackground(brand.surface)
                        }
                        #endif
                    } header: {
                        Text("通告子网")
                            .brandChromeText()
                    }
                }
                let vms = member.objects("vms")
                if !vms.isEmpty {
                    Section {
                        ForEach(Array(vms.enumerated()), id: \.offset) { _, vm in
                            MeshChildRow(child: vm)
                                .listRowBackground(brand.surface)
                        }
                    } header: {
                        Text("虚拟机")
                            .brandChromeText()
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
    /// The path's bidirectional state when the path is bidirectional (`MeshModel.bidirectional`).
    var bidirectional: MeshBidirectionalLines?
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
                    .foregroundStyle(warns ? brand.amberText : brand.text2)
            }
            Text(detailLine)
                .font(.caption)
                .foregroundStyle(brand.text2)
            // The reason and what happens to new connections, then the results per gateway.
            ForEach(Array(extraLines.enumerated()), id: \.offset) { _, line in
                Text(line)
                    .font(.caption)
                    .foregroundStyle(brand.text2)
            }
            // Source, reply and MTU of a bidirectional path in visible text; a phone has no hover (the Mac's help text).
            if let bidirectional {
                Text(bidirectional.hint)
                    .font(.caption2)
                    .foregroundStyle(brand.text2)
                    .accessibilityIdentifier("row-path-bidirectional-notes")
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var warns: Bool {
        if let bidirectional {
            return bidirectional.warns
        }
        return !["active", "pending"].contains(path.string("state"))
    }

    /// Lines under the detail of a bidirectional path: reason, consequence, remarks, results per gateway.
    private var extraLines: [String] {
        guard let bidirectional else {
            return []
        }
        return Array(bidirectional.summary.dropFirst()) + bidirectional.destinations
    }

    private var stateText: String {
        bidirectional?.state ?? Self.stateText(path)
    }

    static func stateText(_ path: MeshObject) -> String {
        switch path.string("state") {
        case "fallback":
            return String(localized: "已回落")
        case "first_hop_only":
            return String(localized: "仅保证第一跳")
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
        if bidirectional != nil {
            // The reason is worded with the state (`extraLines`): the plain reasons do not know the bidirectional ones.
            parts.append(String(localized: "双向"))
        } else {
            parts.append(contentsOf: Self.reasonParts(path))
        }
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
