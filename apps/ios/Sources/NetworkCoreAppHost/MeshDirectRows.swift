import NetworkCoreBridge
import SwiftUI

/// The 直连 and 原因 rows of a member's 当前路径 (`members[].direct`, docs/mesh-ui.md, 直连与中转). Nothing when the
/// snapshot has no `direct` for the member (an older kernel) or a state this version does not know.
struct MeshDirectRows: View {
    let member: MeshObject
    @Environment(\.brand) private var brand

    var body: some View {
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
    }
}

/// This device's NAT type (`self.nat.type`), when the kernel gives a known one.
struct MeshNatRow: View {
    let own: MeshObject
    @Environment(\.brand) private var brand

    var body: some View {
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
    }
}
