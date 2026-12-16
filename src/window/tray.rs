//! Notification area (tray) icon with a menu: a timer or stopwatch, Open
//! config, Start with Windows and Quit.
//!
//! The icon is drawn at runtime (a dark pill with a light outline, readable
//! on light and dark taskbars), so there is no image file to ship. If
//! Explorer restarts, the `TaskbarCreated` message tells us to add it again.

use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::{
    ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, AssocQueryStringW, NIF_ICON, NIF_MESSAGE,
    NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    HICON, ICONINFO, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, PostMessageW,
    RegisterWindowMessageW, SM_CXSMICON, SW_SHOWNORMAL, SetForegroundWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::config;
use crate::system::startup;
use crate::widgets::timer::PRESETS;

/// Mouse and keyboard events on the tray icon; the event is in `lparam`.
pub const WM_TRAY: u32 = WM_APP + 3;
const ICON_ID: u32 = 1;
const TOOLTIP: &str = "Floating Island";

const CMD_OPEN_CONFIG: usize = 1;
const CMD_QUIT: usize = 2;
const CMD_START_WITH_WINDOWS: usize = 3;
const CMD_STOPWATCH: usize = 4;
const CMD_SETTINGS: usize = 6;
const CMD_STOP_TIMER: usize = 5;
/// Plus the index in [`PRESETS`].
const CMD_TIMER: usize = 100;

/// The `TaskbarCreated` message id, registered at startup.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// What the user picked in the tray menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Settings,
    /// A countdown of this many minutes.
    Timer(u32),
    Stopwatch,
    StopTimer,
    OpenConfig,
    ToggleStartWithWindows,
    Quit,
}

/// Owns the tray icon; removes it when dropped.
pub struct Tray {
    hwnd: HWND,
    icon: HICON,
}

impl Tray {
    pub fn new(hwnd: HWND, dpi: u32) -> Self {
        // SAFETY: registers a system-wide message name; no pointers kept.
        let id = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        TASKBAR_CREATED.store(id, Ordering::Relaxed);
        let tray = Self {
            hwnd,
            icon: make_icon(dpi),
        };
        tray.add();
        tray
    }

    /// Adds the icon to the notification area (again, after Explorer restarts).
    pub fn add(&self) {
        let data = self.data();
        // SAFETY: `data` is a valid NOTIFYICONDATAW for our own window.
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                eprintln!("[tray] could not add the icon");
                return;
            }
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }

    /// Redraws the icon at the size for a new DPI.
    pub fn set_dpi(&mut self, dpi: u32) {
        let old = self.icon;
        self.icon = make_icon(dpi);
        let data = self.data();
        // SAFETY: updates our own icon, then frees the one it replaced.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            let _ = DestroyIcon(old);
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        for (slot, unit) in data.szTip.iter_mut().zip(TOOLTIP.encode_utf16()) {
            *slot = unit;
        }
        data
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let data = self.data();
        // SAFETY: removes our own icon and frees its handle.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyIcon(self.icon);
        }
    }
}

/// Whether `msg` is Explorer announcing a new taskbar.
pub fn is_taskbar_created(msg: u32) -> bool {
    let id = TASKBAR_CREATED.load(Ordering::Relaxed);
    id != 0 && msg == id
}

/// Whether a [`WM_TRAY`] message should open the menu: right click, left
/// click, or Enter / Space on the focused icon.
pub fn opens_menu(lparam: LPARAM) -> bool {
    let event = (lparam.0 as u32) & 0xFFFF;
    event == WM_CONTEXTMENU || event == NIN_SELECT || event == NIN_SELECT | NINF_KEY
}

/// Shows the menu at the pointer and returns what was picked.
///
/// The menu runs its own modal loop, so call this while the app state is
/// not borrowed. `timing` is whether a timer or stopwatch is running.
pub fn show_menu(hwnd: HWND, timing: bool) -> Option<Command> {
    // SAFETY: a temporary menu owned and destroyed here, shown for our window.
    // Destroying it destroys the submenu too.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let timers = CreatePopupMenu().ok()?;
        for (i, minutes) in PRESETS.iter().enumerate() {
            let label = if *minutes == 1 {
                "1 minute".to_string()
            } else {
                format!("{minutes} minutes")
            };
            let _ = AppendMenuW(timers, MF_STRING, CMD_TIMER + i, &HSTRING::from(label));
        }
        let _ = AppendMenuW(menu, MF_POPUP, timers.0 as usize, w!("Timer"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_STOPWATCH, w!("Stopwatch"));
        if timing {
            let _ = AppendMenuW(menu, MF_STRING, CMD_STOP_TIMER, w!("Stop timer"));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS, w!("Settings…"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_CONFIG, w!("Open config file"));
        let startup = if startup::is_enabled() {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        let _ = AppendMenuW(
            menu,
            MF_STRING | startup,
            CMD_START_WITH_WINDOWS,
            w!("Start with Windows"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));

        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        // Without this the menu doesn't close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
        .0 as usize;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        match picked {
            CMD_STOPWATCH => Some(Command::Stopwatch),
            CMD_STOP_TIMER => Some(Command::StopTimer),
            n if (CMD_TIMER..CMD_TIMER + PRESETS.len()).contains(&n) => {
                Some(Command::Timer(PRESETS[n - CMD_TIMER]))
            }
            CMD_SETTINGS => Some(Command::Settings),
            CMD_OPEN_CONFIG => Some(Command::OpenConfig),
            CMD_START_WITH_WINDOWS => Some(Command::ToggleStartWithWindows),
            CMD_QUIT => Some(Command::Quit),
            _ => None,
        }
    }
}

/// Flips starting with Windows and logs the result.
pub fn toggle_start_with_windows() {
    let on = !startup::is_enabled();
    match startup::set_enabled(on) {
        Ok(()) => eprintln!(
            "[startup] start with Windows: {}",
            if on { "on" } else { "off" }
        ),
        Err(error) => eprintln!("[startup] could not change it: {error}"),
    }
}

/// Opens the config file in the app registered for `.toml` files, or in
/// Notepad if there is none. Recreates the file if it was deleted.
pub fn open_config() {
    let Some(path) = config::path() else {
        eprintln!("[tray] no config path (APPDATA is not set)");
        return;
    };
    if !path.exists()
        && let Err(error) = config::write_default(&path)
    {
        eprintln!("[tray] could not create {}: {error}", path.display());
        return;
    }
    let file = HSTRING::from(path.as_os_str());
    let quoted = HSTRING::from(format!("\"{}\"", path.display()));
    // SAFETY: shell calls with strings that outlive them.
    unsafe {
        let none = PCWSTR::null();
        // Without an app for `.toml`, "open" shows Windows' "How do you want
        // to open this file?" dialog, so go straight to Notepad instead.
        let mut len = 0u32;
        let has_app = AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN,
            ASSOCSTR_EXECUTABLE,
            w!(".toml"),
            none,
            None,
            &mut len,
        )
        .is_ok();
        // Results up to 32 are errors.
        let opened = has_app
            && ShellExecuteW(None, w!("open"), &file, none, none, SW_SHOWNORMAL).0 as usize > 32;
        if !opened {
            ShellExecuteW(
                None,
                w!("open"),
                w!("notepad.exe"),
                &quoted,
                none,
                SW_SHOWNORMAL,
            );
        }
    }
}

/// Builds the tray icon at the small-icon size for `dpi`.
fn make_icon(dpi: u32) -> HICON {
    // SAFETY: plain metrics query.
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.clamp(16, 64) as usize;
    let pixels = pill_pixels(size);

    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: size as i32,
        // Negative height: rows go top to bottom, like `pixels`.
        biHeight: -(size as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO {
        bmiHeader: header,
        ..Default::default()
    };
    // SAFETY: the DIB section is `size * size` 32-bit pixels, which is
    // exactly what we copy into it. The bitmaps are freed once the icon,
    // which keeps its own copies, exists.
    unsafe {
        let mut bits = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        // All-zero mask: the color bitmap's alpha decides transparency.
        let mask_bytes = vec![0u8; size.div_ceil(16) * 2 * size];
        let mask = CreateBitmap(
            size as i32,
            size as i32,
            1,
            1,
            Some(mask_bytes.as_ptr().cast()),
        );
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        })
        .unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Fill and outline colors, as 0xRRGGBB.
const FILL: u32 = 0x1C1C1E;
const OUTLINE: u32 = 0xF2F2F7;

/// Draws an anti-aliased horizontal pill filling the width of a `size` x
/// `size` square, as straight-alpha BGRA pixels (0xAARRGGBB), row by row.
fn pill_pixels(size: usize) -> Vec<u32> {
    let s = size as f32;
    let height = (s * 0.5).round();
    let radius = height / 2.0;
    let center_y = s / 2.0;
    // Endpoints of the pill's center line.
    let (x0, x1) = (radius, s - radius);
    let border = (s / 16.0).max(1.0);

    let mut pixels = Vec::with_capacity(size * size);
    for row in 0..size {
        for col in 0..size {
            let (px, py) = (col as f32 + 0.5, row as f32 + 0.5);
            let dx = px - px.clamp(x0, x1);
            let dy = py - center_y;
            // Signed distance to the pill's edge: negative inside.
            let d = (dx * dx + dy * dy).sqrt() - radius;
            let outer = (0.5 - d).clamp(0.0, 1.0);
            let inner = (0.5 - (d + border)).clamp(0.0, 1.0);
            pixels.push(blend(outer, inner));
        }
    }
    pixels
}

/// Combines the outline ring (`outer - inner`) and the fill (`inner`).
fn blend(outer: f32, inner: f32) -> u32 {
    if outer <= 0.0 {
        return 0;
    }
    let ring = outer - inner;
    let channel = |shift: u32| {
        let fill = ((FILL >> shift) & 0xFF) as f32;
        let line = ((OUTLINE >> shift) & 0xFF) as f32;
        ((fill * inner + line * ring) / outer).round() as u32
    };
    let alpha = (outer * 255.0).round() as u32;
    (alpha << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u32], size: usize, x: usize, y: usize) -> u32 {
        pixels[y * size + x]
    }

    #[test]
    fn pill_has_filled_center_outline_and_clear_corners() {
        for size in [16, 20, 24, 32] {
            let pixels = pill_pixels(size);
            assert_eq!(pixels.len(), size * size);
            // Center: opaque fill.
            assert_eq!(at(&pixels, size, size / 2, size / 2), 0xFF00_0000 | FILL);
            // Corners and the rows above and below the pill: transparent.
            assert_eq!(at(&pixels, size, 0, 0), 0);
            assert_eq!(at(&pixels, size, size - 1, size - 1), 0);
            assert_eq!(at(&pixels, size, size / 2, 1) >> 24, 0);
            // Top edge at the middle column is the light outline.
            let top = (size as f32 / 2.0 - (size as f32 * 0.5).round() / 2.0) as usize;
            let edge = at(&pixels, size, size / 2, top);
            assert!(edge >> 24 > 0x80, "size {size}: edge {edge:08x}");
            assert!((edge & 0xFF) > 0x80, "size {size}: edge {edge:08x}");
        }
    }

    #[test]
    fn menu_opens_on_clicks_and_keyboard_only() {
        let event = |e: u32| LPARAM(e as isize);
        assert!(opens_menu(event(WM_CONTEXTMENU)));
        assert!(opens_menu(event(NIN_SELECT)));
        assert!(opens_menu(event(NIN_SELECT | NINF_KEY)));
        // Mouse move over the icon.
        assert!(!opens_menu(event(0x0200)));
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn makes_a_real_icon() {
        for dpi in [96, 120, 144, 192] {
            let icon = make_icon(dpi);
            assert!(!icon.is_invalid(), "dpi {dpi}");
            // SAFETY: frees the icon we just made.
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
    }
}
