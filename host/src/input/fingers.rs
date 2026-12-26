//! EternalMonitor4CSP fork: what the iPad's fingers do on the PC.
//!
//! An iPad in drawing mode sends every finger contact raw (input kind 7, see
//! `MORE_RAW_FINGERS`). This state machine decides here what reaches Windows:
//!
//! - The pen draws; fingers only move, zoom and rotate the canvas, through
//!   Windows touch, which CLIP STUDIO PAINT turns into its own gestures.
//! - A finger that lands while the pen hovers or touches, or that is as big
//!   as a palm, is ignored until it lifts. A pen that comes near cancels the
//!   touches Windows holds.
//! - Taps are told apart from gestures here: fingers reach Windows only once
//!   one of them moves or they rest longer than a tap. A two-finger tap
//!   sends undo and a three-finger tap redo as keys, as Windows keeps
//!   three-finger touch for itself.
//! - CSP sees two fingers land a little apart and catches up with their
//!   movement over a few frames, which it would otherwise do in one jump
//!   after recognising the gesture (`fork/probes/csp-gesture-probe`).
//!
//! Times come in as arguments, so tests drive the clock.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Which fingers count, set on the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FingerMode {
    /// Fingers make gestures, except a palm-sized contact and anything while
    /// the pen is near.
    #[default]
    Canvas,
    /// As Canvas, without the palm size check.
    Hover,
    /// Fingers do nothing.
    PenOnly,
}

/// What a tap of two or three fingers sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TapAction {
    None,
    /// Ctrl+Z.
    Undo,
    /// Ctrl+Y.
    Redo,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FingerSettings {
    pub mode: FingerMode,
    /// In Canvas mode, a contact whose major radius (iPad points) exceeds
    /// this is a palm. 80 by default: on an iPad Pro, 30 took ordinary
    /// fingers for palms (device test, 2026-12-16).
    pub palm_radius_pt: f32,
    /// Whether a finger alone reaches Windows (CSP then decides what one
    /// finger does). Off, fingers start only as a pair.
    pub single_finger: bool,
    pub two_finger_tap: TapAction,
    pub three_finger_tap: TapAction,
    /// Between the first and the second finger reaching Windows: fingers
    /// landing in one frame make CSP's canvas jerk.
    pub stagger_ms: u32,
    /// How long after a finger reaches Windows the others stay where they
    /// were, while CSP recognises the gesture.
    pub ease_wait_ms: u32,
    /// Over how long they then catch up with the real fingers.
    pub ease_ramp_ms: u32,
    /// Fingers that lift within this, having moved less than
    /// `tap_slop_px`, are a tap.
    pub tap_ms: u32,
    pub tap_slop_px: u32,
    /// Not the fingers' but kept with the fork's other input settings: the
    /// first real mouse move after the pen puts the cursor back where it
    /// was before the pen (`input::cursor_return`).
    pub return_cursor_after_pen: bool,
}

impl Default for FingerSettings {
    fn default() -> Self {
        Self {
            mode: FingerMode::Canvas,
            palm_radius_pt: 80.0,
            single_finger: false,
            two_finger_tap: TapAction::Undo,
            three_finger_tap: TapAction::Redo,
            stagger_ms: 80,
            ease_wait_ms: 200,
            ease_ramp_ms: 150,
            tap_ms: 250,
            tap_slop_px: 24,
            return_cursor_after_pen: true,
        }
    }
}

impl FingerSettings {
    fn ms(value: u32) -> Duration {
        Duration::from_millis(u64::from(value))
    }
}

/// The settings the input thread uses, set from the saved settings and the
/// settings page; the input relay picks a change up at its next finger or
/// tick.
static CURRENT: std::sync::Mutex<Option<FingerSettings>> = std::sync::Mutex::new(None);

pub fn current() -> FingerSettings {
    CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .unwrap_or_default()
}

pub fn set_current(settings: FingerSettings) {
    *CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(settings);
}

/// Where the pen is, from its own events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PenState {
    #[default]
    Away,
    Hover,
    Contact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerPhase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

/// One finger sample, already mapped to the pixels Windows takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FingerEvent {
    pub id: u16,
    pub phase: FingerPhase,
    pub at: (i32, i32),
    pub radius_pt: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchEdge {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchContact {
    /// Windows pointer id, 0 or 1.
    pub slot: u32,
    pub x: i32,
    pub y: i32,
    pub edge: TouchEdge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FingerOutput {
    /// One Windows touch frame: every contact Windows holds, each once.
    Touch(Vec<TouchContact>),
    Key(TapAction),
}

/// Windows refreshes a still contact this often, as it expires one left
/// alone (the pen's refresh is the same).
const KEEPALIVE: Duration = Duration::from_millis(50);
/// Frames while a contact catches up.
const FRAME: Duration = Duration::from_millis(8);
/// A contact stays at least this long, so a tap played to Windows is one.
const MIN_CONTACT: Duration = Duration::from_millis(16);
/// Most fingers sent to Windows at once: three would be Windows' own.
const MAX_SENT: usize = 2;
/// A round with no finger news this long has lost a lift: the iPad sends
/// each lift twice, but a Wi-Fi burst can drop both. A finger held still
/// sends nothing either, so this is long; only a gesture held motionless
/// for so long ends early, and lifting it then is harmless.
const SILENT_LIMIT: Duration = Duration::from_secs(10);
/// Most contacts ignored at once: far more than a hand puts down.
const IGNORED_MAX: usize = 32;

#[derive(Debug, Clone, Copy)]
struct Sent {
    slot: u32,
    since: Instant,
    anchor: (i32, i32),
    at: (i32, i32),
}

#[derive(Debug, Clone, Copy)]
struct Finger {
    id: u16,
    start: (i32, i32),
    real: (i32, i32),
    lifted: bool,
    sent: Option<Sent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Fingers are down, nothing sent: a tap or a gesture to come.
    Pending,
    /// Fingers reach Windows.
    Gesture,
}

#[derive(Debug)]
pub struct FingerMachine {
    settings: FingerSettings,
    pen: PenState,
    stage: Stage,
    fingers: Vec<Finger>,
    /// Ignored until they lift: palms, fingers the pen came near, and the
    /// rest of a gesture already over.
    ignored: Vec<u16>,
    first_landed: Option<Instant>,
    /// Most fingers down together since the first landed.
    most: usize,
    tap_possible: bool,
    /// When the last finger reached Windows; the others ease from then.
    ease_from: Option<Instant>,
    /// When the next waiting finger may reach Windows.
    next_down: Option<Instant>,
    last_frame: Option<Instant>,
    /// When the gesture last looked for work, sent or not: a frame waits
    /// from here, so a look that sends nothing still moves the next one on.
    last_look: Option<Instant>,
    /// When the last finger event came, to end a round whose lift was lost.
    last_news: Option<Instant>,
}

impl Default for FingerMachine {
    fn default() -> Self {
        Self::new(FingerSettings::default())
    }
}

fn moved_beyond(a: (i32, i32), b: (i32, i32), slop: u32) -> bool {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    dx * dx + dy * dy > i64::from(slop) * i64::from(slop)
}

fn lerp(from: (i32, i32), to: (i32, i32), share: f64) -> (i32, i32) {
    let step = |a: i32, b: i32| a + (f64::from(b - a) * share).round() as i32;
    (step(from.0, to.0), step(from.1, to.1))
}

impl FingerMachine {
    pub fn new(settings: FingerSettings) -> Self {
        Self {
            settings,
            pen: PenState::Away,
            stage: Stage::Idle,
            fingers: Vec::new(),
            ignored: Vec::new(),
            first_landed: None,
            most: 0,
            tap_possible: false,
            ease_from: None,
            next_down: None,
            last_frame: None,
            last_look: None,
            last_news: None,
        }
    }

    pub fn settings(&self) -> FingerSettings {
        self.settings
    }

    /// New settings take effect from the next finger; Pen only ends what
    /// Windows holds at once.
    pub fn set_settings(&mut self, settings: FingerSettings, now: Instant) -> Vec<FingerOutput> {
        self.settings = settings;
        if settings.mode == FingerMode::PenOnly {
            self.cancel_all(now)
        } else {
            Vec::new()
        }
    }

    /// Whether Windows holds a finger now.
    pub fn touching(&self) -> bool {
        self.fingers.iter().any(|f| f.sent.is_some())
    }

    pub fn pen(&mut self, state: PenState, now: Instant) -> Vec<FingerOutput> {
        let was = std::mem::replace(&mut self.pen, state);
        if was == PenState::Away && state != PenState::Away {
            return self.cancel_all(now);
        }
        Vec::new()
    }

    pub fn finger(&mut self, event: FingerEvent, now: Instant) -> Vec<FingerOutput> {
        let mut out = self.end_silent_round(now).unwrap_or_default();
        if self.stage == Stage::Idle {
            // A round that may start now is silent from here, not since the
            // last one's news.
            self.last_news = Some(now);
        }
        let tracked = |m: &Self| m.fingers.iter().any(|f| f.id == event.id);
        let was_tracked = tracked(self);
        out.extend(self.finger_event(event, now));
        // Palms and ignored fingers say nothing about the round: a resting
        // palm must not keep a round whose lift was lost alive.
        if was_tracked || tracked(self) {
            self.last_news = Some(now);
        }
        out
    }

    /// Ends a round whose fingers have been silent past [`SILENT_LIMIT`];
    /// `None` when there is none to end.
    fn end_silent_round(&mut self, now: Instant) -> Option<Vec<FingerOutput>> {
        if self.stage == Stage::Idle || self.last_news.is_none_or(|news| now < news + SILENT_LIMIT)
        {
            return None;
        }
        tracing::info!("No finger news for a while: ending the round as if lifted");
        Some(self.cancel_all(now))
    }

    fn finger_event(&mut self, event: FingerEvent, now: Instant) -> Vec<FingerOutput> {
        let palm = self.settings.mode == FingerMode::Canvas
            && event.radius_pt > self.settings.palm_radius_pt;
        match event.phase {
            FingerPhase::Began => {
                // A repeated id ends its old contact first.
                self.ignored.retain(|&id| id != event.id);
                let mut out = Vec::new();
                if self.fingers.iter().any(|f| f.id == event.id) {
                    out = self.cancel_all(now);
                    self.ignored.retain(|&id| id != event.id);
                }
                if self.settings.mode == FingerMode::PenOnly || self.pen != PenState::Away || palm {
                    self.ignore([event.id]);
                    return out;
                }
                self.land(event, now);
                out.extend(self.advance(now));
                out
            }
            FingerPhase::Moved => {
                // Also one that waits to lift with its pair: Windows still
                // holds it, and would take the lift for a tap.
                if palm && self.in_gesture(event.id) {
                    return self.cancel_all(now);
                }
                if self.ignored.contains(&event.id) {
                    return Vec::new();
                }
                let Some(finger) = self.fingers.iter_mut().find(|f| f.id == event.id) else {
                    return Vec::new();
                };
                if finger.lifted {
                    return Vec::new();
                }
                finger.real = event.at;
                if palm {
                    // A contact that grows to a palm makes the others
                    // doubtful too.
                    return self.cancel_all(now);
                }
                self.advance(now)
            }
            FingerPhase::Ended | FingerPhase::Cancelled => {
                // UIKit cancels what it decides was never a finger, and a
                // palm's size may first show in its end. Either makes the
                // whole gesture doubtful, also while this finger still
                // waits for its turn.
                let cancelled = event.phase == FingerPhase::Cancelled;
                if (palm || cancelled) && self.in_gesture(event.id) {
                    let out = self.cancel_all(now);
                    self.ignored.retain(|&id| id != event.id);
                    return out;
                }
                if let Some(index) = self.ignored.iter().position(|&id| id == event.id) {
                    self.ignored.remove(index);
                    return Vec::new();
                }
                let Some(index) = self.fingers.iter().position(|f| f.id == event.id) else {
                    return Vec::new();
                };
                if self.fingers[index].lifted {
                    return Vec::new();
                }
                if palm || cancelled {
                    self.tap_possible = false;
                    self.fingers.remove(index);
                    return self.advance(now);
                }
                self.fingers[index].real = event.at;
                self.lift(index);
                self.advance(now)
            }
        }
    }

    /// Whether the finger is part of a gesture Windows has begun to see.
    fn in_gesture(&self, id: u16) -> bool {
        self.stage == Stage::Gesture && self.fingers.iter().any(|f| f.id == id)
    }

    /// Timed work: the next finger's turn, catching up, a still contact's
    /// refresh, or a rest long enough to stop being a tap.
    pub fn tick(&mut self, now: Instant) -> Vec<FingerOutput> {
        self.advance(now)
    }

    /// When [`Self::tick`] has work.
    pub fn due(&self) -> Option<Instant> {
        let mut due: Option<Instant> = None;
        let mut at = |t: Instant| due = Some(due.map_or(t, |d| d.min(t)));
        match self.stage {
            Stage::Idle => {}
            Stage::Pending => {
                if self.tap_possible {
                    if let Some(first) = self.first_landed {
                        at(first + FingerSettings::ms(self.settings.tap_ms));
                    }
                }
            }
            Stage::Gesture => {
                if let Some(next) = self.next_down {
                    at(next);
                }
                if let Some(last) = self.last_frame {
                    let moving = self.catching_up(last) || self.fingers.iter().any(|f| f.lifted);
                    // A look that sent nothing (still waiting to ease, a
                    // tap's shortest contact, no finger sent yet) leaves
                    // `last_frame` as it was: the next look is a frame after
                    // it, never at it again.
                    let looked = self.last_look.map_or(last, |look| look.max(last));
                    let next = if moving {
                        looked + FRAME
                    } else {
                        last + KEEPALIVE
                    };
                    at(next.max(looked + FRAME));
                }
            }
        }
        due
    }

    fn catching_up(&self, now: Instant) -> bool {
        self.share(now) < 1.0
            || self
                .fingers
                .iter()
                .any(|f| f.sent.is_some_and(|s| s.at != f.real))
    }

    fn share(&self, now: Instant) -> f64 {
        let Some(from) = self.ease_from else {
            return 1.0;
        };
        let since = now.saturating_duration_since(from);
        let wait = FingerSettings::ms(self.settings.ease_wait_ms);
        let ramp = FingerSettings::ms(self.settings.ease_ramp_ms);
        if since <= wait {
            0.0
        } else if ramp.is_zero() {
            1.0
        } else {
            ((since - wait).as_secs_f64() / ramp.as_secs_f64()).min(1.0)
        }
    }

    fn land(&mut self, event: FingerEvent, now: Instant) {
        let finger = Finger {
            id: event.id,
            start: event.at,
            real: event.at,
            lifted: false,
            sent: None,
        };
        match self.stage {
            Stage::Idle => {
                self.stage = Stage::Pending;
                self.first_landed = Some(now);
                self.most = 0;
                self.tap_possible = true;
                self.fingers.push(finger);
            }
            Stage::Pending => self.fingers.push(finger),
            Stage::Gesture => {
                let taken = self.fingers.iter().filter(|f| !f.lifted).count();
                if taken >= MAX_SENT || !self.settings.single_finger {
                    // A third finger, or one after its pair broke up.
                    self.ignore([event.id]);
                    return;
                }
                self.fingers.push(finger);
                let after = self
                    .fingers
                    .iter()
                    .filter_map(|f| f.sent.map(|s| s.since))
                    .max()
                    .map_or(now, |last| {
                        last + FingerSettings::ms(self.settings.stagger_ms)
                    });
                self.next_down = Some(after.max(now));
            }
        }
        let down = self.fingers.iter().filter(|f| !f.lifted).count();
        self.most = self.most.max(down);
    }

    fn lift(&mut self, index: usize) {
        match self.stage {
            // Kept until the round ends: a single finger's tap is played to
            // Windows where it was.
            Stage::Pending => self.fingers[index].lifted = true,
            Stage::Gesture => {
                self.fingers[index].lifted = true;
                if self.fingers[index].sent.is_none() {
                    self.fingers.remove(index);
                }
                // Without single fingers, a pair that breaks up ends; the
                // finger left behind finishes where it is.
                if !self.settings.single_finger {
                    let mut ignore = Vec::new();
                    for finger in self.fingers.iter_mut().filter(|f| !f.lifted) {
                        finger.lifted = true;
                        ignore.push(finger.id);
                    }
                    self.ignore(ignore);
                    self.fingers.retain(|f| f.sent.is_some());
                    self.next_down = None;
                }
            }
            Stage::Idle => {}
        }
    }

    fn advance(&mut self, now: Instant) -> Vec<FingerOutput> {
        // Checked on the gesture's own wake-ups and at the next finger, not
        // by a wake-up of its own: one 10 s away would hold off the pen's
        // refresh ticks, which wait while any input is due.
        if let Some(out) = self.end_silent_round(now) {
            return out;
        }
        let mut out = Vec::new();
        if self.stage == Stage::Pending {
            self.pending(now, &mut out);
        }
        if self.stage == Stage::Gesture {
            self.gesture(now, &mut out);
        }
        out
    }

    fn pending(&mut self, now: Instant, out: &mut Vec<FingerOutput>) {
        let slop = self.settings.tap_slop_px;
        let rested = self
            .first_landed
            .is_some_and(|first| now >= first + FingerSettings::ms(self.settings.tap_ms));
        if rested
            || self
                .fingers
                .iter()
                .any(|f| moved_beyond(f.real, f.start, slop))
        {
            self.tap_possible = false;
        }
        let down = self.fingers.iter().filter(|f| !f.lifted).count();
        if down == 0 {
            if self.tap_possible && self.most == 1 && self.settings.single_finger {
                // A touch tap for CSP, which taps palettes with it.
                let finger = &mut self.fingers[0];
                finger.sent = Some(Sent {
                    slot: 0,
                    since: now,
                    anchor: finger.real,
                    at: finger.real,
                });
                out.push(FingerOutput::Touch(vec![TouchContact {
                    slot: 0,
                    x: finger.real.0,
                    y: finger.real.1,
                    edge: TouchEdge::Down,
                }]));
                self.fingers.truncate(1);
                self.stage = Stage::Gesture;
                self.last_frame = Some(now);
                return;
            }
            if self.tap_possible {
                let action = match self.most {
                    2 => Some(self.settings.two_finger_tap),
                    3 => Some(self.settings.three_finger_tap),
                    _ => None,
                };
                match action {
                    Some(TapAction::None) | None => {}
                    Some(action) => out.push(FingerOutput::Key(action)),
                }
            }
            self.reset_round();
            return;
        }
        if self.tap_possible {
            return;
        }
        self.fingers.retain(|f| !f.lifted);
        if self.most > MAX_SENT {
            // Three or more fingers that are no tap: Windows' own gesture.
            self.ignore_round();
            return;
        }
        if down == MAX_SENT || (down == 1 && self.settings.single_finger) {
            self.stage = Stage::Gesture;
            self.next_down = Some(now);
        }
    }

    fn ignore_round(&mut self) {
        let ids: Vec<u16> = self.fingers.iter().map(|f| f.id).collect();
        self.ignore(ids);
        self.fingers.clear();
        self.reset_round();
    }

    /// Ignores `ids` until they lift, keeping only the latest
    /// [`IGNORED_MAX`]: a lift lost over Wi-Fi would otherwise keep its id
    /// for good. One dropped from here is no loss: a finger the machine does
    /// not know is ignored anyway; only its `Began` would start a round.
    fn ignore(&mut self, ids: impl IntoIterator<Item = u16>) {
        self.ignored.extend(ids);
        let over = self.ignored.len().saturating_sub(IGNORED_MAX);
        self.ignored.drain(..over);
    }

    fn reset_round(&mut self) {
        self.stage = Stage::Idle;
        self.fingers.clear();
        self.first_landed = None;
        self.most = 0;
        self.tap_possible = false;
        self.ease_from = None;
        self.next_down = None;
        self.last_frame = None;
        self.last_look = None;
    }

    fn gesture(&mut self, now: Instant, out: &mut Vec<FingerOutput>) {
        self.last_look = Some(now);
        let mut frame = Vec::new();
        // The next waiting finger's turn: one per stagger.
        if self.next_down.is_some_and(|at| at <= now) {
            self.next_down = None;
            let share = self.share(now);
            let free = [0u32, 1].into_iter().find(|slot| {
                !self
                    .fingers
                    .iter()
                    .any(|f| f.sent.is_some_and(|s| s.slot == *slot))
            });
            if let (Some(slot), Some(index)) = (
                free,
                self.fingers
                    .iter()
                    .position(|f| f.sent.is_none() && !f.lifted),
            ) {
                // Re-anchor the others where they are: CSP starts
                // recognising again.
                for finger in &mut self.fingers {
                    if let Some(sent) = finger.sent.as_mut() {
                        sent.at = lerp(sent.anchor, finger.real, share);
                        sent.anchor = sent.at;
                    }
                }
                let finger = &mut self.fingers[index];
                finger.sent = Some(Sent {
                    slot,
                    since: now,
                    anchor: finger.start,
                    at: finger.start,
                });
                self.ease_from = Some(now);
                frame.push(TouchContact {
                    slot,
                    x: finger.start.0,
                    y: finger.start.1,
                    edge: TouchEdge::Down,
                });
                if self.fingers.iter().any(|f| f.sent.is_none() && !f.lifted) {
                    self.next_down = Some(now + FingerSettings::ms(self.settings.stagger_ms));
                }
            }
        }
        let share = self.share(now);
        let mut changed = !frame.is_empty();
        let mut gone = Vec::new();
        for (index, finger) in self.fingers.iter_mut().enumerate() {
            let Some(sent) = finger.sent.as_mut() else {
                continue;
            };
            if frame.iter().any(|c| c.slot == sent.slot) {
                continue;
            }
            let at = lerp(sent.anchor, finger.real, share);
            if at != sent.at {
                sent.at = at;
                changed = true;
            }
            let edge = if finger.lifted && sent.at == finger.real && now >= sent.since + MIN_CONTACT
            {
                gone.push(index);
                changed = true;
                TouchEdge::Up
            } else {
                TouchEdge::Move
            };
            frame.push(TouchContact {
                slot: sent.slot,
                x: sent.at.0,
                y: sent.at.1,
                edge,
            });
        }
        for index in gone.into_iter().rev() {
            self.fingers.remove(index);
        }
        let refresh = self.last_frame.is_none_or(|last| now >= last + KEEPALIVE);
        if !frame.is_empty() && (changed || refresh) {
            frame.sort_by_key(|c| c.slot);
            out.push(FingerOutput::Touch(frame));
            self.last_frame = Some(now);
        }
        if self.fingers.is_empty() {
            self.reset_round();
        }
    }

    /// Windows lets go of every finger it holds, as cancelled, and every
    /// finger down is ignored until it lifts.
    pub fn cancel_all(&mut self, _now: Instant) -> Vec<FingerOutput> {
        let frame: Vec<_> = self
            .fingers
            .iter()
            .filter_map(|f| {
                f.sent.map(|s| TouchContact {
                    slot: s.slot,
                    x: s.at.0,
                    y: s.at.1,
                    edge: TouchEdge::Cancel,
                })
            })
            .collect();
        let ids: Vec<u16> = self
            .fingers
            .iter()
            .filter(|f| !f.lifted)
            .map(|f| f.id)
            .collect();
        self.ignore(ids);
        self.reset_round();
        if frame.is_empty() {
            Vec::new()
        } else {
            vec![FingerOutput::Touch(frame)]
        }
    }

    #[cfg(test)]
    fn ignored_len(&self) -> usize {
        self.ignored.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Clock {
        start: Instant,
    }

    impl Clock {
        fn new() -> Self {
            Self {
                start: Instant::now(),
            }
        }
        fn at(&self, ms: u64) -> Instant {
            self.start + Duration::from_millis(ms)
        }
    }

    fn ev(id: u16, phase: FingerPhase, x: i32, y: i32) -> FingerEvent {
        FingerEvent {
            id,
            phase,
            at: (x, y),
            radius_pt: 10.0,
        }
    }

    use FingerPhase::{Began, Cancelled, Ended, Moved};

    /// Ticks every 4 ms through `to`, collecting what comes out.
    fn run(m: &mut FingerMachine, clock: &Clock, from: u64, to: u64) -> Vec<(u64, FingerOutput)> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= to {
            for o in m.tick(clock.at(t)) {
                out.push((t, o));
            }
            t += 4;
        }
        out
    }

    fn touches(out: &[(u64, FingerOutput)]) -> Vec<(u64, Vec<TouchContact>)> {
        out.iter()
            .filter_map(|(t, o)| match o {
                FingerOutput::Touch(frame) => Some((*t, frame.clone())),
                FingerOutput::Key(_) => None,
            })
            .collect()
    }

    fn keys(out: &[FingerOutput]) -> Vec<TapAction> {
        out.iter()
            .filter_map(|o| match o {
                FingerOutput::Key(k) => Some(*k),
                FingerOutput::Touch(_) => None,
            })
            .collect()
    }

    #[test]
    fn two_finger_tap_sends_undo_and_no_touch() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        let mut out = m.finger(ev(1, Began, 100, 100), clock.at(0));
        out.extend(m.finger(ev(2, Began, 200, 100), clock.at(10)));
        out.extend(m.finger(ev(1, Moved, 103, 101), clock.at(50)));
        out.extend(m.finger(ev(1, Ended, 103, 101), clock.at(120)));
        assert!(out.is_empty(), "nothing until the tap is over: {out:?}");
        let out = m.finger(ev(2, Ended, 200, 100), clock.at(130));
        assert_eq!(out, vec![FingerOutput::Key(TapAction::Undo)]);
        assert_eq!(m.due(), None);
    }

    #[test]
    fn three_finger_tap_sends_redo() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        let mut out = Vec::new();
        for (id, t) in [(1, 0), (2, 15), (3, 30)] {
            out.extend(m.finger(ev(id, Began, 100 * i32::from(id), 100), clock.at(t)));
        }
        out.extend(m.finger(ev(2, Ended, 200, 100), clock.at(140)));
        out.extend(m.finger(ev(1, Ended, 100, 100), clock.at(150)));
        out.extend(m.finger(ev(3, Ended, 300, 100), clock.at(160)));
        assert_eq!(out, vec![FingerOutput::Key(TapAction::Redo)]);
    }

    #[test]
    fn tap_actions_follow_the_settings() {
        let clock = Clock::new();
        let mut m = FingerMachine::new(FingerSettings {
            two_finger_tap: TapAction::None,
            ..FingerSettings::default()
        });
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 200, 100), clock.at(5));
        m.finger(ev(1, Ended, 100, 100), clock.at(80));
        assert!(m.finger(ev(2, Ended, 200, 100), clock.at(90)).is_empty());
    }

    #[test]
    fn a_slow_or_moving_tap_is_no_tap() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 200, 100), clock.at(5));
        let out = run(&mut m, &clock, 6, 400);
        assert!(!touches(&out).is_empty(), "a long rest starts the gesture");
        let mut out = m.finger(ev(1, Ended, 100, 100), clock.at(404));
        out.extend(m.finger(ev(2, Ended, 200, 100), clock.at(408)));
        out.extend(run(&mut m, &clock, 412, 600).into_iter().map(|(_, o)| o));
        assert!(keys(&out).is_empty());
    }

    #[test]
    fn two_finger_drag_lands_apart_waits_then_catches_up() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        assert!(m.finger(ev(1, Moved, 110, 100), clock.at(20)).is_empty());
        // Beyond the 24 px slop: the first finger reaches Windows where it
        // landed.
        let out = m.finger(ev(1, Moved, 130, 100), clock.at(30));
        assert_eq!(
            out,
            vec![FingerOutput::Touch(vec![TouchContact {
                slot: 0,
                x: 100,
                y: 100,
                edge: TouchEdge::Down
            }])]
        );
        m.finger(ev(2, Moved, 330, 100), clock.at(32));
        let out = touches(&run(&mut m, &clock, 32, 130));
        let second = out
            .iter()
            .find(|(_, f)| f.iter().any(|c| c.edge == TouchEdge::Down))
            .expect("the second finger lands");
        assert_eq!(second.0, 112, "80 ms after the first");
        assert_eq!(
            second.1,
            vec![
                TouchContact {
                    slot: 0,
                    x: 100,
                    y: 100,
                    edge: TouchEdge::Move
                },
                TouchContact {
                    slot: 1,
                    x: 300,
                    y: 100,
                    edge: TouchEdge::Down
                },
            ]
        );
        // Both stay put while CSP recognises the gesture (200 ms) ...
        let out = touches(&run(&mut m, &clock, 116, 312));
        for (_, frame) in &out {
            assert_eq!((frame[0].x, frame[1].x), (100, 300), "{out:?}");
        }
        assert!(out.len() <= 5, "only refreshes while still: {}", out.len());
        // ... then catch up over 150 ms, a step at a time.
        let out = touches(&run(&mut m, &clock, 316, 470));
        let xs: Vec<i32> = out.iter().map(|(_, f)| f[0].x).collect();
        assert!(xs.windows(2).all(|w| w[1] >= w[0]), "{xs:?}");
        assert!(xs.windows(2).all(|w| w[1] - w[0] <= 4), "{xs:?}");
        assert_eq!(xs.last(), Some(&130));
        assert_eq!(out.last().unwrap().1[1].x, 330);
        // Caught up, they follow the fingers at once and lift there.
        let out = m.finger(ev(1, Moved, 150, 100), clock.at(480));
        assert_eq!(touches(&[(480, out[0].clone())])[0].1[0].x, 150);
        let out = m.finger(ev(1, Ended, 150, 100), clock.at(490));
        let frame = &touches(&[(490, out[0].clone())])[0].1;
        assert_eq!(frame[0].edge, TouchEdge::Up);
        // The other finger of the pair ends with it.
        assert_eq!(frame[1].edge, TouchEdge::Up);
        assert!(!m.touching());
    }

    #[test]
    fn a_short_swipe_still_catches_up_before_it_lifts() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 200, 100), clock.at(30));
        m.finger(ev(2, Moved, 400, 100), clock.at(30));
        run(&mut m, &clock, 31, 150);
        let mut out = m.finger(ev(1, Ended, 200, 100), clock.at(150));
        out.extend(m.finger(ev(2, Ended, 400, 100), clock.at(150)));
        let frames: Vec<_> = touches(&out.into_iter().map(|o| (150, o)).collect::<Vec<_>>());
        assert!(frames
            .iter()
            .all(|(_, f)| f.iter().all(|c| c.edge != TouchEdge::Up)));
        let out = touches(&run(&mut m, &clock, 152, 600));
        let last = out.last().expect("lifts at the end");
        assert!(last.1.iter().all(|c| c.edge == TouchEdge::Up));
        assert_eq!((last.1[0].x, last.1[1].x), (200, 400));
        for (_, frame) in &out[..out.len() - 1] {
            assert!(frame.iter().all(|c| c.edge == TouchEdge::Move));
        }
        assert_eq!(m.due(), None);
    }

    /// The edge of every contact in `outputs`, which hold only touches.
    fn all_edges(outputs: &[FingerOutput]) -> Vec<TouchEdge> {
        outputs
            .iter()
            .flat_map(|output| match output {
                FingerOutput::Touch(frame) => frame.iter().map(|c| c.edge),
                FingerOutput::Key(action) => panic!("a key: {action:?}"),
            })
            .collect()
    }

    #[test]
    fn one_finger_does_nothing_by_default() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        let mut out = m.finger(ev(1, Began, 100, 100), clock.at(0));
        out.extend(m.finger(ev(1, Moved, 300, 100), clock.at(50)));
        out.extend(run(&mut m, &clock, 52, 1500).into_iter().map(|(_, o)| o));
        out.extend(m.finger(ev(1, Ended, 300, 100), clock.at(1500)));
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_second_finger_after_a_resting_one_starts_the_pair() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        assert!(run(&mut m, &clock, 0, 600).is_empty());
        let out = m.finger(ev(2, Began, 300, 100), clock.at(600));
        assert_eq!(
            touches(&out.into_iter().map(|o| (600, o)).collect::<Vec<_>>()).len(),
            1
        );
    }

    #[test]
    fn single_finger_setting_sends_one_finger_and_plays_a_tap() {
        let clock = Clock::new();
        let settings = FingerSettings {
            single_finger: true,
            ..FingerSettings::default()
        };
        let mut m = FingerMachine::new(settings);
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        let out = m.finger(ev(1, Moved, 140, 100), clock.at(20));
        assert_eq!(
            touches(&out.into_iter().map(|o| (20, o)).collect::<Vec<_>>())[0].1[0].edge,
            TouchEdge::Down
        );
        // A long press reaches Windows once it is longer than a tap, for
        // CSP's own long press.
        let mut m = FingerMachine::new(settings);
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        let out = touches(&run(&mut m, &clock, 0, 300));
        assert_eq!(out[0].0, 252);
        assert_eq!(out[0].1[0].edge, TouchEdge::Down);
        // A tap is no key: it is played to Windows as a touch tap.
        let mut m = FingerMachine::new(settings);
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        let out = m.finger(ev(1, Ended, 102, 101), clock.at(80));
        let down = &touches(&[(80, out[0].clone())])[0].1;
        assert_eq!(
            down,
            &vec![TouchContact {
                slot: 0,
                x: 102,
                y: 101,
                edge: TouchEdge::Down
            }]
        );
        let up = touches(&run(&mut m, &clock, 80, 200));
        assert_eq!(up.len(), 1);
        assert!(up[0].0 >= 96, "it stays down a frame: {}", up[0].0);
        assert_eq!(up[0].1[0].edge, TouchEdge::Up);
        assert_eq!(m.due(), None);
    }

    #[test]
    fn pen_near_cancels_fingers_and_ignores_them_until_they_lift() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 200, 100), clock.at(30));
        run(&mut m, &clock, 31, 200);
        assert!(m.touching());
        let out = m.pen(PenState::Hover, clock.at(200));
        let frame = &touches(&[(200, out[0].clone())])[0].1;
        assert_eq!(frame.len(), 2);
        assert!(frame.iter().all(|c| c.edge == TouchEdge::Cancel));
        assert!(!m.touching());
        // Still down after the pen left: ignored.
        m.pen(PenState::Away, clock.at(300));
        assert!(m.finger(ev(1, Moved, 400, 100), clock.at(310)).is_empty());
        assert!(run(&mut m, &clock, 310, 800).is_empty());
        // Fingers placed while the pen hovers are ignored too.
        m.pen(PenState::Hover, clock.at(900));
        m.finger(ev(3, Began, 100, 100), clock.at(900));
        m.finger(ev(4, Began, 300, 100), clock.at(900));
        m.pen(PenState::Away, clock.at(950));
        m.finger(ev(3, Moved, 300, 300), clock.at(960));
        assert!(run(&mut m, &clock, 960, 1500).is_empty());
        for id in 1..=4 {
            m.finger(ev(id, Ended, 0, 0), clock.at(1500));
        }
        // New fingers after everything lifted work again.
        m.finger(ev(5, Began, 100, 100), clock.at(1600));
        m.finger(ev(6, Began, 300, 100), clock.at(1600));
        assert!(!m.finger(ev(5, Moved, 200, 100), clock.at(1620)).is_empty());
    }

    #[test]
    fn a_palm_is_ignored_and_fingers_beside_it_still_work() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        let palm = FingerEvent {
            radius_pt: 95.0,
            ..ev(9, Began, 500, 500)
        };
        assert!(m.finger(palm, clock.at(0)).is_empty());
        m.finger(ev(1, Began, 100, 100), clock.at(10));
        m.finger(ev(2, Began, 300, 100), clock.at(10));
        assert!(!m.finger(ev(1, Moved, 200, 100), clock.at(40)).is_empty());
        // Hover mode does not judge size.
        let mut m = FingerMachine::new(FingerSettings {
            mode: FingerMode::Hover,
            ..FingerSettings::default()
        });
        m.finger(palm, clock.at(0));
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        assert!(!m.finger(ev(9, Moved, 600, 500), clock.at(30)).is_empty());
    }

    #[test]
    fn a_finger_growing_into_a_palm_cancels_the_gesture() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 200, 100), clock.at(30));
        let grown = FingerEvent {
            radius_pt: 100.0,
            ..ev(2, Moved, 300, 120)
        };
        let out = m.finger(grown, clock.at(40));
        let frame = &touches(&[(40, out[0].clone())])[0].1;
        assert_eq!(frame[0].edge, TouchEdge::Cancel);
        assert!(run(&mut m, &clock, 40, 500).is_empty());
    }

    #[test]
    fn pen_only_ignores_every_finger() {
        let clock = Clock::new();
        let mut m = FingerMachine::new(FingerSettings {
            mode: FingerMode::PenOnly,
            ..FingerSettings::default()
        });
        let mut out = Vec::new();
        out.extend(m.finger(ev(1, Began, 100, 100), clock.at(0)));
        out.extend(m.finger(ev(2, Began, 300, 100), clock.at(0)));
        out.extend(m.finger(ev(1, Moved, 300, 300), clock.at(40)));
        out.extend(m.finger(ev(1, Ended, 300, 300), clock.at(60)));
        out.extend(m.finger(ev(2, Ended, 300, 100), clock.at(70)));
        assert!(out.is_empty());
    }

    #[test]
    fn three_fingers_that_move_are_left_to_nobody() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        for id in 1..=3 {
            m.finger(ev(id, Began, 100 * i32::from(id), 100), clock.at(0));
        }
        let mut out = m.finger(ev(1, Moved, 300, 300), clock.at(40));
        out.extend(run(&mut m, &clock, 40, 600).into_iter().map(|(_, o)| o));
        for id in 1..=3 {
            out.extend(m.finger(ev(id, Ended, 0, 0), clock.at(600)));
        }
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_third_finger_during_a_gesture_is_ignored() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 200, 100), clock.at(30));
        run(&mut m, &clock, 31, 200);
        m.finger(ev(3, Began, 500, 100), clock.at(200));
        let out = touches(&run(&mut m, &clock, 200, 600));
        assert!(out
            .iter()
            .all(|(_, f)| f.len() == 2 && f.iter().all(|c| c.slot < 2)));
    }

    #[test]
    fn a_cancelled_contact_from_the_ipad_ends_what_windows_holds() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 200, 100), clock.at(30));
        run(&mut m, &clock, 31, 200);
        let out = m.finger(ev(2, Cancelled, 300, 100), clock.at(200));
        let frame = &touches(&[(200, out[0].clone())])[0].1;
        assert!(frame.iter().all(|c| c.edge == TouchEdge::Cancel));
        // A cancelled finger in a tap spoils the tap.
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Cancelled, 100, 100), clock.at(50));
        assert!(m.finger(ev(2, Ended, 300, 100), clock.at(60)).is_empty());
    }

    #[test]
    fn a_cancelled_finger_that_waits_its_turn_ends_the_gesture() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        // Only the first has reached Windows; the second is 80 ms behind.
        let out = m.finger(ev(1, Moved, 200, 100), clock.at(30));
        assert_eq!(all_edges(&out), [TouchEdge::Down]);
        let out = m.finger(ev(2, Cancelled, 300, 100), clock.at(50));
        assert_eq!(all_edges(&out), [TouchEdge::Cancel]);
        assert!(!m.touching());
        assert!(run(&mut m, &clock, 50, 500).is_empty());
        assert!(m.finger(ev(1, Ended, 200, 100), clock.at(500)).is_empty());
    }

    #[test]
    fn a_palm_that_shows_only_as_it_lifts_is_no_tap_and_no_lift() {
        let clock = Clock::new();
        let palm = FingerEvent {
            radius_pt: 95.0,
            ..ev(2, Ended, 300, 100)
        };
        // In a gesture.
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 200, 100), clock.at(30));
        run(&mut m, &clock, 31, 200);
        let out = m.finger(palm, clock.at(200));
        assert_eq!(all_edges(&out), [TouchEdge::Cancel; 2]);
        // In what would be a two-finger tap.
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        assert!(m.finger(palm, clock.at(50)).is_empty());
        assert!(m.finger(ev(1, Ended, 100, 100), clock.at(60)).is_empty());
        assert_eq!(m.due(), None);
    }

    #[test]
    fn a_finger_that_waits_to_lift_with_its_pair_can_still_be_cancelled() {
        for (phase, radius_pt) in [(Moved, 95.0), (Cancelled, 20.0)] {
            let clock = Clock::new();
            let mut m = FingerMachine::default();
            m.finger(ev(1, Began, 100, 100), clock.at(0));
            m.finger(ev(2, Began, 300, 100), clock.at(0));
            m.finger(ev(1, Moved, 200, 100), clock.at(30));
            m.finger(ev(2, Moved, 330, 100), clock.at(40));
            run(&mut m, &clock, 41, 150);
            // The pair breaks up while CSP is still behind: both stay down.
            m.finger(ev(1, Ended, 200, 100), clock.at(150));
            assert!(m.touching());
            let doubtful = FingerEvent {
                radius_pt,
                ..ev(2, phase, 300, 100)
            };
            let out = m.finger(doubtful, clock.at(170));
            assert_eq!(all_edges(&out), [TouchEdge::Cancel; 2]);
            assert!(run(&mut m, &clock, 170, 800).is_empty());
        }
    }

    #[test]
    fn switching_to_pen_only_cancels_held_fingers() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 200, 100), clock.at(30));
        let out = m.set_settings(
            FingerSettings {
                mode: FingerMode::PenOnly,
                ..FingerSettings::default()
            },
            clock.at(40),
        );
        assert_eq!(out.len(), 1);
        assert!(!m.touching());
    }

    #[test]
    fn a_still_gesture_is_refreshed_for_windows() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        let out = touches(&run(&mut m, &clock, 0, 2000));
        let gaps: Vec<u64> = out.windows(2).map(|w| w[1].0 - w[0].0).collect();
        assert!(gaps.iter().all(|&g| g <= 52), "{gaps:?}");
        assert!(out.len() < 60, "no busy frames while still: {}", out.len());
    }

    #[test]
    fn a_round_whose_lift_was_lost_ends_after_a_long_silence() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        m.finger(ev(1, Moved, 140, 100), clock.at(300));
        run(&mut m, &clock, 0, 1000);
        assert!(m.touching());
        // Both lifts are lost. A finger landing meanwhile is not part of the
        // round, so it does not keep the round alive.
        m.finger(ev(5, Began, 500, 500), clock.at(5000));
        m.finger(ev(5, Moved, 520, 500), clock.at(9000));
        let out = touches(&run(&mut m, &clock, 1000, 10_400));
        assert!(
            out.last()
                .is_some_and(|(_, f)| f.iter().all(|c| c.edge == TouchEdge::Cancel)),
            "{:?}",
            out.last()
        );
        assert!(!m.touching());
        assert_eq!(m.due(), None);
        // The lost fingers' late lifts change nothing; a new one works.
        assert!(m
            .finger(ev(1, Ended, 140, 100), clock.at(11_000))
            .is_empty());
        assert!(m
            .finger(ev(2, Ended, 300, 100), clock.at(11_000))
            .is_empty());
        m.finger(ev(3, Began, 100, 100), clock.at(12_000));
        m.finger(ev(4, Began, 300, 100), clock.at(12_000));
        run(&mut m, &clock, 12_000, 12_600);
        assert!(m.touching());
    }

    /// The injector wakes at `due()` and sleeps only while it lies ahead:
    /// a tick that leaves it at the same instant spins a core.
    #[test]
    fn each_tick_moves_the_next_wake_up_ahead() {
        let clock = Clock::new();
        let mut m = FingerMachine::default();
        m.finger(ev(1, Began, 100, 100), clock.at(0));
        m.finger(ev(2, Began, 300, 100), clock.at(0));
        let end = clock.at(1500);
        let mut wakes = 0;
        while let Some(at) = m.due().filter(|&at| at <= end) {
            m.tick(at);
            wakes += 1;
            assert!(
                m.due().is_none_or(|next| next > at),
                "due stayed at {wakes}"
            );
            assert!(wakes < 400, "too many wake-ups");
        }
        // A tap's lift waits its shortest contact the same way.
        m.finger(ev(1, Ended, 100, 100), clock.at(1500));
        m.finger(ev(2, Ended, 300, 100), clock.at(1500));
        let end = clock.at(2000);
        while let Some(at) = m.due().filter(|&at| at <= end) {
            m.tick(at);
            wakes += 1;
            assert!(
                m.due().is_none_or(|next| next > at),
                "due stayed at {wakes}"
            );
            assert!(wakes < 400, "too many wake-ups");
        }
        // One finger moving the canvas, lifted before it reached Windows.
        let mut m = FingerMachine::new(FingerSettings {
            single_finger: true,
            ..Default::default()
        });
        m.finger(ev(1, Began, 100, 100), clock.at(3000));
        m.finger(ev(1, Ended, 100, 100), clock.at(3005));
        let end = clock.at(3500);
        while let Some(at) = m.due().filter(|&at| at <= end) {
            m.tick(at);
            wakes += 1;
            assert!(
                m.due().is_none_or(|next| next > at),
                "due stayed at {wakes}"
            );
            assert!(wakes < 600, "too many wake-ups");
        }
    }

    #[test]
    fn settings_round_trip_with_defaults_for_missing_fields() {
        let settings: FingerSettings = serde_json::from_str(r#"{"mode":"hover"}"#).unwrap();
        assert_eq!(settings.mode, FingerMode::Hover);
        assert_eq!(settings.stagger_ms, 80);
        let text = serde_json::to_string(&FingerSettings::default()).unwrap();
        assert_eq!(
            serde_json::from_str::<FingerSettings>(&text).unwrap(),
            FingerSettings::default()
        );
    }

    /// A deterministic pseudo-random generator (xorshift64).
    struct SoakRng(u64);

    impl SoakRng {
        fn new(seed: u64) -> Self {
            Self(seed)
        }

        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn range(&mut self, bound: u64) -> u64 {
            self.next_u64() % bound
        }

        fn chance(&mut self, num: u64, den: u64) -> bool {
            self.range(den) < num
        }
    }

    /// Checks frames against Windows' touch contact rules.
    struct TouchModel {
        down: [bool; 2],
    }

    impl TouchModel {
        fn new() -> Self {
            Self { down: [false; 2] }
        }

        fn apply(&mut self, outputs: &[FingerOutput]) {
            for output in outputs {
                let FingerOutput::Touch(frame) = output else {
                    continue;
                };
                assert!(
                    frame.len() <= 2,
                    "more than 2 slots in one frame: {frame:?}"
                );
                let mut seen = [false; 2];
                for c in frame {
                    assert!(c.slot < 2, "slot out of range (0..2): {c:?}");
                    let idx = c.slot as usize;
                    assert!(!seen[idx], "a slot twice in one frame: {frame:?}");
                    seen[idx] = true;
                    match c.edge {
                        TouchEdge::Down => {
                            assert!(!self.down[idx], "Down for a slot already down: {frame:?}");
                            self.down[idx] = true;
                        }
                        TouchEdge::Move => {
                            assert!(self.down[idx], "Move for a slot not down: {frame:?}");
                        }
                        TouchEdge::Up | TouchEdge::Cancel => {
                            assert!(
                                self.down[idx],
                                "{:?} for a slot not down: {frame:?}",
                                c.edge
                            );
                            self.down[idx] = false;
                        }
                    }
                }
                // A cancel takes the whole device (`fork_touch`).
                assert!(
                    frame.iter().all(|c| c.edge != TouchEdge::Cancel) || !self.any_down(),
                    "a cancel left another finger down: {frame:?}"
                );
            }
        }

        fn any_down(&self) -> bool {
            self.down[0] || self.down[1]
        }
    }

    struct ActiveContact {
        id: u16,
        x: i32,
        y: i32,
        radius_pt: f32,
    }

    /// Ticks at `due()` while it is no later than `until`, checking that each tick moves it on (no busy spin).
    fn tick_until(m: &mut FingerMachine, model: &mut TouchModel, until: Instant) {
        let mut ticks = 0u32;
        while let Some(at) = m.due().filter(|&at| at <= until) {
            let out = m.tick(at);
            model.apply(&out);
            let next = m.due();
            assert!(
                next.is_none_or(|n| n > at),
                "due() did not move on after tick({at:?}): {next:?}"
            );
            ticks += 1;
            assert!(ticks < 10_000, "too many ticks in one step: {ticks}");
        }
    }

    fn run_finger_soak(seed: u64, check_ignored_bound: bool) {
        let start = Instant::now();
        let mut elapsed_ms: u64 = 0;
        let mut rng = SoakRng::new(seed);
        let mut settings = FingerSettings::default();
        let mut m = FingerMachine::new(settings);
        let mut model = TouchModel::new();
        let mut active: Vec<ActiveContact> = Vec::new();
        // Start near the end so the u16 ids wrap early.
        let mut next_id: u16 = 65_500;

        let mut step = 0u32;
        while elapsed_ms < 3_600_000 && step < 20_000 {
            step += 1;

            // Every 60 steps, 11 s without input: no contact may be left.
            if step.is_multiple_of(60) {
                active.clear();
                elapsed_ms += 11_000;
                let now = start + Duration::from_millis(elapsed_ms);
                tick_until(&mut m, &mut model, now);
                assert!(
                    !model.any_down(),
                    "a slot still down after 11 s without input (step={step})"
                );
                assert!(
                    !m.touching(),
                    "touching() still true after 11 s without input (step={step})"
                );
                if check_ignored_bound {
                    assert!(
                        m.ignored_len() <= IGNORED_MAX,
                        "ignored grew past 32: {} (step={step})",
                        m.ignored_len()
                    );
                }
                continue;
            }

            let dt_ms = if active.is_empty() {
                400 + rng.range(2_400)
            } else {
                5 + rng.range(55)
            };
            elapsed_ms += dt_ms;
            let now = start + Duration::from_millis(elapsed_ms);
            tick_until(&mut m, &mut model, now);

            let roll = rng.range(100);
            if roll < 20 && active.is_empty() {
                // 2〜3本指の同時着地（タップまたはパン/ピンチの開始）。
                let count = 2 + rng.range(2) as usize;
                let quick_tap = rng.chance(1, 3);
                for _ in 0..count {
                    let id = next_id;
                    next_id = next_id.wrapping_add(1);
                    let x = 200 + rng.range(1600) as i32;
                    let y = 200 + rng.range(1000) as i32;
                    let radius_pt = 10.0 + rng.range(15) as f32;
                    let t = start + Duration::from_millis(elapsed_ms);
                    tick_until(&mut m, &mut model, t);
                    let out = m.finger(
                        FingerEvent {
                            id,
                            phase: Began,
                            at: (x, y),
                            radius_pt,
                        },
                        t,
                    );
                    model.apply(&out);
                    active.push(ActiveContact {
                        id,
                        x,
                        y,
                        radius_pt,
                    });
                    elapsed_ms += rng.range(15);
                }
                if quick_tap {
                    elapsed_ms += 40 + rng.range(100);
                    let t = start + Duration::from_millis(elapsed_ms);
                    tick_until(&mut m, &mut model, t);
                    for c in active.drain(..) {
                        let out = m.finger(
                            FingerEvent {
                                id: c.id,
                                phase: Ended,
                                at: (c.x + 2, c.y - 1),
                                radius_pt: c.radius_pt,
                            },
                            t,
                        );
                        model.apply(&out);
                    }
                }
            } else if roll < 42 && active.len() < 4 {
                // One finger or a palm lands.
                let id = next_id;
                next_id = next_id.wrapping_add(1);
                let is_palm = rng.chance(1, 5);
                let radius_pt = if is_palm {
                    settings.palm_radius_pt + 10.0 + rng.range(40) as f32
                } else {
                    8.0 + rng.range(20) as f32
                };
                let x = 100 + rng.range(1800) as i32;
                let y = 100 + rng.range(1200) as i32;
                let out = m.finger(
                    FingerEvent {
                        id,
                        phase: Began,
                        at: (x, y),
                        radius_pt,
                    },
                    now,
                );
                model.apply(&out);
                active.push(ActiveContact {
                    id,
                    x,
                    y,
                    radius_pt,
                });
            } else if roll < 68 && !active.is_empty() {
                // A contact moves (rarely growing to a palm).
                let idx = rng.range(active.len() as u64) as usize;
                let dx = rng.range(121) as i32 - 60;
                let dy = rng.range(121) as i32 - 60;
                active[idx].x = (active[idx].x + dx).clamp(0, 4000);
                active[idx].y = (active[idx].y + dy).clamp(0, 3000);
                if rng.chance(1, 20) {
                    active[idx].radius_pt = settings.palm_radius_pt + 20.0;
                }
                let c = &active[idx];
                let out = m.finger(
                    FingerEvent {
                        id: c.id,
                        phase: Moved,
                        at: (c.x, c.y),
                        radius_pt: c.radius_pt,
                    },
                    now,
                );
                model.apply(&out);
            } else if roll < 88 && !active.is_empty() {
                // A lift, a cancel, or a lift lost entirely (both copies dropped).
                let idx = rng.range(active.len() as u64) as usize;
                let c = active.swap_remove(idx);
                let lift_kind = rng.range(20);
                if lift_kind == 0 {
                    // Lost lift: no Ended at all.
                } else if lift_kind <= 3 {
                    let out = m.finger(
                        FingerEvent {
                            id: c.id,
                            phase: Cancelled,
                            at: (c.x, c.y),
                            radius_pt: c.radius_pt,
                        },
                        now,
                    );
                    model.apply(&out);
                } else {
                    let out = m.finger(
                        FingerEvent {
                            id: c.id,
                            phase: Ended,
                            at: (c.x, c.y),
                            radius_pt: c.radius_pt,
                        },
                        now,
                    );
                    model.apply(&out);
                }
            } else if roll < 94 {
                // The pen state changes.
                let pen = match rng.range(4) {
                    0 => PenState::Hover,
                    1 => PenState::Contact,
                    _ => PenState::Away,
                };
                let out = m.pen(pen, now);
                model.apply(&out);
            } else if roll < 98 {
                // Settings change (single_finger or the mode).
                settings.single_finger = rng.chance(1, 2);
                settings.mode = match rng.range(8) {
                    0 => FingerMode::Hover,
                    1 => FingerMode::PenOnly,
                    _ => FingerMode::Canvas,
                };
                let out = m.set_settings(settings, now);
                model.apply(&out);
            } else {
                // cancel_all, as a session reset.
                let out = m.cancel_all(now);
                model.apply(&out);
                active.clear();
            }

            if check_ignored_bound {
                assert!(
                    m.ignored_len() <= IGNORED_MAX,
                    "ignored grew past 32: {} (step={step})",
                    m.ignored_len()
                );
            }
        }

        // End with 11 s without input and check nothing is left.
        elapsed_ms += 11_000;
        let end = start + Duration::from_millis(elapsed_ms);
        tick_until(&mut m, &mut model, end);
        assert!(
            !model.any_down(),
            "a slot still down after the final 11 s without input"
        );
        assert!(
            !m.touching(),
            "touching() still true after the final 11 s without input"
        );
        assert!(
            elapsed_ms >= 3_600_000,
            "less than an hour of virtual time: {elapsed_ms} ms"
        );
    }

    #[test]
    fn soak_finger_machine_invariants() {
        run_finger_soak(0x5EED_F1A6_0001, false);
    }

    #[test]
    fn soak_finger_machine_ignored_bounded() {
        run_finger_soak(0x5EED_F1A6_0002, true);
    }
}
