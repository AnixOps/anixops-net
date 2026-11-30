import SwiftUI
import NetworkCoreBridge

/// The pages 组网 opens into, listed under it in the sidebar like a mailbox's folders (docs/mesh-ui.md, 桌面端).
/// 概览 is the page 组网 itself opens; 本机 is there only while the kernel 0.4 parts are shown.
enum MacMeshSection: String, CaseIterable, Identifiable, Hashable {
    case overview
    case members
    case subnets
    case paths
    case own

    var id: String { rawValue }

    /// The sub-pages in the sidebar's order. 本机 needs the 0.4 gate (`MeshSupport.showsV04`).
    @MainActor
    static func children() -> [MacMeshSection] {
        [.overview, .members, .subnets, .paths] + (MeshSupport.showsV04 ? [.own] : [])
    }

    var title: LocalizedStringKey {
        switch self {
        case .overview:
            return "概览"
        case .members:
            return "成员"
        case .subnets:
            return "子网"
        case .paths:
            return "路径"
        case .own:
            return "本机"
        }
    }

    /// The sidebar symbol, as the children of 代理 and 规则 have one.
    var systemImage: String {
        switch self {
        case .overview:
            return "square.grid.2x2"
        case .members:
            return "person.2"
        case .subnets:
            return "network"
        case .paths:
            return "arrow.triangle.branch"
        case .own:
            return "laptopcomputer"
        }
    }

    /// The name as text, for the command palette.
    var name: String {
        switch self {
        case .overview:
            return String(localized: "概览")
        case .members:
            return String(localized: "成员")
        case .subnets:
            return String(localized: "子网")
        case .paths:
            return String(localized: "路径")
        case .own:
            return String(localized: "本机")
        }
    }

    /// The sidebar row's accessibility identifier, `sidebar-mesh-overview` and so on.
    var sidebarIdentifier: String {
        "sidebar-mesh-\(rawValue)"
    }

    /// The segment of the shared mesh page this page shows.
    var segment: MeshPage.Segment {
        switch self {
        case .overview:
            return .overview
        case .members:
            return .members
        case .subnets:
            return .subnets
        case .paths:
            return .paths
        case .own:
            return .own
        }
    }

    /// The page CI screenshots open (`-AnixOpsMesh members`, debug builds only); `region` is the members with the
    /// region request sheet over them, `path-add` the paths with the sheet of a new path, `network` the overview with
    /// the sheet of a new network. Anything else opens the overview.
    static var launch: MacMeshSection {
        #if DEBUG
        let value = UserDefaults.standard.string(forKey: "AnixOpsMesh") ?? ""
        switch value {
        case "region":
            return .members
        case "path-add":
            return .paths
        default:
            return MacMeshSection(rawValue: value) ?? .overview
        }
        #else
        .overview
        #endif
    }
}

/// 组网 on the Mac (docs/mesh-ui.md): the page the sidebar's child rows choose, in the window's detail column.
/// 概览 is the connection card, the regions, the notices and the members with the lowest latency; 成员, 子网 and
/// 路径 are the lists of the shared mesh page (成员 and 子网 as tables, `MacMeshTables`); 本机 (kernel 0.4) is this Mac's identity, region, roles, advertised
/// subnets and how it runs. The 更多 menu is on every page, the search field on the lists.
struct MacMeshPage: View {
    var tunnel: TunnelController
    @ObservedObject var state: MacAppState
    @State private var model = MeshModel()

    /// The page on screen: 本机 falls back to the overview while the 0.4 parts are off.
    private var current: MacMeshSection {
        state.meshSection == .own && !MeshSupport.showsV04 ? .overview : state.meshSection
    }

    var body: some View {
        // No stack of its own: the window's detail already has one, and the search field of the lists (成员, 子网)
        // only shows in the toolbar of the stack it is attached under.
        MeshPage(
            tunnel: tunnel,
            model: model,
            showsOwn: true,
            fixed: current.segment,
            overview: { addNetwork in
                AnyView(
                    MacMeshOverview(
                        tunnel: tunnel,
                        model: model,
                        addNetwork: addNetwork,
                        show: { state.meshSection = $0 }
                    )
                )
            },
            subtitle: current.title,
            membersTable: { answer in
                AnyView(MacMeshMembers(answer: answer, tunnel: tunnel, model: model))
            },
            subnetsTable: { answer, filtered in
                AnyView(MacMeshSubnets(answer: answer, filtered: filtered, tunnel: tunnel, model: model))
            },
            tableColumnsKeys: { segment in
                switch segment {
                case .members:
                    return [MacMeshColumns.membersKey]
                case .subnets:
                    return [MacMeshColumns.subnetsKey]
                case .paths:
                    return [MacMeshColumns.linksKey, MacMeshColumns.pathsKey]
                default:
                    return []
                }
            },
            pathsPage: { addPath in
                AnyView(MacMeshPaths(tunnel: tunnel, model: model, addPath: addPath))
            }
        )
    }
}
