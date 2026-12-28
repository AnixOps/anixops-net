import NetworkCoreBridge
import XCTest

/// Custom paths: the snapshot by member id, `mesh_set_paths` by virtual address (the desktop's mesh.test.ts too).
final class MeshPathsTests: XCTestCase {
    private let status: [String: Any] = [
        "self": ["id": "me", "address": "10.144.0.2/16"],
        "members": [
            ["id": "a", "address": "10.144.0.1/16"],
            ["id": "b", "address": "10.144.1.1/16"],
            ["id": "c"],
        ],
        "paths": [
            ["id": "p1", "target": ["subnet": "172.20.0.0/16"], "via": ["a", "b"], "state": "active"],
            ["id": "p2", "target": ["peer": "b"], "via": ["a"], "state": "fallback"],
        ],
    ]

    func testReadsTheSnapshotsPaths() {
        let paths = MeshPaths.current(status: status)
        XCTAssertEqual(paths.map(\.id), ["p1", "p2"])
        XCTAssertEqual(paths[0].draft, MeshPaths.Draft(isMember: false, target: "172.20.0.0/16", via: ["a", "b"]))
        XCTAssertEqual(paths[1].draft, MeshPaths.Draft(isMember: true, target: "b", via: ["a"]))
    }

    func testSendsTheWholeListByAddress() {
        XCTAssertEqual(
            MeshPaths.routing(status: status, remove: "p1"),
            [MeshRoutingPath(target: .peer("10.144.1.1"), via: ["10.144.0.1"])]
        )
        XCTAssertEqual(
            MeshPaths.routing(status: status, add: MeshPaths.Draft(isMember: false, target: "192.168.9.0/24", via: ["b"])),
            [
                MeshRoutingPath(target: .subnet("172.20.0.0/16"), via: ["10.144.0.1", "10.144.1.1"]),
                MeshRoutingPath(target: .peer("10.144.1.1"), via: ["10.144.0.1"]),
                MeshRoutingPath(target: .subnet("192.168.9.0/24"), via: ["10.144.1.1"]),
            ]
        )
    }

    func testReplacesTheSameTargetAndRefusesWhatCannotBeSent() {
        XCTAssertEqual(
            MeshPaths.routing(status: status, add: MeshPaths.Draft(isMember: true, target: "b", via: ["me"])),
            [
                MeshRoutingPath(target: .subnet("172.20.0.0/16"), via: ["10.144.0.1", "10.144.1.1"]),
                MeshRoutingPath(target: .peer("10.144.1.1"), via: ["10.144.0.2"]),
            ]
        )
        XCTAssertNil(MeshPaths.routing(status: status, add: MeshPaths.Draft(isMember: true, target: "c", via: ["a"])))
        XCTAssertNil(MeshPaths.routing(status: status, add: MeshPaths.Draft(isMember: false, target: "10.9.0.0/16", via: [])))
        XCTAssertNil(MeshPaths.routing(
            status: status,
            add: MeshPaths.Draft(isMember: false, target: "10.9.0.0/16", via: Array(repeating: "a", count: 7))
        ))
    }

    /// The snapshot names a node that is not a member now by its address: it is sent back as it is, so that the
    /// paths through it can still be removed.
    func testAPathThroughANodeThatLeftDoesNotBlockRemoval() {
        let left: [String: Any] = [
            "members": [[String: Any]](),
            "paths": [
                ["id": "p1", "target": ["subnet": "192.0.2.0/24"], "via": ["192.0.2.9"]],
                ["id": "p2", "target": ["peer": "192.0.2.8"], "via": ["192.0.2.9"]],
            ],
        ]
        XCTAssertEqual(
            MeshPaths.routing(status: left, remove: "p1"),
            [MeshRoutingPath(target: .peer("192.0.2.8"), via: ["192.0.2.9"])]
        )
    }

    func testBidirectionalIsKeptAndWrittenOnlyWhenOn() throws {
        var both = status
        both["paths"] = [
            ["id": "p1", "target": ["subnet": "172.20.0.0/16"], "via": ["a"], "state": "active", "bidirectional": true],
            ["id": "p2", "target": ["peer": "b"], "via": ["a"], "state": "active"],
        ]
        let drafts = MeshPaths.current(status: both).map(\.draft)
        XCTAssertEqual(drafts.map(\.bidirectional), [true, false])
        // Removing another path keeps the flag, and a path that is one-way never writes the field.
        let kept = try XCTUnwrap(MeshPaths.routing(status: both, remove: "p2"))
        XCTAssertEqual(kept.map { $0.json["bidirectional"] as? Bool }, [true])
        let list = try XCTUnwrap(MeshPaths.routing(status: both))
        XCTAssertNil(list[1].json["bidirectional"])
        XCTAssertTrue(MeshPaths.involvesBidirectional(list))
        XCTAssertFalse(MeshPaths.involvesBidirectional(try XCTUnwrap(MeshPaths.routing(status: both, remove: "p1"))))
        // A saved entry reads back with its flag; a missing or non-boolean one is one-way.
        XCTAssertTrue(MeshRoutingPath(json: ["to_peer": "192.0.2.9", "via": ["192.0.2.1"], "bidirectional": true])?.bidirectional == true)
        XCTAssertTrue(MeshRoutingPath(json: ["to_peer": "192.0.2.9", "via": ["192.0.2.1"], "bidirectional": "yes"])?.bidirectional == false)
        // The edit of a path keeps the option it was given.
        let edited = MeshPaths.Draft(isMember: false, target: "172.20.0.0/16", via: ["b"], bidirectional: false)
        XCTAssertEqual(try XCTUnwrap(MeshPaths.routing(status: both, remove: "p1", add: edited)).first { $0.json["to_subnet"] != nil }?.bidirectional, false)
    }
}
