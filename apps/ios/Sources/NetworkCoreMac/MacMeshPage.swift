import SwiftUI

/// 组网 on the Mac (docs/mesh-ui.md): the same page as on iOS, in the window's detail column, with members, subnets
/// and paths, the network's 更多 menu and, with kernel 0.4, the Mac's own 本机 segment: identity with the region and
/// its change request, relay and host mode, the advertised subnets with the suggested ones, and how the node runs
/// (listen ports, IP forwarding, the backbone). The segment is hidden while the 0.4 gate is off
/// (`MeshSupport.v04Enabled`).
struct MacMeshPage: View {
    var tunnel: TunnelController
    @State private var model = MeshModel()

    var body: some View {
        NavigationStack {
            MeshPage(tunnel: tunnel, model: model, showsOwn: true)
        }
    }
}
