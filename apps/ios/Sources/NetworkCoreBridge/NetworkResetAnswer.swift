import Foundation

/// The engine's answer to `RuntimeControl.resetNetwork`: how many outbound sessions it dropped and how many open
/// connections it closed.
public struct NetworkResetAnswer: Decodable, Equatable {
    public let reset: Int?
    public let closed: Int?

    public init(reset: Int? = nil, closed: Int? = nil) {
        self.reset = reset
        self.closed = closed
    }
}
