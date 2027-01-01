import Foundation

/// How much capture keeps of each direction of a connection (`set_capture`'s `max_connection_bytes`). The choice is
/// kept on the device and sent every time capture is turned on; the engine itself starts at 64 KiB.
public enum CaptureLimit {
    public static let defaultBytes = 64 * 1024
    static let defaultsKey = "capture.maxConnectionBytes"

    /// The choices. The iOS tunnel extension has little memory, so the engine takes at most 1 MiB there.
    public static var options: [Int] {
        #if os(iOS)
        return [64 * 1024, 256 * 1024, 1024 * 1024]
        #else
        return [64 * 1024, 256 * 1024, 1024 * 1024, 4 * 1024 * 1024]
        #endif
    }

    /// The saved choice, or the default when there is none or it is not one of `options`.
    public static func saved(in defaults: UserDefaults = .standard) -> Int {
        let value = defaults.integer(forKey: defaultsKey)
        return options.contains(value) ? value : defaultBytes
    }

    public static func save(_ bytes: Int, in defaults: UserDefaults = .standard) {
        defaults.set(bytes, forKey: defaultsKey)
    }

    public static func label(_ bytes: Int) -> String {
        bytes >= 1024 * 1024 ? "\(bytes / (1024 * 1024)) MiB" : "\(bytes / 1024) KiB"
    }
}
