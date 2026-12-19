import XCTest
@testable import EternalMonitor

/// EternalMonitor4CSP fork: picking one of the PC's windows to move here.
final class WindowPickerTests: XCTestCase {
    private func entry(_ listId: UInt16, _ index: UInt8, of count: UInt8, _ title: String = "t") -> WindowListMessage {
        .entry(WindowEntry(listId: listId, count: count, index: index, flags: 0, app: "app", title: title))
    }

    func testOpeningAsksForANewListAndEntriesInAnyOrderMakeIt() {
        var picker = WindowPicker()
        let ask = picker.open(nowUs: 10)
        XCTAssertEqual(ask, [WireInputEvent(inputVer: 1, kind: 9, phase: 0, buttons: 0,
            eventId: 0, xNorm: 1, yNorm: 0, keycode: 1, clientTimeUs: 10)])
        XCTAssertEqual(picker.list, .loading)
        XCTAssertFalse(picker.receive(entry(1, 1, of: 2, "b")))
        XCTAssertFalse(picker.receive(entry(1, 1, of: 2, "b")))
        XCTAssertTrue(picker.receive(entry(1, 0, of: 2, "a")))
        guard case .ready(let windows) = picker.list else { return XCTFail("\(picker.list)") }
        XCTAssertEqual(windows.map(\.title), ["a", "b"])
        XCTAssertEqual(picker.open(nowUs: 20).map(\.xNorm), [2])
    }

    func testAnEmptyListIsReady() {
        var picker = WindowPicker()
        _ = picker.open(nowUs: 0)
        XCTAssertTrue(picker.receive(entry(1, 0, of: 0, "")))
        XCTAssertEqual(picker.list, .ready([]))
    }

    func testEntriesOfAnotherListOrAClosedPickerAreIgnored() {
        var picker = WindowPicker()
        _ = picker.open(nowUs: 0)
        XCTAssertFalse(picker.receive(entry(9, 0, of: 1)))
        picker.close()
        XCTAssertFalse(picker.receive(entry(1, 0, of: 1)))
        XCTAssertEqual(picker.list, .closed)
        // The next list does not take the closed one's late entries.
        _ = picker.open(nowUs: 0)
        XCTAssertFalse(picker.receive(entry(1, 0, of: 1)))
        XCTAssertEqual(picker.list, .loading)
    }

    func testAMissingEntryIsAskedForAgainWithTheSameIdThenGivenUpOn() {
        var picker = WindowPicker()
        _ = picker.open(nowUs: 0)
        _ = picker.receive(entry(1, 0, of: 2))
        XCTAssertTrue(picker.tick(nowUs: 499_999).events.isEmpty)
        let again = picker.tick(nowUs: 500_000)
        XCTAssertEqual(again.events.map(\.xNorm), [1])
        XCTAssertEqual(again.events.map(\.keycode), [1])
        _ = picker.tick(nowUs: 1_000_000)
        _ = picker.tick(nowUs: 1_500_000)
        let last = picker.tick(nowUs: 2_000_000)
        XCTAssertTrue(last.changed)
        XCTAssertTrue(last.events.isEmpty)
        XCTAssertEqual(picker.list, .unanswered)
        XCTAssertFalse(picker.waiting)
    }

    func testChoosingMovesTheWindowAndTheAnswerSaysHowItWent() {
        var picker = WindowPicker()
        _ = picker.open(nowUs: 0)
        _ = picker.receive(entry(1, 0, of: 2))
        _ = picker.receive(entry(1, 1, of: 2))
        XCTAssertTrue(picker.choose(2, nowUs: 5).isEmpty)
        let move = picker.choose(1, nowUs: 5)
        XCTAssertEqual(move.map(\.keycode), [2])
        XCTAssertEqual(move.map(\.xNorm), [1])
        XCTAssertEqual(move.map(\.yNorm), [1])
        XCTAssertEqual(picker.pick, .moving(index: 1))
        // A second pick waits for the first.
        XCTAssertTrue(picker.choose(0, nowUs: 6).isEmpty)
        XCTAssertFalse(picker.receive(.moved(listId: 1, index: 0, status: .moved)))
        XCTAssertTrue(picker.receive(.moved(listId: 1, index: 1, status: .denied)))
        XCTAssertEqual(picker.pick, .done(index: 1, status: .denied))
        XCTAssertEqual(picker.choose(0, nowUs: 7).map(\.yNorm), [0])
    }

    func testAnUnansweredMoveIsSentAgainThenGivenUpOn() {
        var picker = WindowPicker()
        _ = picker.open(nowUs: 0)
        _ = picker.receive(entry(1, 0, of: 1))
        _ = picker.choose(0, nowUs: 1_000)
        XCTAssertEqual(picker.tick(nowUs: 501_000).events.map(\.keycode), [2])
        _ = picker.tick(nowUs: 1_001_000)
        _ = picker.tick(nowUs: 1_501_000)
        XCTAssertTrue(picker.tick(nowUs: 2_001_000).changed)
        XCTAssertEqual(picker.pick, .unanswered(index: 0))
    }

    // MARK: Wire, the bytes of proto/testdata/v2_vectors.txt

    private func bytes(_ hex: String) -> Data {
        Data(stride(from: 0, to: hex.count, by: 2).map {
            let start = hex.index(hex.startIndex, offsetBy: $0)
            return UInt8(hex[start..<hex.index(start, offsetBy: 2)], radix: 16)!
        })
    }

    func testTheWindowVectorsParseAndEncodeBack() throws {
        let entryBytes = bytes("454d026000002400785634123500000001000700030102000f434c495053747564696f5061696e740be7b79ae794bb2e636c6970")
        let (_, entryMessage) = try XCTUnwrap(Wire.parseControl(entryBytes))
        XCTAssertEqual(entryMessage, .windowList(.entry(WindowEntry(
            listId: 7, count: 3, index: 1, flags: WindowEntry.minimizedFlag,
            app: "CLIPStudioPaint", title: "線画.clip"))))
        XCTAssertEqual(Wire.encodeControl(sessionId: 0x1234_5678, msgSeq: 53, message: entryMessage), entryBytes)

        let movedBytes = bytes("454d0260000006007856341236000000010107000202")
        let (_, movedMessage) = try XCTUnwrap(Wire.parseControl(movedBytes))
        XCTAssertEqual(movedMessage, .windowList(.moved(listId: 7, index: 2, status: .denied)))
        XCTAssertEqual(Wire.encodeControl(sessionId: 0x1234_5678, msgSeq: 54, message: movedMessage), movedBytes)

        let moveBytes = bytes("454d022000001e0078563412340000000109000050000000070002000000000000000200000044420f0000000000")
        var picker = WindowPicker()
        for _ in 0..<7 { _ = picker.open(nowUs: 0) }
        for index: UInt8 in 0...2 { _ = picker.receive(entry(7, index, of: 3)) }
        var move = try XCTUnwrap(picker.choose(2, nowUs: 1_000_004).first)
        move.eventId = 80
        XCTAssertEqual(Wire.encodeControl(sessionId: 0x1234_5678, msgSeq: 52, message: .inputEvent(move)), moveBytes)
    }

    func testWindowListsRejectWhatRustRejects() {
        let valid = bytes("454d026000002400785634123500000001000700030102000f434c495053747564696f5061696e740be7b79ae794bb2e636c6970")
        XCTAssertNotNil(Wire.parseControl(valid))
        for (offset, value): (Int, UInt8) in [(16, 2), (17, 5), (18, 0), (20, 1), (20, 65), (21, 3)] {
            var bad = valid
            bad[offset] = value
            if offset == 18 { bad[19] = 0 }
            XCTAssertNil(Wire.parseControl(bad), "byte \(offset) = \(value)")
        }
        var badStatus = bytes("454d0260000006007856341236000000010107000202")
        badStatus[21] = 5
        XCTAssertNil(Wire.parseControl(badStatus))
        for cut in 16..<valid.count {
            XCTAssertNil(Wire.parseControl(valid.prefix(cut)), "cut at \(cut)")
        }
    }
}
