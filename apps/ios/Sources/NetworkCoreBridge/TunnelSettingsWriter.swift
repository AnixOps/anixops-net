import Foundation

/// Serializes system settings writes for one provider, even across tunnel stops and starts.
/// Lifecycle methods are called on the provider's queue. The system may complete on any queue.
public final class TunnelSettingsWriter {
    public struct Incarnation: Equatable {
        fileprivate let id = UUID()
    }

    public struct Cancelled: Error {
        public init() {}
    }

    public typealias Completion = (Error?) -> Void
    public typealias Apply = (@escaping Completion) -> Void

    private struct Request {
        let generation = UUID()
        let incarnation: Incarnation
        let apply: Apply
        let completion: Completion
    }

    private struct Flight {
        let generation: UUID
        let incarnation: Incarnation
        var completion: Completion?
    }

    private let queue: DispatchQueue
    private var active: Incarnation?
    private var pending: Request?
    private var inFlight: Flight?

    public init(queue: DispatchQueue) {
        self.queue = queue
    }

    public func begin() -> Incarnation? {
        dispatchPrecondition(condition: .onQueue(queue))
        guard active == nil else { return nil }
        let incarnation = Incarnation()
        active = incarnation
        return incarnation
    }

    public func isCurrent(_ incarnation: Incarnation) -> Bool {
        dispatchPrecondition(condition: .onQueue(queue))
        return active == incarnation
    }

    public func submit(_ incarnation: Incarnation, apply: @escaping Apply, completion: @escaping Completion) {
        dispatchPrecondition(condition: .onQueue(queue))
        guard isCurrent(incarnation), pending == nil else {
            completion(Cancelled())
            return
        }
        pending = Request(incarnation: incarnation, apply: apply, completion: completion)
        submitPending()
    }

    public func end() {
        dispatchPrecondition(condition: .onQueue(queue))
        active = nil
        let queued = pending?.completion
        let issued = inFlight?.completion
        pending = nil
        // Release old callers, while the system callback still owns the in-flight slot.
        inFlight?.completion = nil
        queued?(Cancelled())
        issued?(Cancelled())
    }

    private func submitPending() {
        guard inFlight == nil, let next = pending else { return }
        pending = nil
        inFlight = Flight(generation: next.generation, incarnation: next.incarnation, completion: next.completion)
        next.apply { [weak self, generation = next.generation] error in
            guard let self else { return }
            self.queue.async {
                self.complete(generation, error: error)
            }
        }
    }

    private func complete(_ generation: UUID, error: Error?) {
        guard let completed = inFlight, completed.generation == generation else { return }
        inFlight = nil
        completed.completion?(isCurrent(completed.incarnation) ? error : Cancelled())
        submitPending()
    }
}
