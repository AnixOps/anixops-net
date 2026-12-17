import Foundation
import NetworkCoreBridge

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
