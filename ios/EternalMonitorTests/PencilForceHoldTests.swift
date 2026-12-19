import XCTest
@testable import EternalMonitor

/// EternalMonitor4CSP fork: Pencil samples wait for their measured force.
final class PencilForceHoldTests: XCTestCase {
    private func sample(_ phase: UInt8, pressure: CGFloat, timeUs: UInt64) -> WireInputEvent {
        PencilReading(point: .init(x: 100, y: 100), force: pressure, maximumForce: 1,
            altitude: .pi / 2, azimuth: 0, timeUs: timeUs).event(phase: phase, contact: true)
    }

    func testSettledSamplesPassStraightThrough() {
        var hold = PencilForceHold()
        let down = sample(0, pressure: 0.3, timeUs: 1)
        XCTAssertEqual(hold.push([down], pending: nil, nowUs: 0), [down])
        XCTAssertNil(hold.dueUs)
    }

    func testEstimatedSamplesWaitAndTakeTheMeasuredForce() {
        var hold = PencilForceHold()
        // The estimate iPadOS gave every stroke on the owner's iPad.
        XCTAssertEqual(hold.push([sample(0, pressure: 0.067, timeUs: 1)], pending: 1, nowUs: 0), [])
        XCTAssertEqual(hold.push([sample(1, pressure: 0.067, timeUs: 2)], pending: 2, nowUs: 4_000), [])
        // A settled sample still waits behind them: order is kept.
        XCTAssertEqual(hold.push([sample(1, pressure: 0.2, timeUs: 3)], pending: nil, nowUs: 8_000), [])
        XCTAssertEqual(hold.dueUs, PencilForceHold.limitUs)

        // The second's force arrives first: nothing can go yet.
        XCTAssertEqual(hold.update(index: 2, pressure: 15, nowUs: 20_000), [])
        let out = hold.update(index: 1, pressure: 5, nowUs: 24_000)
        XCTAssertEqual(out.map(\.phase), [0, 1, 1])
        XCTAssertEqual(out.map(\.pressureX1000), [5, 15, 200])
        XCTAssertNil(hold.dueUs)
    }

    func testASampleWhoseForceNeverComesGoesWithTheEstimateAtTheLimit() {
        var hold = PencilForceHold()
        _ = hold.push([sample(0, pressure: 0.067, timeUs: 1)], pending: 1, nowUs: 0)
        XCTAssertEqual(hold.release(nowUs: PencilForceHold.limitUs - 1), [])
        let out = hold.release(nowUs: PencilForceHold.limitUs)
        XCTAssertEqual(out.map(\.pressureX1000), [67])
        // A late update changes nothing already sent.
        XCTAssertEqual(hold.update(index: 1, pressure: 5, nowUs: 60_000), [])
    }

    func testAMidStrokeSampleWhoseForceNeverComesTakesTheLastSentPressure() {
        var hold = PencilForceHold()
        XCTAssertEqual(hold.push([sample(0, pressure: 0.3, timeUs: 1)], pending: nil, nowUs: 0).count, 1)
        XCTAssertEqual(hold.push([sample(1, pressure: 0.067, timeUs: 2)], pending: 2, nowUs: 1_000), [])
        let out = hold.release(nowUs: 1_000 + PencilForceHold.limitUs)
        XCTAssertEqual(out.map(\.pressureX1000), [300])
        // A new stroke starts afresh: its first sample keeps the estimate.
        _ = hold.push([sample(2, pressure: 0, timeUs: 3)], pending: nil, nowUs: 60_000)
        _ = hold.push([sample(0, pressure: 0.067, timeUs: 4)], pending: 4, nowUs: 70_000)
        XCTAssertEqual(hold.release(nowUs: 70_000 + PencilForceHold.limitUs).map(\.pressureX1000), [67])
    }

    func testTheEndAndHoverWaitBehindHeldSamples() {
        var hold = PencilForceHold()
        _ = hold.push([sample(0, pressure: 0.067, timeUs: 1)], pending: 1, nowUs: 0)
        let end = sample(2, pressure: 0.067, timeUs: 2)
        XCTAssertEqual(hold.push([end], pending: nil, nowUs: 1_000), [])
        let out = hold.update(index: 1, pressure: 3, nowUs: 2_000)
        XCTAssertEqual(out.map(\.phase), [0, 2])
        // An end carries no pressure; the update leaves it at zero.
        XCTAssertEqual(out.map(\.pressureX1000), [3, 0])
    }

    func testFlushSendsEverythingHeldForACancel() {
        var hold = PencilForceHold()
        _ = hold.push([sample(0, pressure: 0.067, timeUs: 1)], pending: 1, nowUs: 0)
        _ = hold.push([sample(1, pressure: 0.067, timeUs: 2)], pending: 2, nowUs: 1_000)
        XCTAssertEqual(hold.flush().count, 2)
        XCTAssertNil(hold.dueUs)
        XCTAssertEqual(hold.release(nowUs: 99_000), [])
    }
}
