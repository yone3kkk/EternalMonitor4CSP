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
