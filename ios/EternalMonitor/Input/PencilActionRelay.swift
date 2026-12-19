import Foundation

/// EternalMonitor4CSP fork: Apple Pencil double taps and squeezes, for a PC
/// that acts on them (`HelloAck.hostCapPencilActions`).
///
/// The iPad only says which gesture happened and where the pencil hovers;
/// the PC decides what it does (`host/src/input/pencil_actions.rs`), so its
/// settings stay on the PC and nothing is shown here. Input kind 8, one
/// began event per gesture: `keycode` names the gesture, and `buttons` bit 0
/// says `xNorm`/`yNorm` hold the pencil's position.
struct PencilActionRelay {
    static let kind: UInt8 = 8

    enum Gesture: UInt16 {
        case doubleTap = 1
        case squeeze = 2
    }

    enum Phase {
        case began, changed, ended, cancelled
    }

    private var squeezing = false

    mutating func doubleTap(at point: TouchRelayMachine.Point?, timeUs: UInt64) -> [WireInputEvent] {
        [Self.event(.doubleTap, at: point, timeUs: timeUs)]
    }

    /// A squeeze is sent once, when the hand lets go: the PC presses keys
    /// for it, which would repeat if each phase sent one. A cancelled one
    /// sends nothing.
    mutating func squeeze(_ phase: Phase, at point: TouchRelayMachine.Point?, timeUs: UInt64) -> [WireInputEvent] {
        switch phase {
        case .began:
            squeezing = true
            return []
        case .changed:
            return []
        case .cancelled:
            squeezing = false
            return []
        case .ended:
            // iPadOS can report an end without its start (a squeeze begun
            // before this view appeared): it still counts.
            squeezing = false
            return [Self.event(.squeeze, at: point, timeUs: timeUs)]
        }
    }

    private static func event(_ gesture: Gesture, at point: TouchRelayMachine.Point?, timeUs: UInt64) -> WireInputEvent {
        WireInputEvent(inputVer: 1, kind: kind, phase: 0, buttons: point == nil ? 0 : 1,
            eventId: 0, xNorm: point?.x ?? 0, yNorm: point?.y ?? 0,
            keycode: gesture.rawValue, clientTimeUs: timeUs)
    }
}
