import XCTest
@testable import EternalMonitor

/// EternalMonitor4CSP fork: Apple Pencil double taps and squeezes.
final class PencilActionRelayTests: XCTestCase {
    func testADoubleTapIsOneEventWithThePencilsPoint() {
        let events = PencilActionRelay.doubleTap(at: .init(x: 100, y: 200), timeUs: 7)
        XCTAssertEqual(events, [WireInputEvent(inputVer: 1, kind: 8, phase: 0, buttons: 1,
            eventId: 0, xNorm: 100, yNorm: 200, keycode: 1, clientTimeUs: 7)])
        // Not hovering: no point.
        let away = PencilActionRelay.doubleTap(at: nil, timeUs: 8)
        XCTAssertEqual(away.map(\.buttons), [0])
        XCTAssertEqual(away.map(\.xNorm), [0])
    }

    func testASqueezeSendsOnceWhenItEnds() {
        XCTAssertEqual(PencilActionRelay.squeeze(.began, at: nil, timeUs: 1), [])
        XCTAssertEqual(PencilActionRelay.squeeze(.changed, at: nil, timeUs: 2), [])
        let events = PencilActionRelay.squeeze(.ended, at: .init(x: 5, y: 6), timeUs: 3)
        XCTAssertEqual(events.map(\.keycode), [2])
        XCTAssertEqual(events.map(\.kind), [8])
        XCTAssertEqual(events.map(\.buttons), [1])
        XCTAssertEqual(PencilActionRelay.squeeze(.began, at: nil, timeUs: 4), [])
        XCTAssertEqual(PencilActionRelay.squeeze(.cancelled, at: nil, timeUs: 5), [])
    }
}
