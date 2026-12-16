import Foundation

/// EternalMonitor4CSP fork: holds back Pencil samples whose force iPadOS
/// still estimates, until the measured force arrives
/// (`touchesEstimatedPropertiesUpdated`).
///
/// On the owner's iPad Pro every stroke began at the same estimated pressure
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

    /// When the oldest held event must go, if any is held.
    var dueUs: UInt64? { queue.first.map { $0.sinceUs + Self.limitUs } }

    /// The events of one Pencil sample. `pending` is its update index while
    /// its force is an estimate. Returns what can be sent now, in order.
    mutating func push(_ events: [WireInputEvent], pending: Int?, nowUs: UInt64) -> [WireInputEvent] {
        if queue.isEmpty && pending == nil { return events }
        queue += events.map { Held(event: $0, pending: pending, sinceUs: nowUs) }
        return release(nowUs: nowUs)
    }

    /// The measured force of the sample with update index `index`.
    mutating func update(index: Int, pressure: UInt16, nowUs: UInt64) -> [WireInputEvent] {
        for i in queue.indices where queue[i].pending == index {
            // Only a touching sample carries pressure (see PencilReading.event).
            if queue[i].event.buttons & 1 != 0 && queue[i].event.phase < 2 {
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
        while let first = queue.first,
              first.pending == nil || nowUs >= first.sinceUs + Self.limitUs {
            out.append(first.event)
            queue.removeFirst()
        }
        return out
    }

    /// Everything held, at once: before a cancel, which must follow it.
    mutating func flush() -> [WireInputEvent] {
        defer { queue.removeAll() }
        return queue.map(\.event)
    }
}
