//! Hides the popup Windows shows for the volume keys.
//!
//! There is no official way to turn it off, so we minimize its window, which
//! belongs to Explorer. Explorer keeps showing and hiding the window as usual,
//! but nothing appears on screen. Windows may use the same window for other
//! popups: the island window decides, and calls [`Popup::reveal`] for those.
//!
//! Every call that touches the window is asynchronous, so a busy Explorer
//! can't freeze the island.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW, FindWindowExW, GWL_EXSTYLE, GetClassNameW,
    GetShellWindow, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, OBJID_WINDOW,
    PostMessageW, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, ShowWindowAsync,
    WINEVENT_OUTOFCONTEXT, WM_APP, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{PCWSTR, w};

/// Explorer showed (`lparam` 1) or hid (`lparam` 0) the popup in `wparam`.
pub const WM_POPUP: u32 = WM_APP + 7;

/// Other parts of Explorer, such as Alt+Tab, use this class too.
const CLASS: PCWSTR = w!("XamlExplorerHostIslandWindow");

/// Window that receives [`WM_POPUP`] from the WinEvent callback.
static TARGET: AtomicIsize = AtomicIsize::new(0);

/// Keeps the popup hidden until dropped.
pub struct Popup {
    hook: HWINEVENTHOOK,
    /// Explorer creates it the first time it is needed.
    window: Option<HWND>,
    hidden: bool,
}

impl Popup {
    /// Returns `None` if Explorer isn't running.
    pub fn new(target: HWND) -> Option<Self> {
        TARGET.store(target.0 as isize, Ordering::Relaxed);
        // SAFETY: plain queries. The hook is out of context: the callback runs
        // on this thread's message loop and only posts a message.
        let hook = unsafe {
            let mut explorer = 0;
            GetWindowThreadProcessId(GetShellWindow(), Some(&mut explorer));
            if explorer == 0 {
                return None;
            }
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_HIDE,
                None,
                Some(on_show_or_hide),
                explorer,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_invalid() {
            return None;
        }
        let mut popup = Self {
            hook,
            window: find(),
            hidden: false,
        };
        popup.hide();
        Some(popup)
    }

    /// Explorer showed the popup. Hides it if it is a new window.
    pub fn on_shown(&mut self, window: HWND) {
        if self.window != Some(window) {
            self.window = Some(window);
            self.hidden = false;
            self.hide();
        }
    }

    /// Whether Explorer is showing the popup, even if we keep it out of sight.
    pub fn is_shown(&self) -> bool {
        // SAFETY: plain query; false if the window is gone.
        self.window
            .is_some_and(|window| unsafe { IsWindowVisible(window) }.as_bool())
    }

    pub fn hide(&mut self) {
        if !self.hidden {
            self.hidden = true;
            self.set(SW_SHOWMINNOACTIVE);
        }
    }

    /// Lets the popup be seen. Call [`Self::hide`] once it closes.
    pub fn reveal(&mut self) {
        if self.hidden {
            self.hidden = false;
            self.set(SW_SHOWNOACTIVATE);
        }
    }

    /// Minimizes or restores the popup. Both also show the window, so one that
    /// was closed is closed again.
    fn set(&self, command: SHOW_WINDOW_CMD) {
        let Some(window) = self.window else {
            return;
        };
        let shown = self.is_shown();
        // SAFETY: requests posted to another process; they fail harmlessly if
        // the window is gone.
        unsafe {
            let _ = ShowWindowAsync(window, command);
            if !shown {
                let _ = ShowWindowAsync(window, SW_HIDE);
            }
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: undoes the hook made in `new`.
        unsafe {
            let _ = UnhookWinEvent(self.hook);
        }
        self.reveal();
    }
}

/// Whether a volume key is down, or was pressed since the last call. It tells
/// what the popup is for when the volume is at its limit: Windows shows the
/// popup then, but reports no change.
pub fn volume_key_pressed() -> bool {
    // All three are read, so none stays marked as pressed.
    [VK_VOLUME_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE]
        // SAFETY: plain query of the keyboard state.
        .map(|key| unsafe { GetAsyncKeyState(key.0.into()) } != 0)
        .contains(&true)
}

/// The popup, if Explorer has already created it. `EnumWindows` skips it, but
/// `FindWindowEx` doesn't.
fn find() -> Option<HWND> {
    let mut window = None;
    // SAFETY: plain queries over top-level windows.
    unsafe {
        while let Ok(next) = FindWindowExW(None, window, CLASS, None) {
            if is_popup(next) {
                return Some(next);
            }
            window = Some(next);
        }
    }
    None
}

/// Unlike the other windows of its class, the popup never takes the focus.
fn is_popup(window: HWND) -> bool {
    let mut class = [0u16; 64];
    let style = (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0;
    // SAFETY: plain queries; the class name is written to a local buffer.
    unsafe {
        let len = GetClassNameW(window, &mut class).max(0) as usize;
        class[..len] == *CLASS.as_wide()
            && GetWindowLongW(window, GWL_EXSTYLE) as u32 & style == style
    }
}

unsafe extern "system" fn on_show_or_hide(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || !is_popup(window) {
        return;
    }
    let target = HWND(TARGET.load(Ordering::Relaxed) as _);
    let shown = LPARAM((event == EVENT_OBJECT_SHOW).into());
    // SAFETY: posting to our own window; fails harmlessly if it is gone.
    unsafe {
        let _ = PostMessageW(Some(target), WM_POPUP, WPARAM(window.0 as usize), shown);
    }
}
