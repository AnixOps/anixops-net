import Foundation
import NetworkCoreBridge
import XCTest

final class TunnelPacketIngressTests: XCTestCase {
    func testLateReadFromStoppedIncarnationNeverReachesNextRuntime() throws {
        let queue = DispatchQueue(label: "test.packet-ingress")
        let lifecycle = DispatchQueue(label: "test.packet-lifecycle")
        let writer = TunnelSettingsWriter(queue: lifecycle)
        let first = try lifecycle.sync { try XCTUnwrap(writer.begin()) }
        var reads: [TunnelPacketIngress.Delivery] = []
        var old: [Data] = []
        var current: [Data] = []
        let ingress = TunnelPacketIngress(queue: queue) { reads.append($0) }

        ingress.attach(incarnation: first) { old.append(contentsOf: $0) }
        let late = try queue.sync { try XCTUnwrap(reads.first) }
        ingress.detach()
        let second = try lifecycle.sync {
            writer.end()
            return try XCTUnwrap(writer.begin())
        }
        ingress.attach(incarnation: second) { current.append(contentsOf: $0) }
        queue.sync {
            XCTAssertEqual(reads.count, 1)
        }

        late([Data([1])])
        let active = try queue.sync {
            XCTAssertTrue(old.isEmpty)
            XCTAssertTrue(current.isEmpty)
            XCTAssertEqual(reads.count, 2)
            return try XCTUnwrap(reads.last)
        }

        late([Data([2])])
        active([Data([3])])
        let afterStop = try queue.sync {
            XCTAssertEqual(current, [Data([3])])
            XCTAssertEqual(reads.count, 3)
            return try XCTUnwrap(reads.last)
        }

        ingress.detach()
        afterStop([Data([4])])
        queue.sync {
            XCTAssertTrue(old.isEmpty)
            XCTAssertEqual(current, [Data([3])])
            XCTAssertEqual(reads.count, 3)
        }
    }

    func testSecondRuntimeWithinSameIncarnationCannotReceiveFirstRuntimeRead() throws {
        let queue = DispatchQueue(label: "test.packet-ingress")
        let lifecycle = DispatchQueue(label: "test.packet-lifecycle")
        let writer = TunnelSettingsWriter(queue: lifecycle)
        let incarnation = try lifecycle.sync { try XCTUnwrap(writer.begin()) }
        var reads: [TunnelPacketIngress.Delivery] = []
        let ingress = TunnelPacketIngress(queue: queue) { reads.append($0) }

        ingress.attach(incarnation: incarnation) { _ in XCTFail("retired runtime received input") }
        let oldRead = try queue.sync { try XCTUnwrap(reads.first) }
        ingress.attach(incarnation: incarnation) { _ in XCTFail("old read reached successor") }
        oldRead([Data([1])])
        queue.sync {
            XCTAssertEqual(reads.count, 2)
        }
    }
}
