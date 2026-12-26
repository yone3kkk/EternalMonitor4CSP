import Foundation

/// EternalMonitor4CSP fork: what the fork adds to the wire protocol, apart
/// from `WireProtocol.swift` so that merging upstream's changes there stays
/// easy. The encoding and parsing stay there, next to its private readers.
extension HelloAck {
    /// The PC takes raw fingers as input kind 7 (`RawFingerRelayMachine`) and
    /// decides what they do. A bit of `more`, as the next two: the top
    /// bits keep clear of those upstream hands out from the bottom.
    static let moreRawFingers: UInt32 = 1 << 31
    /// The PC acts on Apple Pencil double taps and squeezes, input kind 8
    /// (`PencilActionRelay`).
    static let morePencilActions: UInt32 = 1 << 30
    /// The PC lists its open windows and moves the one picked onto this
    /// screen (`WindowPicker`).
    static let moreWindows: UInt32 = 1 << 29
}

/// One open window of the PC, one datagram of a list (see the Rust
/// `WindowEntry`). `count` 0 with empty names is an empty list.
struct WindowEntry: Equatable {
    static let version: UInt8 = 1
    static let maxCount: UInt8 = 64
    static let maxTitleLength = 160
    static let onScreenFlag: UInt8 = 1 << 0
    static let minimizedFlag: UInt8 = 1 << 1
    /// A dialog or palette of another window in the list.
    static let dialogFlag: UInt8 = 1 << 2

    var listId: UInt16
    var count: UInt8
    var index: UInt8
    var flags: UInt8
    var app: String
    var title: String
}

/// What became of moving a window (the Rust `WindowMoveStatus`).
enum WindowMoveStatus: UInt8, Equatable {
    case moved = 0
    /// Closed since the list was made, or the list is not the latest.
    case gone = 1
    /// The program runs as administrator; the PC's app may not move it.
    case denied = 2
    case failed = 3
    /// The PC shows nothing on this screen right now.
    case noScreen = 4
}

enum WindowListMessage: Equatable {
    case entry(WindowEntry)
    case moved(listId: UInt16, index: UInt8, status: WindowMoveStatus)
}
