#if os(iOS)
import Foundation
import NetworkCoreBridge
import NetworkCorePhoneLink

extension PhoneLinkController {
    /// The app's controller. Screenshots and UI tests (`-AnixOpsDemo YES`, debug builds) get one that keeps its
    /// settings apart, has no Keychain and a made-up library that opens no socket; the app gives it no host either, so
    /// it never listens. It asks only when the launch asks for the confirmation (`loadDemoState`).
    static func forApp() -> PhoneLinkController {
        #if DEBUG
        let suite = "net.anixops.demo.phone-link"
        if TunnelController.isDemo, let defaults = UserDefaults(suiteName: suite) {
            // Every launch starts with everything off.
            defaults.removePersistentDomain(forName: suite)
            // The log is read when the controller is made.
            if PhoneLinkDemoState.launch != nil {
                DemoPhoneLink.log.save(to: defaults)
            }
            return PhoneLinkController(library: DemoPhoneLink(), secrets: DemoPhoneLink(), defaults: defaults)
        }
        #endif
        return PhoneLinkController()
    }
}

#if DEBUG
/// The states of the page and of the confirmation the UI tests audit: `-AnixOpsDemoPhoneLink paired|pairing|confirm|log`
/// (debug builds only). Without it everything is off and nothing is paired.
private enum PhoneLinkDemoState: String {
    /// Two paired computers, reading and actions allowed, requests in the log.
    case paired
    /// The same, and a third computer waits to be confirmed.
    case pairing
    /// The same as `paired`, and a computer asks for an action.
    case confirm
    /// The same as `paired`; the page opens the access log.
    case log

    static var launch: PhoneLinkDemoState? {
        UserDefaults.standard.string(forKey: "AnixOpsDemoPhoneLink").flatMap(PhoneLinkDemoState.init(rawValue:))
    }
}

extension PhoneLinkController {
    /// Puts the demo controller (`forApp`) into the state the launch asks for, the way the user would get there.
    /// Nothing listens: the demo attaches no host and its library opens nothing.
    func loadDemoState() async {
        guard TunnelController.isDemo, let state = PhoneLinkDemoState.launch else {
            return
        }
        for code in DemoPhoneLink.pairedCodes {
            guard let computer = await pairDemo(code) else {
                return
            }
            try? confirmPairing(computer.id)
        }
        setEnabled(true)
        setAccess(AgentAccess(read: true, act: true, content: .headers))
        switch state {
        case .paired, .log:
            break
        case .pairing:
            _ = await pairDemo(DemoPhoneLink.pendingCode)
        case .confirm:
            await confirmations.askForDemo(
                computerName: DemoPhoneLink.computers[0].name,
                action: .selectNode(node: "Tokyo 01", group: "AnixOps")
            )
        }
    }

    /// Pairing is refused until the scene is active, which may be after the root view's task starts.
    private func pairDemo(_ code: String) async -> PhoneLinkComputer? {
        for _ in 0..<300 {
            do {
                return try await pair(code: code, name: "iPhone")
            } catch PhoneLinkError.notActive {
                try? await Task.sleep(for: .milliseconds(100))
            } catch {
                return nil
            }
        }
        return nil
    }
}

/// Stands in for the Rust library and the Keychain in the demo. It opens no socket: `join` answers made-up computers,
/// `start` only names a port, and nothing else does anything.
private struct DemoPhoneLink: PhoneLinkLibrary, PhoneLinkSecretStore {
    static let computers = [
        PhoneLinkComputer(id: "q3Zt8mV1aXcD5nRb7kLp", name: "MacBook Pro"),
        PhoneLinkComputer(id: "Hf9sW2eJ6uYg4TqNc0Ma", name: "Studio PC"),
        PhoneLinkComputer(id: "B7xKd1oP5vSi8QzEr3Lw", name: "ThinkPad"),
    ]
    static let pairedCodes = ["anxpair1:0", "anxpair1:1"]
    static let pendingCode = "anxpair1:2"

    /// Made-up requests, one of each outcome.
    static var log: AgentAccessLog {
        let requests: [(String, AgentAccessLog.Outcome)] = [
            ("status", .allowed), ("select_node", .denied), ("connect", .granted), ("set_mode", .noAnswer),
            ("set_capture", .refused),
        ]
        var log = AgentAccessLog()
        for (index, request) in requests.enumerated() {
            let computer = computers[index % 2]
            log.append(AgentAccessLog.Entry(
                at: TunnelController.demoClock.addingTimeInterval(TimeInterval(index - requests.count) * 60),
                call: request.0,
                outcome: request.1,
                computer: computer.name,
                computerID: computer.id
            ))
        }
        return log
    }

    private var refusal: PhoneLinkError { .library("demo") }

    func identity() throws -> String? { "demo" }
    func saveIdentity(_ identity: String) throws { throw refusal }
    func generateIdentity() throws -> String { throw refusal }
    func join(identity: String, code: String, name: String, port: UInt16) throws -> PhoneLinkComputer {
        guard let index = (Self.pairedCodes + [Self.pendingCode]).firstIndex(of: code) else {
            throw refusal
        }
        return Self.computers[index]
    }
    func start(identity: String, port: UInt16, paired: [String]) throws -> PhoneLinkListener {
        PhoneLinkListener(handle: 0, port: 1)
    }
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
