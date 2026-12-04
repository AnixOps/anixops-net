import Foundation

/// Owns one outstanding read on the provider's packet flow across runtime lifetimes.
public final class TunnelPacketIngress {
    public typealias Delivery = ([Data]) -> Void
    public typealias Read = (@escaping Delivery) -> Void

    private struct Source: Equatable {
        let incarnation: TunnelSettingsWriter.Incarnation
        let runtime = UUID()
    }

    private struct Sink {
        let source: Source
        let deliver: Delivery
    }

    private let queue: DispatchQueue
    private let read: Read
    private var sink: Sink?
    private var outstanding: UUID?

    public init(queue: DispatchQueue, read: @escaping Read) {
        self.queue = queue
        self.read = read
    }

    /// Installs the running runtime. A read issued for a previous attachment must return before a new one is armed.
    public func attach(incarnation: TunnelSettingsWriter.Incarnation, deliver: @escaping Delivery) {
        queue.sync {
            sink = Sink(source: Source(incarnation: incarnation), deliver: deliver)
            readIfNeeded()
        }
    }

    /// Waits for any delivery in progress, then drops subsequent completions for the former runtime.
    /// The packet flow has no read cancellation. Keep its outstanding read reserved until it returns.
    public func detach() {
        queue.sync {
            sink = nil
        }
    }

    private func readIfNeeded() {
        guard outstanding == nil, let source = sink?.source else { return }
        let request = UUID()
        outstanding = request
        read { [weak self] packets in
            self?.queue.async { [weak self] in
                self?.received(packets, request: request, source: source)
            }
        }
    }

    private func received(_ packets: [Data], request: UUID, source: Source) {
        guard outstanding == request else { return }
        outstanding = nil
        if let sink, sink.source == source {
            sink.deliver(packets)
        }
        readIfNeeded()
    }
}
