//! EternalMonitor4CSP fork: brings the application window under the pencil or
//! the fingers to the front, where Windows sends keys.

#[cfg(windows)]
use windows::Win32::Foundation::{HWND, POINT};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowThreadProcessId,
    SetForegroundWindow, WindowFromPoint, GA_ROOTOWNER,
};

/// What a finger tap's Ctrl+Z / Ctrl+Y needs. Keys land in the foreground
/// window, which need not be the one under the fingers: after a click in a browser on the main monitor, a tap on the
/// iPad undid in the browser (device test, 2026-12-16).
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TapFocus {
    Send,
    /// Bring this window to the front first; send only if that worked.
    Activate(isize),
    /// Nothing to aim at (the desktop, the taskbar): send nothing.
    Skip,
}

/// Brings the application window at `at` to the front for keys, as for a
/// finger tap; `what` names the input in the log.
#[cfg(windows)]
pub(super) fn focus_at(at: Option<(i32, i32)>, what: &str) -> bool {
    let under = at.and_then(|(x, y)| app_window_at(x, y));
    match tap_focus(under, foreground_app_window()) {
        TapFocus::Send => true,
        TapFocus::Skip => {
            tracing::info!("{what}: no application window under it, no key sent");
            false
        }
        TapFocus::Activate(window) => {
            let activated = activate_app_window(window);
            if !activated {
                tracing::warn!("{what}: Windows kept another window in front, no key sent");
            }
            activated
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn tap_focus(under: Option<isize>, foreground: Option<isize>) -> TapFocus {
    match under {
        None => TapFocus::Skip,
        Some(window) if foreground == Some(window) => TapFocus::Send,
        Some(window) => TapFocus::Activate(window),
    }
}

/// The application window under a desktop pixel, as its root owner so a floating palette counts as its app's main window.
/// `None` over the desktop or the taskbar, where an undo key would undo a
/// file operation in Explorer.
#[cfg(windows)]
fn app_window_at(x: i32, y: i32) -> Option<isize> {
    unsafe {
        let window = WindowFromPoint(POINT { x, y });
        if window.is_invalid() {
            return None;
        }
        let root = GetAncestor(window, GA_ROOTOWNER);
        if root.is_invalid() || root == GetShellWindow() {
            return None;
        }
        let mut class = [0u16; 64];
        let length = GetClassNameW(root, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return None;
        }
        Some(root.0 as isize)
    }
}

/// The foreground window's root owner, comparable with [`app_window_at`].
#[cfg(windows)]
fn foreground_app_window() -> Option<isize> {
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let root = GetAncestor(window, GA_ROOTOWNER);
        (!root.is_invalid()).then_some(root.0 as isize)
    }
}

/// Brings an [`app_window_at`] window to the front. Windows refuses `SetForegroundWindow` to a background process, as the
/// host is (device test, 2026-12-16), unless it shares the foreground
/// thread's input state. So it joins that thread's input for the call,
/// which sends the foreground app nothing (a synthetic Alt press would open
/// its menu). True only if the window is in front afterwards.
#[cfg(windows)]
pub(crate) fn activate_app_window(window: isize) -> bool {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow;
    unsafe {
        // Joining a hung app's input or activating its window can wait on
        // it, and this runs on the thread all Pencil and finger input takes.
        let front = GetForegroundWindow();
        if (!front.is_invalid() && IsHungAppWindow(front).as_bool())
            || IsHungAppWindow(HWND(window as *mut _)).as_bool()
        {
            tracing::info!("An app is not responding: no window brought to the front");
            return false;
        }
        let ours = GetCurrentThreadId();
        let theirs = GetWindowThreadProcessId(front, None);
        let joined =
            theirs != 0 && theirs != ours && AttachThreadInput(ours, theirs, true).as_bool();
        let _ = SetForegroundWindow(HWND(window as *mut _));
        if joined {
            let _ = AttachThreadInput(ours, theirs, false);
        }
    }
    foreground_app_window() == Some(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_aims_its_keys_at_the_window_under_the_fingers() {
        assert_eq!(tap_focus(Some(5), Some(5)), TapFocus::Send);
        // A browser clicked on the main monitor is in front.
        assert_eq!(tap_focus(Some(5), Some(9)), TapFocus::Activate(5));
        assert_eq!(tap_focus(Some(5), None), TapFocus::Activate(5));
        // Over the desktop or the taskbar: no undo in Explorer.
        assert_eq!(tap_focus(None, Some(9)), TapFocus::Skip);
    }
}
