import XCTest
@testable import EternalMonitor

/// EternalMonitor4CSP fork: the Apple Pencil Pro's barrel roll on pen samples.
final class PenRollTests: XCTestCase {
    func testRollIsClockwiseTenthsOfADegree() {
        XCTAssertEqual(penRollDegX10(radians: 0), 0)
        XCTAssertEqual(penRollDegX10(radians: .pi / 2), 900)
        XCTAssertEqual(penRollDegX10(radians: -.pi / 2), 2700)
        XCTAssertEqual(penRollDegX10(radians: 2 * .pi), 0)
        XCTAssertEqual(penRollDegX10(radians: 2 * .pi - 0.00001), 0)
        XCTAssertEqual(penRollDegX10(radians: 5 * .pi), 1800)
        XCTAssertNil(penRollDegX10(radians: .nan))
    }

    func testASampleWaitingForItsRollTakesTheLastMeasuredOne() {
        var tracker = PenRollTracker()
        // Nothing measured yet: the estimate goes.
        XCTAssertEqual(tracker.sample(0, pending: true), 0)
        tracker.updated(1.2)
        XCTAssertEqual(tracker.sample(0, pending: true), 1.2)
        XCTAssertEqual(tracker.sample(0.4, pending: false), 0.4)
        XCTAssertEqual(tracker.sample(0, pending: true), 0.4)
        // Hover: zero is not known; anything else is measured.
        XCTAssertEqual(tracker.hover(0), 0.4)
        XCTAssertEqual(tracker.hover(-0.3), -0.3)
        XCTAssertEqual(tracker.sample(0, pending: true), -0.3)
    }

    func testARollingSampleKeepsItsTouchTime() {
        var sequence = InputEventSequencer()
        let reading = PencilReading(point: .init(x: 1, y: 2), force: 0.5, maximumForce: 1,
            altitude: .pi / 2, azimuth: 0, roll: .pi, timeUs: 9)
        let sent = sequence.packets([reading.event(phase: 1, contact: true)], timeUs: 500)
        XCTAssertEqual(sent.map(\.clientTimeUs), [9])
    }

    func testARollingSampleIsInputVersion3() {
        let reading = PencilReading(point: .init(x: 1, y: 2), force: 0.5, maximumForce: 1,
            altitude: .pi / 2, azimuth: 0, roll: .pi, timeUs: 9)
        let event = reading.event(phase: 1, contact: true)
        XCTAssertEqual(event.inputVer, 3)
        XCTAssertEqual(event.rollDegX10, 1800)
        let plain = PencilReading(point: .init(x: 1, y: 2), force: 0.5, maximumForce: 1,
            altitude: .pi / 2, azimuth: 0, timeUs: 9)
        XCTAssertEqual(plain.event(phase: 1, contact: true).inputVer, 2)
    }
}
