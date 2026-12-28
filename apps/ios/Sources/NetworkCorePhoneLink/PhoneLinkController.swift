import Foundation
import NetworkCoreBridge
import Observation

/// The app's scene phase, without SwiftUI.
public enum PhoneLinkPhase: Equatable, Sendable {
    case active
    /// In front but not receiving input: the listener stays, nothing is asked or paired.
    case inactive
    case background
}

/// AI tools on a paired computer (docs/mcp-mobile.md), the iPhone's side: pairing, when the app listens, and the gate
/// every request of a computer passes (`PhoneLinkController+Requests.swift`), with the same permissions as on the
/// other platforms (`crates/client-core/src/client/{phone,agent}.rs`).
///
/// The app listens only while the switch is on, a computer is paired, the client is connected and the app is not in
/// the background. It runs in the app process; no extension links this module.
@MainActor
@Observable
public final class PhoneLinkController {
    /// How long a computer that answered waits for the user to confirm it.
    static let pendingLifetime: TimeInterval = 5 * 60

    public private(set) var enabled: Bool
    public private(set) var computers: [PhoneLinkComputer]
    /// The read and act switches and the content level; all off until the user turns them on.
    public private(set) var access: AgentAccess
    /// Where the app listens now; nil while it does not.
    public private(set) var listeningPort: UInt16?
    /// Why the app does not listen although it should.
    public private(set) var listenError: String?
    /// The computer that answered a pairing and waits to be confirmed.
    public private(set) var pending: PhoneLinkComputer?
    /// The last requests of computers and what came of them.
    public internal(set) var log: AgentAccessLog
    public let confirmations = PhoneLinkConfirmations()

    let library: PhoneLinkLibrary
    private let secrets: PhoneLinkSecretStore
    let defaults: UserDefaults
    private let settings: PhoneLinkSettings
    @ObservationIgnored weak var host: PhoneLinkHost?
    @ObservationIgnored private(set) var phase = PhoneLinkPhase.background
    @ObservationIgnored private(set) var listener: PhoneLinkListener?
    @ObservationIgnored private var requests: Task<Void, Never>?
    /// Every start and stop of the listener, one after the other.
    @ObservationIgnored private var lifecycle: Task<Void, Never>?
    @ObservationIgnored private var pendingSince = Date.distantPast
    /// Actions of paired computers being taken now: an action that disconnects must not close the link before its
    /// answer is sent.
    @ObservationIgnored var acting = 0
    /// 15-minute grants, by computer and kind of action.
    @ObservationIgnored var grants = AgentGrants()
    /// Counts the revocations: a confirmation asked before one grants nothing.
    @ObservationIgnored var revocations = 0
    /// How long after a failed first call the pairing is tried again.
    @ObservationIgnored var retryDelay: Duration = .seconds(1)

    public init(
        library: PhoneLinkLibrary = PhoneLinkFFI(),
        secrets: PhoneLinkSecretStore = PhoneLinkKeychain(),
        defaults: UserDefaults = .standard
    ) {
        self.library = library
        self.secrets = secrets
        self.defaults = defaults
        let settings = PhoneLinkSettings(defaults: defaults)
        self.settings = settings
        enabled = settings.enabled
        computers = settings.computers
        access = AgentAccess.load(from: defaults)
        log = AgentAccessLog.load(from: defaults)
    }

    // MARK: The app's state

    /// Gives the controller the running app; before that nothing listens.
    public func attach(host: PhoneLinkHost) {
        self.host = host
        reconcile()
    }

    public func setPhase(_ next: PhoneLinkPhase) {
        phase = next
        confirmations.isActive = next == .active
        reconcile()
    }

    /// The client connected or disconnected.
    public func connectionChanged() {
        reconcile()
    }

    // MARK: The user's choices

    public func setEnabled(_ on: Bool) {
        enabled = on
        settings.enabled = on
        listenError = nil
        if !on {
            endGrants(of: nil)
            confirmations.withdrawAll()
        }
        reconcile()
    }

    /// Saves the read and act switches and the content level. Turning either switch off ends every grant.
    public func setAccess(_ next: AgentAccess) {
        let saved = AgentAccess(read: next.read, act: next.act, content: next.content)
        access = saved
        saved.save(to: defaults)
        if !saved.read || !saved.act {
            endGrants(of: nil)
        }
        if let listener {
            try? library.setContent(listener.handle, level: saved.content.rawValue)
        }
    }

    /// Forgets a computer and closes its links.
    public func remove(_ id: String) {
        computers.removeAll { $0.id == id }
        settings.computers = computers
        endGrants(of: id)
        confirmations.withdrawAll()
        if let listener {
            try? library.disconnect(listener.handle, computer: id)
            try? library.setPaired(listener.handle, paired: computers.map(\.id))
        }
        reconcile()
    }

    public func clearLog() {
        AgentAccessLog.clear(in: defaults)
        log = AgentAccessLog()
    }

    /// Ends the grants of one computer, or of all of them (nil).
    func endGrants(of computer: String?) {
        if let computer {
            grants.revoke { $0.hasPrefix(computer + "|") }
        } else {
            grants.revokeAll()
        }
        revocations += 1
    }

    // MARK: Pairing

    /// Calls the computer of a scanned code and answers who it is. Nothing is trusted until `confirmPairing`.
    ///
    /// The first connection to the local network fails while the system asks for the permission, so a failed call is
    /// made once more when the app is active again.
    public func pair(code: String, name: String) async throws -> PhoneLinkComputer {
        guard phase == .active else {
            throw PhoneLinkError.notActive
        }
        pending = nil
        let identity = try await identity()
        let port = try await pairingPort(identity: identity)
        let library = library
        let join: @Sendable () throws -> PhoneLinkComputer = {
            try library.join(identity: identity, code: code, name: name, port: port)
        }
        let computer: PhoneLinkComputer
        do {
            computer = try await offMain(join)
        } catch {
            try await Task.sleep(for: retryDelay)
            try await waitUntilActive()
            computer = try await offMain(join)
        }
        pending = computer
        pendingSince = Date()
        return computer
    }

    /// The user confirmed the computer `pair` named.
    public func confirmPairing(_ id: String) throws {
        guard let waiting = pending, waiting.id == id,
              Date().timeIntervalSince(pendingSince) < Self.pendingLifetime
        else {
            throw PhoneLinkError.noPendingComputer
        }
        var others = computers.filter { $0.id != id }
        // Two computers of one name are numbered, so that confirmations and the log tell them apart.
        var name = waiting.name
        var number = 1
        while others.contains(where: { $0.name == name }) {
            number += 1
            name = "\(waiting.name) \(number)"
        }
        others.append(PhoneLinkComputer(id: id, name: name))
        computers = others
        settings.computers = others
        pending = nil
        endGrants(of: id)
        if let listener {
            try? library.setPaired(listener.handle, paired: others.map(\.id))
        }
        reconcile()
    }

    public func cancelPairing() {
        pending = nil
    }

    private func identity() async throws -> String {
        if let saved = try secrets.identity() {
            return saved
        }
        let library = library
        let generated = try await offMain { try library.generateIdentity() }
        try secrets.saveIdentity(generated)
        return generated
    }

    /// The saved port, or for the first pairing one the system picks, which is kept.
    private func pairingPort(identity: String) async throws -> UInt16 {
        if settings.port != 0 {
            return settings.port
        }
        let library = library
        let port = try await offMain { () throws -> UInt16 in
            let listener = try library.start(identity: identity, port: 0, paired: [])
            library.stop(listener.handle)
            return listener.port
        }
        settings.port = port
        return port
    }

    private func waitUntilActive() async throws {
        for _ in 0..<240 {
            if phase == .active {
                return
            }
            try await Task.sleep(for: .milliseconds(250))
        }
        throw PhoneLinkError.notActive
    }

    /// Runs a blocking call of the library away from the main thread.
    private func offMain<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(with: Result(catching: work))
            }
        }
    }

    // MARK: Listening

    /// Opens or closes the port as the switch, the paired computers, the connection and the app's phase say.
    func reconcile() {
        let previous = lifecycle
        lifecycle = Task { [weak self] in
            await previous?.value
            await self?.apply()
        }
    }

    /// Waits for every start and stop asked for so far.
    func settle() async {
        await lifecycle?.value
    }

    private func apply() async {
        let wanted = enabled && !computers.isEmpty && phase != .background
        let connected = host?.phoneLinkConnected ?? false
        if wanted, connected {
            if listener == nil {
                await open()
            }
        } else if let open = listener {
            // A disconnect a computer asked for is answered first; the action reconciles again when done.
            if wanted, acting > 0 {
                return
            }
            await close(open)
        }
    }

    private func open() async {
        do {
            guard let identity = try secrets.identity() else {
                listenError = "the phone has no identity; pair the computer again"
                return
            }
            let library = library
            let port = settings.port
            let paired = computers.map(\.id)
            let opened = try await offMain { try library.start(identity: identity, port: port, paired: paired) }
            // The settings as they are now: they may have changed while the port was opened.
            do {
                try library.setContent(opened.handle, level: access.content.rawValue)
                try library.setPaired(opened.handle, paired: computers.map(\.id))
            } catch {
                // Never leave a port open that nothing here would close.
                try? await offMain { library.stop(opened.handle) }
                throw error
            }
            listener = opened
            listeningPort = opened.port
            listenError = nil
            receive(from: opened.handle)
        } catch let PhoneLinkError.library(reason) {
            listenError = reason
        } catch {
            listenError = "\(error)"
        }
    }

    private func close(_ open: PhoneLinkListener) async {
        listener = nil
        listeningPort = nil
        requests?.cancel()
        requests = nil
        confirmations.withdrawAll()
        let library = library
        try? await offMain { library.stop(open.handle) }
    }

    /// Takes the library's requests until the listener is stopped. Each is served on a task of its own, so that a
    /// question the user has not answered does not hold the others.
    private func receive(from handle: UInt64) {
        let library = library
        requests = Task { [weak self] in
            while !Task.isCancelled {
                let next: PhoneLinkRequest?
                do {
                    guard let self else {
                        return
                    }
                    next = try await self.offMain { try library.nextRequest(handle, timeoutMillis: 1000) }
                } catch {
                    return
                }
                guard let self, !Task.isCancelled else {
                    return
                }
                if let next {
                    Task { await self.serve(next, handle: handle) }
                }
                if self.host?.phoneLinkConnected != true {
                    self.reconcile()
                }
            }
        }
    }
}
