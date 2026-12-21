//! EternalMonitor4CSP fork: lists the PC's open windows for the iPad and
//! moves the one picked onto the iPad's screen (`HOSTCAP_WINDOWS`). Someone
//! away from the PC's own monitors has no other way to bring a window that
//! opened there onto the iPad.
//!
//! Window titles carry document names, so nothing here logs them.
//!
//! [`Broker`] is the portable part: it keeps the list it last sent, so a
//! retry of the same list id resends the same windows in the same order and
//! a pick names the window the iPad showed. [`Worker`] runs it on its own
//! thread, because Windows' window calls wait on the window's own thread,
//! which may be busy or hung.
//!
//! Dialogs follow too. CLIP STUDIO PAINT opens its own dialogs (New,
//! Preferences) on the PC's monitor even with its main window on the iPad,
//! some where they last were and some not (measured 2026-12-20). So once
//! the iPad has moved an app's window, a dialog that app opens off the
//! iPad's screen while its owner is on it is moved there as it appears
//! ([`follows`]). Apps the iPad never moved are left alone, so someone at
//! the PC keeps their dialogs where they put them.

use eternal_wire::v2::control::{
    window_list_messages, InputEvent, WindowListMessage, WindowMoveStatus, WINDOW_ACTION_LIST,
    WINDOW_ACTION_MOVE, WINDOW_ACTION_OPEN_HOST,
};

use crate::input::{CaptureGeometry, KIND_WINDOW, PHASE_BEGAN};

/// One window as the desktop sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    /// The window's handle.
    pub handle: isize,
    /// Its process, so a handle Windows reused for another window since the
    /// list was made is not moved.
    pub pid: u32,
    /// `WINDOW_ON_SCREEN` and `WINDOW_MINIMIZED` bits.
    pub flags: u8,
    pub app: String,
    pub title: String,
}

/// What the list and the follower go by, read from one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shape {
    pub visible: bool,
    /// On another virtual desktop, or a suspended app's.
    pub cloaked: bool,
    pub tool: bool,
    /// It has an owner: a dialog or palette of that window.
    pub owned: bool,
    /// It asks to be on the taskbar although owned.
    pub app_window: bool,
    pub titled: bool,
    pub width: i32,
    pub height: i32,
}

/// Smaller windows are an app's helpers (CLIP STUDIO PAINT keeps 1×1 owned
/// windows), not something to pick.
pub const MIN_SIDE: i32 = 40;

impl Shape {
    fn substantial(&self) -> bool {
        self.visible
            && !self.cloaked
            && !self.tool
            && self.titled
            && self.width >= MIN_SIDE
            && self.height >= MIN_SIDE
    }

    /// Whether the list shows it, and if so whether as a dialog: the
    /// windows Alt+Tab offers, then dialogs, which may open where the iPad
    /// cannot see them.
    pub fn listed(&self) -> Option<bool> {
        self.substantial().then_some(self.owned && !self.app_window)
    }
}

/// A dialog already on the iPad's screen needs no moving, and the iPad
/// lists the others apart, as the ones keeping their app from going on.
pub fn worth_listing(flags: u8) -> bool {
    use eternal_wire::v2::control::{WINDOW_DIALOG, WINDOW_ON_SCREEN};
    flags & (WINDOW_DIALOG | WINDOW_ON_SCREEN) != WINDOW_DIALOG | WINDOW_ON_SCREEN
}

/// What to do with a window that just appeared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Ignore,
    /// Left where it is for now, but looked at again: its app may still move
    /// it off the iPad's screen.
    Watch,
    Move,
}

/// Only a dialog of an app the iPad moved, with its owner on the iPad's
/// screen, follows. One already there stays, and so does an iconic or
/// maximized one: dialogs do not open that way.
pub fn follows(
    shape: &Shape,
    followed: bool,
    owner_on_screen: bool,
    on_screen: bool,
    iconic_or_zoomed: bool,
) -> Follow {
    if !(followed && shape.owned && shape.substantial() && owner_on_screen) {
        Follow::Ignore
    } else if on_screen || iconic_or_zoomed {
        Follow::Watch
    } else {
        Follow::Move
    }
}

/// Processes whose dialogs follow them, by id, with when each started:
/// Windows hands an exited process' id to a new one, which must not inherit
/// the following.
#[derive(Debug, Default)]
pub struct Followed(std::sync::Mutex<std::collections::BTreeMap<u32, u64>>);

/// The ones the running host follows: kept through reconnects and pipeline
/// restarts, which make a new [`Worker`].
static FOLLOWED: std::sync::LazyLock<std::sync::Arc<Followed>> =
    std::sync::LazyLock::new(Default::default);

impl Followed {
    fn lock(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<u32, u64>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The process' dialogs follow it onto the iPad's screen from now on,
    /// while it runs: [`follows`] still asks that the owner be on the iPad's
    /// screen. `started` is when the process started
    /// ([`Desktop::process_started`]); without it nothing is followed.
    pub fn follow(&self, pid: u32, started: Option<u64>) {
        if let Some(started) = started {
            self.lock().insert(pid, started);
        }
    }

    /// Whether `pid` is a followed process. `started` is read only for one:
    /// an exited process, or another one that got its id, is forgotten.
    pub fn is_followed(&self, pid: u32, started: impl FnOnce() -> Option<u64>) -> bool {
        let mut followed = self.lock();
        let Some(&since) = followed.get(&pid) else {
            return false;
        };
        if started() == Some(since) {
            return true;
        }
        followed.remove(&pid);
        false
    }

    /// Forgets every followed process that has exited, so hours of moving
    /// apps that later quit keep nothing.
    pub fn forget_exited(&self, mut started: impl FnMut(u32) -> Option<u64>) {
        self.lock()
            .retain(|&pid, &mut since| started(pid) == Some(since));
    }
}

/// What the broker needs from the desktop.
pub trait Desktop {
    /// The windows a person would pick from, front-most first. `screen` is
    /// the iPad's screen, to mark the windows already on it.
    fn windows(&mut self, screen: Option<CaptureGeometry>) -> Vec<WindowInfo>;
    /// This app's own main window, shown or hidden in the tray.
    fn own_window(&mut self) -> Option<WindowInfo>;
    /// When the process started (any steady stamp), or None once it has
    /// exited.
    fn process_started(&mut self, pid: u32) -> Option<u64>;
    /// Moves `window` onto `screen` and brings it to the front.
    fn move_to(&mut self, window: &WindowInfo, screen: CaptureGeometry) -> WindowMoveStatus;
}

/// A request from the iPad (input kind 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub session_id: u32,
    /// The iPad sends each request twice over Wi-Fi with the same id.
    pub event_id: u32,
    pub action: u16,
    pub list_id: u16,
    pub index: u16,
}

impl Request {
    /// Reads input kind 9 (see `HOSTCAP_WINDOWS` for its layout); `None` for
    /// one the protocol does not allow.
    pub fn from_input(session_id: u32, event: &InputEvent) -> Option<Self> {
        (event.kind == KIND_WINDOW && event.input_ver == 1 && event.phase == PHASE_BEGAN).then_some(
            Self {
                session_id,
                event_id: event.event_id,
                action: event.keycode,
                list_id: event.x_norm,
                index: event.y_norm,
            },
        )
    }
}

pub struct Broker<D> {
    desktop: D,
    followed: std::sync::Arc<Followed>,
    session_id: Option<u32>,
    last_event: Option<u32>,
    list: Option<(u16, Vec<WindowInfo>)>,
}

impl<D: Desktop> Broker<D> {
    pub fn new(desktop: D, followed: std::sync::Arc<Followed>) -> Self {
        Self {
            desktop,
            followed,
            session_id: None,
            last_event: None,
            list: None,
        }
    }

    /// The messages that answer `request`; none for one the protocol does
    /// not allow.
    pub fn handle(
        &mut self,
        request: Request,
        screen: Option<CaptureGeometry>,
    ) -> Vec<WindowListMessage> {
        // A new session numbers its lists afresh.
        if self.session_id != Some(request.session_id) {
            self.session_id = Some(request.session_id);
            self.last_event = None;
            self.list = None;
        }
        if self.last_event.replace(request.event_id) == Some(request.event_id) {
            return Vec::new();
        }
        if request.list_id == 0 {
            return Vec::new();
        }
        match request.action {
            WINDOW_ACTION_LIST => {
                if self
                    .list
                    .as_ref()
                    .is_none_or(|(id, _)| *id != request.list_id)
                {
                    let desktop = &mut self.desktop;
                    self.followed
                        .forget_exited(|pid| desktop.process_started(pid));
                }
                let windows = match &self.list {
                    Some((id, windows)) if *id == request.list_id => windows,
                    _ => {
                        let windows = self.desktop.windows(screen);
                        &self.list.insert((request.list_id, windows)).1
                    }
                };
                let entries: Vec<_> = windows
                    .iter()
                    .map(|w| (w.flags, w.app.clone(), w.title.clone()))
                    .collect();
                window_list_messages(request.list_id, &entries)
            }
            WINDOW_ACTION_MOVE => {
                let Ok(index) = u8::try_from(request.index) else {
                    return Vec::new();
                };
                let window = self
                    .list
                    .as_ref()
                    .filter(|(id, _)| *id == request.list_id)
                    .and_then(|(_, windows)| windows.get(usize::from(index)));
                let status = match (window, screen) {
                    (None, _) => WindowMoveStatus::Gone,
                    (Some(_), None) => WindowMoveStatus::NoScreen,
                    (Some(window), Some(screen)) => self.desktop.move_to(window, screen),
                };
                if let (Some(window), WindowMoveStatus::Moved) = (window, status) {
                    let started = self.desktop.process_started(window.pid);
                    self.followed.follow(window.pid, started);
                }
                tracing::info!(?status, "Moved a window to the iPad's screen as asked");
                vec![WindowListMessage::Moved {
                    list_id: request.list_id,
                    index,
                    status,
                }]
            }
            // Someone looking only at the iPad cannot reach the tray, which
            // stays on the PC's main monitor. The list is left as it was.
            WINDOW_ACTION_OPEN_HOST => {
                let status = match screen {
                    None => WindowMoveStatus::NoScreen,
                    Some(screen) => match self.desktop.own_window() {
                        Some(window) => self.desktop.move_to(&window, screen),
                        None => WindowMoveStatus::Failed,
                    },
                };
                tracing::info!(
                    ?status,
                    "Opened this app's window on the iPad's screen as asked"
                );
                vec![WindowListMessage::Moved {
                    list_id: request.list_id,
                    index: 0,
                    status,
                }]
            }
            _ => Vec::new(),
        }
    }
}

/// The answers for one session, to send if it is still the current one.
pub type Answer = (u32, Vec<WindowListMessage>);

/// Runs a [`Broker`] on its own thread, and on Windows the dialog
/// follower on another. Both end with the worker.
pub struct Worker {
    requests: std::sync::mpsc::Sender<(Request, Option<CaptureGeometry>)>,
    #[cfg(windows)]
    _follower: Option<self::windows::Follower>,
}

impl Worker {
    /// `answers` gets the messages for each request, in order.
    /// `screen` is the iPad's screen as capture last saw it, for the
    /// follower.
    pub fn spawn<D: Desktop + Send + 'static>(
        desktop: D,
        answers: tokio::sync::mpsc::UnboundedSender<Answer>,
        #[cfg_attr(not(windows), allow(unused_variables))] screen: std::sync::Arc<
            parking_lot::Mutex<Option<CaptureGeometry>>,
        >,
    ) -> Self {
        let (requests, incoming) = std::sync::mpsc::channel::<(Request, Option<CaptureGeometry>)>();
        let spawned = std::thread::Builder::new()
            .name("window-move".into())
            .spawn(move || {
                let mut broker = Broker::new(desktop, FOLLOWED.clone());
                for (request, screen) in incoming {
                    let messages = broker.handle(request, screen);
                    if !messages.is_empty() && answers.send((request.session_id, messages)).is_err()
                    {
                        break;
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "Could not start the thread that moves windows");
        }
        Self {
            requests,
            #[cfg(windows)]
            _follower: self::windows::Follower::spawn(screen),
        }
    }

    pub fn request(&self, request: Request, screen: Option<CaptureGeometry>) {
        let _ = self.requests.send((request, screen));
    }
}

/// The real desktop on Windows; elsewhere, one with no windows.
#[cfg(windows)]
pub use self::windows::WindowsDesktop as SystemDesktop;

#[cfg(not(windows))]
pub struct SystemDesktop;

#[cfg(not(windows))]
impl Desktop for SystemDesktop {
    fn windows(&mut self, _: Option<CaptureGeometry>) -> Vec<WindowInfo> {
        Vec::new()
    }
    fn own_window(&mut self) -> Option<WindowInfo> {
        None
    }
    fn process_started(&mut self, _: u32) -> Option<u64> {
        None
    }
    fn move_to(&mut self, _: &WindowInfo, _: CaptureGeometry) -> WindowMoveStatus {
        WindowMoveStatus::Failed
    }
}

/// Where a window of `width` × `height` goes on a work area: centred, and
/// no larger than the area, so its title bar is on the iPad's screen.
pub fn placed(work: (i32, i32, i32, i32), width: i32, height: i32) -> (i32, i32, i32, i32) {
    let (left, top, right, bottom) = work;
    let width = width.clamp(1, (right - left).max(1));
    let height = height.clamp(1, (bottom - top).max(1));
    (
        left + (right - left - width) / 2,
        top + (bottom - top - height) / 2,
        width,
        height,
    )
}

#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests {
    use super::*;
    use eternal_wire::v2::control::{WindowEntry, WINDOW_ON_SCREEN};

    #[derive(Default)]
    struct FakeDesktop {
        windows: Vec<WindowInfo>,
        lists_made: usize,
        moved: Vec<isize>,
        answer: Option<WindowMoveStatus>,
        own: Option<WindowInfo>,
        /// Processes that have exited; the rest all started at 1.
        exited: Vec<u32>,
    }

    impl Desktop for &mut FakeDesktop {
        fn windows(&mut self, _: Option<CaptureGeometry>) -> Vec<WindowInfo> {
            self.lists_made += 1;
            self.windows.clone()
        }
        fn own_window(&mut self) -> Option<WindowInfo> {
            self.own.clone()
        }
        fn process_started(&mut self, pid: u32) -> Option<u64> {
            (!self.exited.contains(&pid)).then_some(1)
        }
        fn move_to(&mut self, window: &WindowInfo, _: CaptureGeometry) -> WindowMoveStatus {
            self.moved.push(window.handle);
            self.answer.unwrap_or(WindowMoveStatus::Moved)
        }
    }

    fn window(handle: isize, title: &str) -> WindowInfo {
        WindowInfo {
            handle,
            pid: 10,
            flags: 0,
            app: "app".into(),
            title: title.into(),
        }
    }

    const SCREEN: CaptureGeometry = CaptureGeometry {
        left: 1920,
        top: 0,
        width: 2360,
        height: 1640,
    };

    fn status(messages: Vec<WindowListMessage>) -> WindowMoveStatus {
        match messages.as_slice() {
            [WindowListMessage::Moved { status, .. }] => *status,
            other => panic!("{other:?}"),
        }
    }

    fn ask(action: u16, list_id: u16, index: u16) -> Request {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        Request {
            session_id: 1,
            event_id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            action,
            list_id,
            index,
        }
    }

    fn titles(messages: &[WindowListMessage]) -> Vec<String> {
        messages
            .iter()
            .map(|m| match m {
                WindowListMessage::Entry(WindowEntry { title, .. }) => title.clone(),
                other => panic!("not an entry: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn asking_again_for_a_list_resends_it_unchanged_and_a_new_id_reads_the_desktop() {
        let mut desktop = FakeDesktop {
            windows: vec![window(1, "a"), window(2, "b")],
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());
        let first = broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        assert_eq!(titles(&first), ["a", "b"]);
        broker.desktop.windows.reverse();
        let again = broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        assert_eq!(again, first);
        let fresh = broker.handle(ask(WINDOW_ACTION_LIST, 6, 0), Some(SCREEN));
        assert_eq!(titles(&fresh), ["b", "a"]);
        assert_eq!(broker.desktop.lists_made, 2);
    }

    #[test]
    fn a_pick_moves_the_window_the_ipad_was_shown() {
        let mut desktop = FakeDesktop {
            windows: vec![window(1, "a"), window(2, "b")],
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());
        broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        broker.desktop.windows.reverse();
        let answer = broker.handle(ask(WINDOW_ACTION_MOVE, 5, 1), Some(SCREEN));
        assert_eq!(
            answer,
            vec![WindowListMessage::Moved {
                list_id: 5,
                index: 1,
                status: WindowMoveStatus::Moved
            }]
        );
        assert_eq!(desktop.moved, [2]);
    }

    #[test]
    fn a_pick_from_an_old_list_another_session_or_past_the_end_is_gone() {
        let mut desktop = FakeDesktop {
            windows: vec![window(1, "a")],
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());
        broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        assert_eq!(
            status(broker.handle(ask(WINDOW_ACTION_MOVE, 4, 0), Some(SCREEN))),
            WindowMoveStatus::Gone
        );
        assert_eq!(
            status(broker.handle(ask(WINDOW_ACTION_MOVE, 5, 1), Some(SCREEN))),
            WindowMoveStatus::Gone
        );
        let other_session = Request {
            session_id: 2,
            ..ask(WINDOW_ACTION_MOVE, 5, 0)
        };
        assert_eq!(
            status(broker.handle(other_session, Some(SCREEN))),
            WindowMoveStatus::Gone
        );
        assert!(desktop.moved.is_empty());
    }

    fn dialog() -> Shape {
        Shape {
            visible: true,
            owned: true,
            titled: true,
            width: 625,
            height: 681,
            ..Default::default()
        }
    }

    #[test]
    fn the_list_has_app_windows_and_dialogs_but_not_helpers_tools_or_hidden_ones() {
        let app = Shape {
            owned: false,
            ..dialog()
        };
        assert_eq!(app.listed(), Some(false));
        assert_eq!(dialog().listed(), Some(true));
        let on_taskbar = Shape {
            app_window: true,
            ..dialog()
        };
        assert_eq!(on_taskbar.listed(), Some(false));
        for hidden in [
            Shape {
                visible: false,
                ..dialog()
            },
            Shape {
                cloaked: true,
                ..dialog()
            },
            Shape {
                tool: true,
                ..dialog()
            },
            Shape {
                titled: false,
                ..dialog()
            },
            // CLIP STUDIO PAINT's helpers are 1×1.
            Shape {
                width: 1,
                height: 1,
                ..dialog()
            },
        ] {
            assert_eq!(hidden.listed(), None, "{hidden:?}");
        }
    }

    #[test]
    fn a_dialog_already_on_the_ipad_is_left_out_of_the_list() {
        use eternal_wire::v2::control::{WINDOW_DIALOG, WINDOW_MINIMIZED, WINDOW_ON_SCREEN};
        assert!(worth_listing(0));
        assert!(worth_listing(WINDOW_ON_SCREEN));
        assert!(worth_listing(WINDOW_DIALOG));
        assert!(worth_listing(WINDOW_DIALOG | WINDOW_MINIMIZED));
        assert!(!worth_listing(WINDOW_DIALOG | WINDOW_ON_SCREEN));
    }

    #[test]
    fn only_a_dialog_of_a_moved_app_off_the_ipad_with_its_owner_on_it_follows() {
        assert_eq!(follows(&dialog(), true, true, false, false), Follow::Move);
        // At the PC: the iPad never moved this app.
        assert_eq!(
            follows(&dialog(), false, true, false, false),
            Follow::Ignore
        );
        // The owner went back to the PC's monitor.
        assert_eq!(
            follows(&dialog(), true, false, false, false),
            Follow::Ignore
        );
        let app = Shape {
            owned: false,
            ..dialog()
        };
        assert_eq!(follows(&app, true, true, false, false), Follow::Ignore);
        let helper = Shape {
            width: 1,
            height: 1,
            ..dialog()
        };
        assert_eq!(follows(&helper, true, true, false, false), Follow::Ignore);
    }

    #[test]
    fn a_dialog_already_there_or_not_at_its_own_size_is_only_watched() {
        // Its app may still move it off the iPad's screen.
        assert_eq!(follows(&dialog(), true, true, true, false), Follow::Watch);
        assert_eq!(follows(&dialog(), true, true, false, true), Follow::Watch);
        // Not one that would follow in the first place.
        assert_eq!(follows(&dialog(), false, true, true, false), Follow::Ignore);
    }

    #[test]
    fn a_moved_window_makes_its_app_followed_and_a_failed_one_does_not() {
        let mut moved = window(1, "a");
        moved.pid = 11;
        let mut denied = window(2, "b");
        denied.pid = 12;
        let mut desktop = FakeDesktop {
            windows: vec![moved, denied],
            ..Default::default()
        };
        let followed = std::sync::Arc::new(Followed::default());
        let mut broker = Broker::new(&mut desktop, followed.clone());
        broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        broker.handle(ask(WINDOW_ACTION_MOVE, 5, 0), Some(SCREEN));
        broker.desktop.answer = Some(WindowMoveStatus::Denied);
        broker.handle(ask(WINDOW_ACTION_MOVE, 5, 1), Some(SCREEN));
        assert!(followed.is_followed(11, || Some(1)));
        assert!(!followed.is_followed(12, || Some(1)));
    }

    #[test]
    fn an_app_that_quit_or_whose_id_went_to_another_is_no_longer_followed() {
        let followed = std::sync::Arc::new(Followed::default());
        followed.follow(11, Some(7));
        followed.follow(12, Some(1));
        followed.follow(13, None);
        followed.follow(14, Some(1));
        assert!(!followed.is_followed(13, || Some(7)));
        // Another process got the id.
        assert!(!followed.is_followed(11, || Some(8)));
        assert!(!followed.is_followed(11, || Some(7)));
        // A fresh list forgets those that have exited, and only those.
        let mut desktop = FakeDesktop {
            exited: vec![12],
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, followed.clone());
        broker.handle(ask(WINDOW_ACTION_LIST, 9, 0), None);
        assert!(!followed.is_followed(12, || Some(1)));
        assert!(followed.is_followed(14, || Some(1)));
    }

    #[test]
    fn a_request_is_read_from_a_began_event_of_the_known_layout_only() {
        let event = InputEvent {
            input_ver: 1,
            kind: KIND_WINDOW,
            phase: PHASE_BEGAN,
            buttons: 0,
            event_id: 21,
            x_norm: 5,
            y_norm: 3,
            pressure_x1000: 0,
            scroll_dx: 0,
            scroll_dy: 0,
            keycode: WINDOW_ACTION_MOVE,
            modifiers: 0,
            client_time_us: 0,
            tilt_x: 0,
            tilt_y: 0,
        };
        assert_eq!(
            Request::from_input(8, &event),
            Some(Request {
                session_id: 8,
                event_id: 21,
                action: WINDOW_ACTION_MOVE,
                list_id: 5,
                index: 3,
            })
        );
        for other in [
            InputEvent {
                input_ver: 2,
                ..event
            },
            InputEvent {
                phase: crate::input::PHASE_ENDED,
                ..event
            },
            InputEvent {
                kind: crate::input::KIND_KEY,
                ..event
            },
        ] {
            assert_eq!(Request::from_input(8, &other), None, "{other:?}");
        }
    }

    #[test]
    fn the_second_copy_of_a_request_is_not_acted_on_again() {
        let mut desktop = FakeDesktop {
            windows: vec![window(1, "a")],
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());
        broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        let pick = ask(WINDOW_ACTION_MOVE, 5, 0);
        assert_eq!(broker.handle(pick, Some(SCREEN)).len(), 1);
        assert!(broker.handle(pick, Some(SCREEN)).is_empty());
        assert_eq!(desktop.moved, [1]);
    }

    #[test]
    fn a_pick_with_nothing_on_the_ipad_moves_nothing() {
        let mut desktop = FakeDesktop {
            windows: vec![window(1, "a")],
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());
        broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), None);
        assert_eq!(
            broker.handle(ask(WINDOW_ACTION_MOVE, 5, 0), None),
            vec![WindowListMessage::Moved {
                list_id: 5,
                index: 0,
                status: WindowMoveStatus::NoScreen
            }]
        );
        assert!(desktop.moved.is_empty());
    }

    #[test]
    fn the_desktops_answer_and_flags_reach_the_ipad() {
        let mut on_screen = window(1, "a");
        on_screen.flags = WINDOW_ON_SCREEN;
        let mut desktop = FakeDesktop {
            windows: vec![on_screen],
            answer: Some(WindowMoveStatus::Denied),
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());
        let list = broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        assert!(matches!(&list[0], WindowListMessage::Entry(e) if e.flags == WINDOW_ON_SCREEN));
        assert!(matches!(
            broker
                .handle(ask(WINDOW_ACTION_MOVE, 5, 0), Some(SCREEN))
                .as_slice(),
            [WindowListMessage::Moved {
                status: WindowMoveStatus::Denied,
                ..
            }]
        ));
    }

    #[test]
    fn a_zero_id_an_unknown_action_or_an_index_past_a_list_answer_nothing() {
        let mut desktop = FakeDesktop::default();
        let mut broker = Broker::new(&mut desktop, Default::default());
        assert!(broker
            .handle(ask(WINDOW_ACTION_LIST, 0, 0), None)
            .is_empty());
        assert!(broker.handle(ask(9, 5, 0), None).is_empty());
        assert!(broker
            .handle(ask(WINDOW_ACTION_MOVE, 5, 300), None)
            .is_empty());
        assert_eq!(desktop.lists_made, 0);
    }

    #[test]
    fn opening_this_app_moves_its_own_window_and_leaves_the_list_alone() {
        let mut desktop = FakeDesktop {
            windows: vec![window(1, "a")],
            own: Some(window(9, "EternalMonitor")),
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());
        broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        let answer = broker.handle(ask(WINDOW_ACTION_OPEN_HOST, 700, 0), Some(SCREEN));
        assert_eq!(
            answer,
            vec![WindowListMessage::Moved {
                list_id: 700,
                index: 0,
                status: WindowMoveStatus::Moved,
            }]
        );
        // The list shown before still picks what it showed.
        broker.handle(ask(WINDOW_ACTION_MOVE, 5, 0), Some(SCREEN));
        drop(broker);
        assert_eq!(desktop.moved, vec![9, 1]);
    }

    #[test]
    fn opening_this_app_with_nothing_on_the_ipad_or_no_window_says_why() {
        let mut desktop = FakeDesktop::default();
        let mut broker = Broker::new(&mut desktop, Default::default());
        assert_eq!(
            status(broker.handle(ask(WINDOW_ACTION_OPEN_HOST, 700, 0), Some(SCREEN))),
            WindowMoveStatus::Failed
        );
        desktop.own = Some(window(9, "EternalMonitor"));
        let mut broker = Broker::new(&mut desktop, Default::default());
        assert_eq!(
            status(broker.handle(ask(WINDOW_ACTION_OPEN_HOST, 701, 0), None)),
            WindowMoveStatus::NoScreen
        );
        drop(broker);
        assert!(desktop.moved.is_empty());
    }

    #[test]
    fn an_empty_desktop_still_answers() {
        let mut desktop = FakeDesktop::default();
        let mut broker = Broker::new(&mut desktop, Default::default());
        let list = broker.handle(ask(WINDOW_ACTION_LIST, 5, 0), None);
        assert!(matches!(&list[..], [WindowListMessage::Entry(e)] if e.count == 0));
    }

    #[test]
    fn a_window_is_centred_and_shrunk_to_fit_the_work_area() {
        let work = (1920, 0, 1920 + 2360, 1580);
        assert_eq!(placed(work, 1000, 800), (1920 + 680, 390, 1000, 800));
        assert_eq!(placed(work, 4000, 3000), (1920, 0, 2360, 1580));
        assert_eq!(placed(work, 0, -5), (1920 + 1179, 789, 1, 1));
    }

    #[test]
    fn the_worker_answers_in_order_on_its_own_thread() {
        struct Shared(FakeDesktop);
        impl Desktop for Shared {
            fn windows(&mut self, s: Option<CaptureGeometry>) -> Vec<WindowInfo> {
                (&mut self.0).windows(s)
            }
            fn own_window(&mut self) -> Option<WindowInfo> {
                (&mut self.0).own_window()
            }
            fn process_started(&mut self, pid: u32) -> Option<u64> {
                (&mut self.0).process_started(pid)
            }
            fn move_to(&mut self, w: &WindowInfo, s: CaptureGeometry) -> WindowMoveStatus {
                (&mut self.0).move_to(w, s)
            }
        }
        let (answers, mut received) = tokio::sync::mpsc::unbounded_channel();
        let worker = Worker::spawn(
            Shared(FakeDesktop {
                windows: vec![window(1, "a")],
                ..Default::default()
            }),
            answers,
            Default::default(),
        );
        worker.request(ask(WINDOW_ACTION_LIST, 5, 0), Some(SCREEN));
        worker.request(ask(WINDOW_ACTION_MOVE, 5, 0), Some(SCREEN));
        let (session, list) = received.blocking_recv().unwrap();
        assert_eq!((session, titles(&list)), (1, vec!["a".to_string()]));
        let (_, moved) = received.blocking_recv().unwrap();
        assert!(matches!(
            moved.as_slice(),
            [WindowListMessage::Moved {
                status: WindowMoveStatus::Moved,
                ..
            }]
        ));
    }

    #[test]
    fn soak_broker() {
        let mut rng: u64 = 0xB20C_E200_0001;
        let mut next_u64 = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut desktop = FakeDesktop {
            windows: vec![window(1, "w1"), window(2, "w2")],
            own: Some(window(9_999_999, "EternalMonitor")),
            ..Default::default()
        };
        let mut broker = Broker::new(&mut desktop, Default::default());

        let mut next_handle: isize = 3;
        let mut session_id: u32 = 1;
        let mut current_session: Option<u32> = None;
        let mut current_list_id: u16 = 1;
        let mut next_event_id: u32 = 1;
        let mut last_event_id: u32 = 1;
        // What the iPad was shown: (session_id, list_id, handles).
        let mut shown: Option<(u32, u16, Vec<isize>)> = None;
        let mut move_hits: usize = 0;
        let mut open_hits: usize = 0;

        for step in 0..20_000u32 {
            // Windows open, close and reorder on the desktop at random.
            match next_u64() % 10 {
                0..=2 if broker.desktop.windows.len() < 16 => {
                    let h = next_handle;
                    next_handle += 1;
                    let mut w = window(h, &format!("win-{h}"));
                    w.flags = if (next_u64() & 1) == 0 {
                        WINDOW_ON_SCREEN
                    } else {
                        0
                    };
                    broker.desktop.windows.push(w);
                }
                3..=4 if !broker.desktop.windows.is_empty() => {
                    let idx = (next_u64() as usize) % broker.desktop.windows.len();
                    broker.desktop.windows.swap_remove(idx);
                }
                5 if broker.desktop.windows.len() >= 2 => {
                    broker.desktop.windows.reverse();
                }
                6 => {
                    broker.desktop.own = if (next_u64() % 4) == 0 {
                        None
                    } else {
                        Some(window(9_999_999, "EternalMonitor"))
                    };
                }
                7 => {
                    broker.desktop.answer = match next_u64() % 4 {
                        0 => Some(WindowMoveStatus::Denied),
                        1 => Some(WindowMoveStatus::Failed),
                        _ => None,
                    };
                }
                _ => {}
            }

            // Now and then a new session id.
            if (next_u64() % 50) == 0 {
                session_id += 1;
                current_list_id = 1;
            }

            // Wi-Fi's double send: a quarter of requests repeat their event_id.
            let event_id = if (next_u64() % 4) == 0 {
                last_event_id
            } else {
                next_event_id += 1;
                last_event_id = next_event_id;
                next_event_id
            };

            let screen = if (next_u64() % 5) == 0 {
                None
            } else {
                Some(SCREEN)
            };

            let roll = next_u64() % 100;
            let req = if roll < 35 {
                let list_id = match next_u64() % 10 {
                    0 => 0,
                    1..=3 => current_list_id,
                    _ => {
                        current_list_id = current_list_id.wrapping_add(1).max(1);
                        current_list_id
                    }
                };
                Request {
                    session_id,
                    event_id,
                    action: WINDOW_ACTION_LIST,
                    list_id,
                    index: 0,
                }
            } else if roll < 80 {
                let list_id = match next_u64() % 10 {
                    0 => 0,
                    1..=2 => current_list_id.wrapping_sub(1),
                    _ => current_list_id,
                };
                let index = if (next_u64() % 20) == 0 {
                    300
                } else {
                    (next_u64() % 20) as u16
                };
                Request {
                    session_id,
                    event_id,
                    action: WINDOW_ACTION_MOVE,
                    list_id,
                    index,
                }
            } else if roll < 95 {
                let list_id = if (next_u64() % 15) == 0 {
                    0
                } else {
                    1 + (next_u64() % 1000) as u16
                };
                Request {
                    session_id,
                    event_id,
                    action: WINDOW_ACTION_OPEN_HOST,
                    list_id,
                    index: 0,
                }
            } else {
                Request {
                    session_id,
                    event_id,
                    action: 99,
                    list_id: current_list_id,
                    index: 0,
                }
            };

            let moved_before = broker.desktop.moved.len();
            let lists_before = broker.desktop.lists_made;
            let messages = broker.handle(req, screen);

            if current_session != Some(req.session_id) {
                current_session = Some(req.session_id);
                shown = None;
            }

            if req.action == WINDOW_ACTION_LIST && broker.desktop.lists_made > lists_before {
                let handles = broker.desktop.windows.iter().map(|w| w.handle).collect();
                shown = Some((req.session_id, req.list_id, handles));
            }

            // The broker keeps at most one list: the one last shown.
            match &shown {
                None => assert!(
                    broker.list.is_none(),
                    "broker.list set with nothing shown (step={step})"
                ),
                Some((_, lid, handles)) => {
                    assert_eq!(
                        broker.list.as_ref().map(|(id, ws)| (*id, ws.len())),
                        Some((*lid, handles.len())),
                        "broker.list differs from the list shown (step={step})"
                    );
                }
            }

            // An answered move or open-host carries the request's list id.
            if req.action == WINDOW_ACTION_MOVE || req.action == WINDOW_ACTION_OPEN_HOST {
                for msg in &messages {
                    match msg {
                        WindowListMessage::Moved { list_id, .. } => {
                            assert_eq!(
                                *list_id, req.list_id,
                                "answer's list id differs from the request's (step={step})"
                            );
                        }
                        other => {
                            panic!("unexpected answer to move/open-host: {other:?} (step={step})")
                        }
                    }
                }
            }

            // A move touches only a window from the list shown in the same session under the same id.
            let moved_now = &broker.desktop.moved[moved_before..];
            match req.action {
                WINDOW_ACTION_MOVE => {
                    if !moved_now.is_empty() {
                        assert_eq!(moved_now.len(), 1);
                        assert!(screen.is_some(), "moved with screen=None (step={step})");
                        let (shown_session, shown_list_id, handles) =
                            shown.as_ref().expect("moved a window with no list shown");
                        assert_eq!(*shown_session, req.session_id);
                        assert_eq!(*shown_list_id, req.list_id);
                        assert_eq!(
                            handles.get(usize::from(req.index)),
                            Some(&moved_now[0]),
                            "moved a window other than the one at the index shown (step={step})"
                        );
                        move_hits += 1;
                    }
                }
                WINDOW_ACTION_OPEN_HOST => {
                    if !moved_now.is_empty() {
                        assert_eq!(moved_now, &[9_999_999]);
                        open_hits += 1;
                    }
                }
                _ => {
                    assert!(
                        moved_now.is_empty(),
                        "moved a window outside move/open-host (step={step})"
                    );
                }
            }
        }

        assert!(broker.desktop.lists_made > 100);
        assert!(move_hits > 100);
        assert!(open_hits > 50);
    }
}
