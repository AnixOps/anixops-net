import NetworkCoreBridge
import SwiftUI

/// 本机 on the Mac (docs/mesh-ui.md, 本机; kernel 0.4): the identity with the region and its change request, the
/// roles, the subnets this device advertises with the local networks found as suggestions, and how it runs. The
/// roles and the subnets are left out while the snapshot has none of their fields. The same sections as the
/// desktop client's 本机 page (`MeshPage.tsx`).
struct MeshOwnSections: View {
    var tunnel: TunnelController
    var model: MeshModel
    /// Opens the region request sheet on a target region (nil: the first one).
    let requestRegion: (String?) -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        if let own = model.own {
            identity(own)
            region(own)
            roles(own)
            #if os(macOS)
            // iOS is an access node: no waypoint setting there.
            MeshWaypointSections(tunnel: tunnel, model: model)
            #endif
            advertising(own)
            running(own)
        } else {
            Section {
                Text("加入网络后显示本机身份。")
                    .font(.meshSecondary(.subheadline))
                    .foregroundStyle(brand.text2)
                    .listRowBackground(brand.surface)
            }
        }
    }

    // MARK: Identity and region

    /// 身份: name, internal domain and virtual address (both copyable), in this order.
    private func identity(_ own: MeshObject) -> some View {
        Section {
            if let name = own.string("name") {
                GeoLabeledContent("名称") {
                    Text(name).foregroundStyle(brand.text2).geometryValue()
                }
                .listRowBackground(brand.surface)
                .accessibilityIdentifier("row-name")
            }
            if let domain = own.string("domain") {
                MeshCopyRow(title: "内网域名", value: domain, identifier: "row-domain")
            }
            if let address = own.string("address") {
                MeshCopyRow(title: "虚拟地址", value: address, identifier: "row-address")
            }
        } header: {
            Text("身份")
                .brandChromeText()
        }
    }

    /// 地区: the current region and its basis, then the request row (status, reason, 申请变更, 撤回申请).
    @ViewBuilder
    private func region(_ own: MeshObject) -> some View {
        if let code = own.string("region") {
            Section {
                GeoLabeledContent("当前地区") {
                    Text(model.regionLine(own, code: code))
                        .foregroundStyle(brand.text2)
                        .geometryValue()
                }
                .listRowBackground(brand.surface)
                .accessibilityIdentifier("row-region")
                MeshRegionRows(tunnel: tunnel, model: model, request: requestRegion)
            } header: {
                Text("地区")
                    .brandChromeText()
            }
        }
    }

    // MARK: Roles

    @ViewBuilder
    private func roles(_ own: MeshObject) -> some View {
        // A switch is shown only when the engine says it runs the command (`capabilities.mesh_commands`). The relay
        // switch is a Mac's alone: `canSetRelay` is false for a phone and for an access node (`MeshRelay`).
        #if os(macOS)
        let relay = model.region.bool("canSetRelay") ? own.raw["relay"] as? Bool : nil
        #else
        let relay: Bool? = nil
        #endif
        let host = model.region.bool("canSetHostMode") ? own.raw["hostMode"] as? Bool : nil
        if relay != nil || host != nil {
            Section {
                if let relay {
                    relayToggle(relay)
                        .disabled(model.busy)
                        .listRowBackground(brand.surface)
                }
                if let host {
                    hostModeToggle(host)
                        .disabled(model.busy)
                        .listRowBackground(brand.surface)
                }
            } header: {
                Text("角色")
                    .brandChromeText()
            }
        }
    }

    /// The relay switch. On the Mac one row of the grouped form with the text block (title and hint, both marked) and
    /// the switch centred on the row's middle; the phone's native toggle with its label.
    @ViewBuilder
    private func relayToggle(_ relay: Bool) -> some View {
        let isOn = Binding(
            get: { relay },
            set: { (value: Bool) in
                Task {
                    await model.setRelay(value, tunnel: tunnel)
                }
            }
        )
        #if os(macOS)
        HStack(alignment: .center, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text("为其他成员转发")
                    .fontWeight(.regular)
                    .uiGeometry(role: .text, name: "key", style: .body)
                Text("开启后，本机可为同一组网中无法直连的成员中转流量，会占用本机带宽。")
                    .font(.meshSecondary(.subheadline))
                    .foregroundStyle(brand.text2)
                    .uiGeometry(role: .text, name: "hint", style: .subheadline)
            }
            Spacer(minLength: 8)
            Toggle("", isOn: isOn)
                .toggleStyle(.switch)
                .accessibilityLabel("为其他成员转发")
                .accessibilityIdentifier("mesh-relay")
        }
        #else
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text("为其他成员转发")
                Text("开启后，本机可为同一组网中无法直连的成员中转流量，会占用本机带宽。")
                    .font(.meshSecondary(.subheadline))
                    .foregroundStyle(brand.text2)
            }
        }
        .accessibilityIdentifier("mesh-relay")
        #endif
    }

    /// The host-mode switch: on the Mac a row of the grouped form with the label (the marked text) and the switch
    /// both centred on the row's middle; the phone's native labelled switch.
    @ViewBuilder
    private func hostModeToggle(_ host: Bool) -> some View {
        let isOn = Binding(
            get: { host },
            set: { (value: Bool) in
                Task {
                    await model.setHostMode(value, tunnel: tunnel)
                }
            }
        )
        #if os(macOS)
        HStack(alignment: .center, spacing: 8) {
            Text("宿主模式")
                .fontWeight(.regular)
                .uiGeometry(role: .text, name: "key", style: .body)
            Spacer(minLength: 8)
            Toggle("", isOn: isOn)
                .toggleStyle(.switch)
                .accessibilityLabel("宿主模式")
                .accessibilityIdentifier("mesh-host-mode")
        }
        #else
        Toggle("宿主模式", isOn: isOn)
            .accessibilityIdentifier("mesh-host-mode")
        #endif
    }

    // MARK: Advertised subnets

    /// The CIDR of an `advertised` entry, which the kernel may give as a string or as `{ cidr }`.
    private func advertisedRanges(_ own: MeshObject) -> [String] {
        own.values("advertised").compactMap { entry in
            (entry as? String) ?? (entry as? [String: Any])?["cidr"] as? String
        }
    }

    @ViewBuilder
    private func advertising(_ own: MeshObject) -> some View {
        if own.raw["advertised"] != nil || own.raw["suggestedSubnets"] != nil {
            let ranges = advertisedRanges(own)
            let canAdvertise = model.region.bool("canAdvertise")
            // Without the commands the advertised ranges are listed, with no 通告 or 停止通告 and no suggestions.
            let suggested = canAdvertise
                ? own.objects("suggestedSubnets").filter { !ranges.contains($0.string("cidr") ?? "") }
                : []
            Section {
                if ranges.isEmpty, suggested.isEmpty {
                    Text("暂无通告子网")
                        .font(.meshSecondary(.subheadline))
                        .foregroundStyle(brand.text2)
                        .listRowBackground(brand.surface)
                }
                ForEach(ranges, id: \.self) { cidr in
                    subnetRow(cidr, hint: nil) {
                        if canAdvertise {
                            Button("停止通告") {
                                Task {
                                    await model.withdraw(cidr, tunnel: tunnel)
                                }
                            }
                            .disabled(model.busy)
                        }
                    }
                }
                ForEach(suggested, id: \.id) { item in
                    let cidr = item.string("cidr") ?? ""
                    subnetRow(cidr, hint: suggestionHint(item)) {
                        // A public range cannot be advertised.
                        if !item.bool("public") {
                            Button("通告") {
                                Task {
                                    await model.advertise(cidr, tunnel: tunnel)
                                }
                            }
                            .disabled(model.busy)
                        }
                    }
                }
            } header: {
                Text("通告子网")
                    .brandChromeText()
            }
        }
    }

    private func suggestionHint(_ item: MeshObject) -> String {
        if item.bool("public") {
            return String(localized: "公网网段，不可通告")
        }
        if let name = item.string("interface") {
            return String(localized: "建议 · \(name)")
        }
        return String(localized: "建议")
    }

    /// One line: the range in monospaced digits at the row's size, the hint after it, the action trailing; all
    /// centred on one line, with the row's own symmetric padding.
    private func subnetRow(_ cidr: String, hint: String?, @ViewBuilder action: () -> some View) -> some View {
        HStack(alignment: .center, spacing: 8) {
            Text(cidr)
                .monospaced()
                .foregroundStyle(brand.text)
                .uiGeometry(role: .text, name: "key", style: .body)
            if let hint {
                Text(hint)
                    .foregroundStyle(brand.text2)
                    .uiGeometry(role: .text, name: "note", style: .body)
            }
            Spacer(minLength: 8)
            action()
                .modifier(MeshActionButtons())
                .geometryButton()
        }
        .listRowBackground(brand.surface)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("row-subnet-\(cidr)")
    }

    // MARK: Running

    @ViewBuilder
    private func running(_ own: MeshObject) -> some View {
        let listen = own.objects("listen")
            .compactMap { entry -> String? in
                guard let transport = entry.string("transport"), let port = entry.int("port") else {
                    return nil
                }
                return "\(transport.uppercased()) \(port)"
            }
            .joined(separator: " · ")
        let forwarding = MeshText.ipForwarding(own.string("ipForwarding"))
        let backbone = own.object("backbone")
        if !listen.isEmpty || forwarding != nil || backbone != nil {
            Section {
                if !listen.isEmpty {
                    GeoLabeledContent("监听端口") {
                        Text(listen)
                            .monospaced()
                            .foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                }
                if let forwarding {
                    GeoLabeledContent("系统 IP 转发") {
                        Text(forwarding).foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                }
                if let backbone {
                    GeoLabeledContent("骨干") {
                        Text(backboneText(backbone))
                            .foregroundStyle(brand.text2)
                    }
                    .listRowBackground(brand.surface)
                    .accessibilityIdentifier("mesh-backbone")
                }
            } header: {
                Text("运行")
                    .brandChromeText()
            }
        }
    }

    /// 已连通 3/4 · 部分中断; the state alone when the kernel gives no link counts.
    private func backboneText(_ backbone: MeshObject) -> String {
        let state = MeshText.backbone(backbone.string("state"))
        guard let up = backbone.int("linksUp"), let total = backbone.int("linksTotal") else {
            return state
        }
        return "\(String(localized: "已连通 \(up)/\(total)")) · \(state)"
    }
}
