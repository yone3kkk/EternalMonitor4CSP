import Foundation

/// EternalMonitor4CSP fork: holds back Pencil samples whose force iPadOS
/// still estimates, until the measured force arrives
/// (`touchesEstimatedPropertiesUpdated`).
///
/// On the owner's iPad Air (M3) every stroke began at the same estimated pressure
/// (67 of 1000) for its first 12-30 ms, whatever the hand did, so a light
/// stroke started with a bump (device test, 2026-12-16). Windows cannot take
/// back a painted sample, so the samples wait instead: the start of a stroke
/// lands up to `limitUs` later, with its real pressure.
struct PencilForceHold {
    /// Longest a sample waits for its force; then it goes with the estimate.
    static let limitUs: UInt64 = 50_000

    private struct Held {
        var event: WireInputEvent
        /// The sample's `estimationUpdateIndex` while its force is pending.
        var pending: Int?
        var sinceUs: UInt64
    }

    private var queue: [Held] = []
    /// The pressure of the last touching sample sent in this stroke.
    private var lastPressure: UInt16?

    /// When the oldest held event must go, if any is held.
    var dueUs: UInt64? { queue.first.map { $0.sinceUs + Self.limitUs } }

    /// The events of one Pencil sample. `pending` is its update index while
    /// its force is an estimate. Returns what can be sent now, in order.
    mutating func push(_ events: [WireInputEvent], pending: Int?, nowUs: UInt64) -> [WireInputEvent] {
        if queue.isEmpty && pending == nil {
            events.forEach { note($0) }
            return events
        }
        queue += events.map { Held(event: $0, pending: pending, sinceUs: nowUs) }
        return release(nowUs: nowUs)
    }

    /// The measured force of the sample with update index `index`.
    mutating func update(index: Int, pressure: UInt16, nowUs: UInt64) -> [WireInputEvent] {
        for i in queue.indices where queue[i].pending == index {
            // Only a touching sample carries pressure (see PencilReading.event).
            if Self.touching(queue[i].event) {
                queue[i].event.pressureX1000 = pressure
            }
            queue[i].pending = nil
        }
        return release(nowUs: nowUs)
    }

    /// Sends, in order, what no longer waits: settled samples and samples
    /// that waited `limitUs`.
    mutating func release(nowUs: UInt64) -> [WireInputEvent] {
        var out: [WireInputEvent] = []
        while var first = queue.first,
              first.pending == nil || nowUs >= first.sinceUs + Self.limitUs {
            // A sample whose force never came goes with its stroke's last
            // sent pressure, not the estimate: on the owner's iPad that was
            // always 67, a bump mid-stroke. A stroke's first sample has no
            // earlier one and keeps the estimate.
            if first.pending != nil, first.event.phase == 1, let lastPressure,
               Self.touching(first.event) {
                first.event.pressureX1000 = lastPressure
            }
            note(first.event)
            out.append(first.event)
            queue.removeFirst()
        }
        return out
    }

    private static func touching(_ event: WireInputEvent) -> Bool {
        event.buttons & 1 != 0 && event.phase < 2
    }

    private mutating func note(_ event: WireInputEvent) {
        lastPressure = Self.touching(event) ? event.pressureX1000 : nil
    }

    /// Everything held, at once: before a cancel, which must follow it.
    mutating func flush() -> [WireInputEvent] {
        defer { queue.removeAll(); lastPressure = nil }
        return queue.map(\.event)
    }
}
