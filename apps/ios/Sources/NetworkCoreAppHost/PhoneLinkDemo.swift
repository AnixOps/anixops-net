#if os(iOS)
import Foundation
import NetworkCorePhoneLink

extension PhoneLinkController {
    /// The app's controller. Screenshots and UI tests (`-AnixOpsDemo YES`, debug builds) get one that keeps its
    /// settings apart, has no Keychain and a library that refuses every call, so it cannot open a socket; the app
    /// gives it no host either, so it never listens or asks.
    static func forApp() -> PhoneLinkController {
        #if DEBUG
        let suite = "net.anixops.demo.phone-link"
        if TunnelController.isDemo, let defaults = UserDefaults(suiteName: suite) {
            // Every launch starts with everything off.
            defaults.removePersistentDomain(forName: suite)
            return PhoneLinkController(library: DemoPhoneLink(), secrets: DemoPhoneLink(), defaults: defaults)
        }
        #endif
        return PhoneLinkController()
    }
}

#if DEBUG
/// Stands in for the Rust library and the Keychain in the demo.
private struct DemoPhoneLink: PhoneLinkLibrary, PhoneLinkSecretStore {
    private var refusal: PhoneLinkError { .library("demo") }

    func identity() throws -> String? { nil }
    func saveIdentity(_ identity: String) throws { throw refusal }
    func generateIdentity() throws -> String { throw refusal }
    func join(identity: String, code: String, name: String, port: UInt16) throws -> PhoneLinkComputer { throw refusal }
    func start(identity: String, port: UInt16, paired: [String]) throws -> PhoneLinkListener { throw refusal }
    func nextRequest(_ handle: UInt64, timeoutMillis: UInt32) throws -> PhoneLinkRequest? { throw refusal }
    func beginAction(_ handle: UInt64, request: UInt64) -> Bool { false }
    func reply(_ handle: UInt64, request: UInt64, with reply: PhoneLinkReply) throws { throw refusal }
    func setContent(_ handle: UInt64, level: String) throws { throw refusal }
    func setPaired(_ handle: UInt64, paired: [String]) throws { throw refusal }
    func disconnect(_ handle: UInt64, computer: String) throws { throw refusal }
    func stop(_ handle: UInt64) {}
}
#endif
#endif
