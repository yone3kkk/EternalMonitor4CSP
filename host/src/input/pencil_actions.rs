//! EternalMonitor4CSP fork: what an Apple Pencil double tap or squeeze does
//! on the PC (`HOSTCAP_PENCIL_ACTIONS`, input kind 8).
//!
//! The iPad only reports that one happened and where the pencil is; each is
//! mapped here, on the PC's settings, to keys. Most actions are one key
//! press. A tool switch (eraser, eyedropper, hand) instead holds its key
//! until the next one: CLIP STUDIO PAINT switches tools only while a tool
//! key is held, and back to the earlier tool on release. Released within
//! about half a second, CSP keeps the new tool (2026-12-16,
//! `fork/probes/csp-gesture-probe`), so a key is held at least
//! [`MIN_HOLD`] before it goes up.
//!
//! Times come in as arguments, so tests drive the clock.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// How long a tool switch key stays down at least.
pub const MIN_HOLD: Duration = Duration::from_secs(1);

/// The two Apple Pencil gestures the iPad reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    DoubleTap,
    Squeeze,
}

/// What a gesture does, set on the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PencilAction {
    None,
    /// Holds E until the next tool switch: the eraser, then back.
    Eraser,
    /// Holds I: the eyedropper, then back.
    Eyedropper,
    /// Holds Space: the hand tool, then back.
    Hand,
    /// Ctrl+Z.
    Undo,
    /// Ctrl+Y.
    Redo,
    /// Ctrl+D.
    Deselect,
    /// The quick access popup, on the key set for it.
    QuickAccess,
    /// Tab: palettes hide and show.
    HidePalettes,
    /// The key set for this gesture.
    Key,
}

impl PencilAction {
    /// The key a tool switch holds, for the tool switches.
    fn held_key(self) -> Option<Key> {
        Some(match self {
            Self::Eraser => Key::plain(0x12, false),
            Self::Eyedropper => Key::plain(0x17, false),
            Self::Hand => Key::plain(0x39, false),
            _ => return None,
        })
    }
}

/// A key and the modifiers pressed with it. Scan codes, which are the same
/// for these keys on US and JIS keyboards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub scan: u16,
    pub extended: bool,
}

impl Key {
    const fn plain(scan: u16, extended: bool) -> Self {
        Self {
            ctrl: false,
            shift: false,
            alt: false,
            scan,
            extended,
        }
    }

    /// Ctrl+Z and Ctrl+Y; their scan codes are the same on US and JIS
    /// keyboards.
    pub const UNDO: Self = Self::ctrl(0x2C);
    pub const REDO: Self = Self::ctrl(0x15);

    const fn ctrl(scan: u16) -> Self {
        Self {
            ctrl: true,
            ..Self::plain(scan, false)
        }
    }

    /// Reads a combination as written in the settings, such as
    /// `Ctrl+Shift+Q` or `F5`: modifiers first, case ignored.
    pub fn parse(text: &str) -> Option<Self> {
        let mut key = Self::plain(0, false);
        let mut main = None;
        for part in text.split('+').map(str::trim) {
            if main.is_some() {
                return None;
            }
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => key.ctrl = true,
                "shift" => key.shift = true,
                "alt" => key.alt = true,
                name => main = Some(scan_code(name)?),
            }
        }
        let (scan, extended) = main?;
        Some(Self {
            scan,
            extended,
            ..key
        })
    }
}

/// Scan code and extended flag of a key name (lowercase).
fn scan_code(name: &str) -> Option<(u16, bool)> {
    const LETTERS: &[u8; 26] = b"\x1e\x30\x2e\x20\x12\x21\x22\x23\x17\x24\x25\x26\x32\x31\x18\x19\x10\x13\x1f\x14\x16\x2f\x11\x2d\x15\x2c";
    let bytes = name.as_bytes();
    if let [c @ b'a'..=b'z'] = bytes {
        return Some((u16::from(LETTERS[usize::from(c - b'a')]), false));
    }
    if let [c @ b'0'..=b'9'] = bytes {
        // 1..9 are 0x02..0x0A and 0 comes after 9.
        let scan = if *c == b'0' {
            0x0B
        } else {
            u16::from(c - b'1') + 2
        };
        return Some((scan, false));
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return match n {
            1..=10 => Some((0x3A + n, false)),
            11 => Some((0x57, false)),
            12 => Some((0x58, false)),
            _ => None,
        };
    }
    Some(match name {
        "tab" => (0x0F, false),
        "space" => (0x39, false),
        "enter" => (0x1C, false),
        "esc" | "escape" => (0x01, false),
        "backspace" => (0x0E, false),
        "insert" => (0x52, true),
        "delete" => (0x53, true),
        "home" => (0x47, true),
        "end" => (0x4F, true),
        "pageup" => (0x49, true),
        "pagedown" => (0x51, true),
        "up" => (0x48, true),
        "down" => (0x50, true),
        "left" => (0x4B, true),
        "right" => (0x4D, true),
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PencilSettings {
    pub double_tap: PencilAction,
    pub squeeze: PencilAction,
    /// What [`PencilAction::QuickAccess`] presses. CSP for Windows has no
    /// key for the quick access popup until one is set there; this one is
    /// free in CSP's defaults.
    pub quick_access_key: String,
    /// What [`PencilAction::Key`] presses for each gesture.
    pub double_tap_key: String,
    pub squeeze_key: String,
}

impl Default for PencilSettings {
    fn default() -> Self {
        // As iPadOS and CSP for iPad: double tap switches to the eraser and
        // back, squeeze opens the quick access popup.
        Self {
            double_tap: PencilAction::Eraser,
            squeeze: PencilAction::QuickAccess,
            quick_access_key: "Ctrl+Shift+Q".into(),
            double_tap_key: String::new(),
            squeeze_key: String::new(),
        }
    }
}

impl PencilSettings {
    pub fn action(&self, gesture: Gesture) -> PencilAction {
        match gesture {
            Gesture::DoubleTap => self.double_tap,
            Gesture::Squeeze => self.squeeze,
        }
    }

    /// The key a single press action sends, or none for nothing to send.
    fn press(&self, gesture: Gesture, action: PencilAction) -> Option<Key> {
        match action {
            PencilAction::Undo => Some(Key::UNDO),
            PencilAction::Redo => Some(Key::REDO),
            PencilAction::Deselect => Some(Key::ctrl(0x20)),
            PencilAction::HidePalettes => Some(Key::plain(0x0F, false)),
            PencilAction::QuickAccess => Key::parse(&self.quick_access_key),
            PencilAction::Key => Key::parse(match gesture {
                Gesture::DoubleTap => &self.double_tap_key,
                Gesture::Squeeze => &self.squeeze_key,
            }),
            PencilAction::None
            | PencilAction::Eraser
            | PencilAction::Eyedropper
            | PencilAction::Hand => None,
        }
    }
}

/// The settings the input thread uses, set from the saved settings and the
/// settings page.
static CURRENT: std::sync::Mutex<Option<PencilSettings>> = std::sync::Mutex::new(None);

pub fn current() -> PencilSettings {
    CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .unwrap_or_default()
}

pub fn set_current(settings: PencilSettings) {
    *CURRENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(settings);
}

/// What the machine asks the relay to inject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PencilOutput {
    /// Press and release, with its modifiers.
    Press(Key),
    /// A tool switch key goes down and stays.
    Hold(Key),
    /// A held tool switch key goes up.
    Release(Key),
}

#[derive(Debug, Clone, Copy)]
struct Held {
    key: Key,
    since: Instant,
    /// Up once [`MIN_HOLD`] has passed: the next switch came early.
    releasing: bool,
}

#[derive(Debug, Default)]
pub struct PencilMachine {
    held: Option<Held>,
}

impl PencilMachine {
    pub fn gesture(
        &mut self,
        gesture: Gesture,
        settings: &PencilSettings,
        now: Instant,
    ) -> Vec<PencilOutput> {
        let action = settings.action(gesture);
        let Some(key) = action.held_key() else {
            return settings
                .press(gesture, action)
                .map(PencilOutput::Press)
                .into_iter()
                .collect();
        };
        let mut outputs = Vec::new();
        match self.held {
            // The same switch again: back to the earlier tool.
            Some(held) if held.key == key => {
                self.held = Some(Held {
                    releasing: true,
                    ..held
                });
                outputs.extend(self.tick(now));
            }
            // Another tool, or a switch while one goes back: the old key
            // goes up now, even early, so no two tool keys are down.
            Some(held) => {
                outputs.push(PencilOutput::Release(held.key));
                outputs.push(PencilOutput::Hold(key));
                self.held = Some(Held {
                    key,
                    since: now,
                    releasing: false,
                });
            }
            None => {
                outputs.push(PencilOutput::Hold(key));
                self.held = Some(Held {
                    key,
                    since: now,
                    releasing: false,
                });
            }
        }
        outputs
    }

    /// Whether [`Self::gesture`] would press a key (and so needs the window
    /// in front) rather than only let one go or do nothing.
    pub fn presses(&self, gesture: Gesture, settings: &PencilSettings) -> bool {
        let action = settings.action(gesture);
        match action.held_key() {
            Some(key) => self.held.is_none_or(|held| held.key != key),
            None => settings.press(gesture, action).is_some(),
        }
    }

    /// New settings: a held tool key neither gesture switches to any more
    /// goes up now, or nothing would ever let it go.
    pub fn settings_changed(&mut self, settings: &PencilSettings) -> Vec<PencilOutput> {
        let still = |held: &Held| {
            [Gesture::DoubleTap, Gesture::Squeeze]
                .into_iter()
                .any(|gesture| settings.action(gesture).held_key() == Some(held.key))
        };
        match self.held {
            Some(held) if !still(&held) => {
                self.held = None;
                vec![PencilOutput::Release(held.key)]
            }
            _ => Vec::new(),
        }
    }

    /// A switch asked back early goes up once it has been held long enough.
    pub fn tick(&mut self, now: Instant) -> Vec<PencilOutput> {
        match self.held {
            Some(held) if held.releasing && now >= held.since + MIN_HOLD => {
                self.held = None;
                vec![PencilOutput::Release(held.key)]
            }
            _ => Vec::new(),
        }
    }

    /// When [`Self::tick`] has a release to make.
    pub fn due(&self) -> Option<Instant> {
        self.held
            .filter(|held| held.releasing)
            .map(|held| held.since + MIN_HOLD)
    }

    /// The session ended: the relay releases every key it holds itself, so
    /// only the machine forgets.
    pub fn forget(&mut self) {
        self.held = None;
    }

    #[cfg(test)]
    fn is_holding(&self) -> bool {
        self.held.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: Key = Key::plain(0x12, false);
    const I: Key = Key::plain(0x17, false);

    fn settings(double_tap: PencilAction, squeeze: PencilAction) -> PencilSettings {
        PencilSettings {
            double_tap,
            squeeze,
            ..Default::default()
        }
    }

    #[test]
    fn a_double_tap_holds_the_eraser_until_the_next_one() {
        let s = PencilSettings::default();
        let mut m = PencilMachine::default();
        let t = Instant::now();
        assert_eq!(
            m.gesture(Gesture::DoubleTap, &s, t),
            [PencilOutput::Hold(E)]
        );
        assert_eq!(m.due(), None);
        let later = t + Duration::from_secs(5);
        assert_eq!(
            m.gesture(Gesture::DoubleTap, &s, later),
            [PencilOutput::Release(E)]
        );
        assert_eq!(m.due(), None);
        // And again from the start.
        assert_eq!(
            m.gesture(Gesture::DoubleTap, &s, later + Duration::from_secs(1)),
            [PencilOutput::Hold(E)]
        );
    }

    #[test]
    fn a_quick_second_tap_releases_only_after_the_minimum_hold() {
        // Released sooner, CSP would keep the eraser.
        let s = PencilSettings::default();
        let mut m = PencilMachine::default();
        let t = Instant::now();
        m.gesture(Gesture::DoubleTap, &s, t);
        let early = t + Duration::from_millis(300);
        assert!(m.gesture(Gesture::DoubleTap, &s, early).is_empty());
        assert_eq!(m.due(), Some(t + MIN_HOLD));
        assert!(m.tick(t + Duration::from_millis(999)).is_empty());
        assert_eq!(m.tick(t + MIN_HOLD), [PencilOutput::Release(E)]);
        assert!(m.tick(t + Duration::from_secs(2)).is_empty());
    }

    #[test]
    fn another_tool_switch_lets_the_first_key_go() {
        let s = settings(PencilAction::Eraser, PencilAction::Eyedropper);
        let mut m = PencilMachine::default();
        let t = Instant::now();
        m.gesture(Gesture::DoubleTap, &s, t);
        assert_eq!(
            m.gesture(Gesture::Squeeze, &s, t + Duration::from_secs(2)),
            [PencilOutput::Release(E), PencilOutput::Hold(I)]
        );
        assert_eq!(
            m.gesture(Gesture::Squeeze, &s, t + Duration::from_secs(4)),
            [PencilOutput::Release(I)]
        );
    }

    #[test]
    fn presses_leave_a_held_tool_alone() {
        let s = settings(PencilAction::Eraser, PencilAction::Undo);
        let mut m = PencilMachine::default();
        let t = Instant::now();
        m.gesture(Gesture::DoubleTap, &s, t);
        assert_eq!(
            m.gesture(Gesture::Squeeze, &s, t),
            [PencilOutput::Press(Key::ctrl(0x2C))]
        );
        assert_eq!(
            m.gesture(Gesture::DoubleTap, &s, t + Duration::from_secs(2)),
            [PencilOutput::Release(E)]
        );
    }

    #[test]
    fn single_presses_and_nothing() {
        let mut m = PencilMachine::default();
        let t = Instant::now();
        let press = |m: &mut PencilMachine, action| {
            m.gesture(Gesture::Squeeze, &settings(PencilAction::None, action), t)
        };
        assert_eq!(
            press(&mut m, PencilAction::Redo),
            [PencilOutput::Press(Key::ctrl(0x15))]
        );
        assert_eq!(
            press(&mut m, PencilAction::Deselect),
            [PencilOutput::Press(Key::ctrl(0x20))]
        );
        assert_eq!(
            press(&mut m, PencilAction::HidePalettes),
            [PencilOutput::Press(Key::plain(0x0F, false))]
        );
        assert_eq!(
            press(&mut m, PencilAction::QuickAccess),
            [PencilOutput::Press(Key {
                ctrl: true,
                shift: true,
                ..Key::plain(0x10, false)
            })]
        );
        assert!(press(&mut m, PencilAction::None).is_empty());
        // A gesture's own key, unset: nothing.
        assert!(press(&mut m, PencilAction::Key).is_empty());
        let s = PencilSettings {
            squeeze: PencilAction::Key,
            squeeze_key: "alt+F5".into(),
            ..Default::default()
        };
        assert_eq!(
            m.gesture(Gesture::Squeeze, &s, t),
            [PencilOutput::Press(Key {
                alt: true,
                ..Key::plain(0x3F, false)
            })]
        );
    }

    #[test]
    fn what_presses() {
        let s = settings(PencilAction::Eraser, PencilAction::None);
        let mut m = PencilMachine::default();
        let t = Instant::now();
        assert!(m.presses(Gesture::DoubleTap, &s));
        assert!(!m.presses(Gesture::Squeeze, &s));
        m.gesture(Gesture::DoubleTap, &s, t);
        // The second tap only lets go.
        assert!(!m.presses(Gesture::DoubleTap, &s));
        let key = PencilSettings {
            squeeze: PencilAction::Key,
            ..s.clone()
        };
        assert!(!m.presses(Gesture::Squeeze, &key));
        assert!(m.presses(Gesture::Squeeze, &PencilSettings::default()));
    }

    #[test]
    fn a_held_key_goes_up_when_no_gesture_switches_to_it() {
        let mut m = PencilMachine::default();
        let t = Instant::now();
        m.gesture(Gesture::DoubleTap, &PencilSettings::default(), t);
        // Still a gesture's tool: kept.
        let moved = settings(PencilAction::Undo, PencilAction::Eraser);
        assert!(m.settings_changed(&moved).is_empty());
        let gone = settings(PencilAction::None, PencilAction::Hand);
        assert_eq!(m.settings_changed(&gone), [PencilOutput::Release(E)]);
        assert_eq!(m.due(), None);
        assert!(m.settings_changed(&gone).is_empty());
    }

    #[test]
    fn key_names() {
        assert_eq!(Key::parse("q"), Some(Key::plain(0x10, false)));
        assert_eq!(Key::parse("A"), Some(Key::plain(0x1E, false)));
        assert_eq!(Key::parse("M"), Some(Key::plain(0x32, false)));
        assert_eq!(Key::parse("1"), Some(Key::plain(0x02, false)));
        assert_eq!(Key::parse("0"), Some(Key::plain(0x0B, false)));
        assert_eq!(Key::parse("F1"), Some(Key::plain(0x3B, false)));
        assert_eq!(Key::parse("F10"), Some(Key::plain(0x44, false)));
        assert_eq!(Key::parse("F12"), Some(Key::plain(0x58, false)));
        assert_eq!(Key::parse("Delete"), Some(Key::plain(0x53, true)));
        assert_eq!(
            Key::parse(" Ctrl + Shift + Q "),
            Some(Key {
                ctrl: true,
                shift: true,
                ..Key::plain(0x10, false)
            })
        );
        for bad in ["", "Ctrl", "Ctrl+", "Q+Ctrl", "F13", "Ctrl+Hyper", "QQ"] {
            assert_eq!(Key::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn settings_read_with_missing_fields() {
        let s: PencilSettings = serde_json::from_str(r#"{"double_tap":"undo"}"#).unwrap();
        assert_eq!(s.double_tap, PencilAction::Undo);
        assert_eq!(s.squeeze, PencilAction::QuickAccess);
        assert_eq!(s.quick_access_key, "Ctrl+Shift+Q");
    }

    #[test]
    fn soak_pencil_machine() {
        const ALL_ACTIONS: [PencilAction; 10] = [
            PencilAction::None,
            PencilAction::Eraser,
            PencilAction::Eyedropper,
            PencilAction::Hand,
            PencilAction::Undo,
            PencilAction::Redo,
            PencilAction::Deselect,
            PencilAction::QuickAccess,
            PencilAction::HidePalettes,
            PencilAction::Key,
        ];
        const KEY_STRINGS: [&str; 4] = ["", "F5", "Alt+F5", "Ctrl+Shift+Z"];

        let mut rng: u64 = 0x9E4C_1100_0001;
        let mut next_u64 = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let apply = |held: &mut Option<Key>, outputs: &[PencilOutput], step: u32| {
            for &out in outputs {
                match out {
                    PencilOutput::Hold(k) => {
                        assert!(
                            held.is_none(),
                            "held {k:?} without releasing {held:?} first (step={step})"
                        );
                        *held = Some(k);
                    }
                    PencilOutput::Release(k) => {
                        assert_eq!(
                            *held,
                            Some(k),
                            "released {k:?}, which was not held (held: {held:?}, step={step})"
                        );
                        *held = None;
                    }
                    PencilOutput::Press(k) => {
                        assert_ne!(
                            *held,
                            Some(k),
                            "pressed {k:?} again while it is held (step={step})"
                        );
                    }
                }
            }
        };

        let tick_until =
            |m: &mut PencilMachine, held: &mut Option<Key>, until: Instant, step: u32| {
                while let Some(at) = m.due().filter(|&at| at <= until) {
                    let out = m.tick(at);
                    apply(held, &out, step);
                    assert!(
                        m.due().is_none_or(|next| next > at),
                        "due() did not move on after a tick (step={step})"
                    );
                }
            };

        let start = Instant::now();
        let mut elapsed_ms: u64 = 0;
        let mut m = PencilMachine::default();
        let mut current = PencilSettings::default();
        let mut held: Option<Key> = None;

        for step in 0..10_000u32 {
            // Mix gaps shorter than MIN_HOLD (1 s) with ordinary ones.
            let dt_ms = if (next_u64() % 10) < 3 {
                10 + (next_u64() % 290)
            } else {
                200 + (next_u64() % 1_600)
            };
            elapsed_ms += dt_ms;
            let now = start + Duration::from_millis(elapsed_ms);
            tick_until(&mut m, &mut held, now, step);

            let roll = next_u64() % 100;
            if roll < 40 {
                let out = m.gesture(Gesture::DoubleTap, &current, now);
                apply(&mut held, &out, step);
            } else if roll < 75 {
                let out = m.gesture(Gesture::Squeeze, &current, now);
                apply(&mut held, &out, step);
            } else if roll < 90 {
                current = PencilSettings {
                    double_tap: ALL_ACTIONS[(next_u64() as usize) % ALL_ACTIONS.len()],
                    squeeze: ALL_ACTIONS[(next_u64() as usize) % ALL_ACTIONS.len()],
                    quick_access_key: "Ctrl+Shift+Q".into(),
                    double_tap_key: KEY_STRINGS[(next_u64() as usize) % KEY_STRINGS.len()].into(),
                    squeeze_key: KEY_STRINGS[(next_u64() as usize) % KEY_STRINGS.len()].into(),
                };
                let out = m.settings_changed(&current);
                apply(&mut held, &out, step);
            } else {
                // The session-end reset: the machine forgets what it held and the relay releases it.
                m.forget();
                assert!(
                    !m.is_holding(),
                    "a key still held after forget() (step={step})"
                );
                assert_eq!(
                    m.due(),
                    None,
                    "due() still set after forget() (step={step})"
                );
                held = None;
            }
        }

        m.forget();
        assert!(!m.is_holding(), "a key still held after the final forget()");
        assert_eq!(m.due(), None, "due() still set after the final forget()");
        assert!(
            elapsed_ms >= 3_600_000,
            "less than an hour of virtual time: {elapsed_ms} ms"
        );
    }
}
