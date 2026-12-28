import Foundation
import NetworkCoreBridge
import NetworkCoreView
import Observation
import SwiftUI

/// 扫描子网 (docs/mesh-ui.md, 子网内的设备). The scan and its safety rules are the shared layer's `scan.` commands
/// (crates/subnet-scan): it runs in this app, and its probes go into the tunnel of the network extension. The engine
/// is in the extension, so while a scan runs the app sends it the engine's status; without one the scan ends.
@MainActor
@Observable
final class MeshScanModel {
    /// The answer of `scan.answer`.
    private var snapshot = MeshObject(nil)
    @ObservationIgnored private var watching: Task<Void, Never>?

    /// The advertised subnets that may be scanned now.
    var scannable: [String] { snapshot.strings("scannable") }

    /// The named and the found devices, as the member list takes them.
    var devices: [Any] {
        MeshView.mergedDevices(named: snapshot.values("devices"), scanned: snapshot.values("scanned"))
    }

    var isScanning: Bool {
        snapshot.object("scans")?.raw.values.contains { MeshObject($0).string("state") == "scanning" } ?? false
    }

    /// The progress of a subnet's last scan, what it found or why it failed; nil before any scan.
    func note(_ subnet: String) -> String? {
        guard let scan = snapshot.object("scans")?.object(subnet) else { return nil }
        switch scan.string("state") {
        case "scanning":
            return String(localized: "正在扫描 \(scan.int("done") ?? 0)/\(scan.int("total") ?? 0)")
        case "done":
            let found = scan.int("found") ?? 0
            return found == 0
                ? String(localized: "未发现设备。部分设备不应答扫描。")
                : String(localized: "已发现 \(found) 台设备")
        default:
            return Self.failure(scan.string("error"))
        }
    }

    private static func failure(_ code: String?) -> String {
        switch code {
        case "busy": return String(localized: "另一项扫描正在进行。")
        case "icmp_unavailable": return String(localized: "系统不允许发送 ICMP 回显请求，无法扫描。")
        case "ipv6": return String(localized: "仅支持扫描 IPv4 子网。")
        case "local_overlap": return String(localized: "该子网与本机网络重叠，未经组网转发，无法扫描。")
        case "not_advertised": return String(localized: "当前组网中无成员通告该子网。")
        case "not_connected": return String(localized: "组网未连接，无法扫描。")
        case "not_private": return String(localized: "仅支持扫描私有地址子网。")
        case "not_routed": return String(localized: "本机没有经组网到达该子网的路由，无法扫描。")
        case "too_large": return String(localized: "仅支持扫描前缀长度不小于 /22 的子网。")
        default: return String(localized: "扫描失败。")
        }
    }

    /// The named and found devices behind one member's subnets: the device children the member list gives it.
    func devices(of member: String, status: [String: Any]?) -> [MeshObject] {
        let answer = MeshObject(MeshView.members(
            status: status, groupBy: "none", filter: "all", sort: "name", query: "", devices: devices
        ))
        let rows = answer.objects("groups").flatMap { $0.objects("rows") }
            + (answer.object("monitors")?.objects("rows") ?? [])
        let row = rows.first { $0.string("id") == member }
        return (row?.objects("children") ?? []).filter { $0.string("kind") == "device" }
    }

    /// Where the found devices are kept on this device, as the local rules are.
    private static var directory: String? {
        (try? LocalRules.defaultURL)?.deletingLastPathComponent().path
    }

    /// Reads how the scans stand and which devices are known, for the status shown.
    func refresh(status: [String: Any]?, named: [String: String]) {
        #if DEBUG
        // The demo has no tunnel to scan through, and its pages stay as they are.
        if TunnelController.isDemo {
            return
        }
        #endif
        guard let directory = Self.directory else { return }
        let devices = named.sorted { $0.key < $1.key }.map { ["address": $0.key, "name": $0.value] }
        let args: [String: Any] = [
            "dir": directory,
            "status": status.map { $0 as Any } ?? NSNull(),
            "named": devices,
        ]
        guard let answer = (try? ClientView.invoke("scan.answer", args)) as? [String: Any],
              !(answer as NSDictionary).isEqual(snapshot.raw as NSDictionary)
        else { return }
        snapshot = MeshObject(answer)
    }

    /// Starts a scan and follows it until none runs; it goes on when the page is left.
    func start(_ subnet: String, tunnel: TunnelController, status: [String: Any]?) {
        guard let directory = Self.directory, let status else { return }
        let args: [String: Any] = ["dir": directory, "subnet": subnet, "status": status]
        _ = try? ClientView.invoke("scan.start", args)
        refresh(status: status, named: tunnel.localRules.devices)
        watching?.cancel()
        // Holds the model until the scan ends: the Mac releases it with the page, and the scan needs its status.
        watching = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                let data = await tunnel.control(.meshStatus)
                guard !Task.isCancelled else { return }
                // A refusal is not a status.
                let status = data.flatMap { RuntimeControl.Refusal.from($0) == nil ? $0 : nil }
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]
                // One unanswered request does not end a scan; a tunnel that is gone does.
                if let status {
                    _ = try? ClientView.invoke("scan.status", ["status": status])
                } else if tunnel.vpnConnection != .connected {
                    _ = try? ClientView.invoke("scan.status", ["status": NSNull()])
                }
                refresh(status: status, named: tunnel.localRules.devices)
                if !isScanning {
                    return
                }
            }
        }
    }
}

extension MeshObject {
    /// A device row's list id.
    var meshAddress: String { string("address") ?? "" }
}

/// What a member row needs to offer 扫描子网 and 命名.
struct MeshScanContext {
    let tunnel: TunnelController
    let model: MeshModel
}

/// Under an advertised subnet: how its last scan stands and, while it may be scanned, 扫描子网.
struct MeshSubnetScanRow: View {
    let subnet: String
    let context: MeshScanContext
    @Environment(\.brand) private var brand

    var body: some View {
        let scan = context.model.scan
        let offered = scan.scannable.contains(subnet)
        let note = scan.note(subnet)
        if offered || note != nil {
            HStack(spacing: 8) {
                if let note {
                    Text(note)
                        .font(.meshSecondary(.footnote))
                        .foregroundStyle(brand.text2)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
                if offered {
                    Button("扫描子网") {
                        scan.start(subnet, tunnel: context.tunnel, status: context.model.status)
                    }
                    .font(.meshSecondary(.footnote.weight(.semibold)))
                    .buttonStyle(.borderless)
                    .disabled(scan.isScanning)
                    .accessibilityLabel(Text("扫描子网 \(subnet)"))
                }
            }
        }
    }
}

/// A device behind an advertised subnet, with 命名.
struct MeshDeviceRow: View {
    let child: MeshObject
    let context: MeshScanContext
    @Environment(\.brand) private var brand
    @State private var asking = false
    @State private var typed = ""
    @State private var failed = false

    var body: some View {
        let address = child.string("address") ?? ""
        let name = child.string("name") ?? address
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                MeshChildRow(child: child)
                Button("命名") {
                    // A name a scan found is not offered as the user's own, which would keep it for good.
                    typed = child.bool("named") ? child.string("name") ?? "" : ""
                    failed = false
                    asking = true
                }
                .font(.meshSecondary(.footnote.weight(.semibold)))
                .buttonStyle(.borderless)
                .accessibilityLabel(Text("命名 \(name)"))
            }
            if failed {
                Text("名称须为 1 到 64 个字符，且不含逗号。")
                    .font(.meshSecondary(.footnote))
                    .foregroundStyle(brand.danger)
            }
        }
        .alert(String(localized: "命名 \(address)"), isPresented: $asking) {
            TextField("名称", text: $typed)
            Button("取消", role: .cancel) {}
            Button("保存") {
                save(address, typed)
            }
        } message: {
            Text("名称仅保存在本机，并按地址生效（所有组网通用）。留空并保存即清除名称。")
        }
    }

    @MainActor
    private func save(_ address: String, _ name: String) {
        Task {
            failed = !(await context.tunnel.nameSubnetDevice(address, name: name))
            context.model.scan.refresh(status: context.model.status, named: context.tunnel.localRules.devices)
        }
    }
}
