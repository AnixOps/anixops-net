import AnixOpsPhoneLink
import Foundation

/// Why the link to computers could not do something.
public enum PhoneLinkError: Error, Equatable, Sendable {
    /// The Rust library's own sentence, or what was wrong with its answer.
    case library(String)
    /// Pairing is only possible while the app is in front.
    case notActive
    case keychain(Int32)
    /// No computer waits to be confirmed; its code has to be scanned again.
    case noPendingComputer
}

/// A listening phone, as the library hands it out.
public struct PhoneLinkListener: Equatable, Sendable {
    public let handle: UInt64
    public let port: UInt16

    public init(handle: UInt64, port: UInt16) {
        self.handle = handle
        self.port = port
    }
}

/// One entry of the library's queue (`anixops_phone_next_request`).
public struct PhoneLinkRequest: Equatable, Sendable {
    public let id: UInt64
    public let computer: String
    public let call: String
    /// The name an access log shows.
    public let name: String
    /// Set when the library refused the request itself: nothing to answer, only to record.
    public let refused: String?
    /// The arguments, a JSON object.
    public let arguments: Data
    /// How long the library still waits for the answer.
    public let expiresIn: TimeInterval

    public init(
        id: UInt64,
        computer: String,
        call: String,
        name: String,
        refused: String? = nil,
        arguments: Data = Data("{}".utf8),
        expiresIn: TimeInterval = 0
    ) {
        self.id = id
        self.computer = computer
        self.call = call
        self.name = name
        self.refused = refused
        self.arguments = arguments
        self.expiresIn = expiresIn
    }

    init?(_ object: [String: Any]) {
        guard let id = object["id"] as? NSNumber,
              let computer = object["computer"] as? String,
              let call = object["call"] as? String,
              let name = object["name"] as? String
        else {
            return nil
        }
        let args = object["args"] as? [String: Any] ?? [:]
        guard let arguments = try? JSONSerialization.data(withJSONObject: args) else {
            return nil
        }
        self.init(
            id: id.uint64Value,
            computer: computer,
            call: call,
            name: name,
            refused: object["refused"] as? String,
            arguments: arguments,
            expiresIn: ((object["expires_in_ms"] as? NSNumber)?.doubleValue ?? 0) / 1000
        )
    }
}

/// What the app replies to a request: its answer as JSON, or a code (`access_off`, `act_off`, `denied`, `no_answer`,
/// `not_connected`) or a sentence saying why there is none.
public enum PhoneLinkReply: Equatable, Sendable {
    case answer(Data)
    case error(String)

    /// An answer without content.
    public static let done = PhoneLinkReply.answer(Data("{}".utf8))

    /// `{"ok": answer}` or `{"error": reason}`, as `anixops_phone_reply` reads it.
    public var envelope: String {
        let object: [String: Any]
        switch self {
        case let .answer(data):
            if let value = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]) {
                object = ["ok": value]
            } else {
                object = ["error": "AnixOps Net on the phone could not build the answer."]
            }
        case let .error(reason):
            object = ["error": reason]
        }
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else {
            return #"{"error":"AnixOps Net on the phone could not build the answer."}"#
        }
        return String(decoding: data, as: UTF8.self)
    }
}

/// `include/anixops_phone.h` of `crates/phone-link-ffi`; the tests put a fake in its place. `join`, `nextRequest`
/// and `stop` block: never call them on the main thread.
public protocol PhoneLinkLibrary: Sendable {
    /// A new identity, the JSON to keep and pass back.
    func generateIdentity() throws -> String
    func join(identity: String, code: String, name: String, port: UInt16) throws -> PhoneLinkComputer
    func start(identity: String, port: UInt16, paired: [String]) throws -> PhoneLinkListener
    func nextRequest(_ handle: UInt64, timeoutMillis: UInt32) throws -> PhoneLinkRequest?
    /// Right before an action is taken; false: do not take it.
    func beginAction(_ handle: UInt64, request: UInt64) -> Bool
    func reply(_ handle: UInt64, request: UInt64, with reply: PhoneLinkReply) throws
    func setContent(_ handle: UInt64, level: String) throws
    func setPaired(_ handle: UInt64, paired: [String]) throws
    func disconnect(_ handle: UInt64, computer: String) throws
    func stop(_ handle: UInt64)
}

/// The Rust library itself (AnixOpsPhoneLink.framework, built by `.github/scripts/build-phone-link-xcframework.sh`).
public struct PhoneLinkFFI: PhoneLinkLibrary {
    /// The interface version this code was written for (`anixops_phone_abi_version`).
    public static let expectedABIVersion: UInt32 = 1

    public init() {}

    /// The `ok` value of an envelope, which is released.
    private static func take(_ raw: UnsafeMutablePointer<CChar>?) throws -> Any {
        guard let raw else {
            throw PhoneLinkError.library("no answer")
        }
        defer { anixops_phone_free(raw) }
        let data = Data(bytes: raw, count: strlen(raw))
        guard let envelope = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            throw PhoneLinkError.library("the answer is not an envelope")
        }
        if let reason = envelope["error"] as? String {
            throw PhoneLinkError.library(reason)
        }
        guard let value = envelope["ok"] else {
            throw PhoneLinkError.library("the answer has neither ok nor error")
        }
        return value
    }

    private static func text(_ object: Any) throws -> String {
        String(decoding: try JSONSerialization.data(withJSONObject: object), as: UTF8.self)
    }

    private static func object(_ value: Any) throws -> [String: Any] {
        guard let object = value as? [String: Any] else {
            throw PhoneLinkError.library("the answer is not an object")
        }
        return object
    }

    public func generateIdentity() throws -> String {
        guard anixops_phone_abi_version() == Self.expectedABIVersion else {
            throw PhoneLinkError.library("the link library has another interface version")
        }
        return try Self.text(try Self.object(try Self.take(anixops_phone_identity_generate())))
    }

    public func join(identity: String, code: String, name: String, port: UInt16) throws -> PhoneLinkComputer {
        let request = try Self.text(["code": code, "name": name, "port": Int(port)] as [String: Any])
        let answer = try Self.object(try Self.take(anixops_phone_join(identity, request)))
        guard let id = answer["id"] as? String, let computer = answer["name"] as? String else {
            throw PhoneLinkError.library("the answer names no computer")
        }
        return PhoneLinkComputer(id: id, name: computer)
    }

    public func start(identity: String, port: UInt16, paired: [String]) throws -> PhoneLinkListener {
        let list = try Self.text(paired)
        let answer = try Self.object(try Self.take(anixops_phone_start(identity, port, list)))
        guard let handle = answer["handle"] as? NSNumber, let listening = answer["port"] as? NSNumber else {
            throw PhoneLinkError.library("the answer names no port")
        }
        return PhoneLinkListener(handle: handle.uint64Value, port: listening.uint16Value)
    }

    public func nextRequest(_ handle: UInt64, timeoutMillis: UInt32) throws -> PhoneLinkRequest? {
        let value = try Self.take(anixops_phone_next_request(handle, timeoutMillis))
        if value is NSNull {
            return nil
        }
        guard let request = PhoneLinkRequest(try Self.object(value)) else {
            throw PhoneLinkError.library("the request cannot be read")
        }
        return request
    }

    public func beginAction(_ handle: UInt64, request: UInt64) -> Bool {
        anixops_phone_begin_action(handle, request)
    }

    public func reply(_ handle: UInt64, request: UInt64, with reply: PhoneLinkReply) throws {
        _ = try Self.take(anixops_phone_reply(handle, request, reply.envelope))
    }

    public func setContent(_ handle: UInt64, level: String) throws {
        _ = try Self.take(anixops_phone_set_content(handle, level))
    }

    public func setPaired(_ handle: UInt64, paired: [String]) throws {
        _ = try Self.take(anixops_phone_set_paired(handle, try Self.text(paired)))
    }

    public func disconnect(_ handle: UInt64, computer: String) throws {
        _ = try Self.take(anixops_phone_disconnect(handle, computer))
    }

    public func stop(_ handle: UInt64) {
        _ = try? Self.take(anixops_phone_stop(handle))
    }
}
