import Foundation

/// EternalMonitor4CSP fork: picks one of the PC's open windows to move onto
/// this screen, for a PC that offers it (`HelloAck.hostCapWindows`).
///
/// Someone away from the PC's own monitors cannot reach a window that
/// opened there; the PC lists its windows and moves the one picked
/// (`host/src/window_move.rs`). The list is fetched each time it is shown,
/// so it is never stale for long.
///
/// Requests are input kind 9, one began event each: `keycode` is the action,
/// `xNorm` the list id, `yNorm` the picked index. Each entry of a list is
/// its own datagram, so a lost one is asked for again with the same id,
/// which makes the PC resend the very same list. Time is passed in, so the
/// retries are testable.
struct WindowPicker {
    static let kind: UInt8 = 9
    static let actionList: UInt16 = 1
    static let actionMove: UInt16 = 2
    /// Long enough for a busy Wi-Fi round trip and the PC reading its windows.
    static let retryAfterUs: UInt64 = 500_000
    static let maxAsks = 4

    enum ListState: Equatable {
        case closed
        case loading
        case ready([WindowEntry])
        /// The PC did not answer in full after every retry.
        case unanswered
    }

    enum PickState: Equatable {
        case none
        case moving(index: UInt8)
        case done(index: UInt8, status: WindowMoveStatus)
        /// The PC did not say how the move went.
        case unanswered(index: UInt8)
    }

    private(set) var list: ListState = .closed
    private(set) var pick: PickState = .none
    private var listId: UInt16 = 0
    private var count: UInt8?
    private var entries: [UInt8: WindowEntry] = [:]
    private var lastAskUs: UInt64 = 0
    private var asks = 0

    /// Whether `tick` has anything to retry.
    var waiting: Bool {
        if list == .loading { return true }
        if case .moving = pick { return true }
        return false
    }

    /// Asks for a fresh list.
    mutating func open(nowUs: UInt64) -> [WireInputEvent] {
        listId = listId &+ 1
        if listId == 0 { listId = 1 }
        list = .loading
        pick = .none
        count = nil
        entries = [:]
        asks = 0
        return ask(Self.actionList, index: 0, nowUs: nowUs)
    }

    /// Stops waiting; answers that still come are ignored.
    mutating func close() {
        list = .closed
        pick = .none
        listId = listId &+ 1
        if listId == 0 { listId = 1 }
    }

    /// Takes one message from the PC. Returns whether anything shown changed.
    @discardableResult
    mutating func receive(_ message: WindowListMessage) -> Bool {
        switch message {
        case .entry(let entry):
            guard entry.listId == listId, list == .loading else { return false }
            if let count, count != entry.count { return false }
            count = entry.count
            if entry.count > 0 { entries[entry.index] = entry }
            guard entries.count == Int(entry.count) else { return false }
            list = .ready((0..<entry.count).compactMap { entries[$0] })
            return true
        case .moved(let id, let index, let status):
            guard id == listId, pick == .moving(index: index) else { return false }
            pick = .done(index: index, status: status)
            return true
        }
    }

    /// Asks again for what has not come. Returns whether anything shown
    /// changed, and what to send.
    mutating func tick(nowUs: UInt64) -> (changed: Bool, events: [WireInputEvent]) {
        guard waiting, nowUs &- lastAskUs >= Self.retryAfterUs else { return (false, []) }
        guard asks < Self.maxAsks else {
            if list == .loading {
                list = .unanswered
            } else if case .moving(let index) = pick {
                pick = .unanswered(index: index)
            }
            return (true, [])
        }
        if list == .loading {
            return (false, ask(Self.actionList, index: 0, nowUs: nowUs))
        }
        if case .moving(let index) = pick {
            // Moving a window already moved only brings it to the front.
            return (false, ask(Self.actionMove, index: index, nowUs: nowUs))
        }
        return (false, [])
    }

    /// Moves the window at `index` of the list shown.
    mutating func choose(_ index: UInt8, nowUs: UInt64) -> [WireInputEvent] {
        guard case .ready(let windows) = list, Int(index) < windows.count else { return [] }
        if case .moving = pick { return [] }
        pick = .moving(index: index)
        asks = 0
        return ask(Self.actionMove, index: index, nowUs: nowUs)
    }

    private mutating func ask(_ action: UInt16, index: UInt8, nowUs: UInt64) -> [WireInputEvent] {
        asks += 1
        lastAskUs = nowUs
        return [WireInputEvent(inputVer: 1, kind: Self.kind, phase: 0, buttons: 0,
            eventId: 0, xNorm: listId, yNorm: UInt16(index),
            keycode: action, clientTimeUs: nowUs)]
    }
}
