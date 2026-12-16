//! Phase 1.5 probe: after a synthetic pen hovers on one monitor and leaves,
//! does Windows keep the next mouse move on that monitor, and which way of
//! putting the cursor back avoids it?
//!
//! Device test (2026-12-17): the host's SetCursorPos put the cursor back on
//! the main monitor, and the next real mouse move landed on the iPad's left
//! edge, x clamped and y kept, with GetClipCursor briefly the iPad's rect.
//!
//! Usage (keep the hands off the mouse for the few seconds it runs):
//!   cargo run --release --bin cursor_clamp -- --pen 5600,800 --home 1400,800
//! `--pen` must be on the monitor to test (the iPad's), `--home` on another.

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only.");
}

#[cfg(windows)]
fn main() {
    probe::run();
}

#[cfg(windows)]
mod probe {
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::Controls::{
        CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, POINTER_FEEDBACK_NONE,
        POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
    };
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE,
        MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, MOUSE_EVENT_FLAGS,
    };
    use windows::Win32::UI::Input::Pointer::{
        InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_INRANGE, POINTER_FLAG_PRIMARY,
        POINTER_FLAG_UPDATE, POINTER_INFO, POINTER_PEN_INFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ClipCursor, GetClipCursor, GetCursorPos, GetSystemMetrics, SetCursorPos, PEN_MASK_PRESSURE, PT_PEN,
        SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    fn point(arg: Option<String>, default: (i32, i32)) -> (i32, i32) {
        arg.and_then(|v| {
            let (x, y) = v.split_once(',')?;
            Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
        })
        .unwrap_or(default)
    }

    fn cursor() -> (i32, i32) {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        (p.x, p.y)
    }

    fn clip() -> (i32, i32, i32, i32) {
        let mut r = RECT::default();
        let _ = unsafe { GetClipCursor(&mut r) };
        (r.left, r.top, r.right, r.bottom)
    }

    fn send_mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        };
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    }

    fn absolute(to: (i32, i32)) {
        let (left, top, width, height) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
            )
        };
        let nx = ((to.0 - left) as i64 * 65535 / (width - 1) as i64) as i32;
        let ny = ((to.1 - top) as i64 * 65535 / (height - 1) as i64) as i32;
        send_mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            nx,
            ny,
        );
    }

    type Pen = windows::Win32::UI::Controls::HSYNTHETICPOINTERDEVICE;

    fn new_pen() -> Pen {
        unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) }
            .expect("CreateSyntheticPointerDevice(PT_PEN)")
    }

    /// Like the host: a hover, then a frame without INRANGE (the leave).
    fn hover_and_leave(device: Pen, at: (i32, i32), hovers: usize) {
        let frame = |flags: u32, at: (i32, i32)| POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 {
                penInfo: POINTER_PEN_INFO {
                    pointerInfo: POINTER_INFO {
                        pointerType: PT_PEN,
                        pointerId: 1,
                        pointerFlags: POINTER_FLAGS(flags | POINTER_FLAG_PRIMARY.0),
                        ptPixelLocation: POINT { x: at.0, y: at.1 },
                        ..Default::default()
                    },
                    penMask: PEN_MASK_PRESSURE,
                    ..Default::default()
                },
            },
        };
        // A moving hover, as a hand brings the pen in, so tools that follow
        // the cursor (LittleBigMouse) see it travel on the pen's monitor.
        let mut last = at;
        for step in 0..hovers {
            last = (at.0 + 6 * step as i32, at.1 + 3 * step as i32);
            let _ = unsafe {
                InjectSyntheticPointerInput(
                    device,
                    &[frame(POINTER_FLAG_INRANGE.0 | POINTER_FLAG_UPDATE.0, last)],
                )
            };
            sleep(Duration::from_millis(8));
        }
        let _ =
            unsafe { InjectSyntheticPointerInput(device, &[frame(POINTER_FLAG_UPDATE.0, last)]) };
        sleep(Duration::from_millis(30));
    }

    /// Small relative moves, as a real mouse sends, with what Windows did.
    fn nudge_and_watch(label: &str, home: (i32, i32)) {
        let start = Instant::now();
        let mut seen = Vec::new();
        for _ in 0..6 {
            send_mouse(MOUSEEVENTF_MOVE, 2, 1);
            sleep(Duration::from_millis(10));
            seen.push((start.elapsed().as_millis(), cursor(), clip()));
        }
        let last = seen.last().map(|s| s.1).unwrap_or_default();
        let ok = (last.0 - home.0).abs() < 50 && (last.1 - home.1).abs() < 50;
        println!("{label}: {}", if ok { "stays home" } else { "MOVED AWAY" });
        for (ms, at, clip) in seen {
            println!("    {ms:>3} ms  cursor {at:?}  clip {clip:?}");
        }
    }

    pub fn run() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let mut args = std::env::args().skip(1);
        let (mut pen, mut home) = ((5600, 800), (1400, 800));
        // Variant letters to run, e.g. "AKMN"; empty runs all.
        let mut only = String::new();
        let mut via: Vec<(i32, i32)> = Vec::new();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--pen" => pen = point(args.next(), pen),
                "--home" => home = point(args.next(), home),
                "--only" => only = args.next().unwrap_or_default(),
                "--via" => {
                    via = args
                        .next()
                        .unwrap_or_default()
                        .split(';')
                        .map(|stop| point(Some(stop.to_string()), home))
                        .collect()
                }
                _ => {}
            }
        }
        println!("pen {pen:?}, home {home:?}, clip now {:?}", clip());
        let pause = Duration::from_millis(600);

        // Control: no pen, the cursor only set across monitors.
        let _ = unsafe { SetCursorPos(pen.0, pen.1) };
        sleep(pause);
        let _ = unsafe { SetCursorPos(home.0, home.1) };
        nudge_and_watch("0 no pen, SetCursorPos", home);

        // The host keeps one pen device for the whole connection.
        let device = new_pen();
        let variants: [(&str, &dyn Fn()); 13] = [
            ("A pen, SetCursorPos", &|| {
                let _ = unsafe { SetCursorPos(home.0, home.1) };
            }),
            ("B pen, SendInput absolute", &|| absolute(home)),
            ("E pen, the same pen device hovers home and leaves", &|| {
                hover_and_leave(device, home, 1);
            }),
            ("F pen, E then SetCursorPos", &|| {
                hover_and_leave(device, home, 1);
                let _ = unsafe { SetCursorPos(home.0, home.1) };
            }),
            ("H pen, relative 0,0 move, 20ms, SetCursorPos", &|| {
                send_mouse(MOUSEEVENTF_MOVE, 0, 0);
                sleep(Duration::from_millis(20));
                let _ = unsafe { SetCursorPos(home.0, home.1) };
            }),
            ("I pen, relative 1,0 move, 20ms, SetCursorPos", &|| {
                send_mouse(MOUSEEVENTF_MOVE, 1, 0);
                sleep(Duration::from_millis(20));
                let _ = unsafe { SetCursorPos(home.0, home.1) };
            }),
            ("J pen, 3 s more, SetCursorPos", &|| {
                sleep(Duration::from_secs(3));
                let _ = unsafe { SetCursorPos(home.0, home.1) };
            }),
            // LittleBigMouse (found 2026-12-17) takes a jump across monitors
            // for a crossing and stops it at the next monitor's edge: a jump
            // repeated may walk it home one monitor at a time.
            ("K pen, SendInput absolute 3 times 15ms apart", &|| {
                for _ in 0..3 {
                    absolute(home);
                    sleep(Duration::from_millis(15));
                }
            }),
            ("L pen, SetCursorPos 3 times, each after a relative 0,0 move", &|| {
                for _ in 0..3 {
                    let _ = unsafe { SetCursorPos(home.0, home.1) };
                    send_mouse(MOUSEEVENTF_MOVE, 0, 0);
                    sleep(Duration::from_millis(15));
                }
                let _ = unsafe { SetCursorPos(home.0, home.1) };
            }),
            ("M pen, SendInput absolute until home (max 6)", &|| {
                for _ in 0..6 {
                    absolute(home);
                    sleep(Duration::from_millis(15));
                    if cursor() == home {
                        break;
                    }
                }
            }),
            ("N pen, ClipCursor(None) + SendInput absolute until home (max 6)", &|| {
                for _ in 0..6 {
                    let _ = unsafe { ClipCursor(None) };
                    absolute(home);
                    sleep(Duration::from_millis(15));
                    if cursor() == home {
                        break;
                    }
                }
            }),
            // The host's walk, monitor by monitor, for the owner's layout
            // since 2026-12-17 (the iPad above the main monitor): pass the
            // stops with --via x,y;x,y.
            ("P pen, SendInput absolute through the --via stops, then home", &|| {
                for &stop in &via {
                    absolute(stop);
                    sleep(Duration::from_millis(15));
                }
                for _ in 0..3 {
                    absolute(home);
                    sleep(Duration::from_millis(15));
                    if cursor() == home {
                        break;
                    }
                }
            }),
            ("G pen, another pen device hovers home and leaves", &|| {
                let other = new_pen();
                hover_and_leave(other, home, 1);
                unsafe { DestroySyntheticPointerDevice(other) };
            }),
        ];
        for (label, put_back) in variants {
            if !only.is_empty() && !label.starts_with(|c| only.contains(c)) {
                continue;
            }
            hover_and_leave(device, pen, 40);
            sleep(pause);
            put_back();
            nudge_and_watch(label, home);
        }
        unsafe { DestroySyntheticPointerDevice(device) };
        let _ = unsafe { SetCursorPos(home.0, home.1) };
    }
}
