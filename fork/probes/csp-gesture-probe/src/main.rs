//! Fork prototype (phase 1): compares two ways of turning iPad finger
//! gestures into CLIP STUDIO PAINT canvas moves, before any iPad work.
//!
//!   A (`touch-*`): inject Windows touch (PT_TOUCH) and let CSP interpret it.
//!   B (`key-*`):   send CSP's default shortcuts plus mouse drags (SendInput).
//!
//! Usage (from fork/probes/csp-gesture-probe): cargo run -- <scenario> [--delay <s>] [--size <px>] [--at <fx,fy>]
//! Run with no scenario to list them. During the countdown, click CSP's title
//! bar (keyboard input goes to the focused window) and rest the cursor on the
//! canvas: the cursor position becomes the gesture centre. This injects into
//! whatever is there, so do not leave another app in front.

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This probe injects Windows input; run it on an interactive Windows desktop.");
}

#[cfg(windows)]
mod watch;

#[cfg(windows)]
mod win {
    use std::f64::consts::PI;
    use std::thread::sleep;
    use std::time::Duration;

    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::Controls::{
        CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
        POINTER_FEEDBACK_DEFAULT, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
    };
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
        KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE,
        MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK,
        MOUSEEVENTF_WHEEL, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_CONTROL, VK_E, VK_SHIFT,
        VK_SPACE, VK_Y, VK_Z,
    };
    use windows::Win32::UI::Input::Pointer::{
        InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_DOWN, POINTER_FLAG_FIRSTBUTTON,
        POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_PRIMARY, POINTER_FLAG_UP,
        POINTER_FLAG_UPDATE, POINTER_INFO, POINTER_PEN_INFO, POINTER_TOUCH_INFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, PEN_MASK_PRESSURE, PEN_MASK_ROTATION, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN, PT_TOUCH,
        SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, TOUCH_MASK_CONTACTAREA, TOUCH_MASK_PRESSURE,
    };

    /// Roughly the iPad's 120 Hz touch rate, so CSP sees a realistic stream.
    const FRAME: Duration = Duration::from_millis(8);
    const STEPS: usize = 60;

    const SCENARIOS: &[(&str, &str)] = &[
        ("touch-pan", "A: two fingers drag together (move)"),
        ("touch-pinch", "A: two fingers spread apart (zoom in)"),
        ("touch-rotate", "A: two fingers turn 60 degrees (rotate)"),
        ("touch-tap2", "A: two-finger tap (undo?)"),
        ("touch-tap3", "A: three-finger tap (redo?)"),
        ("touch-1drag", "A: one finger drag (must NOT draw)"),
        ("touch-1tap", "A: one finger tap"),
        ("touch-1hold", "A: one finger held still (--hold, default 1200 ms)"),
        ("pen-touch", "A: pen stroke, two-finger pan, pen stroke"),
        ("key-pan", "B: Space + drag (hand tool)"),
        ("key-zoom-drag", "B: Ctrl+Space + drag right (zoom tool)"),
        ("key-wheel", "B: mouse wheel up 5 notches"),
        ("key-rotate", "B: Shift+Space + drag in an arc (rotate)"),
        ("key-undo", "B: Ctrl+Z"),
        ("key-redo", "B: Ctrl+Y"),
        ("hold-e", "Pencil double tap idea: pen line, E held + pen stroke across it, E up + pen line"),
        ("hold-e-undo", "as hold-e, plus Ctrl+Z while E is still held"),
        ("tap-e", "E down for --hold ms then up, then a pen line (erases = eraser stayed)"),
        ("pen-roll", "Pencil roll idea: five pen lines at barrel roll 0/45/90/135/180 deg, thickness measured"),
        ("pen-tilt", "Five pen lines tilted 45 deg toward 0/45/90/135/180 deg (right, then clockwise), thickness measured"),
    ];

    #[derive(Clone, Copy)]
    struct Pt {
        x: f64,
        y: f64,
    }

    impl Pt {
        fn offset(self, dx: f64, dy: f64) -> Pt {
            Pt {
                x: self.x + dx,
                y: self.y + dy,
            }
        }
        fn point(self) -> POINT {
            POINT {
                x: self.x.round() as i32,
                y: self.y.round() as i32,
            }
        }
    }

    pub fn run() {
        let mut args = std::env::args().skip(1);
        let mut scenario = None;
        let mut delay = 5u64;
        let mut size = 150.0f64;
        let mut at: Option<(f64, f64)> = None;
        let mut px: Option<(i32, i32)> = None;
        let mut timing = Timing::default();
        let mut watch = false;
        let mut label = String::new();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--delay" => delay = args.next().and_then(|v| v.parse().ok()).unwrap_or(delay),
                "--size" => size = args.next().and_then(|v| v.parse().ok()).unwrap_or(size),
                // Fractions of the primary monitor, e.g. 0.75,0.5: for runs driven
                // by a tool that moves the cursor away after positioning it.
                // Desktop pixels, for a canvas on a monitor other than the main one.
                "--px" => {
                    px = args.next().and_then(|v| {
                        let (x, y) = v.split_once(',')?;
                        Some((x.parse().ok()?, y.parse().ok()?))
                    })
                }
                "--at" => {
                    at = args.next().and_then(|v| {
                        let (x, y) = v.split_once(',')?;
                        Some((x.parse().ok()?, y.parse().ok()?))
                    })
                }
                // Isolate a one-frame jump at the start of a two-finger pan:
                // --stagger lands (and lifts) the fingers apart, as real hands do;
                // --hold keeps them still before moving.
                "--stagger" => timing.stagger = frames(args.next()),
                // Record the view's movement numerically (see watch.rs).
                "--watch" => watch = true,
                "--label" => label = args.next().unwrap_or_default(),
                // W,R in ms: send the landing position for W (longer than CSP's
                // gesture recognition), then close the gap to the real fingers
                // over R, so CSP has nothing to catch up on in one frame.
                "--ease" => {
                    timing.ease = args.next().and_then(|v| {
                        let (w, r) = v.split_once(',')?;
                        Some((
                            Duration::from_millis(w.parse().ok()?),
                            Duration::from_millis(r.parse().ok()?),
                        ))
                    })
                }
                "--hold" => {
                    timing.hold =
                        Duration::from_millis(args.next().and_then(|v| v.parse().ok()).unwrap_or(0))
                }
                _ => scenario = Some(arg),
            }
        }
        let Some(scenario) = scenario.filter(|s| SCENARIOS.iter().any(|(n, _)| n == s)) else {
            eprintln!(
                "usage: csp_gesture_probe <scenario> [--delay <s>] [--size <px>] [--at <fx,fy>] [--stagger <ms>] [--hold <ms>] [--watch] [--label <name>] [--ease <W,R>]"
            );
            for (name, what) in SCENARIOS {
                eprintln!("  {name:<14} {what}");
            }
            std::process::exit(2);
        };

        // Physical pixels for both GetCursorPos and pointer injection, so the
        // gesture lands where the cursor is on any scaled monitor.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        for left in (1..=delay).rev() {
            eprintln!("{scenario} in {left}s: focus CSP, rest the cursor on the canvas");
            sleep(Duration::from_secs(1));
        }
        let mut cursor = POINT::default();
        unsafe { GetCursorPos(&mut cursor).expect("GetCursorPos") };
        if let Some((fx, fy)) = at {
            let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
            cursor = Pt {
                x: fx * w as f64,
                y: fy * h as f64,
            }
            .point();
        }
        if let Some((x, y)) = px {
            cursor = POINT { x, y };
        }
        let c = Pt {
            x: cursor.x as f64,
            y: cursor.y as f64,
        };
        eprintln!("centre ({}, {})", cursor.x, cursor.y);

        let r = size;
        // A baseline before the gesture and a tail after it, so the report
        // sees the view at rest on both sides.
        let watcher = watch.then(|| {
            let w = crate::watch::Watcher::start(watch_rect());
            sleep(Duration::from_millis(200));
            w
        });
        let gesture_start = std::time::Instant::now();
        match scenario.as_str() {
            "touch-pan" => touch_gesture(timing, |t| {
                let m = c.offset(1.6 * r * t, r * t);
                vec![m.offset(-0.5 * r, 0.0), m.offset(0.5 * r, 0.0)]
            }),
            "touch-pinch" => touch_gesture(timing, |t| {
                let d = r * (0.4 + 0.9 * t);
                vec![c.offset(-d, 0.0), c.offset(d, 0.0)]
            }),
            "touch-rotate" => touch_gesture(timing, |t| {
                let a = PI / 3.0 * t;
                let (dx, dy) = (0.8 * r * a.cos(), 0.8 * r * a.sin());
                vec![c.offset(-dx, -dy), c.offset(dx, dy)]
            }),
            "touch-tap2" => touch_tap(&[c.offset(-0.3 * r, 0.0), c.offset(0.3 * r, 0.0)]),
            "touch-tap3" => touch_tap(&[
                c.offset(-0.4 * r, 0.0),
                c.offset(0.0, -0.2 * r),
                c.offset(0.4 * r, 0.0),
            ]),
            "touch-1drag" => touch_gesture(timing, |t| vec![c.offset(1.6 * r * t, 0.0)]),
            "touch-1tap" => touch_tap(&[c]),
            // A still finger for --hold (default 1.2 s, longer than Windows'
            // press-and-hold), to see what CSP binds to a long press.
            "touch-1hold" => {
                let hold = if timing.hold.is_zero() {
                    Duration::from_millis(1200)
                } else {
                    timing.hold
                };
                touch_hold(c, hold);
            }
            "pen-touch" => {
                pen_stroke(c.offset(-r, -0.6 * r), c.offset(r, -0.6 * r));
                sleep(Duration::from_millis(400));
                touch_gesture(timing, |t| {
                    let m = c.offset(0.0, 0.8 * r * t);
                    vec![m.offset(-0.5 * r, 0.0), m.offset(0.5 * r, 0.0)]
                });
                sleep(Duration::from_millis(400));
                pen_stroke(c.offset(-r, 0.6 * r), c.offset(r, 0.6 * r));
            }
            "key-pan" => with_keys(&[VK_SPACE], || mouse_drag(|t| c.offset(1.6 * r * t, r * t))),
            "key-zoom-drag" => with_keys(&[VK_CONTROL, VK_SPACE], || {
                mouse_drag(|t| c.offset(1.6 * r * t, 0.0))
            }),
            "key-wheel" => {
                mouse_move(c);
                for _ in 0..5 {
                    send(&[mouse(MOUSEEVENTF_WHEEL, 0, 0, 120)]);
                    sleep(Duration::from_millis(80));
                }
            }
            "key-rotate" => with_keys(&[VK_SHIFT, VK_SPACE], || {
                mouse_drag(|t| {
                    let a = PI / 3.0 * t;
                    c.offset(r * a.cos(), r * a.sin())
                })
            }),
            "key-undo" => with_keys(&[VK_CONTROL, VK_Z], || {}),
            "key-redo" => with_keys(&[VK_CONTROL, VK_Y], || {}),
            // The double-tap toggle holds E for as long as the eraser should
            // stay, then lets go; CSP is expected to switch back on release.
            // Top line: drawn before. Vertical stroke: during the hold (a gap
            // in the top line means the eraser). Bottom line: after release
            // (a line means the earlier tool came back).
            "hold-e" | "hold-e-undo" => {
                pen_stroke(c.offset(-r, -0.6 * r), c.offset(r, -0.6 * r));
                sleep(Duration::from_millis(400));
                send(&[key(VK_E, false)]);
                let held = HeldKeys(&[VK_E]);
                let hold = if timing.hold.is_zero() {
                    Duration::from_millis(1500)
                } else {
                    timing.hold
                };
                sleep(hold);
                pen_stroke(c.offset(0.0, -r), c.offset(0.0, -0.2 * r));
                sleep(Duration::from_millis(400));
                if scenario == "hold-e-undo" {
                    with_keys(&[VK_CONTROL, VK_Z], || {});
                    sleep(Duration::from_millis(400));
                    pen_stroke(c.offset(0.4 * r, -r), c.offset(0.4 * r, -0.2 * r));
                    sleep(Duration::from_millis(400));
                }
                drop(held);
                sleep(Duration::from_millis(400));
                pen_stroke(c.offset(-r, 0.6 * r), c.offset(r, 0.6 * r));
            }
            // Finds how long E must be held for CSP to switch back on release
            // rather than keep the eraser. A line is drawn first and the test
            // stroke crosses it: if it vanishes, the eraser stayed.
            "tap-e" => {
                pen_stroke(c.offset(-r, 0.0), c.offset(r, 0.0));
                sleep(Duration::from_millis(400));
                with_keys(&[VK_E], || sleep(timing.hold));
                sleep(Duration::from_millis(400));
                pen_stroke(c.offset(0.0, -0.5 * r), c.offset(0.0, 0.5 * r));
            }
            // Does CSP read a synthetic pen's barrel rotation? Each line keeps
            // one roll and the same pressure, so with a flat tip whose
            // direction follows "pen barrel rotation" only the roll can make
            // the lines differ in thickness. Without that setting (or if CSP
            // ignores the rotation) all five come out the same.
            "pen-roll" => {
                let rows: Vec<(u32, f64)> = ROLLS
                    .iter()
                    .enumerate()
                    .map(|(i, &deg)| (deg, c.y + (i as f64 - 2.0) * 0.5 * r))
                    .collect();
                for &(deg, y) in &rows {
                    let (from, to) = (Pt { x: c.x - r, y }, Pt { x: c.x + r, y });
                    pen_stroke_with(from, to, |_| (600, Some(deg), None));
                    sleep(Duration::from_millis(300));
                }
                // Let CSP finish painting the last line before the grab.
                sleep(Duration::from_millis(500));
                report_thickness(c, r, &rows);
            }
            // Does CSP turn a tip by the direction a synthetic pen leans?
            // Each line leans 45 degrees, toward one direction, as the iPad
            // sends tilt (PencilReading: tilt_x = atan(cos az), tilt_y =
            // atan(sin az) at 45 degrees elevation). Same pressure, no roll.
            "pen-tilt" => {
                let rows: Vec<(u32, f64)> = ROLLS
                    .iter()
                    .enumerate()
                    .map(|(i, &deg)| (deg, c.y + (i as f64 - 2.0) * 0.5 * r))
                    .collect();
                for &(deg, y) in &rows {
                    let az = f64::from(deg).to_radians();
                    let tilt = (
                        az.cos().atan().to_degrees().round() as i32,
                        az.sin().atan().to_degrees().round() as i32,
                    );
                    let (from, to) = (Pt { x: c.x - r, y }, Pt { x: c.x + r, y });
                    pen_stroke_with(from, to, |_| (600, None, Some(tilt)));
                    sleep(Duration::from_millis(300));
                }
                sleep(Duration::from_millis(500));
                report_thickness(c, r, &rows);
            }
            _ => unreachable!(),
        }
        if let Some(w) = watcher {
            sleep(Duration::from_millis(400));
            let samples = w.finish(gesture_start);
            let name = if label.is_empty() {
                scenario.clone()
            } else {
                format!("{scenario}-{label}")
            };
            crate::watch::report(
                &samples,
                std::path::Path::new(&format!("target/watch/{name}.csv")),
            );
        }
        eprintln!("done");
    }

    /// CSP's canvas view on the primary monitor, leaving out the navigator and
    /// layer thumbnails, which show the red paper too.
    fn watch_rect() -> RECT {
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        RECT {
            left: (0.28 * w as f64) as i32,
            top: (0.09 * h as f64) as i32,
            right: (0.97 * w as f64) as i32,
            bottom: (0.90 * h as f64) as i32,
        }
    }

    // ---- A: synthetic touch ----------------------------------------------

    struct Device(HSYNTHETICPOINTERDEVICE);

    impl Drop for Device {
        fn drop(&mut self) {
            unsafe { DestroySyntheticPointerDevice(self.0) };
        }
    }

    fn touch_device() -> Device {
        // DEFAULT feedback draws Windows' touch circles, so the owner can see
        // where the synthetic fingers are while watching CSP react.
        let handle = unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 5, POINTER_FEEDBACK_DEFAULT) }
            .expect("CreateSyntheticPointerDevice(PT_TOUCH)");
        Device(handle)
    }

    /// One frame with every contact: Windows requires all active touches of a
    /// device in each injection call, or it treats the missing ones as lifted.
    /// Each contact keeps its slice index as its pointer id across frames.
    fn touch_frame(device: &Device, contacts: &[(Pt, u32)]) {
        let infos: Vec<POINTER_TYPE_INFO> = contacts
            .iter()
            .enumerate()
            .map(|(i, &(p, flags))| {
                let at = p.point();
                let primary = if i == 0 { POINTER_FLAG_PRIMARY.0 } else { 0 };
                POINTER_TYPE_INFO {
                    r#type: PT_TOUCH,
                    Anonymous: POINTER_TYPE_INFO_0 {
                        touchInfo: POINTER_TOUCH_INFO {
                            pointerInfo: POINTER_INFO {
                                pointerType: PT_TOUCH,
                                pointerId: i as u32,
                                pointerFlags: POINTER_FLAGS(flags | primary),
                                ptPixelLocation: at,
                                ..Default::default()
                            },
                            touchMask: TOUCH_MASK_CONTACTAREA | TOUCH_MASK_PRESSURE,
                            rcContact: RECT {
                                left: at.x - 4,
                                top: at.y - 4,
                                right: at.x + 4,
                                bottom: at.y + 4,
                            },
                            pressure: 512,
                            ..Default::default()
                        },
                    },
                }
            })
            .collect();
        if let Err(error) = unsafe { InjectSyntheticPointerInput(device.0, &infos) } {
            eprintln!("touch injection refused: {error}");
        }
    }

    fn all(points: &[Pt], flags: u32) -> Vec<(Pt, u32)> {
        points.iter().map(|&p| (p, flags)).collect()
    }

    const CONTACT: u32 = POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0;
    const DOWN: u32 = CONTACT | POINTER_FLAG_DOWN.0;
    const MOVE: u32 = CONTACT | POINTER_FLAG_UPDATE.0;

    #[derive(Clone, Copy, Default)]
    struct Timing {
        /// Frames between the first finger and the rest landing (and lifting).
        stagger: usize,
        /// How long all fingers rest before the movement starts. Measured on
        /// the clock rather than in frames, to find CSP's threshold to the ms.
        hold: Duration,
        /// Wait and ramp durations of `--ease`.
        ease: Option<(Duration, Duration)>,
    }

    /// How much of the fingers' real movement to send, `since` the last
    /// finger landed: none while CSP recognises the gesture, then a linear
    /// ramp up to all of it.
    fn ease_share(ease: Option<(Duration, Duration)>, since: Duration) -> f64 {
        let Some((wait, ramp)) = ease else {
            return 1.0;
        };
        if since <= wait {
            0.0
        } else if ramp.is_zero() {
            1.0
        } else {
            ((since - wait).as_secs_f64() / ramp.as_secs_f64()).min(1.0)
        }
    }

    fn frames(ms: Option<String>) -> usize {
        let ms: u64 = ms.and_then(|v| v.parse().ok()).unwrap_or(0);
        (ms / FRAME.as_millis() as u64) as usize
    }

    fn touch_gesture(timing: Timing, path: impl Fn(f64) -> Vec<Pt>) {
        let device = touch_device();
        let start = path(0.0);
        if timing.stagger > 0 {
            touch_frame(&device, &[(start[0], DOWN)]);
            for _ in 0..timing.stagger {
                sleep(FRAME);
                touch_frame(&device, &[(start[0], MOVE)]);
            }
            sleep(FRAME);
            let mut frame = all(&start, DOWN);
            frame[0].1 = MOVE;
            touch_frame(&device, &frame);
        } else {
            touch_frame(&device, &all(&start, DOWN));
        }
        let landed = std::time::Instant::now();
        while landed.elapsed() < timing.hold {
            sleep(FRAME.min(timing.hold.saturating_sub(landed.elapsed())));
            touch_frame(&device, &all(&start, MOVE));
        }
        let moving = std::time::Instant::now();
        for step in 1..=STEPS {
            sleep(FRAME);
            let share = ease_share(timing.ease, moving.elapsed());
            let sent: Vec<Pt> = path(step as f64 / STEPS as f64)
                .iter()
                .zip(&start)
                .map(|(real, from)| {
                    from.offset((real.x - from.x) * share, (real.y - from.y) * share)
                })
                .collect();
            touch_frame(&device, &all(&sent, MOVE));
        }
        sleep(FRAME);
        let end = path(1.0);
        if timing.stagger > 0 {
            let mut frame = all(&end, POINTER_FLAG_UP.0);
            frame[0].1 = MOVE;
            touch_frame(&device, &frame);
            for _ in 0..timing.stagger {
                sleep(FRAME);
                touch_frame(&device, &[(end[0], MOVE)]);
            }
            sleep(FRAME);
            touch_frame(&device, &[(end[0], POINTER_FLAG_UP.0)]);
        } else {
            touch_frame(&device, &all(&end, POINTER_FLAG_UP.0));
        }
    }

    /// One still finger for `hold`, timed on the clock, so CSP's long-press
    /// threshold can be bracketed; prints how long the contact really lasted.
    fn touch_hold(at: Pt, hold: Duration) {
        let device = touch_device();
        touch_frame(&device, &[(at, DOWN)]);
        let landed = std::time::Instant::now();
        while landed.elapsed() < hold {
            sleep(FRAME.min(hold.saturating_sub(landed.elapsed())));
            touch_frame(&device, &[(at, MOVE)]);
        }
        touch_frame(&device, &[(at, POINTER_FLAG_UP.0)]);
        eprintln!("held {} ms", landed.elapsed().as_millis());
    }

    fn touch_tap(points: &[Pt]) {
        let device = touch_device();
        touch_frame(&device, &all(points, DOWN));
        for _ in 0..8 {
            sleep(FRAME);
            touch_frame(&device, &all(points, MOVE));
        }
        touch_frame(&device, &all(points, POINTER_FLAG_UP.0));
    }

    // ---- A: synthetic pen, to check pen and touch devices coexist ---------

    /// Barrel roll of each `pen-roll` line, in degrees (POINTER_PEN_INFO's 0..=359).
    const ROLLS: [u32; 5] = [0, 45, 90, 135, 180];

    fn pen_frame(
        device: &Device,
        at: Pt,
        flags: u32,
        pressure: u32,
        rotation: Option<u32>,
        tilt: Option<(i32, i32)>,
    ) {
        let info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 {
                penInfo: POINTER_PEN_INFO {
                    pointerInfo: POINTER_INFO {
                        pointerType: PT_PEN,
                        pointerId: 1,
                        pointerFlags: POINTER_FLAGS(flags | POINTER_FLAG_PRIMARY.0),
                        ptPixelLocation: at.point(),
                        ..Default::default()
                    },
                    penMask: PEN_MASK_PRESSURE
                        | rotation.map_or(0, |_| PEN_MASK_ROTATION)
                        | tilt.map_or(0, |_| PEN_MASK_TILT_X | PEN_MASK_TILT_Y),
                    pressure,
                    rotation: rotation.unwrap_or(0),
                    tiltX: tilt.map_or(0, |t| t.0),
                    tiltY: tilt.map_or(0, |t| t.1),
                    ..Default::default()
                },
            },
        };
        if let Err(error) = unsafe { InjectSyntheticPointerInput(device.0, &[info]) } {
            eprintln!("pen injection refused: {error}");
        }
    }

    fn pen_stroke(from: Pt, to: Pt) {
        pen_stroke_with(from, to, |t| (300 + (400.0 * t) as u32, None, None));
    }

    /// `sample(t)` gives the pressure, optional barrel rotation and optional
    /// tilt (x, y degrees) at `t` in 0..=1.
    fn pen_stroke_with(
        from: Pt,
        to: Pt,
        sample: impl Fn(f64) -> (u32, Option<u32>, Option<(i32, i32)>),
    ) {
        let handle = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_DEFAULT) }
            .expect("CreateSyntheticPointerDevice(PT_PEN)");
        let device = Device(handle);
        let at = |t: f64| from.offset((to.x - from.x) * t, (to.y - from.y) * t);
        let hover = POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UPDATE.0;
        let touching =
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_INCONTACT.0 | POINTER_FLAG_FIRSTBUTTON.0;
        // Hover first, as a real pen does, so CSP sees the pen approach.
        let (p0, roll0, tilt0) = sample(0.0);
        for _ in 0..5 {
            pen_frame(&device, at(0.0), hover, 0, roll0, tilt0);
            sleep(FRAME);
        }
        pen_frame(&device, at(0.0), touching | POINTER_FLAG_DOWN.0, p0, roll0, tilt0);
        for step in 1..=STEPS {
            sleep(FRAME);
            let t = step as f64 / STEPS as f64;
            let (pressure, roll, tilt) = sample(t);
            pen_frame(
                &device,
                at(t),
                touching | POINTER_FLAG_UPDATE.0,
                pressure,
                roll,
                tilt,
            );
        }
        sleep(FRAME);
        let (_, roll1, tilt1) = sample(1.0);
        pen_frame(
            &device,
            at(1.0),
            POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UP.0,
            0,
            roll1,
            tilt1,
        );
        sleep(FRAME);
        pen_frame(&device, at(1.0), POINTER_FLAG_UPDATE.0, 0, roll1, tilt1);
    }

    /// Grabs the screen around the `pen-roll` lines and prints each line's
    /// thickness in pixels: the median, over the middle 60% of the line, of
    /// the dark pixels in each column of its band. A still image is enough
    /// here, so a GDI grab does instead of watch.rs's frame capture.
    fn report_thickness(c: Pt, r: f64, rows: &[(u32, f64)]) {
        use windows::Win32::Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
            GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
            DIB_RGB_COLORS, SRCCOPY,
        };
        let band = 0.25 * r;
        let left = (c.x - r).round() as i32;
        let top = (c.y - 1.0 * r - band).round() as i32;
        let width = (2.0 * r).round() as i32;
        let height = (2.0 * r + 2.0 * band).round() as i32;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(mem, bitmap);
            BitBlt(mem, 0, 0, width, height, screen, left, top, SRCCOPY).expect("BitBlt");
            SelectObject(mem, old);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // Negative: top-down rows, so row 0 is the top of the grab.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let lines = GetDIBits(
                mem,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(bitmap);
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            assert_eq!(lines, height, "GetDIBits");
        }
        let dark = |x: i32, y: i32| {
            let i = ((y * width + x) * 4) as usize;
            // Every channel low: black ink, but not the red test paper the
            // `--watch` scenarios use (its luminance is low too).
            pixels[i..i + 3].iter().all(|&v| v < 100)
        };
        eprintln!("roll_deg  thickness_px (median / min / max over the middle 60%)");
        for &(deg, y) in rows {
            let mid = (y - top as f64).round() as i32;
            let (y0, y1) = ((mid as f64 - band) as i32, (mid as f64 + band) as i32);
            let mut counts: Vec<u32> = ((0.2 * width as f64) as i32..(0.8 * width as f64) as i32)
                .map(|x| (y0.max(0)..y1.min(height)).filter(|&y| dark(x, y)).count() as u32)
                .collect();
            counts.sort_unstable();
            let median = counts[counts.len() / 2];
            eprintln!(
                "{deg:>8}  {median:>4} / {:>4} / {:>4}",
                counts[0],
                counts[counts.len() - 1]
            );
        }
        eprintln!("same thickness on every line = CSP did not use the rotation (or the brush does not follow it)");
    }

    // ---- B: keyboard shortcuts and mouse --------------------------------

    fn send(inputs: &[INPUT]) {
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            eprintln!("SendInput inserted {sent} of {} events", inputs.len());
        }
    }

    fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
        // Some apps read the scan code rather than the virtual key.
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// Releases held keys even if the body panics, so a failed run never
    /// leaves Space or Ctrl stuck down in CSP.
    struct HeldKeys<'a>(&'a [VIRTUAL_KEY]);

    impl Drop for HeldKeys<'_> {
        fn drop(&mut self) {
            let ups: Vec<INPUT> = self.0.iter().rev().map(|&vk| key(vk, true)).collect();
            send(&ups);
        }
    }

    fn with_keys(keys: &[VIRTUAL_KEY], body: impl FnOnce()) {
        for &vk in keys {
            send(&[key(vk, false)]);
            sleep(Duration::from_millis(40));
        }
        let _held = HeldKeys(keys);
        // CSP switches tools on key-down; give it a moment before dragging.
        sleep(Duration::from_millis(80));
        body();
        sleep(Duration::from_millis(40));
    }

    fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data as u32,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn mouse_move(at: Pt) {
        let (left, top, width, height) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
            )
        };
        let p = at.point();
        let nx = ((p.x - left) as i64 * 65535 / (width - 1) as i64) as i32;
        let ny = ((p.y - top) as i64 * 65535 / (height - 1) as i64) as i32;
        send(&[mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            nx,
            ny,
            0,
        )]);
    }

    struct HeldButton;

    impl Drop for HeldButton {
        fn drop(&mut self) {
            send(&[mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0)]);
        }
    }

    fn mouse_drag(path: impl Fn(f64) -> Pt) {
        mouse_move(path(0.0));
        sleep(FRAME);
        send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0)]);
        let _held = HeldButton;
        for step in 1..=STEPS {
            sleep(FRAME);
            mouse_move(path(step as f64 / STEPS as f64));
        }
        sleep(FRAME);
    }
}
