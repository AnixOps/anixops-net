import Foundation
import NetworkCoreBridge
import NetworkCoreRuntimeC

/// The delay test: an HTTP request to a test URL through the node's own protocol, timed to the
/// first line of the response (crates/engine-embedded `networkcore_ios_measure_delay`). It runs in the app, so it works
/// while the tunnel is down and never goes through the tunnel.
enum NodeDelayFFI {
    /// A widely used delay-test URL that answers 204 with no body.
    static let testURL = "http://www.gstatic.com/generate_204"
    static let timeoutMillis: UInt32 = 5000

    /// Runs `measure` on a dispatch queue, so the blocking call never holds a Swift concurrency thread. `url` is the
    /// address to time; the default is the delay-test URL.
    static func measureOffPool(_ node: NativeImportReport.Node, profileID: String, url: String = testURL) async -> NodeLatency {
        await measureOffPool(outbound: node.outbound, profileID: profileID, url: url)
    }

    /// The same for an outbound entry that is not a saved node, such as the direct one.
    static func measureOffPool(outbound: [String: JSONValue], profileID: String, url: String = testURL) async -> NodeLatency {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .utility).async {
                continuation.resume(returning: measure(outbound: outbound, profileID: profileID, url: url))
            }
        }
    }

    /// Blocks the calling thread for up to `timeoutMillis`.
    static func measure(_ node: NativeImportReport.Node, profileID: String) -> NodeLatency {
        measure(outbound: node.outbound, profileID: profileID, url: testURL)
    }

    /// Blocks the calling thread for up to `timeoutMillis`.
    static func measure(outbound: [String: JSONValue], profileID: String, url: String) -> NodeLatency {
        guard let config = envelope(outbound: outbound, profileID: profileID) else {
            return .unsupported
        }
        var millis: UInt32 = 0
        let configBytes = Array(config)
        let urlBytes = Array(url.utf8)
        let code = configBytes.withUnsafeBufferPointer { configBuffer in
            urlBytes.withUnsafeBufferPointer { urlBuffer in
                networkcore_ios_measure_delay(
                    configBuffer.baseAddress, configBuffer.count,
                    urlBuffer.baseAddress, urlBuffer.count,
                    timeoutMillis, &millis
                )
            }
        }
        switch code {
        case NETWORKCORE_IOS_OK:
            return .millis(Int(millis))
        case NETWORKCORE_IOS_ERR_DELAY_TIMEOUT:
            return .timeout
        case NETWORKCORE_IOS_ERR_CONFIG_REJECTED, NETWORKCORE_IOS_ERR_SCHEMA_MISMATCH:
            // WireGuard and other packet-level outbounds cannot carry a single HTTP request.
            return .unsupported
        default:
            return .failed
        }
    }

    /// The outbound that connects straight to the destination, for timing a site around the proxy.
    static var directOutbound: [String: JSONValue] {
        [
            "type": .string(TunnelProfile.directOutboundType),
            "server": .string("127.0.0.1"),
            "port": .int(1),
        ]
    }

    private struct Envelope: Encodable {
        let schemaVersion: Int
        let profileID: String
        let outbound: [String: JSONValue]

        enum CodingKeys: String, CodingKey {
            case schemaVersion = "schema_version"
            case profileID = "profile_id"
            case outbound
        }
    }

    /// The engine envelope of one node, as delay tests and checkups send it.
    static func envelope(for node: NativeImportReport.Node, profileID: String) -> Data? {
        envelope(outbound: node.outbound, profileID: profileID)
    }

    static func envelope(outbound: [String: JSONValue], profileID: String) -> Data? {
        try? JSONEncoder().encode(
            Envelope(schemaVersion: EmbeddedRuntimeConfig.schemaVersion, profileID: profileID, outbound: outbound)
        )
    }
}
