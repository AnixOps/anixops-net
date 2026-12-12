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

    func testAcceptedSystemConnectClearsGateAcrossSeparateDefaults() async throws {
        try withSeparateConnectGates { app, widget in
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
        try withSeparateConnectGates { app, widget in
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

    func testExistingBooleanGateRequiresAnExplicitConnect() async throws {
        let name = "VPNConfigurationRemovalTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        defaults.set(true, forKey: "settings.vpnConfigurationRequiresConnect")
        XCTAssertFalse(VPNConfigurationRemoval.beginConnect(automatic: true, in: defaults))
        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: false, in: defaults))
        XCTAssertFalse(VPNConfigurationRemoval.requiresExplicitConnect(in: defaults))
    }

    private func withSeparateConnectGates(
        _ body: (VPNConfigurationRemoval.ConnectGate, VPNConfigurationRemoval.ConnectGate) throws -> Void
    ) throws {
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
        try body(gate(in: app), gate(in: widget))
        XCTAssertTrue(shared.isEmpty)
    }
}
