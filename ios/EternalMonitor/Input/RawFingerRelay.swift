import CoreGraphics
import Foundation

/// EternalMonitor4CSP fork: in drawing mode, a PC with
/// `HelloAck.moreRawFingers` gets every finger raw, as input kind 7, and
/// decides there what it does (palm rejection, gestures as Windows touch).
/// The PC owns those choices, so this only numbers the contacts and keeps
/// their last position for a cancel.
struct RawFingerRelayMachine<Key: Hashable> {
    static var kind: UInt8 { 7 }

    private struct Contact {
        var id: UInt16
        var point: TouchRelayMachine.Point
        var radius: CGFloat
        var tolerance: CGFloat
    }

    private var contacts: [Key: Contact] = [:]
    private var nextId: UInt16 = 1

    var isEmpty: Bool { contacts.isEmpty }

    /// `radius` and `tolerance` are `UITouch.majorRadius` and its tolerance,
    /// in points.
    mutating func began(_ key: Key, at point: TouchRelayMachine.Point, radius: CGFloat,
                        tolerance: CGFloat, timeUs: UInt64) -> [WireInputEvent] {
        var events: [WireInputEvent] = []
        if contacts[key] != nil {
            events += ended(key, at: nil, radius: nil, tolerance: nil, cancelled: true, timeUs: timeUs)
        }
        let contact = Contact(id: nextId, point: point, radius: radius, tolerance: tolerance)
        // Ids only need to differ among the fingers down together.
        nextId = nextId == .max ? 1 : nextId + 1
        contacts[key] = contact
        return events + [Self.event(contact, phase: 0, timeUs: timeUs)]
    }

    mutating func moved(_ key: Key, at point: TouchRelayMachine.Point, radius: CGFloat,
                        tolerance: CGFloat, timeUs: UInt64) -> [WireInputEvent] {
        guard var contact = contacts[key] else { return [] }
        contact.point = point
        contact.radius = radius
        contact.tolerance = tolerance
        contacts[key] = contact
        return [Self.event(contact, phase: 1, timeUs: timeUs)]
    }

    /// A nil point or size ends the contact where it was last seen.
    mutating func ended(_ key: Key, at point: TouchRelayMachine.Point?, radius: CGFloat?,
                        tolerance: CGFloat?, cancelled: Bool, timeUs: UInt64) -> [WireInputEvent] {
        guard var contact = contacts.removeValue(forKey: key) else { return [] }
        contact.point = point ?? contact.point
        contact.radius = radius ?? contact.radius
        contact.tolerance = tolerance ?? contact.tolerance
        return [Self.event(contact, phase: cancelled ? 3 : 2, timeUs: timeUs)]
    }

    /// Every finger down, cancelled: the app left the foreground or the
    /// picture moved under them.
    mutating func cancelAll(timeUs: UInt64) -> [WireInputEvent] {
        let events = contacts.values.sorted { $0.id < $1.id }.map {
            Self.event($0, phase: 3, timeUs: timeUs)
        }
        contacts.removeAll()
        return events
    }

    private static func tenths(_ points: CGFloat) -> Int {
        guard points.isFinite else { return 0 }
        return Int((min(max(points, 0), 100_000) * 10).rounded())
    }

    private static func event(_ contact: Contact, phase: UInt8, timeUs: UInt64) -> WireInputEvent {
        var event = WireInputEvent(kind: kind, phase: phase, buttons: 0, eventId: 0,
            xNorm: contact.point.x, yNorm: contact.point.y, clientTimeUs: timeUs)
        event.keycode = contact.id
        event.pressureX1000 = UInt16(clamping: tenths(contact.radius))
        event.scrollDx = Int16(clamping: tenths(contact.tolerance))
        return event
    }
}
