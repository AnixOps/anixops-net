import NetworkCoreBridge
import SwiftUI

// 成员 and 子网 of 组网 on the Mac (docs/mesh-ui.md, 桌面 Mac 的侧栏子页): one SwiftUI Table each, grouped rows
// that open, the detail of the selected row in the window's inspector. The answers are the mesh page's own
// (`MeshView.members`, `MeshView.subnets`); the lines below only put them in columns. Colour shows status (the
// dot) and nothing else; every font is the system's text style.

// MARK: - Launch

enum MacMeshLaunch {
    /// The row the CI screenshots select (`-AnixOpsMeshSelect ams-gw`, debug builds only): a member's name, a
    /// subnet's address or the target of a custom path. The inspector is then open on it.
    static var select: String? {
        #if DEBUG
        let value = UserDefaults.standard.string(forKey: "AnixOpsMeshSelect") ?? ""
        return value.isEmpty ? nil : value
        #else
        nil
        #endif
    }
}

// MARK: - Columns

/// The columns the user changed (order, visibility, width), kept per table in the defaults as JSON under one key
/// each, and given back by 更多 → 恢复默认 (N17).
enum MacMeshColumns {
    static let membersKey = "MacMeshMembersColumns"
    static let subnetsKey = "MacMeshSubnetsColumns"
    static let linksKey = "MacMeshLinksColumns"
    static let pathsKey = "MacMeshPathsColumns"
    static let membersOpenKey = "MacMeshMembersOpen"
    static let subnetsOpenKey = "MacMeshSubnetsOpen"

    /// The folded and opened groups of a table, kept in the defaults as JSON so the page finds them as left.
    static func openState(_ stored: Binding<String>) -> Binding<[String: Bool]> {
        Binding(
            get: {
                macTablesInDemo
                    ? [:]
                    : (try? JSONDecoder().decode([String: Bool].self, from: Data(stored.wrappedValue.utf8))) ?? [:]
            },
            set: { value in
                guard !macTablesInDemo else {
                    return
                }
                stored.wrappedValue = (try? JSONEncoder().encode(value)).flatMap { String(data: $0, encoding: .utf8) } ?? ""
            }
        )
    }

    static func customization<Row: Identifiable>(_ stored: Binding<String>) -> Binding<TableColumnCustomization<Row>> {
        Binding(
            get: {
                // The demo starts from the default columns and writes nothing back (see `macColumnCustomization`).
                macTablesInDemo
                    ? TableColumnCustomization<Row>()
                    : (try? JSONDecoder().decode(TableColumnCustomization<Row>.self, from: Data(stored.wrappedValue.utf8)))
                        ?? TableColumnCustomization<Row>()
            },
            set: { value in
                guard !macTablesInDemo else {
                    return
                }
                stored.wrappedValue = (try? JSONEncoder().encode(value)).flatMap { String(data: $0, encoding: .utf8) } ?? ""
            }
        )
    }
}

/// A text cell: the value, or 「—」 in label-3 where it is absent (N13). A cell that does not apply to the row at
/// all (`applies` false: a region's own line has no role) stays empty.
private struct MacMeshValueCell: View {
    let value: String
    var applies = true
    var monospaced = false
    var truncation = Text.TruncationMode.tail
    /// The help text when it is not the value itself.
    var help: String?
    @Environment(\.brand) private var brand

    var body: some View {
        if !applies {
            // Nothing is shown, but the cell is still read as 「不适用」 (not hidden).
            Text(verbatim: "")
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text("不适用"))
        } else if value.isEmpty {
            Text(verbatim: "—")
                .foregroundStyle(brand.text3)
        } else {
            Text(verbatim: value)
                .monospaced(monospaced)
                .lineLimit(1)
                .truncationMode(truncation)
                .help(help ?? value)
        }
    }
}

// MARK: - Frame

enum MacMeshMargin {
    /// The content margin the Mac's grouped forms use at the sides of the window; the tables of 成员 and 子网 sit at
    /// the same distance from the edge, so the pages of one sidebar group share a left edge.
    static let page: CGFloat = 20
}

extension View {
    /// A table inside the page's margins, on a rounded group like the forms' (content margin, rounded corners).
    fileprivate func meshTableGroup(_ brand: BrandPalette) -> some View {
        scrollContentBackground(.hidden)
            .background(brand.surface)
            .clipShape(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(brand.border))
    }
}

/// What both pages share: the refused command above the table, the table in its group, a note under it.
private struct MacMeshTableFrame<TableView: View, NoteView: View>: View {
    var model: MeshModel
    /// The page's own notices, a row above the table (the members with an address the network does not manage).
    let notices: [MeshObject]
    let table: TableView
    let note: NoteView
    @Environment(\.brand) private var brand

    init(model: MeshModel, notices: [MeshObject] = [], @ViewBuilder table: () -> TableView, @ViewBuilder note: () -> NoteView) {
        self.model = model
        self.notices = notices
        self.table = table()
        self.note = note()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: BrandSpacing.sm) {
            if let refusal = model.refusal {
                MeshNoticeRow(text: MeshText.failure(refusal.code), detail: refusal.detail) {
                    model.clearRefusal()
                }
                .padding(BrandSpacing.sm)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(brand.border))
            }
            ForEach(notices, id: \.id) { notice in
                MeshNoticeRow(text: MeshText.notice(notice), detail: nil, dismiss: nil)
                    .padding(BrandSpacing.sm)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous).strokeBorder(brand.border))
            }
            table
                .meshTableGroup(brand)
            note
        }
        // The page margin of the Mac's grouped forms (the system's 20), so the table's edge is the edge of the
        // groups on 路径 and 本机 when the inspector is open.
        .padding(MacMeshMargin.page)
    }
}

/// The text in the middle of an empty table.
private struct MacMeshEmpty: View {
    let text: Text
    @Environment(\.brand) private var brand

    var body: some View {
        text
            .foregroundStyle(brand.text2)
    }
}

/// A key-value row of the inspector: the key and the value in one regular weight at one size, on one baseline
/// (G8); the value trailing and wrapping to the right edge, the key never cut. Section headings are not rows and
/// keep their own style.
struct MacInspectorKeyValueStyle: LabeledContentStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            // The weight is part of the font, and the whole style is also set under it: a grouped form on the Mac
            // draws the key of a row in a heavier weight unless the text itself says otherwise (M11).
            configuration.label
                .font(.body.weight(.regular))
                .fontWeight(.regular)
                .fixedSize()
            Spacer(minLength: 8)
            configuration.content
                .font(.body.weight(.regular))
                .fontWeight(.regular)
                .multilineTextAlignment(.trailing)
        }
    }
}

/// The inspector's column and the page of the nothing-selected case.
struct MacMeshInspector<Content: View>: View {
    let content: Content

    init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    var body: some View {
        // No navigation stack of its own (the requests inspector has none either): a stack inside the page takes the
        // page's `.searchable` for itself, and the search field of 成员 and 子网 then never reaches the window toolbar.
        // The audit test finds the inspector's frame by this identifier: on the content (below the toolbar), not on
        // the column, whose frame also covers the window toolbar's buttons.
        content
            .accessibilityIdentifier("mesh-inspector")
            .environment(\.inspectorEmbedded, true)
            // The inspector's content in one labelled container, not an anonymous one.
            .accessibilityElement(children: .contain)
            .accessibilityLabel("检查器")
        // Narrow enough that the tables keep every column at the smallest window; a long value (an internal domain)
        // takes the whole row width under its label instead (`MeshCopyRow`).
        .inspectorColumnWidth(min: 240, ideal: 240, max: 360)
    }
}

/// Reads a visually empty cell as 「不适用」 instead of leaving it an empty group.
private struct NotApplicableIf: ViewModifier {
    let on: Bool
    init(_ on: Bool) { self.on = on }

    func body(content: Content) -> some View {
        if on {
            content
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text("不适用"))
                .accessibilityAddTraits(.isStaticText)
        } else {
            content
        }
    }
}

/// The latency column: the number in monospaced digits, 超时 for a member that does not answer, 「—」 where nothing
/// was measured. The unit is in the header.
private struct MacMeshLatencyCell: View {
    let milliseconds: Int?
    let failed: Bool
    /// A region's group line has no latency of its own: its cell stays empty instead of showing 「—」.
    var blank = false
    @Environment(\.brand) private var brand

    var body: some View {
        text
            .monospacedDigit()
            .foregroundStyle(milliseconds == nil ? (failed ? brand.text2 : brand.text3) : brand.text)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .frame(maxWidth: .infinity, alignment: .trailing)
            // A region's blank latency shows nothing, but is read as 「不适用」.
            .modifier(NotApplicableIf(blank && milliseconds == nil && !failed))
    }

    private var text: Text {
        if let milliseconds {
            return Text(verbatim: "\(milliseconds)")
        }
        if blank {
            return Text(verbatim: "")
        }
        return failed ? Text("超时") : Text(verbatim: "—")
    }
}

// MARK: - Members

/// One line of the 成员 table: a member, or the line of a region (the summary of another region, or the local one).
struct MacMeshMemberLine: Identifiable {
    let id: String
    let name: String
    let role: String
    let address: String
    let connection: String
    /// The status dot's state; nil for a line without a dot (the local region, a role).
    let state: String?
    let isOwn: Bool
    let isGroup: Bool
    /// The members of an open region, shown after its name; nil for a member and for a summary line.
    var count: Int?
    let latency: Int?
    let failed: Bool
    let open: Bool
    var children: [MacMeshMemberLine] = []
    /// A summary range of another region (a child of its line): no member, no inspector.
    var isRange = false
    /// The marks after the name: 重名 and 地址未受管 in the warning colour, 外部网络桥接 in the secondary one.
    var marks: [String] = []
    /// What the summary line of another region says on hover: its state, the exit border member.
    var summaryHelp = ""
    /// The worst state among the region's members (`unreachable`, or `fallback` for a path that fell back) and how
    /// many members have it; shown while the region is folded (N33).
    var worst: (state: String, count: Int)?

    var latencyKey: Int {
        latency ?? Int.max
    }

    /// Zero-padded, so the text order is the address order.
    var addressKey: String {
        address.split(separator: ".").map { String(repeating: "0", count: max(0, 3 - $0.count)) + $0 }.joined(separator: ".")
    }

    init(member row: MeshObject) {
        id = row.string("id") ?? ""
        name = row.string("name") ?? ""
        role = MeshText.role(row.string("role")) ?? ""
        address = (row.string("address") ?? "").split(separator: "/").first.map(String.init) ?? ""
        connection = MeshText.connection(row.string("connection"), hops: row.int("hops") ?? 0)
        state = row.string("state")
        isOwn = row.bool("self")
        isGroup = false
        latency = isOwn ? nil : row.int("latencyMs")
        failed = MeshText.unreachable(row)
        open = false
        marks = row.strings("marks").filter { ["duplicate", "unmanaged", "external_bridge"].contains($0) }
    }

    /// A summary range of another region, listed under its line.
    init(range subnet: MeshObject, region key: String) {
        let cidr = subnet.string("cidr") ?? ""
        id = "range:\(key):\(cidr)"
        name = subnet.string("display") ?? cidr
        role = ""
        address = ""
        connection = MeshText.subnetKind(subnet.string("kind")) ?? ""
        let unreachable = subnet.string("state") == "unreachable"
        state = unreachable ? "unreachable" : "online"
        isOwn = false
        isGroup = false
        latency = unreachable ? nil : subnet.int("latencyMs")
        failed = unreachable
        open = false
        isRange = true
    }

    init(group key: String, title: String, summary: MeshObject?, link: MeshObject?, count: Int, worst: MeshObject?, open: Bool, children: [MacMeshMemberLine]) {
        id = "region:\(key)"
        name = title
        self.count = count > 0 ? count : nil
        if let worst, let state = worst.string("state") {
            self.worst = (state, worst.int("count") ?? 0)
        }
        role = ""
        address = ""
        isOwn = false
        isGroup = true
        self.open = open
        self.children = children
        if let summary {
            let state = summary.string("state")
            var text = state == "down" ? String(localized: "不可达") : MeshText.regionLinkState(state)
            if state == "detour", let via = summary.string("viaName").map(MeshText.region) {
                text += " · " + String(localized: "经\(via)")
            }
            connection = text
            summaryHelp = text + (summary.object("exitBorder")?.string("name").map { " · " + String(localized: "经 \($0)") } ?? "")
            self.state = state == "down" ? "unreachable" : (state == "detour" ? "partial" : "online")
            latency = summary.int("latencyMs")
            failed = state == "down"
        } else {
            connection = ""
            state = nil
            latency = nil
            failed = false
        }
    }
}

/// 成员 on the Mac: the table of the members by region (the local one open, another as a summary line that opens),
/// the selected member's detail in the inspector.
struct MacMeshMembers: View {
    let answer: MeshObject
    var tunnel: TunnelController
    var model: MeshModel
    @Environment(\.brand) private var brand
    @State private var selection: String?
    @State private var sortOrder = [KeyPathComparator(\MacMeshMemberLine.name)]
    @State private var launched = false
    @AppStorage(MacMeshColumns.membersKey) private var storedColumns = ""
    @AppStorage(MacMeshColumns.membersOpenKey) private var storedOpen = ""

    private var open: [String: Bool] {
        get { MacMeshColumns.openState($storedOpen).wrappedValue }
        nonmutating set { MacMeshColumns.openState($storedOpen).wrappedValue = newValue }
    }

    /// The lines as the table lists them: a region's members in the order of the sorted column, this Mac first.
    private var lines: [MacMeshMemberLine] {
        let by = answer.string("groupBy")
        var result: [MacMeshMemberLine] = []
        for group in answer.objects("groups") {
            let key = group.string("key") ?? ""
            let members = sorted(group.objects("rows").map { MacMeshMemberLine(member: $0) })
            if by == "none" {
                result.append(contentsOf: members)
                continue
            }
            let title = by == "role" ? (MeshText.role(key) ?? key) : model.regionName(key)
            // Another region lists its summary ranges first, then the members the snapshot names (docs/mesh-ui.md).
            let ranges = (group.object("summary")?.objects("subnets") ?? []).map { MacMeshMemberLine(range: $0, region: key) }
            result.append(MacMeshMemberLine(
                group: key,
                title: title,
                summary: group.object("summary"),
                link: group.object("link"),
                count: group.int("count") ?? 0,
                worst: group.object("worst"),
                open: group.bool("open"),
                children: ranges + members
            ))
        }
        return (by == "none" ? sorted(result) : result) + monitorLines
    }

    /// The 监测节点 group (docs/mesh-ui.md): the online monitoring service's instances, last and folded unless a search
    /// or filter matches them. The shared answer already leaves them out of the counts.
    private var monitorLines: [MacMeshMemberLine] {
        guard let monitors = answer.object("monitors") else {
            return []
        }
        return [MacMeshMemberLine(
            group: "~monitors",
            title: String(localized: "监测节点"),
            summary: nil,
            link: nil,
            count: monitors.int("count") ?? 0,
            worst: nil,
            open: monitors.bool("open"),
            children: sorted(monitors.objects("rows").map { MacMeshMemberLine(member: $0) })
        )]
    }

    private func sorted(_ members: [MacMeshMemberLine]) -> [MacMeshMemberLine] {
        let own = members.filter(\.isOwn)
        let others = members.filter { !$0.isOwn }.sorted(using: sortOrder)
        return own + others
    }

    private func expanded(_ line: MacMeshMemberLine) -> Binding<Bool> {
        Binding(
            get: { open[line.id] ?? line.open },
            set: { open[line.id] = $0 }
        )
    }

    private var everyLine: [MacMeshMemberLine] {
        lines.flatMap { [$0] + $0.children }
    }

    private func isOpen(_ line: MacMeshMemberLine) -> Bool {
        open[line.id] ?? line.open
    }

    var body: some View {
        MacMeshTableFrame(
            model: model,
            notices: model.notices.filter { $0.string("id") == "mesh.notice.address_unmanaged" },
            table: { table },
            note: { EmptyView() }
        )
        .inspector(isPresented: Binding(get: { selection != nil }, set: { if !$0 { selection = nil } })) {
            MacMeshInspector {
                if let selection {
                    MeshMemberDetail(id: selection, tunnel: tunnel, model: model)
                        .labeledContentStyle(MacInspectorKeyValueStyle())
                        .id(selection)
                }
            }
        }
        .onChange(of: selection) { _, new in
            // A region line opens or closes, a summary range is no member; neither has a detail.
            guard let new, let line = everyLine.first(where: { $0.id == new }), line.isGroup || line.isRange else {
                return
            }
            if line.isGroup {
                open[line.id] = !(open[line.id] ?? line.open)
            }
            selection = nil
        }
        .onAppear {
            guard !launched, let name = MacMeshLaunch.select else {
                return
            }
            launched = true
            selection = everyLine.first { $0.name == name && !$0.isGroup && !$0.isRange }?.id
        }
    }

    private var table: some View {
        // Only the name flexes (N9); the other columns have one width.
        Table(of: MacMeshMemberLine.self, selection: $selection, sortOrder: $sortOrder,
              columnCustomization: MacMeshColumns.customization($storedColumns)) {
            TableColumn("名称", value: \MacMeshMemberLine.name) { line in
                TableCellContent {
                    nameCell(line)
                }
            }
            .width(min: 156, ideal: 168)
            .customizationID("name")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("角色", value: \MacMeshMemberLine.role) { line in
                TableCellContent {
                    MacMeshValueCell(value: line.role, applies: !line.isGroup)
                }
            }
            .width(min: 40, ideal: 48, max: 48)
            .customizationID("role")
            TableColumn("虚拟地址", value: \MacMeshMemberLine.addressKey) { line in
                TableCellContent {
                    MacMeshValueCell(value: line.address, applies: !line.isGroup, monospaced: true, truncation: .middle)
                }
            }
            .width(min: 100, ideal: 104, max: 104)
            .customizationID("address")
            TableColumn("连接", value: \MacMeshMemberLine.connection) { line in
                TableCellContent {
                    connectionCell(line)
                }
            }
            .width(min: 60, ideal: 72, max: 72)
            .customizationID("connection")
            TableColumn("延迟 (ms)", value: \MacMeshMemberLine.latencyKey) { line in
                TableCellContent {
                    MacMeshLatencyCell(milliseconds: line.latency, failed: line.failed, blank: line.isGroup && !line.failed)
                }
            }
            .width(min: 60, ideal: 64, max: 64)
            .customizationID("latency")
        } rows: {
            ForEach(lines) { line in
                if line.children.isEmpty {
                    TableRow(line)
                } else {
                    DisclosureTableRow(line, isExpanded: expanded(line)) {
                        ForEach(line.children) { child in
                            TableRow(child)
                        }
                    }
                }
            }
        }
        .macFirstColumnStretches()
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .overlay {
            if lines.isEmpty {
                MacMeshEmpty(text: (answer.int("total") ?? 0) == 0 ? Text("暂无成员") : Text("无匹配的成员"))
            }
        }
        .accessibilityLabel(Text("成员"))
        .accessibilityIdentifier("list-members")
    }

    /// A folded region shows its worst member in the dot and in the 连接 column; an open one has none of its own.
    private func dotState(_ line: MacMeshMemberLine) -> String? {
        if line.isGroup, !isOpen(line), let worst = line.worst {
            return worst.state == "unreachable" ? "unreachable" : "partial"
        }
        return line.state
    }

    /// The connection, or for a folded region with a failing member the worst of them as a word and a count (N33).
    @ViewBuilder
    private func connectionCell(_ line: MacMeshMemberLine) -> some View {
        if line.isGroup, !isOpen(line), let worst = line.worst {
            Text(worst.state == "unreachable" ? String(localized: "\(worst.count) 台不可达") : String(localized: "\(worst.count) 条路径已回落"))
                .lineLimit(1)
                .help(worst.state == "unreachable" ? String(localized: "\(worst.count) 台不可达") : String(localized: "\(worst.count) 条路径已回落"))
        } else {
            MacMeshValueCell(value: line.connection, applies: !line.isGroup || !line.connection.isEmpty)
                .help(line.summaryHelp.isEmpty ? line.connection : line.summaryHelp)
        }
    }

    /// The status dot, the name and after it the count of a region or the marks of a member (this Mac's own line
    /// says 本机 in the 连接 column). A region's name is bold, a range is set in monospaced type. The name and what
    /// follows are one text, so the gap before and after the separator is the same.
    private func nameCell(_ line: MacMeshMemberLine) -> some View {
        // The marks are shown whole or not at all: when the name and its marks do not fit, the name is shown alone
        // (a mark cut to an ellipsis says nothing); the marks are in the row's inspector.
        ViewThatFits(in: .horizontal) {
            nameLine(line, showsMarks: true)
            nameLine(line, showsMarks: false)
        }
        .accessibilityElement(children: .contain)
        // A label on the container: a cell whose child has none is an unlabelled Group to the audit.
        .accessibilityLabel(Text(verbatim: line.name))
        .accessibilityIdentifier(line.isGroup ? (line.id == "region:~monitors" ? "row-monitors" : "row-region-\(line.id)") : (line.isRange ? "row-range-\(line.name)" : "row-member-\(line.name)"))
    }

    private func nameLine(_ line: MacMeshMemberLine, showsMarks: Bool) -> some View {
        HStack(alignment: .center, spacing: BrandSpacing.xs) {
            if let state = dotState(line) {
                MeshStateDot(state: state)
            }
            if let count = line.count {
                (Text(verbatim: line.name).fontWeight(.semibold).foregroundStyle(brand.text)
                    + Text(verbatim: " · ").foregroundStyle(brand.text2)
                    + Text("\(count) 台").foregroundStyle(brand.text2))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .layoutPriority(1)
                    .help(line.name)
            } else {
                Text(verbatim: line.name)
                    .fontWeight(line.isGroup ? .semibold : .regular)
                    .monospaced(line.isRange)
                    .lineLimit(1)
                    .truncationMode(line.isRange ? .middle : .tail)
                    .layoutPriority(1)
                    .help(line.name)
            }
            // The name wins the width: the marks go whole when they do not fit.
            if showsMarks {
                ForEach(line.marks, id: \.self) { mark in
                    if let text = MeshText.mark(mark) {
                        Text(text)
                            .foregroundStyle(mark == "external_bridge" ? brand.text2 : brand.amberText)
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                            .help(text)
                    }
                }
            }
        }
    }
}

// MARK: - Subnets

/// One line of the 子网 table: a subnet, or a virtual machine of a host group.
struct MacMeshSubnetLine: Identifiable {
    let id: String
    /// The subnet this line belongs to: its own address, or the host group's.
    let cidr: String
    let title: String
    /// The title is an address or a range, set in monospaced type; a label or a machine's name is not.
    let isAddress: Bool
    /// The address after a name (an external network's named address), in secondary monospaced type; empty else.
    var address = ""
    let kind: String
    let advertiser: String
    let region: String
    let state: String
    let latency: Int?
    let failed: Bool
    var children: [MacMeshSubnetLine] = []
    var isHostGroup: Bool {
        !children.isEmpty
    }

    var latencyKey: Int {
        latency ?? Int.max
    }

    init(subnet row: MeshObject) {
        let cidr = row.string("cidr") ?? ""
        let kind = row.string("kind")
        let label = row.string("label") ?? ""
        id = cidr
        self.cidr = cidr
        if kind == "external", !label.isEmpty {
            title = label
            isAddress = false
            address = row.string("display") ?? cidr
        } else {
            title = row.string("display") ?? cidr
            isAddress = true
        }
        self.kind = MeshText.subnetKind(kind) ?? ""
        advertiser = row.string("advertiser") ?? ""
        region = row.string("regionName").map(MeshText.region) ?? ""
        let state = row.string("state") ?? "ok"
        self.state = state == "ok" ? "online" : (state == "refused" ? "refused" : "unreachable")
        latency = state == "refused" ? nil : row.int("latencyMs")
        failed = state == "unreachable"
        children = kind == "host_group" ? row.objects("vms").map { MacMeshSubnetLine(machine: $0, cidr: cidr) } : []
    }

    init(machine vm: MeshObject, cidr: String) {
        let name = vm.string("name") ?? ""
        id = "vm:\(cidr):\(name)"
        self.cidr = cidr
        title = name
        isAddress = false
        kind = String(localized: "虚拟机")
        advertiser = ""
        region = ""
        state = "none"
        latency = nil
        failed = false
    }

    var isMachine: Bool {
        id.hasPrefix("vm:")
    }
}

/// 子网 on the Mac: the table of the subnets, a host group opening into its virtual machines, the selected
/// subnet's detail in the inspector.
struct MacMeshSubnets: View {
    @Environment(\.brand) private var brand
    let answer: MeshObject
    let filtered: Bool
    var tunnel: TunnelController
    var model: MeshModel
    @State private var selection: String?
    @State private var sortOrder: [KeyPathComparator<MacMeshSubnetLine>] = []
    @State private var launched = false
    @AppStorage(MacMeshColumns.subnetsKey) private var storedColumns = ""
    @AppStorage(MacMeshColumns.subnetsOpenKey) private var storedOpen = ""

    private var open: [String: Bool] {
        get { MacMeshColumns.openState($storedOpen).wrappedValue }
        nonmutating set { MacMeshColumns.openState($storedOpen).wrappedValue = newValue }
    }

    private var lines: [MacMeshSubnetLine] {
        let all = answer.objects("rows").map { MacMeshSubnetLine(subnet: $0) }
        return sortOrder.isEmpty ? all : all.sorted(using: sortOrder)
    }

    private var everyLine: [MacMeshSubnetLine] {
        lines.flatMap { [$0] + $0.children }
    }

    var body: some View {
        MacMeshTableFrame(model: model, table: { table }, note: { refusedNote })
        .inspector(isPresented: Binding(get: { selection != nil }, set: { if !$0 { selection = nil } })) {
            MacMeshInspector {
                if let cidr = everyLine.first(where: { $0.id == selection })?.cidr,
                   let row = answer.objects("rows").first(where: { $0.string("cidr") == cidr }) {
                    MacMeshSubnetDetail(row: row, tunnel: tunnel, model: model)
                        .labeledContentStyle(MacInspectorKeyValueStyle())
                        .id(cidr)
                }
            }
        }
        .onAppear {
            guard !launched, let cidr = MacMeshLaunch.select else {
                return
            }
            launched = true
            selection = everyLine.first { $0.cidr == cidr }?.id
        }
    }

    @ViewBuilder
    private var refusedNote: some View {
        if let refused = answer.int("refused"), refused > 0 {
            MacMeshNote(text: Text("已拒绝 \(refused) 项公网网段通告。"))
        }
    }

    private var table: some View {
        // Only the address column flexes (N9); the other columns have one width.
        Table(of: MacMeshSubnetLine.self, selection: $selection, sortOrder: $sortOrder,
              columnCustomization: MacMeshColumns.customization($storedColumns)) {
            TableColumn("网段", value: \MacMeshSubnetLine.title) { line in
                TableCellContent {
                    titleCell(line)
                }
            }
            .width(min: 152, ideal: 176)
            .customizationID("subnet")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("类型", value: \MacMeshSubnetLine.kind) { line in
                TableCellContent {
                    kindCell(line)
                }
            }
            .width(min: 64, ideal: 64, max: 64)
            .customizationID("kind")
            TableColumn("通告者", value: \MacMeshSubnetLine.advertiser) { line in
                TableCellContent {
                    MacMeshValueCell(value: line.advertiser)
                }
            }
            .width(min: 72, ideal: 72, max: 72)
            .customizationID("advertiser")
            TableColumn("地区", value: \MacMeshSubnetLine.region) { line in
                TableCellContent {
                    MacMeshValueCell(value: line.region)
                }
            }
            .width(min: 56, ideal: 56, max: 56)
            .customizationID("region")
            TableColumn("延迟 (ms)", value: \MacMeshSubnetLine.latencyKey) { line in
                TableCellContent {
                    MacMeshLatencyCell(milliseconds: line.latency, failed: line.failed)
                }
            }
            .width(min: 60, ideal: 60, max: 60)
            .customizationID("latency")
        } rows: {
            ForEach(lines) { line in
                if line.children.isEmpty {
                    TableRow(line)
                } else {
                    DisclosureTableRow(line, isExpanded: Binding(
                        get: { open[line.id] ?? false },
                        set: { open[line.id] = $0 }
                    )) {
                        ForEach(line.children) { child in
                            TableRow(child)
                        }
                    }
                }
            }
        }
        .macFirstColumnStretches()
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .overlay {
            if lines.isEmpty {
                MacMeshEmpty(text: filtered ? Text("无匹配的子网") : Text("暂无子网"))
            }
        }
        .accessibilityLabel(Text("子网"))
        .accessibilityIdentifier("list-subnets")
    }

    /// The kind; a host group says what it holds after it (N31), the full count on hover.
    @ViewBuilder
    private func kindCell(_ line: MacMeshSubnetLine) -> some View {
        if line.isHostGroup {
            Text(verbatim: String(localized: "\(line.kind) · \(line.children.count)"))
                .lineLimit(1)
                .help(String(localized: "\(line.children.count) 台虚拟机"))
        } else {
            MacMeshValueCell(value: line.kind)
        }
    }

    /// The status dot and the address (monospaced) or the name. A virtual machine has no dot of its own.
    private func titleCell(_ line: MacMeshSubnetLine) -> some View {
        HStack(alignment: .center, spacing: BrandSpacing.xs) {
            if !line.isMachine {
                MeshStateDot(state: line.state)
            }
            if line.isAddress {
                // One line; when the column is narrow the middle goes, the ends of an address stay readable.
                Text(verbatim: line.title)
                    .monospaced()
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(line.title)
            } else {
                Text(verbatim: line.title)
                    .lineLimit(1)
                    .help(line.title)
                // The name first, the address after it (docs/mesh-ui.md, 外部网络).
                if !line.address.isEmpty {
                    Text(verbatim: line.address)
                        .monospaced()
                        .foregroundStyle(brand.text2)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(line.address)
                }
            }
        }
        .accessibilityElement(children: .contain)
        // A label on the container: a cell whose child has none is an unlabelled Group to the audit.
        .accessibilityLabel(Text(verbatim: line.title))
        .accessibilityIdentifier(line.isMachine ? "row-vm-\(line.title)" : "row-subnet-\(line.cidr)")
    }
}

/// A line of secondary text under the table.
private struct MacMeshNote: View {
    let text: Text
    @Environment(\.brand) private var brand

    var body: some View {
        text
            .foregroundStyle(brand.text2)
            .padding(.horizontal, BrandSpacing.xs)
    }
}

// MARK: - Subnet detail

/// One subnet in full, in the inspector: the address and its kind, who advertises it, the path, the backup gateway,
/// the bridge, the overlaps, and for a host group its virtual machines.
struct MacMeshSubnetDetail: View {
    let row: MeshObject
    var tunnel: TunnelController
    var model: MeshModel
    @Environment(\.brand) private var brand

    var body: some View {
        GroupedForm(maxWidth: .infinity) {
            identity
            route
            notes
            machines
        }
        .scrollContentBackground(.hidden)
        .background(brand.bg.ignoresSafeArea())
    }

    private var identity: some View {
        Section {
            MeshCopyRow(title: "网段", value: row.string("display") ?? row.string("cidr") ?? "")
            if let label = row.string("label"), !label.isEmpty {
                value("名称", label)
            }
            if let kind = MeshText.subnetKind(row.string("kind")) {
                value("类型", kind)
            }
            if let advertiser = row.string("advertiser") {
                value("通告者", advertiser)
            }
            if let region = row.string("regionName") {
                value("地区", MeshText.region(region))
            }
            GeoLabeledContent("延迟") {
                Text(verbatim: latencyText)
                    .monospacedDigit()
                    .foregroundStyle(brand.text2)
                    .geometryValue()
            }
            .listRowBackground(brand.surface)
        }
    }

    private var latencyText: String {
        if row.string("state") == "refused" {
            return "—"
        }
        if let milliseconds = row.int("latencyMs") {
            return MeshText.latency(milliseconds)
        }
        return MeshText.latency(nil, unreachable: row.string("state") == "unreachable")
    }

    private func value(_ title: LocalizedStringKey, _ text: String) -> some View {
        GeoLabeledContent(title) {
            Text(verbatim: text)
                .foregroundStyle(brand.text2)
                .geometryValue()
                .meshSingleLine(text, when: true)
        }
        .listRowBackground(brand.surface)
    }

    @ViewBuilder
    private var route: some View {
        let hops = row.strings("path")
        let advertisers = row.objects("advertisers")
        if !hops.isEmpty || advertisers.count > 1 {
            Section("当前路径") {
                if !hops.isEmpty {
                    // A key like the members inspector's 经过.
                    LabeledContent("经过") {
                        Text(verbatim: hops.joined(separator: " → "))
                            .foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                }
                if advertisers.count > 1 {
                    ForEach(Array(advertisers.enumerated()), id: \.offset) { _, advertiser in
                        let use = advertiser.bool("inUse") ? String(localized: "使用中") : String(localized: "备用")
                        Text(verbatim: "\(advertiser.string("name") ?? "") · \(use)")
                            .foregroundStyle(brand.text2)
                            .listRowBackground(brand.surface)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var notes: some View {
        let overlaps = row.strings("overlaps")
        let bridge = row.object("bridge")?.string("name")
        let backup = row.object("hostGroup")?.bool("hasBackup") == true
        let local = row.strings("marks").contains("local_overlap")
        if row.string("state") == "refused" || !overlaps.isEmpty || bridge != nil || backup || local {
            Section {
                if row.string("state") == "refused" {
                    Text("公网网段，未安装路由")
                        .listRowBackground(brand.surface)
                }
                if backup {
                    Text("已配置备用网关")
                        .listRowBackground(brand.surface)
                }
                if let bridge {
                    Text("经 \(bridge) 桥接")
                        .listRowBackground(brand.surface)
                }
                if !overlaps.isEmpty {
                    Text("与 \(overlaps.formatted(.list(type: .and))) 重叠")
                        .foregroundStyle(brand.amberText)
                        .listRowBackground(brand.surface)
                }
                if local, let cidr = row.string("cidr") {
                    routeSwitch(cidr: cidr)
                }
            }
        }
    }

    /// A subnet that overlaps this Mac's network uses the local network unless switched to the mesh.
    private func routeSwitch(cidr: String) -> some View {
        let isOn = Binding(
            get: { row.string("route") == "mesh" },
            set: { (value: Bool) in
                Task {
                    await model.setRoute(value ? "mesh" : "local", cidr: cidr, tunnel: tunnel)
                }
            }
        )
        return LabeledContent("走组网") {
            Toggle("", isOn: isOn)
                .accessibilityLabel("走组网")
                .toggleStyle(.switch)
        }
        .disabled(model.busy)
        .listRowBackground(brand.surface)
    }

    @ViewBuilder
    private var machines: some View {
        let vms = row.objects("vms")
        if row.string("kind") == "host_group", !vms.isEmpty {
            Section("虚拟机") {
                ForEach(Array(vms.enumerated()), id: \.offset) { _, vm in
                    MeshChildRow(child: MeshObject(vm.raw.merging(["kind": "vm" as Any]) { _, new in new }))
                        .listRowBackground(brand.surface)
                }
            }
        }
    }
}

// MARK: - Links

/// One line of the 跨区链路 table of 路径: a pair of regions with the state of the link between them.
struct MacMeshLinkLine: Identifiable {
    let id: String
    let pair: String
    /// The status dot's state (`online`, `partial` for a detour, `unreachable`).
    let dot: String
    let state: String
    let borders: String
    let latency: Int?
    /// The loss as text (1.2%), empty where the kernel measured none.
    let loss: String
    let lossValue: Double?

    /// Sort keys: a value that is not there goes last.
    var latencyKey: Int {
        latency ?? Int.max
    }

    var lossKey: Double {
        lossValue ?? Double.greatestFiniteMagnitude
    }

    init(link: MeshObject) {
        let from = link.string("from") ?? ""
        let to = link.string("to") ?? ""
        id = "\(from)-\(to)"
        let fromName = MeshText.region(link.string("fromName"))
        let toName = MeshText.region(link.string("toName"))
        pair = String(localized: "\(fromName)至\(toName)")
        let state = link.string("state")
        var text = MeshText.regionLinkState(state)
        if state == "detour", let via = link.string("viaName").map(MeshText.region) {
            text += " · " + String(localized: "经\(via)")
        }
        self.state = text
        dot = state == "down" ? "unreachable" : (state == "detour" ? "partial" : "online")
        borders = link.strings("borders").formatted(.list(type: .and, width: .narrow))
        latency = state == "down" ? nil : link.int("latencyMs")
        lossValue = link.double("loss")
        loss = lossValue.map { $0.formatted(.percent.precision(.fractionLength(0...1))) } ?? ""
    }
}

/// 跨区链路 on the Mac: the table of the links between regions, in the columns of the member table (a value that
/// is not there is 「—」 in label-3). It sits in the group of its section and is as tall as its rows (at most
/// `limit` of them until the page shows all, N24); the page scrolls, not the table. Only the first column
/// flexes (N9); the header sorts (N16) and the columns are the user's, kept under `MacMeshColumns.linksKey` and
/// given back by 更多 → 恢复默认 (N17); ⌘A selects every row.
struct MacMeshLinks: View {
    /// The rows a comfortable page shows of a table before 显示全部 (density N24).
    static let limit = 10

    let links: [MeshObject]
    var showsAll = false
    @State private var selection = Set<String>()
    @State private var sortOrder: [KeyPathComparator<MacMeshLinkLine>] = []
    @AppStorage(MacMeshColumns.linksKey) private var storedColumns = ""

    private var shown: [MacMeshLinkLine] {
        let all = links.map { MacMeshLinkLine(link: $0) }
        let sorted = sortOrder.isEmpty ? all : all.sorted(using: sortOrder)
        return showsAll ? sorted : Array(sorted.prefix(Self.limit))
    }

    /// The columns' minimum widths add up to less than the narrowest pane the table gets (the path editor's inspector
    /// open leaves 516 pt): with larger minimums the table was wider than the pane and its last column was cut off.
    var body: some View {
        let lines = shown
        Table(of: MacMeshLinkLine.self, selection: $selection, sortOrder: $sortOrder,
              columnCustomization: MacMeshColumns.customization($storedColumns)) {
            TableColumn("链路", value: \MacMeshLinkLine.pair) { line in
                TableCellContent(identifier: "row-link-\(line.id)") {
                    MacMeshValueCell(value: line.pair)
                }
            }
            .width(min: 112, ideal: 176)
            .customizationID("pair")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("状态", value: \MacMeshLinkLine.state) { line in
                TableCellContent {
                    HStack(alignment: .center, spacing: BrandSpacing.xs) {
                        MeshStateDot(state: line.dot)
                        MacMeshValueCell(value: line.state)
                    }
                }
            }
            .width(min: 64, ideal: 80, max: 100)
            .customizationID("state")
            TableColumn("边界成员", value: \MacMeshLinkLine.borders) { line in
                TableCellContent {
                    MacMeshValueCell(value: line.borders)
                }
            }
            .width(min: 84, ideal: 120, max: 160)
            .customizationID("borders")
            TableColumn("延迟 (ms)", value: \MacMeshLinkLine.latencyKey) { line in
                TableCellContent {
                    MacMeshLatencyCell(milliseconds: line.latency, failed: false)
                }
            }
            .width(min: 84, ideal: 84, max: 84)
            .customizationID("latency")
            TableColumn("丢包", value: \MacMeshLinkLine.lossKey) { line in
                TableCellContent {
                    MacMeshValueCell(value: line.loss)
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .width(min: 56, ideal: 56, max: 56)
            .customizationID("loss")
        } rows: {
            ForEach(lines) { line in
                TableRow(line)
            }
        }
        .macFirstColumnStretches()
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .scrollDisabled(true)
        .scrollContentBackground(.hidden)
        .frame(height: 32 + 28 * CGFloat(max(lines.count, 1)))
        .accessibilityLabel(Text("跨区链路"))
        .accessibilityIdentifier("list-links")
    }
}

// MARK: - Custom paths

/// One line of the 自定义路径 table: a path with its target, the route it takes and its state.
struct MacMeshPathLine: Identifiable {
    let id: String
    let target: String
    /// `本机 → 途经点 → 目标`.
    let route: String
    let status: String
    /// The status dot's state.
    let dot: String
    /// The help text of the status: source, reply and MTU of a bidirectional path (`MeshBidirectionalLines.hint`).
    let hint: String?

    /// The path's own words, or, for a bidirectional path, the answer's (`MeshBidirectional.view`): 「双向」 follows the
    /// route, the state word and the reason replace the plain ones, which do not know the bidirectional reasons.
    init(path: MeshObject, bidirectional: MeshBidirectionalLines? = nil) {
        id = path.string("id") ?? ""
        target = path.string("targetLabel") ?? ""
        let hops = ([String(localized: "本机")] + path.strings("via") + [target]).joined(separator: " → ")
        if let bidirectional {
            route = hops + " · " + String(localized: "双向")
            status = bidirectional.summary.joined(separator: " · ")
            // Only a path in effect shows online; pending, per-destination and unknown states do not.
            switch path.string("state") {
            case "active": dot = bidirectional.warns ? "partial" : "online"
            case "pending": dot = "joining"
            case "fallback", "first_hop_only": dot = "partial"
            default: dot = "unknown"
            }
            hint = bidirectional.hint
            return
        }
        hint = nil
        route = hops
        status = ([MeshCustomPathRow.stateText(path)] + MeshCustomPathRow.reasonParts(path)).joined(separator: " · ")
        switch path.string("state") {
        case "fallback", "first_hop_only":
            dot = "partial"
        case "pending":
            dot = "joining"
        default:
            dot = "online"
        }
    }
}

/// 自定义路径 on the Mac: the table of the paths the user added, a selected path's editor in the window's
/// inspector. Row actions are the context menu's (编辑, 移除) and the Delete key's; a removal can be undone, so
/// it asks nothing. Only the target column flexes (N9); the header sorts (N16) and the columns are the user's,
/// kept under `MacMeshColumns.pathsKey` and given back by 更多 → 恢复默认 (N17).
struct MacMeshCustomPaths: View {
    /// The rows a list of the user's own things shows before 显示全部 (density N26).
    static let limit = 5

    let paths: [MeshObject]
    /// The rows of `MeshModel.bidirectional` for the bidirectional paths among `paths`.
    var bidirectional: [MeshObject] = []
    var showsAll = false
    var busy = false
    /// False while the engine does not run `mesh_set_paths`: the list stays, without 编辑 and 移除.
    var editable = true
    /// A device-managed network: the rows are shown without selecting, editing or removing.
    var readOnly = false
    @Binding var selection: String?
    let remove: (String) -> Void
    @State private var sortOrder: [KeyPathComparator<MacMeshPathLine>] = []
    @AppStorage(MacMeshColumns.pathsKey) private var storedColumns = ""

    private var shown: [MacMeshPathLine] {
        let all = paths.map { MacMeshPathLine(path: $0, bidirectional: MeshBidirectionalLines.find($0.string("id"), in: bidirectional)) }
        let sorted = sortOrder.isEmpty ? all : all.sorted(using: sortOrder)
        return showsAll ? sorted : Array(sorted.prefix(Self.limit))
    }

    var body: some View {
        let lines = shown
        Table(of: MacMeshPathLine.self, selection: readOnly ? .constant(nil) : $selection, sortOrder: $sortOrder,
              columnCustomization: MacMeshColumns.customization($storedColumns)) {
            TableColumn("目标", value: \MacMeshPathLine.target) { line in
                TableCellContent(identifier: "row-path-\(line.id)") {
                    HStack(alignment: .center, spacing: BrandSpacing.xs) {
                        MeshStateDot(state: line.dot)
                        // The middle goes when the column is narrow, like the route's, so the prefix length stays.
                        MacMeshValueCell(value: line.target, truncation: .middle)
                            .accessibilityIdentifier("cell-mesh-custom-path-target-\(line.id)")
                    }
                    .accessibilityElement(children: .contain)
                    .accessibilityLabel(Text(verbatim: line.target))
                }
            }
            .width(min: 144, ideal: 144, max: 176)
            .customizationID("target")
            .disabledCustomizationBehavior(.visibility)
            TableColumn("路径", value: \MacMeshPathLine.route) { line in
                TableCellContent(identifier: "cell-mesh-custom-path-via-\(line.id)") {
                    MacMeshValueCell(value: line.route, truncation: .middle)
                }
            }
            .width(min: 80, ideal: 320)
            .customizationID("route")
            TableColumn("状态", value: \MacMeshPathLine.status) { line in
                TableCellContent(identifier: "cell-mesh-custom-path-state-\(line.id)") {
                    MacMeshValueCell(value: line.status, help: line.hint.map { line.status + "\n" + $0 })
                }
            }
            .width(min: 80, ideal: 120, max: 200)
            .customizationID("state")
        } rows: {
            ForEach(lines) { line in
                TableRow(line)
            }
        }
        .macFirstColumnStretches()
        .tableStyle(.inset(alternatesRowBackgrounds: false))
        .scrollDisabled(true)
        .scrollContentBackground(.hidden)
        .frame(height: 32 + 28 * CGFloat(max(lines.count, 1)))
        .contextMenu(forSelectionType: String.self) { ids in
            if editable, !readOnly, let id = ids.first, ids.count == 1 {
                Button("编辑") {
                    selection = id
                }
                Divider()
                Button("移除", role: .destructive) {
                    remove(id)
                }
                .disabled(busy)
            }
        }
        .onDeleteCommand {
            if editable, !readOnly, let selection, !busy {
                remove(selection)
            }
        }
        .accessibilityLabel(Text("自定义路径"))
        .accessibilityIdentifier("list-paths")
    }
}
