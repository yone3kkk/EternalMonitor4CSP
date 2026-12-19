import CoreGraphics
import Foundation

/// A measured Pencil sample. No predicted points are sent to a remote app:
/// Windows cannot retract an already-painted brush stroke.
struct PencilReading {
    var point: TouchRelayMachine.Point
    var pressure: UInt16
    var tiltX: Int16
    var tiltY: Int16
    /// Fork: barrel roll for a PC that reads it (`hostCapPenRoll`), as the
    /// wire's tenths of a degree. Its presence makes the event input_ver 3.
    var rollDegX10: UInt16?
    var timeUs: UInt64

    init(point: TouchRelayMachine.Point, force: CGFloat, maximumForce: CGFloat,
         altitude: CGFloat, azimuth: CGFloat, roll: CGFloat? = nil, timeUs: UInt64) {
        self.point = point
        rollDegX10 = roll.flatMap { penRollDegX10(radians: Double($0)) }
        pressure = Self.pressure(force: force, maximumForce: maximumForce)
        // UIKit's azimuth is already in this view's coordinate system. Project
        // the shaft onto XZ/YZ planes, matching Windows' signed tilt axes.
        if altitude.isFinite && azimuth.isFinite {
            let elevation = min(CGFloat.pi / 2, max(0, altitude))
            let z = sin(elevation)
            let radial = cos(elevation)
            tiltX = Int16((atan2(cos(azimuth) * radial, z) * 180 / .pi).rounded())
            tiltY = Int16((atan2(sin(azimuth) * radial, z) * 180 / .pi).rounded())
        } else {
            tiltX = 0
            tiltY = 0
        }
        self.timeUs = timeUs
    }

    /// Force as the wire's 0-1000 pressure.
    static func pressure(force: CGFloat, maximumForce: CGFloat) -> UInt16 {
        // A device without a pressure sensor still draws at a fixed pressure.
        let normalized = maximumForce.isFinite && maximumForce > 0 && force.isFinite
            ? min(1, max(0, force / maximumForce)) : 0.5
        return UInt16((normalized * 1000).rounded())
    }

    func event(phase: UInt8, contact: Bool) -> WireInputEvent {
        WireInputEvent(inputVer: rollDegX10 == nil ? 2 : 3, kind: 1, phase: phase, buttons: contact ? 1 : 0,
            eventId: 0, xNorm: point.x, yNorm: point.y,
            pressureX1000: contact && phase < 2 ? pressure : 0,
            clientTimeUs: timeUs, tiltX: tiltX, tiltY: tiltY, rollDegX10: rollDegX10 ?? 0)
    }
}

/// EternalMonitor4CSP fork: UIKit's barrel roll in radians as the wire's
/// tenths of a degree, 0..<3600 clockwise.
func penRollDegX10(radians: Double) -> UInt16? {
    guard radians.isFinite else { return nil }
    let tenths = (radians * 1800 / .pi).rounded()
    let wrapped = tenths.truncatingRemainder(dividingBy: 3600)
    return UInt16(wrapped < 0 ? wrapped + 3600 : wrapped) % 3600
}

/// EternalMonitor4CSP fork: the barrel roll to send. iPadOS first gives a
/// Pencil Pro sample an estimated roll, 0 on the owner's iPad for every
/// sample (2026-12-20, 6140 of 6140), and the measured one later over
/// Bluetooth (`touchesEstimatedPropertiesUpdated`, WWDC24 "Squeeze the most
/// out of Apple Pencil"). A sent sample cannot be taken back, and the roll
/// turns slowly, so a sample still waiting goes with the last measured roll.
struct PenRollTracker {
    private(set) var measured: CGFloat?

    /// A touch sample's roll; `pending` while iPadOS will still update it.
    mutating func sample(_ roll: CGFloat, pending: Bool) -> CGFloat {
        guard pending else {
            measured = roll
            return roll
        }
        return measured ?? roll
    }

    /// A sample's measured roll, arriving after the sample.
    mutating func updated(_ roll: CGFloat) {
        measured = roll
    }

    /// A hovering pencil's roll, which iPadOS never updates. A zero reads as
    /// "not known yet" while a measured roll is at hand.
    mutating func hover(_ roll: CGFloat) -> CGFloat {
        if roll != 0 {
            measured = roll
            return roll
        }
        return measured ?? roll
    }
}

/// Independent from finger gestures, which must never end a Pencil stroke.
struct PencilRelayMachine {
    private(set) var isDown = false
    private var last: PencilReading?

    mutating func began(_ reading: PencilReading) -> [WireInputEvent] {
        let releases = cancel()
        isDown = true
        last = reading
        return releases + [reading.event(phase: 0, contact: true)]
    }

    mutating func moved(_ reading: PencilReading) -> [WireInputEvent] {
        guard isDown, reading.timeUs > (last?.timeUs ?? 0) else { return [] }
        last = reading
        return [reading.event(phase: 1, contact: true)]
    }

    mutating func ended(_ reading: PencilReading?, cancelled: Bool) -> [WireInputEvent] {
        guard isDown, let sample = reading ?? last else { return [] }
        isDown = false
        last = nil
        return [sample.event(phase: cancelled ? 3 : 2, contact: true)]
    }

    mutating func hover(_ reading: PencilReading?) -> [WireInputEvent] {
        guard !isDown else { return [] }
        if let reading {
            last = reading
            return [reading.event(phase: 1, contact: false)]
        }
        guard let sample = last else { return [] }
        last = nil
        return [sample.event(phase: 2, contact: false)]
    }

    mutating func cancel() -> [WireInputEvent] {
        if isDown { return ended(nil, cancelled: true) }
        return hover(nil)
    }
}

/// The preset is fixed at connection time, like input/audio negotiation.
struct DrawingProfile {
    let enabled: Bool
    let isUSB: Bool

    func preferredFPS(_ preference: Int, maximum: Int) -> UInt8 {
        UInt8(clamping: enabled && isUSB ? min(120, maximum) : preference)
    }
}
