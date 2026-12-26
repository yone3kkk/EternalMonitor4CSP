//! EternalMonitor4CSP fork: the relay's side of raw fingers and Apple Pencil
//! gestures. [`fingers`] and [`pencil_actions`] decide; this maps their wire
//! events to them and injects what they answer. Kept out of `mod.rs` so that
//! merging upstream's changes there stays easy.

use eternal_wire::v2::control::InputEvent;

use super::pencil_actions::{Key, PencilSettings};
#[cfg(windows)]
use super::window_focus::focus_at;
use super::{
    current_virtual_screen, desktop_pixel_to_abs, desktop_pixel_to_pointer_location, fingers,
    measure, norm_to_output_pixel, pencil_actions, CaptureGeometry, Injection, InputRelay,
    PHASE_BEGAN, PHASE_CANCELLED, PHASE_ENDED, PHASE_MOVED,
};

/// How many lifted fingers [`FingerEdges`] remembers. The iPad numbers each
/// contact anew, so only a replay looks back, and only over the last few
/// edges.
const LIFTED_FINGERS: usize = 32;

/// Drops a finger's replayed press that arrives after its release. Edges go
/// twice and Wi-Fi reorders them; [`super::EventDeduper`] only remembers the
/// last [`super::RECENT_EDGE_IDS`] edges, so with several fingers a press's
/// second copy can come through after the release and leave a finger Windows
/// never sees lifted (review, 2026-12-16).
#[derive(Debug, Default)]
pub(super) struct FingerEdges {
    /// Contact id and the `event_id` of its release, oldest first.
    lifted: std::collections::VecDeque<(u16, u32)>,
}

impl FingerEdges {
    fn accept(&mut self, id: u16, phase: fingers::FingerPhase, event_id: u32) -> bool {
        let released = self
            .lifted
            .iter()
            .find(|(lifted, _)| *lifted == id)
            .map(|&(_, at)| at);
        match phase {
            fingers::FingerPhase::Began | fingers::FingerPhase::Moved => {
                // Older than the release: a replay or a straggler.
                if released.is_some_and(|at| event_id.wrapping_sub(at) as i32 <= 0) {
                    return false;
                }
                // Newer: the iPad's 16-bit id came round to a new contact.
                if released.is_some() && phase == fingers::FingerPhase::Began {
                    self.lifted.retain(|(lifted, _)| *lifted != id);
                }
                true
            }
            fingers::FingerPhase::Ended | fingers::FingerPhase::Cancelled => {
                if released.is_some() {
                    return false;
                }
                if self.lifted.len() == LIFTED_FINGERS {
                    self.lifted.pop_front();
                }
                self.lifted.push_back((id, event_id));
                true
            }
        }
    }
}

fn down(key: Key) -> Injection {
    Injection::KeyDown {
        scan: key.scan,
        extended: key.extended,
    }
}

fn up(key: Key) -> Injection {
    Injection::KeyUp {
        scan: key.scan,
        extended: key.extended,
    }
}

/// A key pressed and let go, inside its modifiers.
fn press(key: Key) -> Vec<Injection> {
    // Scan codes of Ctrl, Shift and Alt.
    let modifiers: Vec<_> = [(key.ctrl, 0x1D), (key.shift, 0x2A), (key.alt, 0x38)]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, scan)| Key {
            scan,
            extended: false,
            ..key
        })
        .collect();
    let mut injections: Vec<_> = modifiers.iter().map(|&m| down(m)).collect();
    injections.push(down(key));
    injections.push(up(key));
    injections.extend(modifiers.iter().rev().map(|&m| up(m)));
    injections
}

impl InputRelay {
    /// New Pencil settings from the settings page: a tool key they no longer
    /// switch to goes up. Returns the settings now in use.
    pub(super) fn sync_pencil_settings(&mut self) -> PencilSettings {
        let settings = pencil_actions::current();
        if self.pencil_settings.as_ref() != Some(&settings) {
            let outputs = self.pencil.settings_changed(&settings);
            self.pencil_outputs(outputs);
            self.pencil_settings = Some(settings.clone());
        }
        settings
    }

    /// New finger settings from the settings page reach the machine.
    pub(super) fn sync_finger_settings(&mut self, now: std::time::Instant) {
        let settings = fingers::current();
        if settings != self.fingers.settings() {
            let outputs = self.fingers.set_settings(settings, now);
            self.finger_outputs(outputs);
        }
    }

    pub(super) fn finger_outputs(&mut self, outputs: Vec<fingers::FingerOutput>) {
        #[cfg(windows)]
        let mut round_dropped = false;
        for output in outputs {
            match output {
                fingers::FingerOutput::Touch(frame) => {
                    #[cfg(windows)]
                    if round_dropped {
                        continue;
                    }
                    #[cfg(windows)]
                    if !self.fork_touch.inject(&frame) {
                        // The device that held the round's contacts is gone,
                        // so the round is over for Windows too: the fingers
                        // are ignored until they lift, and this batch's
                        // later frames belong to the round.
                        let _ = self.fingers.cancel_all(std::time::Instant::now());
                        round_dropped = true;
                        continue;
                    }
                    #[cfg(not(windows))]
                    self.touch_frames.push(frame);
                }
                fingers::FingerOutput::Key(action) => {
                    let key = match action {
                        fingers::TapAction::Undo => Key::UNDO,
                        fingers::TapAction::Redo => Key::REDO,
                        fingers::TapAction::None => continue,
                    };
                    // Keys go to Windows' foreground window: make sure that
                    // is the one under the fingers.
                    #[cfg(windows)]
                    if !focus_at(self.last_finger_px, "Finger tap") {
                        continue;
                    }
                    self.inject(&press(key));
                }
            }
        }
    }

    /// Injects what the Pencil machine asks for. The caller has brought the
    /// window to the front for any press.
    pub(super) fn pencil_outputs(&mut self, outputs: Vec<pencil_actions::PencilOutput>) {
        use pencil_actions::PencilOutput;
        if outputs.is_empty() {
            return;
        }
        let mut injections = Vec::new();
        for output in outputs {
            match output {
                PencilOutput::Release(key) => injections.push(up(key)),
                PencilOutput::Hold(key) => injections.push(down(key)),
                PencilOutput::Press(key) => injections.extend(press(key)),
            }
        }
        self.held.record(&injections);
        self.inject(&injections);
    }

    /// An Apple Pencil double tap or squeeze (input kind 8).
    pub(super) fn relay_pencil_action(&mut self, event: &InputEvent, output: CaptureGeometry) {
        use eternal_wire::v2::control::{PENCIL_ACTION_DOUBLE_TAP, PENCIL_ACTION_SQUEEZE};
        let gesture = match event.keycode {
            PENCIL_ACTION_DOUBLE_TAP => pencil_actions::Gesture::DoubleTap,
            PENCIL_ACTION_SQUEEZE => pencil_actions::Gesture::Squeeze,
            _ => return,
        };
        let at = (event.buttons & 1 != 0)
            .then(|| norm_to_output_pixel(event.x_norm, event.y_norm, output))
            .or_else(|| self.held.pen.map(|pen| (pen.x, pen.y)));
        let settings = self.sync_pencil_settings();
        let action = settings.action(gesture);
        tracing::debug!(?gesture, ?action, "Pencil gesture");
        // Keys go to the window under the pencil, brought to the front as
        // for a finger tap. With no position known (the pencil away from
        // the screen, iPadOS before 17.5), to the window already in front.
        // Decided before the machine moves: a press not sent must not count
        // as held.
        #[cfg(windows)]
        if self.pencil.presses(gesture, &settings)
            && at.is_some()
            && !focus_at(at, "Pencil gesture")
        {
            return;
        }
        // CSP opens the popup at the cursor. A hovering pen has put it
        // there already; otherwise it goes where the pencil was.
        if action == pencil_actions::PencilAction::QuickAccess && self.held.pen.is_none() {
            if let Some((x, y)) = at {
                let (ax, ay) = desktop_pixel_to_abs(x, y, current_virtual_screen(output));
                let moved = [Injection::MoveAbs { x: ax, y: ay }];
                self.held.record(&moved);
                self.inject(&moved);
            }
        }
        let outputs = self
            .pencil
            .gesture(gesture, &settings, std::time::Instant::now());
        self.pencil_outputs(outputs);
    }

    /// Off Windows: the touch frames injected so far, for tests.
    #[cfg(not(windows))]
    pub fn take_touch_frames(&mut self) -> Vec<Vec<fingers::TouchContact>> {
        std::mem::take(&mut self.touch_frames)
    }

    /// A raw finger: mapped like the pen, then [`fingers`] decides.
    pub(super) fn relay_finger(&mut self, event: &InputEvent, output: CaptureGeometry, late: bool) {
        let phase = match event.phase {
            PHASE_BEGAN => fingers::FingerPhase::Began,
            PHASE_MOVED => fingers::FingerPhase::Moved,
            PHASE_ENDED => fingers::FingerPhase::Ended,
            PHASE_CANCELLED => fingers::FingerPhase::Cancelled,
            _ => return,
        };
        // Late input only lets go of what is held.
        if event.input_ver != 1
            || (late
                && matches!(
                    phase,
                    fingers::FingerPhase::Began | fingers::FingerPhase::Moved
                ))
        {
            return;
        }
        let deduper = &mut self.session.as_mut().expect("relay_event ensured it").1;
        if !deduper.accept(event) {
            return;
        }
        if !self
            .finger_edges
            .accept(event.keycode, phase, event.event_id)
        {
            return;
        }
        let screen = current_virtual_screen(output);
        self.output = Some(output);
        let (px, py) = norm_to_output_pixel(event.x_norm, event.y_norm, output);
        self.last_finger_px = Some((px, py));
        if measure::enabled() {
            let radius_pt = f32::from(event.pressure_x1000) / 10.0;
            let ended = matches!(
                phase,
                fingers::FingerPhase::Ended | fingers::FingerPhase::Cancelled
            );
            if let Some((first, largest)) =
                self.finger_sizes.sample(event.keycode, ended, radius_pt)
            {
                tracing::info!(
                    first_pt = first,
                    largest_pt = largest,
                    palm_pt = self.fingers.settings().palm_radius_pt,
                    "Measure: finger size"
                );
            }
        }
        let now = std::time::Instant::now();
        self.sync_finger_settings(now);
        let outputs = self.fingers.finger(
            fingers::FingerEvent {
                id: event.keycode,
                phase,
                at: desktop_pixel_to_pointer_location(px, py, screen),
                radius_pt: f32::from(event.pressure_x1000) / 10.0,
            },
            now,
        );
        self.finger_outputs(outputs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finger_press_replayed_after_its_release_is_dropped() {
        use fingers::FingerPhase::{Began, Ended, Moved};
        let mut edges = FingerEdges::default();
        assert!(edges.accept(1, Began, 10));
        assert!(edges.accept(1, Moved, 11));
        assert!(edges.accept(1, Ended, 12));
        // The press's second copy and a late move, after the release.
        assert!(!edges.accept(1, Began, 10));
        assert!(!edges.accept(1, Moved, 11));
        // The release's own second copy.
        assert!(!edges.accept(1, Ended, 12));
        // Other contacts are untouched.
        assert!(edges.accept(2, Began, 13));
    }

    #[test]
    fn a_finger_id_that_comes_round_again_is_a_new_contact() {
        use fingers::FingerPhase::{Began, Ended};
        let mut edges = FingerEdges::default();
        assert!(edges.accept(7, Began, u32::MAX - 1));
        assert!(edges.accept(7, Ended, u32::MAX));
        // Newer across the event_id wrap: the iPad reused the 16-bit id.
        assert!(edges.accept(7, Began, 3));
        assert!(edges.accept(7, Ended, 4));
        assert!(!edges.accept(7, Began, 3));
    }

    #[test]
    fn lifted_fingers_are_remembered_up_to_a_bound() {
        use fingers::FingerPhase::{Began, Ended};
        let mut edges = FingerEdges::default();
        for id in 0..(LIFTED_FINGERS as u16 + 8) {
            let at = u32::from(id) * 2;
            assert!(edges.accept(id, Began, at));
            assert!(edges.accept(id, Ended, at + 1));
        }
        assert_eq!(edges.lifted.len(), LIFTED_FINGERS);
        assert!(!edges.accept(LIFTED_FINGERS as u16 + 7, Began, 0));
    }

    #[test]
    fn a_press_holds_its_modifiers_around_the_key() {
        let on = |scan| Injection::KeyDown {
            scan,
            extended: false,
        };
        let off = |scan| Injection::KeyUp {
            scan,
            extended: false,
        };
        assert_eq!(press(Key::UNDO), [on(0x1D), on(0x2C), off(0x2C), off(0x1D)]);
        assert_eq!(press(Key::REDO), [on(0x1D), on(0x15), off(0x15), off(0x1D)]);
        let all = Key::parse("Ctrl+Shift+Alt+Delete").expect("a known key");
        assert_eq!(
            press(all),
            [
                on(0x1D),
                on(0x2A),
                on(0x38),
                Injection::KeyDown {
                    scan: 0x53,
                    extended: true
                },
                Injection::KeyUp {
                    scan: 0x53,
                    extended: true
                },
                off(0x38),
                off(0x2A),
                off(0x1D),
            ]
        );
    }
}
