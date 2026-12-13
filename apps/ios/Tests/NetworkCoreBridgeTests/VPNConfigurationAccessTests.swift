@testable import NetworkCoreBridge
import XCTest

/// Which paths may create or start the VPN configuration while a removal is pending. The controller asks
/// `VPNConfigurationAccess` at every entry, so these tables are the regression test for the bug that removed
/// configurations came back by themselves.
final class VPNConfigurationAccessTests: XCTestCase {
    private struct Row {
        let entry: VPNConfigurationEntry
        let startsWhilePending: Bool
        let startsAfterwards: Bool
        let createsWhilePending: Bool
        let clears: Bool
    }

    /// One row for every entry; `testTableNamesEveryEntryOnce` fails when an entry is added without a row.
    private static let table: [Row] = [
        // The user's own start: allowed while pending, and it ends the pending removal.
        Row(entry: .manualConnect, startsWhilePending: true, startsAfterwards: true, createsWhilePending: true, clears: true),
        Row(entry: .explicitMeshJoin, startsWhilePending: true, startsAfterwards: true, createsWhilePending: true, clears: true),
        // Starts made by the system: they start a configuration that exists and never create one.
        Row(entry: .widgetStart, startsWhilePending: true, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .systemSettingsStart, startsWhilePending: true, startsAfterwards: true, createsWhilePending: false, clears: false),
        // Imports and refreshes save a profile, never start the tunnel.
        Row(entry: .singleNodeImport, startsWhilePending: false, startsAfterwards: false, createsWhilePending: true, clears: false),
        Row(entry: .subscriptionImport, startsWhilePending: false, startsAfterwards: false, createsWhilePending: false, clears: false),
        Row(entry: .subscriptionRefresh, startsWhilePending: false, startsAfterwards: false, createsWhilePending: false, clears: false),
        // Automatic paths: refused while the removal is pending, allowed again once it is cleared.
        Row(entry: .launchAutoConnect, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .crashRecovery, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .automaticConnect, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .autoFastest, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .autoNodeSelect, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .automaticMeshJoin, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .staleCopyRestart, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
        Row(entry: .systemExtensionApproval, startsWhilePending: false, startsAfterwards: true, createsWhilePending: false, clears: false),
    ]

    func testTableNamesEveryEntryOnce() {
        let named = Self.table.map(\.entry)
        XCTAssertEqual(named.count, Set(named.map { "\($0)" }).count, "an entry has two rows")
        XCTAssertEqual(Set(named.map { "\($0)" }), Set(VPNConfigurationEntry.allCases.map { "\($0)" }))
    }

    func testStartWhileRemovalIsPending() {
        for row in Self.table {
            XCTAssertEqual(
                VPNConfigurationAccess.mayStart(row.entry, removalPending: true), row.startsWhilePending, "\(row.entry)"
            )
        }
    }

    func testStartOnceRemovalIsCleared() {
        for row in Self.table {
            XCTAssertEqual(
                VPNConfigurationAccess.mayStart(row.entry, removalPending: false), row.startsAfterwards, "\(row.entry)"
            )
        }
    }

    func testCreatingTheProfileWhileRemovalIsPending() {
        for row in Self.table {
            XCTAssertEqual(
                VPNConfigurationAccess.mayCreateProfile(row.entry, removalPending: true), row.createsWhilePending,
                "\(row.entry)"
            )
        }
    }

    func testCreatingTheProfileOnceRemovalIsCleared() {
        // Only the system's own starts never create; every other path may save a new profile.
        for row in Self.table {
            let expected = row.entry != .widgetStart && row.entry != .systemSettingsStart
            XCTAssertEqual(VPNConfigurationAccess.mayCreateProfile(row.entry, removalPending: false), expected, "\(row.entry)")
        }
    }

    func testNoAutomaticPathCreatesOrStartsWhilePending() {
        for entry in VPNConfigurationEntry.allCases where entry.isAutomatic {
            XCTAssertFalse(VPNConfigurationAccess.mayStart(entry, removalPending: true), "\(entry) starts")
            XCTAssertFalse(VPNConfigurationAccess.mayCreateProfile(entry, removalPending: true), "\(entry) creates")
            XCTAssertFalse(VPNConfigurationAccess.clearsRemoval(entry), "\(entry) clears")
            XCTAssertFalse(
                VPNConfigurationAccess.maySaveProfile(entry, removalPending: true, hasConfiguration: false),
                "\(entry) saves a profile that does not exist"
            )
        }
    }

    func testSavingAnExistingProfileIsAllowedWhilePending() {
        // A refresh keeps an installed profile current; it just never installs one.
        XCTAssertTrue(VPNConfigurationAccess.maySaveProfile(.subscriptionRefresh, removalPending: true, hasConfiguration: true))
        XCTAssertFalse(VPNConfigurationAccess.maySaveProfile(.subscriptionRefresh, removalPending: true, hasConfiguration: false))
        XCTAssertTrue(VPNConfigurationAccess.maySaveProfile(.subscriptionImport, removalPending: true, hasConfiguration: true))
        XCTAssertFalse(VPNConfigurationAccess.maySaveProfile(.subscriptionImport, removalPending: true, hasConfiguration: false))
        // A single node lives only in the profile, so an explicit import saves it before Connect.
        XCTAssertTrue(VPNConfigurationAccess.maySaveProfile(.singleNodeImport, removalPending: true, hasConfiguration: false))
    }

    func testClearingCases() {
        for row in Self.table {
            XCTAssertEqual(VPNConfigurationAccess.clearsRemoval(row.entry), row.clears, "\(row.entry)")
        }
    }

    /// The table must say what the real gate does: the controller calls `beginConnect(automatic:)` with
    /// `isAutomatic`, so a path the table calls automatic cannot clear a pending removal.
    func testTableAgreesWithTheConnectGate() throws {
        let name = "vpn-configuration-access-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let gate = VPNConfigurationRemoval.ConnectGate(defaults: defaults)

        // The two system starts do not go through `beginConnect`: a receipt or a connected stamped profile clears them.
        let viaGate = VPNConfigurationEntry.allCases.filter { $0 != .widgetStart && $0 != .systemSettingsStart }
        for entry in viaGate where VPNConfigurationAccess.mayStart(entry, removalPending: true) || entry.isAutomatic {
            gate.requireExplicitConnect()
            let allowed = VPNConfigurationRemoval.beginConnect(automatic: entry.isAutomatic, in: defaults)
            XCTAssertEqual(allowed, !entry.isAutomatic, "\(entry)")
            XCTAssertEqual(
                VPNConfigurationRemoval.requiresExplicitConnect(in: defaults), entry.isAutomatic, "\(entry) leaves the gate"
            )
            XCTAssertEqual(VPNConfigurationAccess.clearsRemoval(entry), !entry.isAutomatic, "\(entry)")
        }
        // With nothing pending an automatic path runs.
        defaults.removePersistentDomain(forName: name)
        XCTAssertTrue(VPNConfigurationRemoval.beginConnect(automatic: true, in: defaults))
    }

    @MainActor
    func testRemovalReportsEachFailureAndGoesOn() async throws {
        struct RemovalFailure: Error {}
        let name = "vpn-configuration-failed-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let gate = VPNConfigurationRemoval.ConnectGate(defaults: defaults)
        var saved = [1, 2, 3]
        var reported = 0
        let remaining = try await gate.removeAll(
            load: { saved },
            remove: { id in
                if id == 2 { throw RemovalFailure() }
                saved.removeAll { $0 == id }
            },
            failed: { _ in reported += 1 }
        )
        XCTAssertEqual(reported, 1)
        XCTAssertEqual(remaining, [2])
        // A partial failure keeps automatic starts paused until a manual connect.
        XCTAssertTrue(gate.requiresExplicitConnect())
        XCTAssertFalse(gate.beginConnect(automatic: true))
        XCTAssertTrue(gate.beginConnect(automatic: false))
        XCTAssertFalse(gate.requiresExplicitConnect())
    }
}
