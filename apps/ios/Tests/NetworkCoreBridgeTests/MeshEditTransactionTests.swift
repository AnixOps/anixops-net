import NetworkCoreBridge
import XCTest

@MainActor
final class MeshEditTransactionTests: XCTestCase {
    private enum Event: Equatable {
        case save(address: String?, secret: String?)
        case join(String)
        case rollback(String)
        case persist
    }

    private let previousAddress = "192.0.2.20/24"
    private let repairedAddress = "192.0.2.21/24"
    private let ok = Data(#"{"ok":true}"#.utf8)

    private func network(address: String?, joined: Bool = true) -> MeshNetwork {
        let addressField = address.map { #","address":"\#($0)""# } ?? ""
        return MeshNetwork(
            name: "office",
            config: """
                {"config_version":1,"network":{"name":"office","kind":"managed","secure_mode":true},
                 "node":{"role":"access"\(addressField)},"peers":[{"server":"192.0.2.10","transport":"udp"}]}
                """,
            joined: joined
        )
    }

    private func refusal(_ code: String) -> Data {
        Data(#"{"ok":false,"error":{"code":"\#(code)"}}"#.utf8)
    }

    private func connectedRuntime(
        previous: MeshNetwork, outcome: TunnelMeshOutcome, failure: String
    ) -> MeshEditTransaction.RuntimeState {
        let status: [String: Any] = ["network": NSNull()]
        let shown = outcome.merged(into: status, saved: [previous])
        let displayed = shown["network"] as? [String: Any]
        XCTAssertEqual(displayed?["id"] as? String, previous.name)
        XCTAssertEqual((displayed?["failure"] as? [String: Any])?["code"] as? String, failure)
        let live = status["network"] as? [String: Any]
        return .init(connected: true, liveNetwork: live?["id"] as? String, saved: previous)
    }

    private func event(for command: RuntimeControl) -> Event? {
        switch command {
        case let .meshSaveNetwork(config):
            let object = (try? JSONSerialization.jsonObject(with: Data(config.utf8))) as? [String: Any]
            let network = object?["network"] as? [String: Any]
            XCTAssertEqual(network?["name"] as? String, "office")
            let node = object?["node"] as? [String: Any]
            return .save(address: node?["address"] as? String, secret: network?["secret"] as? String)
        case let .meshJoin(network):
            return .join(network)
        case let .meshRollbackNetwork(network):
            return .rollback(network)
        default:
            XCTFail("unexpected mesh control command")
            return nil
        }
    }

    private func apply(
        runtime: MeshEditTransaction.RuntimeState,
        answers: [Data?] = [],
        previous: MeshNetwork? = nil,
        previousSecret: String? = "saved",
        secret: String = "saved",
        switchAfter: Event? = nil,
        storeFailure: String? = nil
    ) async -> (MeshEditTransaction.Failure?, [Event]) {
        var events: [Event] = []
        var displayedNetwork = "office"
        var replies = answers[...]
        let previous = previous ?? network(address: previousAddress)
        let result = await MeshEditTransaction.apply(
            network: network(address: repairedAddress, joined: previous.joined),
            secret: secret,
            previous: previous,
            previousSecret: previousSecret,
            runtime: runtime,
            selectedNetwork: { displayedNetwork },
            control: { command in
                guard let sent = self.event(for: command) else { return nil }
                events.append(sent)
                if let switchAfter, sent == switchAfter {
                    await Task.yield()
                    displayedNetwork = "branch"
                }
                guard !replies.isEmpty else {
                    XCTFail("the transaction sent an extra control command")
                    return nil
                }
                return replies.removeFirst()
            },
            persist: {
                events.append(.persist)
                return storeFailure
            }
        )
        XCTAssertTrue(replies.isEmpty, "the transaction omitted a control command")
        return (result, events)
    }

    func testOmittedNetworkWithRepairedAddressIsSavedAndJoinedBeforePersistence() async {
        let previous = network(address: nil)
        let runtime = connectedRuntime(
            previous: previous, outcome: TunnelMeshOutcome(rejectedCode: 6), failure: "address_missing"
        )
        let (failure, events) = await apply(runtime: runtime, answers: [ok, ok], previous: previous)
        XCTAssertNil(failure)
        XCTAssertEqual(events, [.save(address: repairedAddress, secret: "saved"), .join("office"), .persist])
    }

    func testOmittedNetworkCanRejoinWithAReplacementForAnUnavailableSecret() async {
        let previous = network(address: previousAddress)
        let runtime = connectedRuntime(
            previous: previous, outcome: TunnelMeshOutcome(leftOut: [previous.name]), failure: "credentials_unavailable"
        )
        let (failure, events) = await apply(
            runtime: runtime, answers: [ok, ok], previous: previous, previousSecret: nil, secret: "replacement"
        )
        XCTAssertNil(failure)
        XCTAssertEqual(events, [.save(address: repairedAddress, secret: "replacement"), .join("office"), .persist])
    }

    func testJoinRefusalRemovesTheRuntimeRegistrationWithoutPersisting() async {
        let (failure, events) = await apply(
            runtime: .omitted,
            answers: [ok, refusal("config_rejected"), ok],
            previousSecret: nil,
            secret: "replacement"
        )
        XCTAssertEqual(failure, .engine("config_rejected"))
        XCTAssertEqual(events, [.save(address: repairedAddress, secret: "replacement"), .join("office"), .rollback("office")])
    }

    func testSaveRefusalDoesNotJoinOrPersist() async {
        let (failure, events) = await apply(runtime: .omitted, answers: [refusal("config_rejected")])
        XCTAssertEqual(failure, .engine("config_rejected"))
        XCTAssertEqual(events, [.save(address: repairedAddress, secret: "saved")])
    }

    func testMalformedSaveReplyNeverJoinsOrPersists() async {
        let (failure, events) = await apply(runtime: .omitted, answers: [Data("{}".utf8), refusal("not_found")])
        XCTAssertEqual(failure, .engine("unknown"))
        XCTAssertEqual(events, [.save(address: repairedAddress, secret: "saved"), .rollback("office")])
    }

    func testSelectionChangesWhileReplacingLiveConfigRestoresTheOldConfigWithoutPersisting() async {
        let replacement = Event.save(address: repairedAddress, secret: "replacement")
        let (failure, events) = await apply(
            runtime: .present, answers: [ok, ok], secret: "replacement", switchAfter: replacement
        )
        XCTAssertEqual(failure, .engine("not_found"))
        XCTAssertEqual(events, [replacement, .save(address: previousAddress, secret: "saved")])
    }

    func testSelectionChangesWhileJoiningTheRepairedNetworkRollsBackWithoutPersisting() async {
        let (failure, events) = await apply(runtime: .omitted, answers: [ok, ok, ok], switchAfter: .join("office"))
        XCTAssertEqual(failure, .engine("not_found"))
        XCTAssertEqual(events, [.save(address: repairedAddress, secret: "saved"), .join("office"), .rollback("office")])
    }

    func testSelectionChangesWhileSavingTheRepairedNetworkRollsBackWithoutJoining() async {
        let save = Event.save(address: repairedAddress, secret: "saved")
        let (failure, events) = await apply(runtime: .omitted, answers: [ok, ok], switchAfter: save)
        XCTAssertEqual(failure, .engine("not_found"))
        XCTAssertEqual(events, [save, .rollback("office")])
    }

    func testFailedPersistenceRollsBackTheRepairedNetwork() async {
        let (failure, events) = await apply(runtime: .omitted, answers: [ok, ok, ok], storeFailure: "profile write failed")
        XCTAssertEqual(failure, .persistence("profile write failed"))
        XCTAssertEqual(events, [
            .save(address: repairedAddress, secret: "saved"), .join("office"), .persist, .rollback("office"),
        ])
    }

    func testUnconfirmedRollbackReportsRestorationFailure() async {
        let (failure, _) = await apply(runtime: .omitted, answers: [ok, refusal("config_rejected"), nil])
        XCTAssertEqual(failure, .restorationFailed)
    }

    func testExistingRuntimeNetworkKeepsItsMembership() async {
        let (failure, events) = await apply(runtime: .present, answers: [ok])
        XCTAssertNil(failure)
        XCTAssertEqual(events, [.save(address: repairedAddress, secret: "saved"), .persist])
    }

    func testOfflineEditOnlyPersists() async {
        let previous = network(address: previousAddress)
        let runtime = MeshEditTransaction.RuntimeState(connected: false, liveNetwork: nil, saved: previous)
        let (failure, events) = await apply(runtime: runtime, previous: previous)
        XCTAssertNil(failure)
        XCTAssertEqual(events, [.persist])
    }

    func testConnectedButAbsentUnjoinedNetworkKeepsItsMembership() async {
        let previous = network(address: previousAddress, joined: false)
        let runtime = MeshEditTransaction.RuntimeState(connected: true, liveNetwork: nil, saved: previous)
        let (failure, events) = await apply(runtime: runtime, previous: previous)
        XCTAssertNil(failure)
        XCTAssertEqual(events, [.persist])
    }
}
