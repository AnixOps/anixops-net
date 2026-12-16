import NetworkCoreBridge
import SwiftUI

/// The sort, filter and group menu of the member list.
struct MeshMemberMenu: View {
    @Binding var groupBy: String
    @Binding var filter: String
    @Binding var sort: String

    var body: some View {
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
}

/// The 监测节点 group at the end of the member list (docs/mesh-ui.md): the online monitoring service's short-lived
/// instances, folded by default with the count in the header. `monitors` is `MeshView.members`' answer
/// (`{ count, matched, open, rows }`); the shared rules leave them out of every count.
struct MeshMonitorSection: View {
    let monitors: MeshObject
    let open: Bool
    let toggle: () -> Void
    let showDetail: (String) -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        Section {
            if open {
                ForEach(Array(monitors.objects("rows").enumerated()), id: \.element.id) { _, row in
                    MeshMemberRow(row: row, showDetail: showDetail)
                        .listRowBackground(brand.surface)
                }
            }
        } header: {
            Button(action: toggle) {
                HStack(spacing: 6) {
                    Image(systemName: open ? "chevron.down" : "chevron.right")
                        .font(.meshChevron(ios: .caption.weight(.bold), mac: .footnote.weight(.bold)))
                        .accessibilityHidden(true)
                    Text("监测节点")
                        .font(.footnote.weight(.semibold))
                    Text("\(monitors.int("count") ?? 0) 台")
                        .font(.footnote.monospacedDigit())
                    Spacer(minLength: 0)
                }
                .foregroundStyle(brand.text2)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("group-monitors")
            .accessibilityValue(open ? Text("已展开") : Text("已折叠"))
        }
    }
}
