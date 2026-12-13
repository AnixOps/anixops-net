@testable import NetworkCoreBridge
import XCTest
#if canImport(NetworkExtension)
import NetworkExtension
#endif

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

    func testFailureToReadPreferencesLeavesAnAbsentOrEarlierGateAlone() async throws {
        try await withSeparateConnectGates { app, widget in
            await expectReadFailure(app)
            XCTAssertTrue(app.beginConnect(automatic: true))

            app.requireExplicitConnect()
            app.publishPendingSystemConnect()
            let previousRemoval = try XCTUnwrap(widget.pendingSystemConnect())
            await expectReadFailure(app)
            XCTAssertEqual(widget.pendingSystemConnect(), previousRemoval)
            XCTAssertFalse(app.beginConnect(automatic: true))

            widget.acceptSystemConnect(for: previousRemoval)
            let saved = app.defaults.dictionaryRepresentation() as NSDictionary
            await expectReadFailure(app)
            await expectReadFailure(app, firstReadIsEmpty: true)
            XCTAssertEqual(app.defaults.dictionaryRepresentation() as NSDictionary, saved)
            XCTAssertNil(widget.pendingSystemConnect())
            XCTAssertTrue(app.beginConnect(automatic: true), "The earlier system connect receipt must still count.")
        }
    }

    func testAConfigurationAppearingDuringAnEmptyRemovalLeavesAutomationAlone() async throws {
        try await withSeparateConnectGates { app, _ in
            var reads = 0
            let remaining = try await app.removeAll(
                load: {
                    reads += 1
                    return reads == 1 ? [] : [1]
                },
                prepare: { _ in XCTFail("A newly appeared profile is not part of this removal attempt.") },
                remove: { _ in XCTFail("There were no profiles in the initial read.") }
            )
            XCTAssertEqual(remaining, [1])
            XCTAssertTrue(app.beginConnect(automatic: true))
        }
    }

    func testRemovalAttemptsEveryConfigurationAndReadsBackWhatRemains() async throws {
        try await withSeparateConnectGates { app, widget in
            var saved = [1, 2, 3]
            var attempted: [Int] = []
            var reads = 0
            let remaining = try await app.removeAll(
                load: {
                    reads += 1
                    return saved
                },
                prepare: { hasConfigurations in
                    XCTAssertTrue(hasConfigurations)
                    XCTAssertEqual(reads, 1)
                    XCTAssertTrue(attempted.isEmpty)
                    XCTAssertTrue(app.requiresExplicitConnect())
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
            XCTAssertFalse(app.beginConnect(automatic: true))
            XCTAssertNil(widget.pendingSystemConnect())

            let retried = try await app.removeAll(
                load: { saved },
                remove: { id in saved.removeAll { $0 == id } }
            )
            XCTAssertTrue(retried.isEmpty)
            XCTAssertTrue(app.requiresExplicitConnect())
        }
    }

    func testRemovalRequiresAReadableVerificationAndKeepsTheGateOnFailure() async throws {
        try await withSeparateConnectGates { app, widget in
            var removed = false
            do {
                _ = try await app.removeAll(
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
            XCTAssertFalse(app.beginConnect(automatic: true))
            XCTAssertNil(widget.pendingSystemConnect())
        }
    }

    private func expectReadFailure(
        _ app: VPNConfigurationRemoval.ConnectGate, firstReadIsEmpty: Bool = false
    ) async {
        var reads = 0
        do {
            let _: [Int] = try await app.removeAll(
                load: {
                    reads += 1
                    if firstReadIsEmpty, reads == 1 { return [] }
                    throw PreferencesError()
                },
                prepare: { _ in XCTFail("Preparation requires a removable configuration or verified absence.") },
                remove: { _ in XCTFail("There are no configurations to remove.") }
            )
            XCTFail("A preferences read failure must be reported.")
        } catch {
            XCTAssertTrue(error is PreferencesError)
        }
        XCTAssertEqual(reads, firstReadIsEmpty ? 2 : 1)
    }

    func testOnlyExplicitConnectClearsRemovalGateAfterRelaunch() async throws {
        let name = "VPNConfigurationRemovalTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: true, in: defaults))

        let gate = VPNConfigurationRemoval.ConnectGate(defaults: defaults)
        var reads = 0
        var prepared = false
        let remaining: [Int] = try await gate.removeAll(
            load: {
                reads += 1
                XCTAssertFalse(gate.requiresExplicitConnect())
                return []
            },
            prepare: { hasConfigurations in
                prepared = true
                XCTAssertFalse(hasConfigurations)
                XCTAssertTrue(gate.requiresExplicitConnect())
                XCTAssertEqual(reads, 2)
            },
            remove: { _ in XCTFail("An empty configuration list requires no deletion.") }
        )
        XCTAssertTrue(prepared)
        XCTAssertTrue(remaining.isEmpty)
        let relaunched = try XCTUnwrap(UserDefaults(suiteName: name))
        XCTAssertFalse(VPNConfigurationRemoval.beginConnect(automatic: true, in: relaunched))
        XCTAssertTrue(VPNConfigurationRemoval.requiresExplicitConnect(in: relaunched))

        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: false, in: relaunched))
        XCTAssertFalse(VPNConfigurationRemoval.requiresExplicitConnect(in: defaults))
        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: true, in: defaults))
    }

    func testAcceptedSystemConnectClearsGateAcrossSeparateDefaults() async throws {
        try await withSeparateConnectGates { app, widget in
            app.requireExplicitConnect()
            XCTAssertNil(widget.pendingSystemConnect(), "Removal must be verified before a system connect can clear it.")
            app.publishPendingSystemConnect()
            let removal = try XCTUnwrap(widget.pendingSystemConnect())
            XCTAssertFalse(app.beginConnect(automatic: true), "Reading the token alone leaves the gate closed.")

            widget.acceptSystemConnect(for: removal)
            XCTAssertTrue(app.beginConnect(automatic: true))
            XCTAssertNil(widget.pendingSystemConnect())
        }
    }

    func testOldSystemConnectCannotClearNewRemovalGate() async throws {
        try await withSeparateConnectGates { app, widget in
            app.requireExplicitConnect()
            app.publishPendingSystemConnect()
            let oldRemoval = try XCTUnwrap(widget.pendingSystemConnect())

            app.requireExplicitConnect()
            widget.acceptSystemConnect(for: oldRemoval)
            XCTAssertTrue(app.requiresExplicitConnect())
            XCTAssertNil(widget.pendingSystemConnect())

            app.publishPendingSystemConnect()
            let newRemoval = try XCTUnwrap(widget.pendingSystemConnect())
            XCTAssertNotEqual(oldRemoval, newRemoval)
            widget.acceptSystemConnect(for: newRemoval)
            widget.acceptSystemConnect(for: oldRemoval)
            XCTAssertFalse(app.requiresExplicitConnect())
        }
    }

    #if canImport(NetworkExtension)
    func testFreshProfileStampSurvivesRewriteAndRelaunch() async throws {
        let name = "VPNConfigurationRemovalTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let app = VPNConfigurationRemoval.ConnectGate(defaults: defaults)
        app.requireExplicitConnect()

        var fresh: [String: Any] = [:]
        app.stampProfile(&fresh, previous: [:], creating: true)
        var rewritten: [String: Any] = [:]
        app.stampProfile(&rewritten, previous: fresh, creating: false)

        let relaunched = VPNConfigurationRemoval.ConnectGate(defaults: try XCTUnwrap(UserDefaults(suiteName: name)))
        let inactiveStatuses: [NEVPNStatus] = [.invalid, .disconnected, .disconnecting, .reasserting]
        for status in inactiveStatuses {
            relaunched.observeConnection(in: rewritten, status: status)
            XCTAssertTrue(relaunched.requiresExplicitConnect())
        }
        relaunched.observeConnection(in: rewritten, status: .connecting)
        XCTAssertFalse(relaunched.requiresExplicitConnect())
    }

    func testObservedConnectionIgnoresOlderProfilesAndClearsSharedMetadataForCurrentProfile() async throws {
        try await withSeparateConnectGates { app, widget in
            app.requireExplicitConnect()
            var old: [String: Any] = [:]
            app.stampProfile(&old, previous: nil, creating: true)
            app.publishPendingSystemConnect()
            let abandoned = try XCTUnwrap(widget.pendingSystemConnect())
            widget.acceptSystemConnect(for: abandoned)

            app.requireExplicitConnect()
            app.observeConnection(in: old, status: .connected)
            app.observeConnection(in: nil, status: .connected)
            XCTAssertTrue(app.requiresExplicitConnect())

            var rewritten = old
            app.stampProfile(&rewritten, previous: old, creating: false)
            XCTAssertTrue(rewritten.isEmpty)
            app.observeConnection(in: rewritten, status: .connected)
            XCTAssertTrue(app.requiresExplicitConnect())

            let replacement: [String: Any] = ["node": "Saved"]
            var updated = replacement
            app.stampProfile(&updated, previous: nil, creating: false)
            XCTAssertEqual(updated as NSDictionary, replacement as NSDictionary)
            app.observeConnection(in: updated, status: .connected)
            XCTAssertTrue(app.requiresExplicitConnect())

            var fresh: [String: Any] = [:]
            app.stampProfile(&fresh, previous: nil, creating: true)
            app.publishPendingSystemConnect()
            XCTAssertNotNil(widget.pendingSystemConnect())
            app.observeConnection(in: fresh, status: .connected)
            XCTAssertNil(widget.pendingSystemConnect())
            XCTAssertFalse(app.requiresExplicitConnect())
        }
    }
    #endif

    private func withSeparateConnectGates(
        _ body: @MainActor (VPNConfigurationRemoval.ConnectGate, VPNConfigurationRemoval.ConnectGate) async throws -> Void
    ) async throws {
        let appName = "VPNConfigurationRemovalTests-app-\(UUID().uuidString)"
        let widgetName = "VPNConfigurationRemovalTests-widget-\(UUID().uuidString)"
        let app = try XCTUnwrap(UserDefaults(suiteName: appName))
        let widget = try XCTUnwrap(UserDefaults(suiteName: widgetName))
        defer {
            app.removePersistentDomain(forName: appName)
            widget.removePersistentDomain(forName: widgetName)
        }
        var shared: [String: String] = [:]
        func gate(in defaults: UserDefaults) -> VPNConfigurationRemoval.ConnectGate {
            .init(
                defaults: defaults,
                read: { shared[$0] },
                write: { shared[$0] = $1 },
                remove: { shared[$0] = nil }
            )
        }
        try await body(gate(in: app), gate(in: widget))
        XCTAssertTrue(shared.isEmpty)
    }
}
