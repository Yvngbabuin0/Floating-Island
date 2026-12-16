//! OS integration: fullscreen and gaming-mode detection, and starting with
//! Windows ([`startup`]). [`osd`] hides the Windows volume popup.
//!
//! Detection is event driven, with no polling:
//! - The shell sends `ABN_FULLSCREENAPP` to every registered AppBar when a
//!   fullscreen app opens or closes. We register one that reserves no space.
//! - A WinEvent hook fires when the foreground window changes.
//!
//! Both post [`WM_GAMING_CHECK`] to the island window, which then calls
//! [`fullscreen_reason`].

pub mod osd;
pub mod startup;

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{
    ABM_NEW, ABM_REMOVE, APPBARDATA, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    SHAppBarMessage, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetShellWindow,
    GetWindowLongW, GetWindowRect, IsIconic, IsZoomed, PostMessageW, SPI_GETCLIENTAREAANIMATION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_APP, WS_CAPTION,
};

/// AppBar notifications from the shell; `wparam` is the `ABN_*` code.
pub const WM_APPBAR: u32 = WM_APP + 1;
/// Asks the island window to re-check whether something is fullscreen.
pub const WM_GAMING_CHECK: u32 = WM_APP + 2;

/// Window that receives [`WM_GAMING_CHECK`] from the WinEvent callback.
static TARGET: AtomicIsize = AtomicIsize::new(0);

/// Desktop windows that cover the monitor but are never a fullscreen app
/// (wallpaper engines draw into `WorkerW`).
const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];

/// How many pixels a window may fall short of each monitor edge and still
/// count as fullscreen. Some games size their borderless window one pixel
/// smaller than the monitor (Geometry Dash uses 1919 x 1080 on 1920 x 1080)
/// so Windows doesn't treat it as fullscreen.
const EDGE_TOLERANCE_PX: i32 = 4;

/// Keeps the AppBar registration and the foreground hook alive.
pub struct FullscreenWatcher {
    hwnd: HWND,
    hook: HWINEVENTHOOK,
    appbar: bool,
}

impl FullscreenWatcher {
    pub fn new(hwnd: HWND) -> Self {
        TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
        let mut data = appbar_data(hwnd);
        // SAFETY: `data` is a valid APPBARDATA for our own window. Without
        // ABM_SETPOS the AppBar reserves no screen space.
        let appbar = unsafe { SHAppBarMessage(ABM_NEW, &mut data) } != 0;
        if !appbar {
            eprintln!("[gaming] AppBar registration failed; using foreground changes only");
        }
        // SAFETY: out-of-context hook; the callback runs on this thread's
        // message loop and only posts a message.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            eprintln!("[gaming] foreground hook failed");
        }
        Self { hwnd, hook, appbar }
    }
}

impl Drop for FullscreenWatcher {
    fn drop(&mut self) {
        // SAFETY: undoes the registrations made in `new` for the same window.
        unsafe {
            if self.appbar {
                let mut data = appbar_data(self.hwnd);
                SHAppBarMessage(ABM_REMOVE, &mut data);
            }
            if !self.hook.is_invalid() {
                let _ = UnhookWinEvent(self.hook);
            }
        }
    }
}

fn appbar_data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_APPBAR,
        ..Default::default()
    }
}

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let target = HWND(TARGET.load(Ordering::Relaxed) as _);
    // SAFETY: posting to our own window; fails harmlessly if it is gone.
    unsafe {
        let _ = PostMessageW(Some(target), WM_GAMING_CHECK, WPARAM(0), LPARAM(0));
    }
}

/// The foreground window is minimized, usually because it is being restored
/// and its final size isn't known yet. Callers should keep their current
/// state and check again later.
pub fn foreground_is_minimized() -> bool {
    // SAFETY: read-only query about the foreground window.
    unsafe { IsIconic(GetForegroundWindow()).as_bool() }
}

/// Whether the user turned off Windows' animation effects (Settings >
/// Accessibility > Visual effects). Then the island fades instead of moving.
pub fn reduced_motion() -> bool {
    let mut animations = windows::core::BOOL(1);
    // SAFETY: reads one BOOL setting into a local.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animations).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !animations.as_bool()
}

/// Returns why the island should hide, or `None` if nothing is fullscreen on
/// `monitor` (the island's monitor, in physical pixels).
pub fn fullscreen_reason(own: HWND, monitor: RECT) -> Option<&'static str> {
    // SAFETY: plain shell query with no arguments.
    match unsafe { SHQueryUserNotificationState() } {
        Ok(QUNS_RUNNING_D3D_FULL_SCREEN) => return Some("Direct3D fullscreen"),
        Ok(QUNS_PRESENTATION_MODE) => return Some("presentation mode"),
        _ => {}
    }

    // SAFETY: read-only queries about the foreground window.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() || window == own || window == GetShellWindow() {
            return None;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(window, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..len]);

        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );

        // The visible frame, without the invisible resize borders.
        let mut rect = RECT::default();
        if DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(window, &mut rect).ok()?;
        }

        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        let maximized_with_frame =
            IsZoomed(window).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0;

        let result = looks_fullscreen(rect, monitor, maximized_with_frame, cloaked != 0, &class);
        #[cfg(debug_assertions)]
        eprintln!(
            "[gaming] check: {class} ({}, {}, {}, {}) zoomed+frame={maximized_with_frame} cloaked={} → {result}",
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            cloaked != 0
        );
        result.then_some("fullscreen window")
    }
}

/// Decides from plain data whether a foreground window is a fullscreen app.
///
/// A maximized window with a title bar is not fullscreen, even if it covers
/// the monitor because the taskbar auto-hides.
fn looks_fullscreen(
    window: RECT,
    monitor: RECT,
    maximized_with_frame: bool,
    cloaked: bool,
    class: &str,
) -> bool {
    !cloaked
        && !maximized_with_frame
        && !DESKTOP_CLASSES.contains(&class)
        && window.left <= monitor.left + EDGE_TOLERANCE_PX
        && window.top <= monitor.top + EDGE_TOLERANCE_PX
        && window.right >= monitor.right - EDGE_TOLERANCE_PX
        && window.bottom >= monitor.bottom - EDGE_TOLERANCE_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: RECT = RECT {
        left: 0,
        top: 0,
        right: 2560,
        bottom: 1440,
    };

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn borderless_window_covering_the_monitor_is_fullscreen() {
        assert!(looks_fullscreen(
            MONITOR,
            MONITOR,
            false,
            false,
            "UnityWndClass"
        ));
        // Slightly larger than the monitor still counts.
        // One pixel short of the monitor, like Geometry Dash in borderless mode.
        let one_short = rect(0, 0, 2559, 1440);
        assert!(looks_fullscreen(one_short, MONITOR, false, false, "GLFW30"));
        let bigger = rect(-8, -8, 2568, 1448);
        assert!(looks_fullscreen(
            bigger,
            MONITOR,
            false,
            false,
            "Chrome_WidgetWin_1"
        ));
    }

    #[test]
    fn smaller_or_other_monitor_windows_are_not_fullscreen() {
        let maximized = rect(0, 0, 2560, 1392); // taskbar visible
        assert!(!looks_fullscreen(maximized, MONITOR, false, false, "App"));
        // A borderless window sized to the work area is not fullscreen.
        let work_area = rect(0, 0, 2560, 1392);
        assert!(!looks_fullscreen(work_area, MONITOR, false, false, "App"));
        let other_monitor = rect(2560, 0, 5120, 1440);
        assert!(!looks_fullscreen(
            other_monitor,
            MONITOR,
            false,
            false,
            "App"
        ));
    }

    #[test]
    fn exceptions_are_not_fullscreen() {
        // Maximized with a title bar and an auto-hiding taskbar.
        assert!(!looks_fullscreen(MONITOR, MONITOR, true, false, "App"));
        // Desktop and wallpaper windows.
        assert!(!looks_fullscreen(MONITOR, MONITOR, false, false, "WorkerW"));
        assert!(!looks_fullscreen(MONITOR, MONITOR, false, false, "Progman"));
        // Cloaked windows (other virtual desktops, suspended UWP apps).
        assert!(!looks_fullscreen(MONITOR, MONITOR, false, true, "App"));
    }
}
