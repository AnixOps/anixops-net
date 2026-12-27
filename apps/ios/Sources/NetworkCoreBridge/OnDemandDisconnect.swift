/// The user's disconnect from outside the app (widget, Control Center, Shortcuts, the Live Activity). On Demand would
/// start the tunnel again at once, so it is turned off and saved before the stop. Free of NetworkExtension, so tests
/// can run the steps.
public enum OnDemandDisconnect {
    /// The tunnel was stopped, but On Demand is still on in the saved configuration.
    public struct StillEnabled: Error, Equatable {
        public init() {}
    }

    /// Turns On Demand off and stops the tunnel. A failed save is tried once more on a configuration read again
    /// (another process may have saved it in between). The tunnel stops either way; `StillEnabled` is thrown after
    /// the stop when On Demand could not be turned off.
    public static func run(
        isEnabled: () -> Bool,
        disable: () -> Void,
        save: () async throws -> Void,
        reload: () async throws -> Void,
        stop: () -> Void
    ) async throws {
        var stillEnabled = false
        if isEnabled() {
            disable()
            do {
                try await save()
            } catch {
                var reloaded = true
                do {
                    try await reload()
                } catch {
                    reloaded = false
                }
                // A configuration read again with On Demand off has nothing left to save.
                if !reloaded || isEnabled() {
                    disable()
                    do {
                        try await save()
                    } catch {
                        stillEnabled = true
                    }
                }
            }
        }
        stop()
        if stillEnabled {
            throw StillEnabled()
        }
    }
}
