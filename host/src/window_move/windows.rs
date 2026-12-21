//! The Windows side of [`super`]: reading, moving and following windows.

use super::{placed, Desktop, WindowInfo};
use crate::input::CaptureGeometry;
use eternal_wire::v2::control::{
    WindowMoveStatus, WINDOW_DIALOG, WINDOW_MINIMIZED, WINDOW_ON_SCREEN,
};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowPlacement;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetShellWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, InternalGetWindowText, IsHungAppWindow, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, SetWindowPos, ShowWindow, GWL_EXSTYLE, GW_OWNER, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_MAXIMIZE, SW_RESTORE, SW_SHOW, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

pub struct WindowsDesktop;

/// The title of this app's main window (`gui`), as `single_instance` also
/// finds it.
const OWN_TITLE: &str = "EternalMonitor";

impl Desktop for WindowsDesktop {
    fn windows(&mut self, screen: Option<CaptureGeometry>) -> Vec<WindowInfo> {
        let mut handles: Vec<HWND> = Vec::new();
        unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
            let handles = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
            handles.push(window);
            TRUE
        }
        // Top-level windows come front-most first.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut handles as *mut _ as isize)) };
        let target = screen.and_then(monitor_of);
        let shell = unsafe { GetShellWindow() };
        let own = std::process::id();
        handles
            .into_iter()
            .filter(|&window| window != shell)
            .filter_map(|window| {
                let title = title_of(window);
                let dialog = shape_of(window, title.is_some()).listed()?;
                let title = title?;
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
                let mut flags = if dialog { WINDOW_DIALOG } else { 0 };
                if unsafe { IsIconic(window) }.as_bool() {
                    flags |= WINDOW_MINIMIZED;
                }
                let on = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
                if target == Some(on) {
                    flags |= WINDOW_ON_SCREEN;
                }
                if !super::worth_listing(flags) {
                    return None;
                }
                let app = if pid == own {
                    "EternalMonitor".to_string()
                } else {
                    app_of(pid).unwrap_or_default()
                };
                Some(WindowInfo {
                    handle: window.0 as isize,
                    pid,
                    flags,
                    app,
                    title,
                })
            })
            .collect()
    }

    fn own_window(&mut self) -> Option<WindowInfo> {
        struct Search {
            pid: u32,
            found: Option<HWND>,
        }
        unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
            let search = unsafe { &mut *(data.0 as *mut Search) };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
            // The main window keeps the app's name as its title; the tray's
            // popups and notices are untitled or named otherwise.
            if pid == search.pid
                && owner_of(window).is_none()
                && title_of(window).as_deref() == Some(OWN_TITLE)
            {
                search.found = Some(window);
                return BOOL(0);
            }
            TRUE
        }
        let mut search = Search {
            pid: std::process::id(),
            found: None,
        };
        // Hidden in the tray, it is still a top-level window to find.
        let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut search as *mut _ as isize)) };
        search.found.map(|window| WindowInfo {
            handle: window.0 as isize,
            pid: search.pid,
            flags: 0,
            app: OWN_TITLE.to_string(),
            title: OWN_TITLE.to_string(),
        })
    }

    fn process_started(&mut self, pid: u32) -> Option<u64> {
        process_started(pid)
    }

    fn move_to(&mut self, info: &WindowInfo, screen: CaptureGeometry) -> WindowMoveStatus {
        let window = HWND(info.handle as *mut _);
        let mut pid = 0;
        if !unsafe { IsWindow(window) }.as_bool()
            || unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) } == 0
            || pid != info.pid
        {
            return WindowMoveStatus::Gone;
        }
        let Some(target) = monitor_of(screen) else {
            return WindowMoveStatus::NoScreen;
        };
        // A hung window would hold this thread until it answers.
        if unsafe { IsHungAppWindow(window) }.as_bool() {
            return WindowMoveStatus::Failed;
        }
        let maximized = unsafe { IsZoomed(window) }.as_bool();
        let minimized = unsafe { IsIconic(window) }.as_bool();
        let here = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        if here != target {
            // A maximized window keeps its monitor: restore it, move it
            // in screen coordinates, then maximize it there. A
            // minimized one is restored first too (to maximized if it
            // was, which the restore below then undoes and redoes).
            let was_maximized = maximized || (minimized && restores_maximized(window));
            unsafe {
                if minimized || maximized {
                    let _ = ShowWindow(window, SW_RESTORE);
                    if IsZoomed(window).as_bool() {
                        let _ = ShowWindow(window, SW_RESTORE);
                    }
                }
            }
            if !center_on(window, target) {
                return WindowMoveStatus::NoScreen;
            }
            if was_maximized {
                let _ = unsafe { ShowWindow(window, SW_MAXIMIZE) };
            }
        } else if minimized {
            let _ = unsafe { ShowWindow(window, SW_RESTORE) };
        }
        // Only this app's own window, closed to the tray, is hidden here:
        // the tray minimizes before hiding, so the restore above showed it,
        // but nothing else may rely on that.
        if !unsafe { IsWindowVisible(window) }.as_bool() {
            let _ = unsafe { ShowWindow(window, SW_SHOW) };
        }
        crate::input::window_focus::activate_app_window(info.handle);
        if unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) } == target {
            WindowMoveStatus::Moved
        } else if elevated(Some(pid)) != Some(false) && elevated(None) == Some(false) {
            // Windows keeps a program without administrator rights
            // from moving one that has them.
            WindowMoveStatus::Denied
        } else {
            WindowMoveStatus::Failed
        }
    }
}

/// Puts a restored window in the middle of `monitor`'s work area, shrunk
/// to fit. False if the monitor is gone.
fn center_on(window: HWND, monitor: HMONITOR) -> bool {
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut rect) };
    let Some(work) = work_area(monitor) else {
        return false;
    };
    let (x, y, w, h) = placed(
        (work.left, work.top, work.right, work.bottom),
        rect.right - rect.left,
        rect.bottom - rect.top,
    );
    let _ = unsafe { SetWindowPos(window, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    true
}

/// What [`super::Shape`] needs, read without asking the window. A
/// minimized window counts at its restored size.
fn shape_of(window: HWND, titled: bool) -> super::Shape {
    unsafe {
        let ex = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        let mut cloaked = 0u32;
        let read = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        let mut rect = RECT::default();
        if IsIconic(window).as_bool() {
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(window, &mut placement).is_ok() {
                rect = placement.rcNormalPosition;
            }
        } else {
            let _ = GetWindowRect(window, &mut rect);
        }
        super::Shape {
            visible: IsWindowVisible(window).as_bool(),
            cloaked: read.is_ok() && cloaked != 0,
            tool: ex & WS_EX_TOOLWINDOW.0 != 0,
            owned: owner_of(window).is_some(),
            app_window: ex & WS_EX_APPWINDOW.0 != 0,
            titled,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        }
    }
}

fn owner_of(window: HWND) -> Option<HWND> {
    unsafe { GetWindow(window, GW_OWNER) }
        .ok()
        .filter(|owner| !owner.is_invalid())
}

/// The title, without asking the window (a hung one would not answer).
fn title_of(window: HWND) -> Option<String> {
    let mut text = [0u16; 512];
    let length = unsafe { InternalGetWindowText(window, &mut text) };
    let title = String::from_utf16_lossy(&text[..usize::try_from(length).ok()?]);
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_string())
}

/// When a running process started, as a FILETIME; None once it has exited
/// or cannot be read.
fn process_started(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::{FILETIME, STILL_ACTIVE};
    use windows::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes};
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut code = 0;
    let running =
        unsafe { GetExitCodeProcess(process, &mut code) }.is_ok() && code == STILL_ACTIVE.0 as u32;
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let read =
        unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
    let _ = unsafe { CloseHandle(process) };
    (running && read.is_ok())
        .then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// The program's file name without `.exe`.
fn app_of(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut name = [0u16; 1024];
    let mut length = name.len() as u32;
    let image = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(name.as_mut_ptr()),
            &mut length,
        )
    }
    .is_ok()
    .then(|| String::from_utf16_lossy(&name[..length as usize]));
    unsafe {
        let _ = CloseHandle(process);
    }
    let path = std::path::PathBuf::from(image?);
    Some(path.file_stem()?.to_string_lossy().into_owned())
}

/// Whether the process (this one for `None`) runs as administrator;
/// `None` when Windows will not say, as for one with more rights.
fn elevated(pid: Option<u32>) -> Option<bool> {
    unsafe {
        let process = match pid {
            Some(pid) => OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?,
            None => GetCurrentProcess(),
        };
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok();
        if pid.is_some() {
            let _ = CloseHandle(process);
        }
        if !opened {
            return None;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0;
        let read = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        read.is_ok().then_some(elevation.TokenIsElevated != 0)
    }
}

/// A minimized window that was maximized before.
fn restores_maximized(window: HWND) -> bool {
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(window, &mut placement) }.is_ok()
        && placement.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0
}

/// The monitor that shows exactly the captured output.
fn monitor_of(screen: CaptureGeometry) -> Option<HMONITOR> {
    let rect = RECT {
        left: screen.left,
        top: screen.top,
        right: screen.left + screen.width as i32,
        bottom: screen.top + screen.height as i32,
    };
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) };
    if monitor.is_invalid() {
        return None;
    }
    let info = monitor_info(monitor)?;
    (info.rcMonitor == rect).then_some(monitor)
}

fn work_area(monitor: HMONITOR) -> Option<RECT> {
    Some(monitor_info(monitor)?.rcWork)
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info)
}

/// Moves the dialogs of apps the iPad moved onto the iPad's screen as they
/// appear ([`super::follows`]). Windows tells it of every window shown, on
/// its own thread with a message loop; it ends when dropped.
pub struct Follower {
    thread_id: u32,
}

/// A dialog moved once is looked at again after each of these: an app may
/// place its dialog after showing it. CLIP STUDIO PAINT moved its New and
/// Preferences dialogs to yet another monitor within 0.2 s of showing them
/// (2026-12-20), and they stayed there without a second look.
const RECHECKS: [std::time::Duration; 3] = [
    std::time::Duration::from_millis(150),
    std::time::Duration::from_millis(400),
    std::time::Duration::from_millis(1000),
];

type Screen = std::sync::Arc<parking_lot::Mutex<Option<CaptureGeometry>>>;

struct FollowState {
    screen: Screen,
    recheck: Vec<(HWND, std::time::Instant)>,
}

thread_local! {
    static FOLLOW: std::cell::RefCell<Option<FollowState>> = const { std::cell::RefCell::new(None) };
}

impl Follower {
    pub fn spawn(screen: Screen) -> Option<Self> {
        let (started, thread_id) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("window-follow".into())
            .spawn(move || follow_loop(screen, started));
        if let Err(error) = spawned {
            tracing::warn!(%error, "Could not start the thread that moves dialogs to the iPad");
            return None;
        }
        Some(Self {
            thread_id: thread_id.recv().ok()?,
        })
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

fn follow_loop(screen: Screen, started: std::sync::mpsc::Sender<u32>) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage,
        EVENT_OBJECT_SHOW, MSG, PM_NOREMOVE, PM_REMOVE, QS_ALLINPUT, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS, WM_QUIT,
    };
    FOLLOW.with(|state| {
        *state.borrow_mut() = Some(FollowState {
            screen,
            recheck: Vec::new(),
        })
    });
    let mut message = MSG::default();
    // The queue must exist before Drop can post WM_QUIT to it.
    unsafe {
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
    }
    if started.send(unsafe { GetCurrentThreadId() }).is_err() {
        return;
    }
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(on_show),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_invalid() {
        tracing::warn!("Windows would not report new windows: dialogs stay where they open");
        return;
    }
    'pump: loop {
        unsafe {
            let _ = MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT);
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    break 'pump;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        recheck_due();
    }
    unsafe {
        let _ = UnhookWinEvent(hook);
    }
}

unsafe extern "system" fn on_show(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Only whole windows; OBJID_WINDOW and CHILDID_SELF are both 0.
    if object != 0 || child != 0 || window.is_invalid() {
        return;
    }
    if follow_one(window) {
        let now = std::time::Instant::now();
        FOLLOW.with(|state| {
            if let Some(state) = state.borrow_mut().as_mut() {
                state
                    .recheck
                    .extend(RECHECKS.iter().map(|after| (window, now + *after)));
            }
        });
    }
}

fn recheck_due() {
    let now = std::time::Instant::now();
    let due: Vec<HWND> = FOLLOW.with(|state| {
        let mut state = state.borrow_mut();
        let Some(state) = state.as_mut() else {
            return Vec::new();
        };
        let (due, later) = state.recheck.drain(..).partition(|(_, at)| *at <= now);
        state.recheck = later;
        due.into_iter().map(|(window, _)| window).collect()
    });
    for window in due {
        if unsafe { IsWindow(window) }.as_bool() {
            follow_one(window);
        }
    }
}

/// Moves `window` onto the iPad's screen if [`super::follows`] says so.
/// True if it is a dialog to keep an eye on, moved or already there: one
/// that opened on the iPad's screen may still be moved off it by its app.
fn follow_one(window: HWND) -> bool {
    let Some(screen) = FOLLOW
        .with(|state| state.borrow().as_ref().map(|s| *s.screen.lock()))
        .flatten()
    else {
        return false;
    };
    let Some(target) = monitor_of(screen) else {
        return false;
    };
    let Some(owner) = owner_of(window) else {
        return false;
    };
    let root = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetAncestor(
            owner,
            windows::Win32::UI::WindowsAndMessaging::GA_ROOTOWNER,
        )
    };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    let shape = shape_of(window, title_of(window).is_some());
    let on = |w: HWND| unsafe { MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST) } == target;
    let followed = super::FOLLOWED.is_followed(pid, || process_started(pid));
    let iconic_or_zoomed = unsafe { IsIconic(window).as_bool() || IsZoomed(window).as_bool() };
    match super::follows(&shape, followed, on(root), on(window), iconic_or_zoomed) {
        super::Follow::Ignore => return false,
        super::Follow::Watch => return true,
        super::Follow::Move => {}
    }
    // A hung dialog would hold this thread, and with it every other
    // dialog's move, until it answers; a recheck may find it awake.
    if unsafe { IsHungAppWindow(window) }.as_bool() {
        return true;
    }
    if center_on(window, target) {
        tracing::info!("Moved a dialog of a window on the iPad onto the iPad's screen");
    }
    true
}
