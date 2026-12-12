@testable import NetworkCoreBridge
import XCTest

final class TunnelProfileStateTests: XCTestCase {
    func testStateFollowsTheSavedConfiguration() {
        XCTAssertEqual(TunnelProfileState.of(hasConfiguration: false, isEnabled: false), .missing)
        // A configuration that is gone cannot be enabled; "missing" wins.
        XCTAssertEqual(TunnelProfileState.of(hasConfiguration: false, isEnabled: true), .missing)
        XCTAssertEqual(TunnelProfileState.of(hasConfiguration: true, isEnabled: false), .disabled)
        XCTAssertEqual(TunnelProfileState.of(hasConfiguration: true, isEnabled: true), .ready)
    }

    func testOffHintSaysWhatAConnectDoes() {
        XCTAssertEqual(TunnelProfileState.missing.offHint, .firstConnect)
        XCTAssertEqual(TunnelProfileState.disabled.offHint, .reenable)
        XCTAssertNil(TunnelProfileState.ready.offHint)
    }
}

@MainActor
final class VPNConfigurationRemovalTests: XCTestCase {
    private struct PreferencesError: Error {}

    func testRemovalAttemptsEveryConfigurationAndReadsBackWhatRemains() async throws {
        var saved = [1, 2, 3]
        var attempted: [Int] = []
        var reads = 0
        let remaining = try await VPNConfigurationRemoval.removeAll(
            load: {
                reads += 1
                return saved
            },
            remove: { id in
                attempted.append(id)
                if id == 2 { throw PreferencesError() }
                saved.removeAll { $0 == id }
            }
        )
        XCTAssertEqual(attempted, [1, 2, 3])
        XCTAssertEqual(reads, 2)
        XCTAssertEqual(remaining, [2])

        let retried = try await VPNConfigurationRemoval.removeAll(
            load: { saved },
            remove: { id in saved.removeAll { $0 == id } }
        )
        XCTAssertTrue(retried.isEmpty)
    }

    func testRemovalRequiresAReadableVerification() async {
        var removed = false
        do {
            _ = try await VPNConfigurationRemoval.removeAll(
                load: {
                    if removed { throw PreferencesError() }
                    return [1]
                },
                remove: { _ in removed = true }
            )
            XCTFail("A failure to read preferences after removal must be reported.")
        } catch {
            XCTAssertTrue(error is PreferencesError)
        }
    }

    func testOnlyExplicitConnectClearsRemovalGateAfterRelaunch() async throws {
        let name = "VPNConfigurationRemovalTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: true, in: defaults))

        VPNConfigurationRemoval.requireExplicitConnect(in: defaults)
        let relaunched = try XCTUnwrap(UserDefaults(suiteName: name))
        XCTAssertFalse(VPNConfigurationRemoval.beginConnect(automatic: true, in: relaunched))
        XCTAssertTrue(VPNConfigurationRemoval.requiresExplicitConnect(in: relaunched))

        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: false, in: relaunched))
        XCTAssertFalse(VPNConfigurationRemoval.requiresExplicitConnect(in: defaults))
        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: true, in: defaults))
    }
}
