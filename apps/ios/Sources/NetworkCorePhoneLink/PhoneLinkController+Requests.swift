import Foundation
import NetworkCoreBridge

// The gate of a paired computer's requests, as `phone_agent` and `agent_for` of `client-core`: the computer must be
// paired and the client connected, nothing is read while reading is off, an action needs its own switch, the user's
// confirmation (or a 15-minute grant of its kind for that computer) and the same checks again right before it is
// taken.

private let notAllowed = "AnixOps Net on the phone does not allow this computer (any more)."
private let noTunnelAnswer = "The tunnel gave no answer."
private let badArguments = "The request's arguments are not valid."
/// The tools that change something (`client_mcp::tools::ACTIONS`).
private let actionTools: Set<String> = [
    "connect", "disconnect", "set_mode", "select_node", "test_node_delays", "set_capture", "close_connection",
]

extension PhoneLinkController {
    /// One entry of the library's queue.
    func serve(_ request: PhoneLinkRequest, handle: UInt64) async {
        if request.refused != nil {
            // The library answered it already.
            let computer = computers.first { $0.id == request.computer }
                ?? PhoneLinkComputer(id: request.computer, name: "?")
            record(request.name, .refused, computer)
            return
        }
        guard let computer = paired(request.computer) else {
            send(.error(notAllowed), to: request, handle)
            return
        }
        guard let host, host.phoneLinkConnected else {
            send(.error("not_connected"), to: request, handle)
            return
        }
        let arguments = (try? JSONSerialization.jsonObject(with: request.arguments)) as? [String: Any] ?? [:]
        switch request.call {
        case "agent.access":
            send(json(["read": access.read, "act": access.act]), to: request, handle)
        case "agent.refused":
            send(toolRefused(arguments, computer), to: request, handle)
        case "agent.status", "agent.nodes", "agent.logs", "agent.engine", "agent.act":
            guard access.read else {
                record(request.name, .refused, computer)
                send(.error("access_off"), to: request, handle)
                return
            }
            if request.call == "agent.act" {
                await act(arguments, request, computer, handle)
            } else {
                send(await read(arguments, request, computer, host), to: request, handle)
            }
        default:
            send(.error("\(request.call) is not a request of an AI tool"), to: request, handle)
        }
    }

    /// The paired computer of `id`, while the switch is on.
    private func paired(_ id: String) -> PhoneLinkComputer? {
        enabled ? computers.first { $0.id == id } : nil
    }

    private func send(_ reply: PhoneLinkReply, to request: PhoneLinkRequest, _ handle: UInt64) {
        // Fails when the request timed out or the listener stopped; the computer was told so by the library.
        try? library.reply(handle, request: request.id, with: reply)
    }

    private func record(_ call: String, _ outcome: AgentAccessLog.Outcome, _ computer: PhoneLinkComputer) {
        var next = log
        next.append(AgentAccessLog.Entry(call: call, outcome: outcome, computer: computer.name, computerID: computer.id))
        next.save(to: defaults)
        log = next
    }

    private func json(_ object: Any) -> PhoneLinkReply {
        (try? JSONSerialization.data(withJSONObject: object)).map(PhoneLinkReply.answer) ?? .error(badArguments)
    }

    private func encoded(_ value: some Encodable) -> PhoneLinkReply {
        (try? JSONEncoder().encode(value)).map(PhoneLinkReply.answer)
            ?? .error("AnixOps Net on the phone could not build the answer.")
    }

    /// The MCP program refused a tool itself; recorded when the settings do refuse it.
    private func toolRefused(_ arguments: [String: Any], _ computer: PhoneLinkComputer) -> PhoneLinkReply {
        guard let tool = arguments["tool"] as? String else {
            return .error(badArguments)
        }
        if !access.read || (actionTools.contains(tool) && !access.act) {
            record(tool, .refused, computer)
        }
        return .done
    }

    /// A request that only reads.
    private func read(
        _ arguments: [String: Any],
        _ request: PhoneLinkRequest,
        _ computer: PhoneLinkComputer,
        _ host: PhoneLinkHost
    ) async -> PhoneLinkReply {
        switch request.call {
        case "agent.status":
            record(request.name, .allowed, computer)
            return encoded(host.phoneLinkStatus())
        case "agent.nodes":
            record(request.name, .allowed, computer)
            return encoded(host.phoneLinkNodes())
        case "agent.logs":
            record(request.name, .allowed, computer)
            guard let lines = await host.phoneLinkLogs() else {
                return .error(noTunnelAnswer)
            }
            let limit = max(0, (arguments["limit"] as? NSNumber)?.intValue ?? 0)
            return encoded(Array(lines.suffix(limit)))
        default:
            return await engine(arguments, request, computer, host)
        }
    }

    private func engine(
        _ arguments: [String: Any],
        _ request: PhoneLinkRequest,
        _ computer: PhoneLinkComputer,
        _ host: PhoneLinkHost
    ) async -> PhoneLinkReply {
        guard let object = arguments["request"] as? [String: Any],
              let data = try? JSONSerialization.data(withJSONObject: object)
        else {
            record(request.name, .refused, computer)
            return .error(badArguments)
        }
        switch AgentGate.engineRequest(String(decoding: data, as: UTF8.self), content: access.content) {
        case let .failure(refusal):
            record(request.name, .refused, computer)
            return .error(refusal.message)
        case let .success(gated):
            record(request.name, .allowed, computer)
            guard let answer = await host.phoneLinkEngine(gated) else {
                return .error(noTunnelAnswer)
            }
            return .answer(answer)
        }
    }

    /// An action: the switch, the action itself, the user's confirmation, the checks again, then the window's code.
    private func act(
        _ arguments: [String: Any],
        _ request: PhoneLinkRequest,
        _ computer: PhoneLinkComputer,
        _ handle: UInt64
    ) async {
        guard access.act else {
            record(request.name, .refused, computer)
            send(.error("act_off"), to: request, handle)
            return
        }
        let text = arguments["action"]
            .flatMap { try? JSONSerialization.data(withJSONObject: $0, options: [.fragmentsAllowed]) }
            .map { String(decoding: $0, as: UTF8.self) } ?? ""
        let action: AgentAction
        switch AgentAction.parse(text) {
        case let .success(parsed):
            action = parsed
        case let .failure(refusal):
            record(request.name, .refused, computer)
            send(.error(refusal.message), to: request, handle)
            return
        }
        if let why = host?.phoneLinkCheck(action) {
            record(request.name, .refused, computer)
            send(.error(why), to: request, handle)
            return
        }
        let grant = "\(computer.id)|\(action.kind)"
        // Set when the user was asked and allowed the kind: the revocations counted before the question.
        var asked: (forKind: Bool, revocations: Int)?
        if !grants.allows(grant) {
            let before = revocations
            guard let forKind = await confirm(action, request, computer, handle) else {
                return
            }
            asked = (forKind: forKind, revocations: before)
        }
        acting += 1
        defer {
            acting -= 1
            reconcile()
        }
        // The user may have turned access off, removed the computer or disconnected while the question was open.
        if let refusal = stillRefused(computer) {
            record(request.name, .refused, computer)
            send(.error(refusal), to: request, handle)
            return
        }
        guard let host, library.beginAction(handle, request: request.id) else {
            record(request.name, .refused, computer)
            send(.error("no_answer"), to: request, handle)
            return
        }
        if let asked {
            if asked.forKind, asked.revocations == revocations {
                grants.grant(grant)
            }
            record(request.name, .allowed, computer)
        } else {
            record(request.name, .granted, computer)
        }
        let failure = await host.phoneLinkTake(action)
        // Replied before `acting` is counted down, so that the listener is still there.
        send(failure.map(PhoneLinkReply.error) ?? .done, to: request, handle)
    }

    /// Asks the user. Answers whether the kind was allowed for a while too, or nil after replying why there is no
    /// action.
    private func confirm(
        _ action: AgentAction,
        _ request: PhoneLinkRequest,
        _ computer: PhoneLinkComputer,
        _ handle: UInt64
    ) async -> Bool? {
        do {
            // The library waits two seconds past the 60 for the answer; one second is left for the checks.
            let answer = try await confirmations.ask(
                computerID: computer.id,
                computerName: computer.name,
                action: action,
                timeout: request.expiresIn - 3
            )
            switch answer {
            case let .allowed(forKind):
                return forKind
            case .denied:
                record(request.name, .denied, computer)
                send(.error("denied"), to: request, handle)
            case .noAnswer:
                record(request.name, .noAnswer, computer)
                send(.error("no_answer"), to: request, handle)
            }
        } catch {
            let why = (error as? PhoneLinkConfirmations.CannotAsk)?.sentence ?? "\(error)"
            record(request.name, .refused, computer)
            send(.error(
                "AnixOps Net could not ask the user to confirm this action: \(why). It was not taken."
            ), to: request, handle)
        }
        return nil
    }

    /// Why an action of `computer` may not be taken now.
    private func stillRefused(_ computer: PhoneLinkComputer) -> String? {
        if !access.read {
            return "access_off"
        }
        if !access.act {
            return "act_off"
        }
        if paired(computer.id) == nil {
            return notAllowed
        }
        return host?.phoneLinkConnected == true ? nil : "not_connected"
    }
}
