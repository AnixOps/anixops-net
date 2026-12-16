import Foundation

/// Orders the running-engine change before the saved configuration and restores it if the edit cannot commit.
public enum MeshEditTransaction {
    public enum RuntimeState: Equatable {
        case offline, present, omitted

        public init(connected: Bool, liveNetwork: String?, saved: MeshNetwork) {
            if connected, liveNetwork == saved.name {
                self = .present
            } else if connected, liveNetwork == nil, saved.joined {
                self = .omitted
            } else {
                self = .offline
            }
        }
    }

    public enum Failure: Equatable {
        case engine(String)
        case persistence(String)
        case restorationFailed
    }

    @MainActor
    public static func apply(
        network: MeshNetwork, secret: String,
        previous: MeshNetwork, previousSecret: String?, runtime: RuntimeState,
        selectedNetwork: @MainActor () -> String?,
        control: @MainActor (RuntimeControl) async -> Data?, persist: @MainActor () async -> String?
    ) async -> Failure? {
        let name = previous.name
        guard selectedNetwork() == name else { return .engine("not_found") }
        if runtime == .offline { return (await persist()).map(Failure.persistence) }
        guard runtime != .present || previousSecret != nil else { return .engine("credentials_unavailable") }
        guard let config = network.runtimeConfigJSON(secret: secret) else { return .engine("config_rejected") }

        let saveError = refusal(from: await control(.meshSaveNetwork(configJSON: config)))
        if let saveError, saveError != "unknown" { return .engine(saveError) }
        let failure: Failure?
        if let saveError {
            // A lost acknowledgement leaves the effect of the request unknown.
            failure = .engine(saveError)
        } else if selectedNetwork() != name {
            failure = .engine("not_found")
        } else if runtime == .omitted, let joinError = refusal(from: await control(.meshJoin(network: name))) {
            failure = .engine(joinError)
        } else if selectedNetwork() != name {
            failure = .engine("not_found")
        } else {
            failure = (await persist()).map(Failure.persistence)
        }
        guard let failure else { return nil }

        if runtime == .omitted {
            // The original configuration never reached the engine. Restore its absence and keep its device key.
            let error = refusal(from: await control(.meshRollbackNetwork(network: name)))
            return error == nil || error == "not_found" ? failure : .restorationFailed
        }
        guard let previousSecret, let original = previous.runtimeConfigJSON(secret: previousSecret),
              refusal(from: await control(.meshSaveNetwork(configJSON: original))) == nil
        else { return .restorationFailed }
        return failure
    }

    private static func refusal(from answer: Data?) -> String? {
        if RuntimeControl.acknowledged(answer) { return nil }
        return RuntimeControl.Refusal.from(answer)?.code ?? "unknown"
    }
}
