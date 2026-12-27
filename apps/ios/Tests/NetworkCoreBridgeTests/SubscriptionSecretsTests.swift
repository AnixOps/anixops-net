@testable import NetworkCoreBridge
import Security
import XCTest

final class SubscriptionSecretsTests: XCTestCase {
    private let report = """
    {"nodes":[{"id":"a","name":"Tokyo","protocol":"trojan","server":"a.example","port":443,
     "outbound":{"type":"trojan","server":"a.example","port":443,"password":"pa"}}],
    "unsupported":[]}
    """

    private let failure = NodeSecretStore.Failure(status: errSecInteractionNotAllowed)
    private let groupsAccount = SubscriptionGroups.keychainAccount
    private let libraryAccount = NodeLibrary.keychainAccount
    private let old = [
        SubscriptionGroups.keychainAccount: "old groups",
        NodeLibrary.keychainAccount: "old library",
    ]

    /// An in-memory Keychain that fails the writes named, each once: putting the old values back works again.
    private final class Store {
        var items: [String: String]
        var failingSaves: Set<String> = []
        var failingDeletes: Set<String> = []
        let failure = NodeSecretStore.Failure(status: errSecInteractionNotAllowed)

        init(_ items: [String: String] = [:]) {
            self.items = items
        }

        func write(_ groups: SubscriptionGroups) throws {
            try SubscriptionSecrets.write(
                groups,
                read: { self.items[$0] },
                save: { value, account in
                    if self.failingSaves.remove(account) != nil { throw self.failure }
                    self.items[account] = value
                },
                delete: { account in
                    if self.failingDeletes.remove(account) != nil { throw self.failure }
                    // As `NodeSecretStore.delete`: an item that is not there is no error.
                    self.items[account] = nil
                }
            )
        }
    }

    private func groups(active: Bool = true) throws -> SubscriptionGroups {
        let group = SubscriptionGroup(
            id: "g", name: "Group",
            library: NodeLibrary(
                report: try NativeImportReport.decoded(from: Data(report.utf8)), subscriptionURL: nil, keeping: "a"
            )
        )
        return SubscriptionGroups(groups: [group], activeID: active ? group.id : nil)
    }

    private func assertFails(_ store: Store, _ groups: SubscriptionGroups) {
        XCTAssertThrowsError(try store.write(groups)) { error in
            XCTAssertEqual(error as? NodeSecretStore.Failure, failure)
        }
    }

    func testWritesTheGroupsAndTheActiveLibrary() throws {
        let store = Store(old)
        let next = try groups()
        try store.write(next)
        XCTAssertEqual(store.items[groupsAccount], try next.keychainValue())
        XCTAssertEqual(store.items[libraryAccount], try next.activeLibrary()?.keychainValue())
    }

    func testAFailedGroupsWriteLeavesBothAsTheyWere() throws {
        let store = Store(old)
        store.failingSaves = [groupsAccount]
        assertFails(store, try groups())
        XCTAssertEqual(store.items, old)
    }

    func testAFailedLibraryWritePutsTheGroupsBack() throws {
        let store = Store(old)
        store.failingSaves = [libraryAccount]
        assertFails(store, try groups())
        XCTAssertEqual(store.items, old)
    }

    func testAFailedFirstWriteLeavesNothingBehind() throws {
        let store = Store()
        store.failingSaves = [libraryAccount]
        assertFails(store, try groups())
        XCTAssertEqual(store.items, [:])
    }

    func testAFailedLibraryDeleteIsReportedAndPutsTheGroupsBack() throws {
        let store = Store(old)
        store.failingDeletes = [libraryAccount]
        assertFails(store, try groups(active: false))
        XCTAssertEqual(store.items, old)
    }

    func testRemovingALibraryThatIsNotThereIsNoError() throws {
        let store = Store()
        let next = try groups(active: false)
        try store.write(next)
        XCTAssertEqual(store.items, [groupsAccount: try next.keychainValue()])
        XCTAssertNoThrow(try NodeSecretStore.checkDelete(errSecItemNotFound))
        XCTAssertThrowsError(try NodeSecretStore.checkDelete(errSecInteractionNotAllowed))
    }
}
