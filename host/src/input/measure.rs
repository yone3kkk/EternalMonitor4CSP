//! EternalMonitor4CSP fork: measurements for device tests, off unless the
//! host starts with `ETERNAL4CSP_MEASURE=1`. The owner judges subtle input
//! by feel; these lines give the numbers behind it, one line per pen stroke
//! start and one per finger, in the host log.

use std::sync::OnceLock;

/// Whether this host run measures.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("ETERNAL4CSP_MEASURE").is_some_and(|value| value == "1"))
}

/// Samples of a stroke's start that one line shows: enough to see whether
/// the first pressures sit on one value before following the hand.
const STROKE_SAMPLES: usize = 16;

/// The first samples of each pen stroke, as `<ms since contact>:<pressure>`
/// with the wire's 0-1000 pressure.
#[derive(Debug, Default)]
pub struct StrokeStart {
    start_us: Option<u64>,
    samples: Vec<(u64, u16)>,
    logged: bool,
}

impl StrokeStart {
    /// One pen sample; `contact` is whether the tip touches. Returns the
    /// line for this stroke once: when it has its samples, or when a
    /// shorter stroke lifts.
    pub fn sample(&mut self, contact: bool, pressure: u16, client_time_us: u64) -> Option<String> {
        if !contact {
            let line = (!self.logged && !self.samples.is_empty()).then(|| self.line());
            *self = Self::default();
            return line;
        }
        if self.logged {
            return None;
        }
        let start = *self.start_us.get_or_insert(client_time_us);
        self.samples
            .push((client_time_us.saturating_sub(start) / 1000, pressure));
        if self.samples.len() < STROKE_SAMPLES {
            return None;
        }
        self.logged = true;
        Some(self.line())
    }

    fn line(&self) -> String {
        self.samples
            .iter()
            .map(|(ms, pressure)| format!("{ms}:{pressure}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// How large each finger contact was, for the palm size setting.
#[derive(Debug, Default)]
pub struct FingerSizes {
    /// Contact id, first and largest radius in points.
    open: Vec<(u16, f32, f32)>,
}

/// Contacts tracked at once; a palm and a hand's fingers stay well under.
const OPEN_FINGERS: usize = 16;

impl FingerSizes {
    /// One finger event. Returns the first and largest radius when the
    /// contact ends.
    pub fn sample(&mut self, id: u16, ended: bool, radius_pt: f32) -> Option<(f32, f32)> {
        let index = match self.open.iter().position(|(open, _, _)| *open == id) {
            Some(index) => index,
            None => {
                if self.open.len() == OPEN_FINGERS {
                    self.open.remove(0);
                }
                self.open.push((id, radius_pt, radius_pt));
                self.open.len() - 1
            }
        };
        let entry = &mut self.open[index];
        entry.2 = entry.2.max(radius_pt);
        if !ended {
            return None;
        }
        let (_, first, largest) = self.open.remove(index);
        Some((first, largest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_logs_its_first_samples_once() {
        let mut stroke = StrokeStart::default();
        let mut lines = Vec::new();
        for i in 0..40u64 {
            lines.extend(stroke.sample(true, 300 + i as u16, 1_000_000 + i * 4_000));
        }
        lines.extend(stroke.sample(false, 0, 2_000_000));
        assert_eq!(lines.len(), 1);
        let samples: Vec<&str> = lines[0].split(' ').collect();
        assert_eq!(samples.len(), STROKE_SAMPLES);
        assert_eq!(samples[0], "0:300");
        assert_eq!(samples[1], "4:301");
    }

    #[test]
    fn a_short_stroke_logs_when_it_lifts_and_hover_alone_logs_nothing() {
        let mut stroke = StrokeStart::default();
        assert_eq!(stroke.sample(false, 0, 0), None);
        assert_eq!(stroke.sample(true, 500, 10_000), None);
        assert_eq!(stroke.sample(true, 520, 18_000), None);
        assert_eq!(
            stroke.sample(false, 0, 20_000).as_deref(),
            Some("0:500 8:520")
        );
        // The next stroke starts its own clock.
        assert_eq!(stroke.sample(true, 100, 90_000), None);
        assert_eq!(stroke.sample(false, 0, 91_000).as_deref(), Some("0:100"));
    }

    #[test]
    fn a_finger_reports_its_first_and_largest_size_when_it_lifts() {
        let mut sizes = FingerSizes::default();
        assert_eq!(sizes.sample(1, false, 20.0), None);
        assert_eq!(sizes.sample(2, false, 60.0), None);
        assert_eq!(sizes.sample(1, false, 35.0), None);
        assert_eq!(sizes.sample(1, true, 25.0), Some((20.0, 35.0)));
        assert_eq!(sizes.sample(2, true, 50.0), Some((60.0, 60.0)));
        assert!(sizes.open.is_empty());
    }
}
