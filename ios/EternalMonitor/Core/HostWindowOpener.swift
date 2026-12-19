import Foundation

/// EternalMonitor4CSP fork: asks the PC to show its own app's window on
/// this screen, for a PC that offers it (`HelloAck.hostCapWindows`).
///
/// The PC app lives in the tray, which stays on the PC's main monitor, so
/// someone looking only at this screen cannot open the PC app's settings
/// otherwise. The request is input kind 9 with `WindowPicker`'s layout and
/// the open-host action; the PC answers with a `.moved` message carrying
/// the request id. Asking again only brings the window to the front again,
/// so a lost answer is simply asked for again. Time is passed in, so the
/// retries are testable.
struct HostWindowOpener {
    static let actionOpenHost: UInt16 = 3
    /// Ids from here up, so an answer is never taken for one of
    /// `WindowPicker`'s, whose ids start at 1 and would take tens of
    /// thousands of lists to get here.
    static let firstId: UInt16 = 0x8000

    enum State: Equatable {
        case idle
        case opening
        case done(WindowMoveStatus)
        /// The PC did not say whether its window opened.
        case unanswered
    }

    private(set) var state: State = .idle
    private var requestId: UInt16 = firstId &- 1
    private var lastAskUs: UInt64 = 0
    private var asks = 0

    /// Whether `tick` has anything to retry.
    var waiting: Bool { state == .opening }

    /// Asks the PC to open its window here. Nothing while already asking.
    mutating func open(nowUs: UInt64) -> [WireInputEvent] {
        guard !waiting else { return [] }
        requestId = requestId &+ 1
        if requestId < Self.firstId { requestId = Self.firstId }
        state = .opening
        asks = 0
        return ask(nowUs: nowUs)
    }

    /// Forgets the last outcome; a late answer is then ignored.
    mutating func reset() {
        state = .idle
        requestId = requestId &+ 1
        if requestId < Self.firstId { requestId = Self.firstId }
    }

    /// Takes one message from the PC. Returns whether the state changed.
    @discardableResult
    mutating func receive(_ message: WindowListMessage) -> Bool {
        guard case .moved(let id, _, let status) = message,
              id == requestId, state == .opening else { return false }
        state = .done(status)
        return true
    }

    /// Asks again while the PC has not answered. Returns whether the state
    /// changed, and what to send.
    mutating func tick(nowUs: UInt64) -> (changed: Bool, events: [WireInputEvent]) {
        guard waiting, nowUs &- lastAskUs >= WindowPicker.retryAfterUs else { return (false, []) }
        guard asks < WindowPicker.maxAsks else {
            state = .unanswered
            return (true, [])
        }
        return (false, ask(nowUs: nowUs))
    }

    private mutating func ask(nowUs: UInt64) -> [WireInputEvent] {
        asks += 1
        lastAskUs = nowUs
        return [WireInputEvent(inputVer: 1, kind: WindowPicker.kind, phase: 0, buttons: 0,
            eventId: 0, xNorm: requestId, yNorm: 0,
            keycode: Self.actionOpenHost, clientTimeUs: nowUs)]
    }
}
