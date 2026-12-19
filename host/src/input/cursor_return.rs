//! EternalMonitor4CSP fork: after the iPad's pen, the PC's own mouse starts
//! from where it was.
//!
//! Windows has one cursor for the pen and the mouse: a stroke on the second
//! screen leaves it on the iPad, and the hand on the mouse has to drag it
//! back to the main monitor. The relay notes where the cursor was when the
//! pen came near; once the pen has gone, the first move of the real mouse
//! (seen by a low-level mouse hook, without the injected mark) puts the
//! cursor back there instead of moving it. Only that first move: the mouse
//! may then go to the iPad's screen and work there as usual.
//! See `docs/decisions.md`, "Fork decisions", 2026-12-16 (phase 1.5).
//!
//! The cursor goes back by absolute mouse moves from monitor to monitor
//! ([`walk_home`]), not by one `SetCursorPos`: LittleBigMouse, which the
//! owner uses, follows the cursor from mouse moves alone and takes a jump
//! for a straight move along the line between the two points. Where that
//! line leaves every screen (from the iPad above the main monitor to the one
//! beside it, past the iPad's corner), it stops the cursor at the edge
//! (2026-12-17, `fork/probes/csp-gesture-probe/src/bin/cursor_clamp.rs`).
//! A move to a point on an edge the monitor shares with the next one never
//! leaves the monitor, so each move crosses one edge LittleBigMouse knows.

/// Where the cursor goes back to, from the pen's and the real mouse's
/// edges. No clock: nothing here waits.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CursorReturn {
    /// The cursor before the pen, not yet given back.
    saved: Option<(i32, i32)>,
    pen_near: bool,
}

impl CursorReturn {
    /// The pen's state from its own events; `cursor` is read only when it
    /// comes near, before its first sample moves the cursor.
    ///
    /// A pen that comes near again before the mouse has moved keeps the
    /// first position: between a stroke's end and the next hover, the
    /// cursor already is on the iPad.
    pub fn pen(&mut self, near: bool, cursor: impl FnOnce() -> Option<(i32, i32)>) {
        if near && !self.pen_near && self.saved.is_none() {
            self.saved = cursor();
        }
        self.pen_near = near;
    }

    /// The real mouse moved: where to put the cursor instead, if anywhere.
    ///
    /// While the pen is near, the hand chose the mouse over the pen, so
    /// nothing goes back afterwards either. Off, the move only forgets.
    pub fn mouse_moved(&mut self, enabled: bool) -> Option<(i32, i32)> {
        let saved = self.saved.take();
        if self.pen_near || !enabled {
            return None;
        }
        saved
    }
}

/// A monitor's rectangle in desktop pixels, right and bottom exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Monitor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Monitor {
    fn contains(&self, (x, y): (i32, i32)) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    /// Where a move from `self` enters `next`: the middle of the stretch of
    /// edge they share, on `next`'s side. `None` when they don't touch.
    fn entry_into(&self, next: &Monitor) -> Option<(i32, i32)> {
        let overlap = |a0: i32, a1: i32, b0: i32, b1: i32| {
            let (low, high) = (a0.max(b0), a1.min(b1));
            (low < high).then(|| low + (high - low) / 2)
        };
        if self.right == next.left {
            Some((
                next.left,
                overlap(self.top, self.bottom, next.top, next.bottom)?,
            ))
        } else if next.right == self.left {
            Some((
                next.right - 1,
                overlap(self.top, self.bottom, next.top, next.bottom)?,
            ))
        } else if self.bottom == next.top {
            Some((
                overlap(self.left, self.right, next.left, next.right)?,
                next.top,
            ))
        } else if next.bottom == self.top {
            Some((
                overlap(self.left, self.right, next.left, next.right)?,
                next.bottom - 1,
            ))
        } else {
            None
        }
    }
}

/// Where to move next from `from` on the way to `target`: into the next
/// monitor on the fewest crossings, or `target` itself once on its monitor
/// (or when no way across the monitors is known).
pub fn next_stop(from: (i32, i32), target: (i32, i32), monitors: &[Monitor]) -> (i32, i32) {
    let index = |point| monitors.iter().position(|m| m.contains(point));
    let (Some(start), Some(goal)) = (index(from), index(target)) else {
        return target;
    };
    if start == goal {
        return target;
    }
    // Breadth first from the goal, so each monitor knows its next step.
    let mut toward_goal: Vec<Option<usize>> = vec![None; monitors.len()];
    let mut queue = std::collections::VecDeque::from([goal]);
    let mut seen = vec![false; monitors.len()];
    seen[goal] = true;
    while let Some(current) = queue.pop_front() {
        for (other, monitor) in monitors.iter().enumerate() {
            if !seen[other] && monitor.entry_into(&monitors[current]).is_some() {
                seen[other] = true;
                toward_goal[other] = Some(current);
                queue.push_back(other);
            }
        }
    }
    toward_goal[start]
        .and_then(|next| monitors[start].entry_into(&monitors[next]))
        .unwrap_or(target)
}

/// Most moves a walk home may take: one per monitor crossed, and the last.
pub const WALK_MOVES: usize = 8;

/// Moves the cursor toward `target` with `jump`, a monitor at a time
/// ([`next_stop`]), reading with `at` after each `wait`, until it is there (a
/// pixel off counts: absolute moves land on a 0..65535 grid). Each step
/// starts from where the cursor really got, which another tool may have
/// changed. How many moves it took, or `None` if it never got there.
pub fn walk_home(
    target: (i32, i32),
    monitors: &[Monitor],
    mut jump: impl FnMut((i32, i32)),
    mut at: impl FnMut() -> Option<(i32, i32)>,
    mut wait: impl FnMut(),
) -> Option<usize> {
    let arrived = |point: Option<(i32, i32)>| {
        point.is_some_and(|(x, y)| (x - target.0).abs() <= 1 && (y - target.1).abs() <= 1)
    };
    let mut here = at();
    for moves in 1..=WALK_MOVES {
        jump(here.map_or(target, |from| next_stop(from, target, monitors)));
        wait();
        here = at();
        if arrived(here) {
            return Some(moves);
        }
    }
    None
}

#[cfg(windows)]
pub use windows_hook::pen;

#[cfg(windows)]
mod windows_hook {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, Once, PoisonError};
    use std::time::Duration;

    use tracing::{debug, warn};
    use windows::Win32::Foundation::{BOOL, HINSTANCE, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, SetWindowsHookExW,
        TranslateMessage, MSG, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_MOUSEMOVE,
    };

    use super::{walk_home, CursorReturn, Monitor};
    use crate::input::windows_inject::{push_input, virtual_screen};
    use crate::input::{desktop_pixel_to_abs, Injection};

    static STATE: Mutex<CursorReturn> = Mutex::new(CursorReturn {
        saved: None,
        pen_near: false,
    });
    static HOOK: Once = Once::new();
    /// While the cursor walks home, the real mouse's moves are dropped: they
    /// would start from wherever the walk has got to.
    static WALKING: AtomicBool = AtomicBool::new(false);
    /// Between a move home and reading where it got: LittleBigMouse puts
    /// the cursor back within this (15 ms in the probe).
    const WALK_WAIT: Duration = Duration::from_millis(15);

    /// `LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED`: SendInput and injected
    /// pointer input, the host's own included.
    const INJECTED: u32 = 0x1 | 0x2;
    /// `GetMessageExtraInfo` of mouse messages Windows makes from pen and
    /// touch input (`MI_WP_SIGNATURE`), in case one comes unmarked.
    const PEN_OR_TOUCH_MASK: usize = 0xFFFF_FF00;
    const PEN_OR_TOUCH_SIGNATURE: usize = 0xFF51_5700;

    /// The relay's pen state, before the sample is injected.
    pub fn pen(near: bool) {
        if near && crate::input::fingers::current().return_cursor_after_pen {
            // Installed with the first pen it is on for, so a host used
            // without one, or with this off, never sits in every mouse move
            // of the PC.
            HOOK.call_once(start_hook);
        }
        STATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pen(near, cursor);
    }

    fn cursor() -> Option<(i32, i32)> {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }
            .ok()
            .map(|()| (point.x, point.y))
    }

    fn start_hook() {
        let spawned = std::thread::Builder::new()
            .name("cursor-return-hook".into())
            .spawn(|| unsafe {
                // Every mouse move of the PC waits for this thread: keep it
                // ahead of the encoder's busy ones.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                let module = GetModuleHandleW(None).unwrap_or_default();
                if let Err(error) =
                    SetWindowsHookExW(WH_MOUSE_LL, Some(hook), HINSTANCE(module.0), 0)
                {
                    warn!(%error, "Mouse hook for returning the cursor after the pen failed");
                    return;
                }
                // A low-level hook runs on this thread's message loop.
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            });
        if let Err(error) = spawned {
            warn!(%error, "Mouse hook thread for returning the cursor failed to start");
        }
    }

    fn walk(target: (i32, i32)) {
        let monitors = monitors();
        let jump = |to: (i32, i32)| {
            let (x, y) = desktop_pixel_to_abs(to.0, to.1, virtual_screen());
            let mut inputs = Vec::with_capacity(1);
            push_input(&mut inputs, Injection::MoveAbs { x, y });
            unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        };
        let moves = walk_home(target, &monitors, jump, cursor, || {
            std::thread::sleep(WALK_WAIT)
        });
        WALKING.store(false, Ordering::Release);
        match moves {
            // Once per pen-to-mouse switch: hours of drawing make thousands.
            Some(moves) => debug!(
                x = target.0,
                y = target.1,
                moves,
                "Cursor returned to where it was before the pen"
            ),
            None => warn!(
                x = target.0,
                y = target.1,
                at = ?cursor(),
                "Cursor did not get back to where it was before the pen"
            ),
        }
    }

    fn monitors() -> Vec<Monitor> {
        unsafe extern "system" fn add(
            monitor: HMONITOR,
            _: HDC,
            _: *mut RECT,
            list: LPARAM,
        ) -> BOOL {
            let list = unsafe { &mut *(list.0 as *mut Vec<Monitor>) };
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                let r = info.rcMonitor;
                list.push(Monitor {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                });
            }
            BOOL(1)
        }
        let mut list: Vec<Monitor> = Vec::new();
        let _ = unsafe {
            EnumDisplayMonitors(
                None,
                None,
                Some(add),
                LPARAM(&mut list as *mut Vec<Monitor> as isize),
            )
        };
        list
    }

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && wparam.0 == WM_MOUSEMOVE as usize {
            let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let real = event.flags & INJECTED == 0
                && event.dwExtraInfo & PEN_OR_TOUCH_MASK != PEN_OR_TOUCH_SIGNATURE;
            if real {
                if WALKING.load(Ordering::Acquire) {
                    return LRESULT(1);
                }
                let enabled = crate::input::fingers::current().return_cursor_after_pen;
                let back = STATE
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .mouse_moved(enabled);
                if let Some(target) = back {
                    // A hook that takes long is dropped by Windows: the walk
                    // waits on its own thread. This move would have gone on
                    // from the iPad, so it is dropped.
                    WALKING.store(true, Ordering::Release);
                    let spawned = std::thread::Builder::new()
                        .name("cursor-return-walk".into())
                        .spawn(move || walk(target));
                    if spawned.is_err() {
                        WALKING.store(false, Ordering::Release);
                    }
                    return LRESULT(1);
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}

#[cfg(test)]
mod tests {
    use super::{next_stop, walk_home, CursorReturn, Monitor};

    const MAIN: (i32, i32) = (500, 400);
    const IPAD: (i32, i32) = (2500, 600);

    #[test]
    fn the_first_mouse_move_after_the_pen_goes_back_once() {
        let mut state = CursorReturn::default();
        state.pen(true, || Some(MAIN));
        state.pen(false, || Some(IPAD));
        assert_eq!(state.mouse_moved(true), Some(MAIN));
        assert_eq!(state.mouse_moved(true), None);
    }

    #[test]
    fn a_pen_that_comes_back_before_the_mouse_keeps_the_first_place() {
        let mut state = CursorReturn::default();
        state.pen(true, || Some(MAIN));
        state.pen(false, || unreachable!("read only when the pen comes near"));
        // The stroke ended; the pen hovers again with the cursor on the iPad.
        state.pen(true, || Some(IPAD));
        state.pen(false, || Some(IPAD));
        assert_eq!(state.mouse_moved(true), Some(MAIN));
    }

    #[test]
    fn the_mouse_used_while_the_pen_is_near_returns_nothing_later() {
        let mut state = CursorReturn::default();
        state.pen(true, || Some(MAIN));
        assert_eq!(state.mouse_moved(true), None);
        state.pen(false, || None);
        assert_eq!(state.mouse_moved(true), None);
    }

    #[test]
    fn the_next_pen_notes_the_place_again() {
        let mut state = CursorReturn::default();
        state.pen(true, || Some(MAIN));
        state.pen(false, || None);
        assert_eq!(state.mouse_moved(true), Some(MAIN));
        // The mouse went on to work on the iPad's screen; the pen came then.
        state.pen(true, || Some(IPAD));
        state.pen(false, || None);
        assert_eq!(state.mouse_moved(true), Some(IPAD));
    }

    #[test]
    fn off_the_mouse_moves_on_and_forgets() {
        let mut state = CursorReturn::default();
        state.pen(true, || Some(MAIN));
        state.pen(false, || None);
        assert_eq!(state.mouse_moved(false), None);
        assert_eq!(state.mouse_moved(true), None);
    }

    #[test]
    fn settings_saved_before_it_existed_turn_it_on() {
        let saved = r#"{"palm_radius_pt": 60.0, "tap_ms": 250}"#;
        let settings: crate::input::fingers::FingerSettings = serde_json::from_str(saved).unwrap();
        assert!(settings.return_cursor_after_pen);
        assert_eq!(settings.palm_radius_pt, 60.0);
    }

    /// The owner's desktop, 2026-12-17: the iPad above the main monitor,
    /// another monitor beside the main one, a laptop below it.
    const IPAD_ABOVE: [Monitor; 4] = [
        Monitor {
            left: 0,
            top: -1640,
            right: 2360,
            bottom: 0,
        },
        Monitor {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        },
        Monitor {
            left: 2560,
            top: 164,
            right: 4480,
            bottom: 1244,
        },
        Monitor {
            left: 0,
            top: 1440,
            right: 1920,
            bottom: 2520,
        },
    ];

    #[test]
    fn a_target_on_the_same_monitor_is_one_move() {
        assert_eq!(
            next_stop((100, -500), (2000, -100), &IPAD_ABOVE),
            (2000, -100)
        );
    }

    #[test]
    fn from_the_ipad_to_the_side_monitor_goes_through_the_main_one() {
        // Straight, the line leaves every screen past the iPad's corner.
        let first = next_stop((2000, -800), (3865, 653), &IPAD_ABOVE);
        assert_eq!(first, (1180, 0), "into the main monitor, mid shared edge");
        let second = next_stop(first, (3865, 653), &IPAD_ABOVE);
        assert_eq!(
            second,
            (2560, 704),
            "into the side monitor, mid shared edge"
        );
        assert_eq!(next_stop(second, (3865, 653), &IPAD_ABOVE), (3865, 653));
    }

    #[test]
    fn from_the_ipad_to_the_laptop_crosses_two_edges() {
        let first = next_stop((500, -800), (900, 2000), &IPAD_ABOVE);
        assert_eq!(first, (1180, 0));
        assert_eq!(next_stop(first, (900, 2000), &IPAD_ABOVE), (960, 1440));
    }

    #[test]
    fn off_every_monitor_or_unconnected_it_aims_straight_home() {
        assert_eq!(next_stop((9999, 9999), MAIN, &IPAD_ABOVE), MAIN);
        let apart = [
            Monitor {
                left: 0,
                top: 0,
                right: 100,
                bottom: 100,
            },
            Monitor {
                left: 200,
                top: 0,
                right: 300,
                bottom: 100,
            },
        ];
        assert_eq!(next_stop((50, 50), (250, 50), &apart), (250, 50));
    }

    #[test]
    fn the_walk_home_moves_a_monitor_at_a_time_from_where_the_cursor_got() {
        let target = (3865, 653);
        let cursor = std::cell::Cell::new((2000, -800));
        let mut aims = Vec::new();
        let moves = walk_home(
            target,
            &IPAD_ABOVE,
            |to| {
                aims.push(to);
                cursor.set(to);
            },
            || Some(cursor.get()),
            || {},
        );
        assert_eq!(moves, Some(3));
        assert_eq!(aims, vec![(1180, 0), (2560, 704), target]);
    }

    #[test]
    fn a_walk_that_never_gets_there_gives_up() {
        let mut jumps = 0;
        let moves = walk_home(MAIN, &[], |_| jumps += 1, || Some(IPAD), || {});
        assert_eq!(moves, None);
        assert_eq!(jumps, super::WALK_MOVES);
    }

    #[test]
    fn an_unread_cursor_returns_nothing() {
        let mut state = CursorReturn::default();
        state.pen(true, || None);
        state.pen(false, || None);
        assert_eq!(state.mouse_moved(true), None);
    }

    #[test]
    fn soak_cursor_return() {
        let mut rng: u64 = 0xC050_2E70_0001;
        let mut next_u64 = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut state = CursorReturn::default();
        let mut pen_near = false;
        let mut next_pos: i32 = 1;
        let mut saved_pos: Option<(i32, i32)> = None;
        let mut returned_for_current = false;
        let mut returned_count: u64 = 0;

        for step in 0..100_000u32 {
            let roll = next_u64() % 10;
            if roll < 6 {
                // The pen comes near or leaves.
                let near = (next_u64() & 1) == 0;
                let cursor_unavailable = (next_u64() % 10) == 0;
                let mut closure_called = false;
                let mut newly_saved = None;
                state.pen(near, || {
                    closure_called = true;
                    if cursor_unavailable {
                        None
                    } else {
                        let p = (next_pos, next_pos.wrapping_mul(3));
                        next_pos = next_pos.wrapping_add(1);
                        newly_saved = Some(p);
                        Some(p)
                    }
                });
                if closure_called {
                    assert!(
                        near && !pen_near && saved_pos.is_none(),
                        "cursor read at an unexpected time (step={step})"
                    );
                    saved_pos = newly_saved;
                    if newly_saved.is_some() {
                        returned_for_current = false;
                    }
                }
                pen_near = near;
            } else {
                // The real mouse moves (enabled on and off).
                let enabled = (next_u64() % 4) != 0;
                let got = state.mouse_moved(enabled);
                if let Some(pos) = got {
                    assert!(
                        !pen_near,
                        "returned {pos:?} while the pen is near (step={step})"
                    );
                    assert!(enabled, "returned {pos:?} with enabled=false (step={step})");
                    assert!(
                        !returned_for_current,
                        "returned twice for one save (step={step})"
                    );
                    assert_eq!(
                        saved_pos,
                        Some(pos),
                        "returned {pos:?}, which was never saved (step={step})"
                    );
                    returned_for_current = true;
                    saved_pos = None;
                    returned_count += 1;
                } else {
                    if !pen_near && enabled {
                        assert_eq!(
                            saved_pos, None,
                            "a saved position was not returned (step={step})"
                        );
                    }
                    saved_pos = None;
                }
            }
        }

        assert!(returned_count > 1_000, "too few returns: {returned_count}");
    }
}
