import Foundation
import NetworkCoreBridge
import NetworkCoreRuntimeC

extension PacketTunnelProvider {
    /// Where a mesh network that picks its own address keeps it between starts: a folder in the extension's own
    /// Application Support (only the extension runs the engine), closed to everyone else (mode 0700, which the engine
    /// requires) and left out of backups, so a restored device does not reuse an address a peer now holds. Nil when it
    /// cannot be made: the network then has no address of its own.
    static func meshStatePath() -> String? {
        guard var url = try? FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("mesh-state", isDirectory: true)
        else {
            return nil
        }
        do {
            try FileManager.default.createDirectory(
                at: url, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700]
            )
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: url.path)
        } catch {
            return nil
        }
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)
        return url.path
    }
}

/// Asks the engine this extension links what it can do, before the tunnel's own engine exists, so the config of a
/// start can follow it (`MeshSupport.listsAutoAddress`). The same question as the app's `EngineCapabilities`: an
/// engine built with the release gate's `allow_mesh`, never started and holding no outbound but `direct`.
enum EngineProbe {
    /// The engine's answer to `MeshSupport.capabilitiesRequest`; nil when it could not be asked.
    static func capabilities() -> Data? {
        let envelope: [String: Any] = EmbeddedRuntimeConfig.withAllowMesh([
            "schema_version": EmbeddedRuntimeConfig.schemaVersion,
            "profile_id": "capabilities-probe",
            "outbound": ["type": "direct"],
        ])
        guard let config = try? JSONSerialization.data(withJSONObject: envelope) else {
            return nil
        }
        var handle: OpaquePointer?
        let created = config.withUnsafeBytes { raw -> Int32 in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else {
                return NetworkCoreRuntimeFFI.Code.invalidArgument
            }
            return networkcore_ios_runtime_init(base, raw.count, &handle)
        }
        guard created == NetworkCoreRuntimeFFI.Code.ok, let handle else {
            return nil
        }
        defer { networkcore_ios_runtime_free_handle(handle) }
        var buffer = NetworkCoreBuffer(ptr: nil, len: 0, cap: 0)
        let code = MeshSupport.capabilitiesRequest.withUnsafeBytes { (input: UnsafeRawBufferPointer) -> Int32 in
            networkcore_ios_runtime_control(
                handle, input.bindMemory(to: UInt8.self).baseAddress, input.count, &buffer
            )
        }
        defer { networkcore_ios_runtime_free_buffer(buffer) }
        guard code == NetworkCoreRuntimeFFI.Code.ok else {
            return nil
        }
        return buffer.ptr.map { Data(bytes: $0, count: buffer.len) }
    }
}
