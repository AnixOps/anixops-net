import NetworkCoreBridge
import XCTest

final class OnDemandDisconnectTests: XCTestCase {
    private struct Refused: Error {}

    /// A configuration with On Demand, as the disconnect sees it: `saved` is what the system has.
    private final class Configuration {
        var enabled: Bool
        var saved: Bool
        var failingSaves = 0
        var reloadFails = false
        var steps: [String] = []

        init(enabled: Bool = true) {
            self.enabled = enabled
            saved = enabled
        }

        func disconnect() async throws {
            try await OnDemandDisconnect.run(
                isEnabled: { self.enabled },
                disable: { self.enabled = false },
                save: {
                    self.steps.append("save")
                    if self.failingSaves > 0 {
                        self.failingSaves -= 1
                        throw Refused()
                    }
                    self.saved = self.enabled
                },
                reload: {
                    self.steps.append("reload")
                    if self.reloadFails { throw Refused() }
                    self.enabled = self.saved
                },
                stop: { self.steps.append("stop") }
            )
        }
    }

    func testTurnsOnDemandOffBeforeTheStop() async throws {
        let configuration = Configuration()
        try await configuration.disconnect()
        XCTAssertEqual(configuration.steps, ["save", "stop"])
        XCTAssertFalse(configuration.saved)
    }

    func testSavesNothingWhenOnDemandIsOff() async throws {
        let configuration = Configuration(enabled: false)
        try await configuration.disconnect()
        XCTAssertEqual(configuration.steps, ["stop"])
    }

    func testAFailedSaveIsTriedAgainOnAReloadedConfiguration() async throws {
        let configuration = Configuration()
        configuration.failingSaves = 1
        try await configuration.disconnect()
        XCTAssertEqual(configuration.steps, ["save", "reload", "save", "stop"])
        XCTAssertFalse(configuration.saved)
    }

    func testRetriesEvenWhenTheReloadFails() async throws {
        let configuration = Configuration()
        configuration.failingSaves = 1
        configuration.reloadFails = true
        try await configuration.disconnect()
        XCTAssertEqual(configuration.steps, ["save", "reload", "save", "stop"])
        XCTAssertFalse(configuration.saved)
    }

    func testStopsAndThenThrowsWhenOnDemandStaysOn() async {
        let configuration = Configuration()
        configuration.failingSaves = 2
        do {
            try await configuration.disconnect()
            XCTFail("On Demand is still on")
        } catch {
            XCTAssertTrue(error is OnDemandDisconnect.StillEnabled)
        }
        XCTAssertEqual(configuration.steps, ["save", "reload", "save", "stop"])
        XCTAssertTrue(configuration.saved)
    }
}
