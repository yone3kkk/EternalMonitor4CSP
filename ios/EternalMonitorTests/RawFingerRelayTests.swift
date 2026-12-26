import XCTest
@testable import EternalMonitor

/// EternalMonitor4CSP fork: raw fingers for a PC with `moreRawFingers`.
final class RawFingerRelayTests: XCTestCase {
    private func point(_ x: UInt16) -> TouchRelayMachine.Point { .init(x: x, y: 1_000) }

    func testContactsCarryIdRadiusAndPhases() {
        var fingers = RawFingerRelayMachine<Int>()
        let down = fingers.began(1, at: point(100), radius: 21.54, tolerance: 5.2, timeUs: 10)
        XCTAssertEqual(down.count, 1)
        XCTAssertEqual(down[0].kind, 7)
        XCTAssertEqual(down[0].inputVer, 1)
        XCTAssertEqual(down[0].phase, 0)
        XCTAssertEqual(down[0].keycode, 1)
        XCTAssertEqual(down[0].pressureX1000, 215)
        XCTAssertEqual(down[0].scrollDx, 52)
        XCTAssertEqual(down[0].xNorm, 100)

        let other = fingers.began(2, at: point(300), radius: 10, tolerance: 2, timeUs: 11)
        XCTAssertEqual(other[0].keycode, 2)

        let move = fingers.moved(1, at: point(150), radius: 40, tolerance: 5, timeUs: 12)
        XCTAssertEqual(move.map(\.phase), [1])
        XCTAssertEqual(move[0].keycode, 1)
        XCTAssertEqual(move[0].pressureX1000, 400)
        XCTAssertEqual(move[0].xNorm, 150)

        let up = fingers.ended(1, at: nil, radius: nil, tolerance: nil, cancelled: false, timeUs: 13)
        XCTAssertEqual(up.map(\.phase), [2])
        XCTAssertEqual(up[0].xNorm, 150, "ends where it was last seen")
        XCTAssertTrue(fingers.moved(1, at: point(1), radius: 1, tolerance: 1, timeUs: 14).isEmpty)
        XCTAssertTrue(fingers.ended(1, at: nil, radius: nil, tolerance: nil, cancelled: false, timeUs: 14).isEmpty)
    }

    func testCancelAllEndsEveryFingerOnce() {
        var fingers = RawFingerRelayMachine<Int>()
        _ = fingers.began(1, at: point(100), radius: 10, tolerance: 1, timeUs: 1)
        _ = fingers.began(2, at: point(200), radius: 10, tolerance: 1, timeUs: 1)
        let cancelled = fingers.cancelAll(timeUs: 2)
        XCTAssertEqual(cancelled.map(\.phase), [3, 3])
        XCTAssertEqual(cancelled.map(\.keycode), [1, 2])
        XCTAssertTrue(fingers.isEmpty)
        XCTAssertTrue(fingers.cancelAll(timeUs: 3).isEmpty)
    }

    func testARepeatedKeyCancelsItsOldContactAndSensorsAreSanitized() {
        var fingers = RawFingerRelayMachine<Int>()
        _ = fingers.began(1, at: point(100), radius: 10, tolerance: 1, timeUs: 1)
        let again = fingers.began(1, at: point(200), radius: .nan, tolerance: -3, timeUs: 2)
        XCTAssertEqual(again.map(\.phase), [3, 0])
        XCTAssertEqual(again[0].keycode, 1)
        XCTAssertEqual(again[1].keycode, 2)
        XCTAssertEqual(again[1].pressureX1000, 0)
        XCTAssertEqual(again[1].scrollDx, 0)
        let huge = fingers.moved(1, at: point(200), radius: 1e9, tolerance: 1e9, timeUs: 3)
        XCTAssertEqual(huge[0].pressureX1000, .max)
        XCTAssertEqual(huge[0].scrollDx, .max)
    }
}
