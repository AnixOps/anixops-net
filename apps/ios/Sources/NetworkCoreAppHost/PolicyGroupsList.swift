#if os(iOS)
import NetworkCoreBridge
import SwiftUI

/// The subscription's policy groups, the 策略组 segment of the proxies page: what each group uses now, its members'
/// last delay, and the member the user picks.
struct PolicyGroupsList: View {
    var tunnel: TunnelController
    @Environment(\.brand) private var brand
    /// The running engine's groups by id: what each group uses now and its members' last delay.
    @State private var runtime: [String: RuntimeControl.Groups.Group] = [:]

    var body: some View {
        List {
            if let library = tunnel.library, let routing = library.routing, !routing.groups.isEmpty {
                groups(library, routing)
            } else {
                Section {
                    Text("当前节点没有策略组")
                        .brandChromeText()
                        .listRowBackground(brand.surface)
                }
            }
        }
        .scrollContentBackground(.hidden)
        .task(id: tunnel.connection) {
            while !Task.isCancelled, tunnel.connection == .connected {
                await loadRuntime()
                try? await Task.sleep(for: .seconds(5))
            }
            runtime = [:]
        }
    }

    private func groups(_ library: NodeLibrary, _ routing: NativeImportReport.Routing) -> some View {
        Section {
            ForEach(routing.groups) { group in
                groupRow(group, library: library, first: group.id == routing.groups.first?.id)
                    .wholePointHeight()
                    .listRowBackground(brand.surface)
            }
        } header: {
            Text("策略组 · \(routing.rules.count) 条规则")
                .wholePointHeight()
                .brandChromeText()
        } footer: {
            Text("色条为每个成员最近一次测得的延迟：绿色低于 120 ms，琥珀色低于 250 ms，橙色更慢，灰色无数据。")
                .wholePointHeight()
                .brandChromeText()
        }
        .disabled(tunnel.mode != .rule)
    }

    private func loadRuntime() async {
        if let answer = RuntimeControl.decode(RuntimeControl.Groups.self, from: await tunnel.control(.groups)) {
            runtime = Dictionary(answer.groups.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        }
    }

    private func groupRow(_ group: NativeImportReport.Routing.Group, library: NodeLibrary, first: Bool) -> some View {
        PolicyGroupCard(
            group: group,
            selected: library.selection(in: group),
            runtime: runtime[group.id],
            name: { name(of: $0, in: library) },
            select: { member in
                Task {
                    await tunnel.selectMember(member, inGroup: group.id)
                    await loadRuntime()
                }
            },
            switchIdentifier: first ? "proxies.groups" : nil
        )
    }

    private func name(of member: String, in library: NodeLibrary) -> String {
        switch member {
        case "DIRECT":
            return String(localized: "直连")
        case "REJECT":
            return String(localized: "拒绝")
        default:
            return library.displayName(ofMember: member)
        }
    }
}
#endif
