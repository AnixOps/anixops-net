import Foundation
import NetworkCoreBridge

/// What the link needs of the running app: its state for the answers and the window's own code for actions. The app
/// implements it on its tunnel controller (`PhoneLinkHostAdapter.swift`); the tests use a fake.
@MainActor
public protocol PhoneLinkHost: AnyObject {
    /// The client is connected. Nothing is answered and the port is closed otherwise.
    var phoneLinkConnected: Bool { get }
    func phoneLinkStatus() -> PhoneLinkStatus
    func phoneLinkNodes() -> [PhoneLinkNodeGroup]
    /// The tunnel's recent events, oldest first; nil when it gave no answer.
    func phoneLinkLogs() async -> [AgentLogLine]?
    /// The engine's answer to a request `AgentGate` let through; nil when it gave none. The library removes what a
    /// computer may not see.
    func phoneLinkEngine(_ request: Data) async -> Data?
    /// Why `action` cannot be taken, to be answered before the user is asked about it; nil when it can.
    func phoneLinkCheck(_ action: AgentAction) -> String?
    /// Takes an action the user allowed, with the window's own code; nil once done, else why not.
    func phoneLinkTake(_ action: AgentAction) async -> String?
}
