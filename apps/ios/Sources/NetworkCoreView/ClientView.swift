import AnixOpsView
import Foundation

/// Why a call to the shared layer gave no answer.
public enum ClientViewError: Error, Equatable {
    /// The shared layer refused the command (an unknown command, an unknown sort column). A programming error, not the user's.
    case refused(command: String, message: String)
    /// The call itself failed: no answer, text that is not UTF-8 or not an envelope, or a library of another interface version.
    case transport(String)
}

/// The Apple apps' door into `crates/client-view`: `view.*` commands with JSON arguments, answered with JSON.
///
/// The contract is the one the other platforms use (`crates/client-view/fixtures/cases.json`); a command is added in
/// the shared layer and its samples, never here. Calls keep no state and may come from any thread. Only the apps link
/// this target: the tunnel extensions, the widget and `NetworkCoreBridge` must not (docs/architecture/apple-client-view.md §2.5,
/// checked by .github/scripts/check-extension-isolation.sh).
public enum ClientView {
    /// The interface version this code was written for (`anixops_view_abi_version`).
    public static let expectedABIVersion: UInt32 = 1

    private static let versionMatches: Bool = anixops_view_abi_version() == expectedABIVersion

    /// Answers `command` with `args` (a JSON object as `[String: Any]`); the result is the envelope's `ok` value
    /// (`NSNull` for JSON null).
    public static func invoke(_ command: String, _ args: [String: Any] = [:]) throws -> Any {
        guard versionMatches else {
            throw ClientViewError.transport("the shared layer has interface version \(anixops_view_abi_version()), expected \(expectedABIVersion)")
        }
        guard JSONSerialization.isValidJSONObject(args) else {
            throw ClientViewError.transport("the arguments of \(command) are not JSON")
        }
        let argsText = String(decoding: try JSONSerialization.data(withJSONObject: args), as: UTF8.self)
        let answer: Data = try command.withCString { commandText in
            try argsText.withCString { argsPointer in
                guard let raw = anixops_view_invoke(commandText, argsPointer) else {
                    throw ClientViewError.transport("no answer for \(command)")
                }
                defer { anixops_view_free(raw) }
                return Data(bytes: raw, count: strlen(raw))
            }
        }
        return try read(answer, for: command)
    }

    /// The same call away from the calling thread, for data that is not small.
    public static func invokeAsync(_ command: String, _ args: [String: Any] = [:]) async throws -> Any {
        let arguments = UncheckedBox(args)
        let answer = try await Task.detached(priority: .userInitiated) {
            UncheckedBox(try invoke(command, arguments.value))
        }.value
        return answer.value
    }

    /// The network connection decision of the shared layer (`crates/client-view/include/mesh_connection.h`): 1 for an
    /// automatic connection, 2 for an explicit one, 0 for no decision. The apps reach it through this library, which is the
    /// only place that exports `anixops_mesh_connection`.
    public static func meshConnection(
        _ requested: UnsafePointer<CChar>?, _ joined: UnsafePointer<UnsafePointer<CChar>?>?, _ count: Int
    ) -> UInt8 {
        anixops_mesh_connection(requested, joined, count)
    }

    /// Reads `{"ok": answer}` or `{"error": "reason"}`.
    static func read(_ data: Data, for command: String) throws -> Any {
        guard String(data: data, encoding: .utf8) != nil,
              let object = try? JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed]),
              let envelope = object as? [String: Any]
        else {
            throw ClientViewError.transport("the answer to \(command) is not an envelope")
        }
        if let reason = envelope["error"] as? String {
            throw ClientViewError.refused(command: command, message: reason)
        }
        guard let value = envelope["ok"] else {
            throw ClientViewError.transport("the answer to \(command) has neither ok nor error")
        }
        return value
    }
}

/// Carries a JSON value (arrays, dictionaries, numbers, strings) across a task boundary. It is only read after the
/// producing call has finished and is never mutated, so sharing it is safe.
private struct UncheckedBox<Value>: @unchecked Sendable {
    let value: Value

    init(_ value: Value) {
        self.value = value
    }
}
