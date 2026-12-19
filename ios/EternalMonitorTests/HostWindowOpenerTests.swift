import XCTest
@testable import EternalMonitor

/// EternalMonitor4CSP fork: asking the PC to show its own app's window here.
final class HostWindowOpenerTests: XCTestCase {
    func testOpeningSendsTheOpenHostActionWithAnIdAboveThePickersAndTakesItsAnswer() {
        var opener = HostWindowOpener()
        let ask = opener.open(nowUs: 10)
        XCTAssertEqual(ask, [WireInputEvent(inputVer: 1, kind: 9, phase: 0, buttons: 0,
            eventId: 0, xNorm: 0x8000, yNorm: 0, keycode: 3, clientTimeUs: 10)])
        XCTAssertEqual(opener.state, .opening)
        // Another id's answer, such as the window list's, is not this one.
        XCTAssertFalse(opener.receive(.moved(listId: 1, index: 0, status: .moved)))
        XCTAssertTrue(opener.receive(.moved(listId: 0x8000, index: 0, status: .noScreen)))
        XCTAssertEqual(opener.state, .done(.noScreen))
        XCTAssertFalse(opener.receive(.moved(listId: 0x8000, index: 0, status: .moved)))
        XCTAssertEqual(opener.open(nowUs: 20).map(\.xNorm), [0x8001])
    }

    func testPressingAgainWhileWaitingSendsNothing() {
        var opener = HostWindowOpener()
        _ = opener.open(nowUs: 0)
        XCTAssertEqual(opener.open(nowUs: 1), [])
    }

    func testALostAnswerIsAskedForAgainThenGivenUp() {
        var opener = HostWindowOpener()
        _ = opener.open(nowUs: 0)
        XCTAssertEqual(opener.tick(nowUs: 100_000).events, [])
        var sent = 1
        var now: UInt64 = 0
        while true {
            now += WindowPicker.retryAfterUs
            let (changed, events) = opener.tick(nowUs: now)
            if changed { break }
            XCTAssertEqual(events.map(\.xNorm), [0x8000])
            sent += events.count
        }
        XCTAssertEqual(sent, WindowPicker.maxAsks)
        XCTAssertEqual(opener.state, .unanswered)
        XCTAssertFalse(opener.waiting)
    }

    func testResetDropsALateAnswer() {
        var opener = HostWindowOpener()
        _ = opener.open(nowUs: 0)
        opener.reset()
        XCTAssertEqual(opener.state, .idle)
        XCTAssertFalse(opener.receive(.moved(listId: 0x8000, index: 0, status: .moved)))
    }

    func testIdsWrapBackAboveThePickers() {
        var opener = HostWindowOpener()
        for _ in 0..<0x8000 { opener.reset() }
        XCTAssertGreaterThanOrEqual(opener.open(nowUs: 0).first?.xNorm ?? 0, 0x8000)
    }
}
