import Foundation
import NetworkCoreBridge
import XCTest

final class TunnelSettingsWriterTests: XCTestCase {
    func testStoppedWriteDrainsBeforeTheNextIncarnationSubmits() throws {
        let queue = DispatchQueue(label: "test.tunnel-settings")
        let writer = TunnelSettingsWriter(queue: queue)
        var oldReply: TunnelSettingsWriter.Completion?
        var newReply: TunnelSettingsWriter.Completion?
        var applied: [String] = []
        var cancellations = 0

        try queue.sync {
            let old = try XCTUnwrap(writer.begin())
            writer.submit(old, apply: { oldReply = $0 }, completion: { error in
                if error is TunnelSettingsWriter.Cancelled { cancellations += 1 }
                if error == nil { applied.append("old") }
            })
            writer.end()

            let current = try XCTUnwrap(writer.begin())
            writer.submit(current, apply: { newReply = $0 }, completion: { error in
                if error == nil { applied.append("current") }
            })
            XCTAssertEqual(cancellations, 1)
            XCTAssertNil(newReply)
        }

        let finishOld = try XCTUnwrap(oldReply)
        finishOld(nil)
        try queue.sync {
            XCTAssertEqual(cancellations, 1)
            XCTAssertTrue(applied.isEmpty)
            let finishNew = try XCTUnwrap(newReply)
            finishOld(nil)
            finishNew(nil)
        }
        queue.sync {
            XCTAssertEqual(cancellations, 1)
            XCTAssertEqual(applied, ["current"])
        }
    }

    func testFailureDoesNotReportSuccessAndCancelledQueuedWriteIsNeverIssued() throws {
        struct Failure: Error {}
        let queue = DispatchQueue(label: "test.tunnel-settings")
        let writer = TunnelSettingsWriter(queue: queue)
        var firstReply: TunnelSettingsWriter.Completion?
        var secondReply: TunnelSettingsWriter.Completion?
        var failed = false
        var issued = false
        var cancelled = false

        let current = try queue.sync {
            let first = try XCTUnwrap(writer.begin())
            writer.submit(first, apply: { firstReply = $0 }, completion: { failed = $0 is Failure })
            return first
        }
        try XCTUnwrap(firstReply)(Failure())
        try queue.sync {
            XCTAssertTrue(failed)
            writer.submit(current, apply: { secondReply = $0 }, completion: { _ in })
            writer.end()
            let next = try XCTUnwrap(writer.begin())
            writer.submit(next, apply: { _ in issued = true }, completion: {
                cancelled = $0 is TunnelSettingsWriter.Cancelled
            })
            writer.end()
            XCTAssertTrue(cancelled)
            XCTAssertFalse(issued)
        }
        try XCTUnwrap(secondReply)(nil)
        queue.sync {
            XCTAssertFalse(issued)
        }
    }
}
