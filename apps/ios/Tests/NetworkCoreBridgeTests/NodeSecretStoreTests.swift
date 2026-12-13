@testable import NetworkCoreBridge
import XCTest
import Security

final class NodeSecretStoreTests: XCTestCase {
    func testCleanUpKeepsTheSavedKeyAndTheKeysOfSavesOnTheirWay() {
        let saved = NodeSecretStore.versionedAccount("saved")
        let inFlight = NodeSecretStore.versionedAccount("in-flight")
        let older = [NodeSecretStore.versionedAccount("old-1"), NodeSecretStore.versionedAccount("old-2")]
        // The fixed account and the store's other values are no key versions.
        let others = [
            NodeSecretStore.tunnelProfileAccount,
            SubscriptionGroups.keychainAccount,
            NodeLibrary.keychainAccount,
            AnxLicense.keychainAccount,
            MitmProfileBundle.accountPrefix + "0",
        ]
        let accounts = others + [older[0], saved, inFlight, older[1]]
        XCTAssertEqual(NodeSecretStore.staleNodeKeyAccounts(accounts, keeping: ["saved", "in-flight"]), older)
    }

    func testKeyOfTheProfileSavedLastSurvivesTheCleanUp() {
        // 0.3.0-beta.11: two saves ran at once and each kept only the key it wrote itself, so the clean-up of the
        // save that finished first removed the key of the profile that stayed in the system settings. The key the
        // saved profile names, and that of a save still on its way, stay.
        let first = NodeSecretStore.versionedAccount("first")
        let second = NodeSecretStore.versionedAccount("second")
        XCTAssertEqual(NodeSecretStore.staleNodeKeyAccounts([first, second], keeping: ["first", "second"]), [])
        XCTAssertEqual(NodeSecretStore.staleNodeKeyAccounts([first, second], keeping: ["second"]), [first])
        XCTAssertEqual(NodeSecretStore.staleNodeKeyAccounts([first, second], keeping: []), [first, second])
    }

    func testRemovalDeletesOnlyProfileCredentialsAndCanBeRepeated() throws {
        let unrelated = [
            SubscriptionGroups.keychainAccount,
            NodeLibrary.keychainAccount,
            MeshNetworkLibrary.secretAccount("mesh"),
            MeshNetworkLibrary.privateKeyAccount("mesh"),
            MitmProfileBundle.accountPrefix + "0",
            "default-settings",
        ]
        var accounts = unrelated + [
            NodeSecretStore.tunnelProfileAccount,
            NodeSecretStore.versionedAccount("old"),
            NodeSecretStore.versionedAccount("current"),
        ]

        for _ in 0..<2 {
            try NodeSecretStore.removeTunnelProfileCredentials(
                listAccounts: { accounts },
                deleteAccount: { account in accounts.removeAll { $0 == account } }
            )
            XCTAssertEqual(accounts, unrelated)
        }
    }

    func testRemovalReportsFailedDeleteAfterTryingOtherProfileAccounts() throws {
        let first = NodeSecretStore.versionedAccount("first")
        let second = NodeSecretStore.versionedAccount("second")
        var accounts = [NodeSecretStore.tunnelProfileAccount, first, second]
        let failure = NodeSecretStore.Failure(status: errSecInteractionNotAllowed)
        XCTAssertThrowsError(try NodeSecretStore.removeTunnelProfileCredentials(
            listAccounts: { accounts },
            deleteAccount: { account in
                if account == first { throw failure }
                accounts.removeAll { $0 == account }
            }
        )) { error in
            XCTAssertEqual(error as? NodeSecretStore.Failure, failure)
        }
        XCTAssertEqual(accounts, [first])

        try NodeSecretStore.removeTunnelProfileCredentials(
            listAccounts: { accounts },
            deleteAccount: { account in accounts.removeAll { $0 == account } }
        )
        XCTAssertTrue(accounts.isEmpty)
    }

    func testRemovalAttemptsFixedAccountWhenListingFails() {
        let failure = NodeSecretStore.Failure(status: errSecInteractionNotAllowed)
        var attempted: [String] = []
        XCTAssertThrowsError(try NodeSecretStore.removeTunnelProfileCredentials(
            listAccounts: { throw failure },
            deleteAccount: { attempted.append($0) }
        )) { error in
            XCTAssertEqual(error as? NodeSecretStore.Failure, failure)
        }
        XCTAssertEqual(attempted, [NodeSecretStore.tunnelProfileAccount])
    }

    func testOnlyALockedKeychainCountsAsReadableLater() {
        // The app reads its subscription groups again after the first unlock and refuses to overwrite them until
        // then; a failure that repeats on every read must not block every write for good.
        XCTAssertTrue(NodeSecretStore.Failure(status: errSecInteractionNotAllowed).isLockedUntilFirstUnlock)
        XCTAssertFalse(NodeSecretStore.Failure(status: errSecDecode).isLockedUntilFirstUnlock)
        XCTAssertFalse(NodeSecretStore.Failure(status: errSecMissingEntitlement).isLockedUntilFirstUnlock)
    }
}
