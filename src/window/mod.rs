//! Topmost, non-activating Win32 window and the frame scheduler.
//!
//! The message loop blocks in `GetMessageW` while nothing moves (0% CPU).
//! While a spring is moving it switches to a frame loop paced by
//! `DCompositionWaitForCompositorClock`, and goes back to blocking as soon as
//! every spring settles.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows::Win32::Graphics::Dwm::{DWMWA_EXCLUDED_FROM_PEEK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    ScreenToClient, SetWindowRgn,
};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, TME_LEAVE,
    TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW,
    GetSystemMetrics, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IsWindowVisible, KillTimer,
    LoadCursorW, MA_NOACTIVATE, MSG, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SIZE_MINIMIZED, SM_CXDRAG, SM_CYDRAG, SPI_SETCLIENTAREAANIMATION,
    SPI_SETWORKAREA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
    WHEEL_DELTA, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_POWERBROADCAST,
    WM_QUIT, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, w};

mod settings;
mod shelf;
mod tray;

use crate::config::{Config, Position, Style};
use crate::island::{Button, Frame, Island, Layout, ShelfRow, State, Widget};
use crate::render::{Renderer, View, canvas_pixels};
use crate::system::osd::{Popup, WM_POPUP, volume_key_pressed};
use crate::system::{
    FullscreenWatcher, WM_APPBAR, WM_GAMING_CHECK, foreground_is_minimized, fullscreen_reason,
    reduced_motion,
};
use crate::widgets::Level;
use crate::widgets::artwork::Artwork;
use crate::widgets::battery::{Battery, BatteryWatcher, WM_BATTERY};
use crate::widgets::brightness::{BrightnessWatcher, WM_BRIGHTNESS};
use crate::widgets::media::{Command, MediaWatcher, NowPlaying, WM_MEDIA, now_ticks};
use crate::widgets::microphone::{MicrophoneWatcher, WM_MICROPHONE};
use crate::widgets::monitor::{MonitorBrightness, WM_MONITOR_BRIGHTNESS};
use crate::widgets::shelf::{Icons, Shelf, WM_SHELF_ICONS, display_name, load_icons};
use crate::widgets::timer::{Reading, Timer};
use crate::widgets::volume::{Volume, VolumeWatcher, WM_VOLUME, WM_VOLUME_DEVICE};

const TIMER_COLLAPSE: usize = 1;
/// Games often switch to fullscreen a moment after they become the
/// foreground window, so every check is repeated once after this delay.
const GAMING_RECHECK_MS: u32 = 1000;
const TIMER_GAMING_RECHECK: usize = 2;
/// Frame interval for the waveform when nothing else moves. Its small bars
/// look smooth at 30 fps, at a fraction of the cost of the full refresh rate.
const WAVE_FRAME_MS: u32 = 33;
/// Same for the progress bar in the expanded view, which moves about one
/// pixel a second.
const PROGRESS_FRAME_MS: u32 = 250;
const TIMER_MEDIA: usize = 3;
/// How long a paused song stays in view before the island shrinks.
const PAUSED_LINGER_MS: u32 = 5000;
/// Same when the player closes. Some report nothing for a moment between
/// two songs, so shrinking at once would make the island flicker.
const CLOSED_LINGER_MS: u32 = 1000;
const TIMER_LINGER: usize = 4;
/// Room left around the target shape for springs that overshoot, in DIPs.
const OVERSHOOT_MARGIN: f32 = 10.0;
/// How long the volume stays in view after the last change.
const LEVEL_MS: u32 = 1500;
/// The battery and the microphone aren't shown in answer to a key, so they
/// take longer to notice.
const BATTERY_MS: u32 = 3000;
const TIMER_LEVEL: usize = 5;
/// How long after Windows shows its popup we decide what it is for, and how
/// recent a change must be to belong to it.
const POPUP_CHECK_MS: u32 = 120;
const POPUP_REPORT: Duration = Duration::from_millis(1000);
const TIMER_POPUP: usize = 6;
/// Fires each time a running timer's clock shows another second.
const TIMER_CLOCK: usize = 7;
/// How long the island shows that a timer ended, unless clicked.
const ALERT_MS: u32 = 30_000;
const TIMER_ALERT: usize = 8;
/// After files are dropped, the island stays open this long unless the
/// pointer moves on it.
const DROP_LINGER_MS: u32 = 1500;
/// `ABN_FULLSCREENAPP`: a fullscreen app opened or closed.
const ABN_FULLSCREENAPP: usize = 2;
/// `WM_MOUSELEAVE` lives in the Controls bindings; defined here to avoid the dependency.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Longest frame step; avoids a jump after the system was busy.
const MAX_DT: f32 = 1.0 / 30.0;
/// Upper bound for one compositor-clock wait, in milliseconds.
const FRAME_WAIT_TIMEOUT_MS: u32 = 100;

const HOTKEY_QUIT: i32 = 1;
#[cfg(debug_assertions)]
const HOTKEY_IDLE: i32 = 2;
#[cfg(debug_assertions)]
const HOTKEY_COMPACT: i32 = 3;
#[cfg(debug_assertions)]
const HOTKEY_EXPANDED: i32 = 4;
#[cfg(debug_assertions)]
const HOTKEY_SLOW_MOTION: i32 = 5;
#[cfg(debug_assertions)]
const HOTKEY_REDUCED_MOTION: i32 = 6;

/// A change of a [`Level`].
#[derive(Clone, Copy)]
struct Report {
    from: Level,
    to: Level,
    at: Instant,
}

struct App {
    hwnd: HWND,
    renderer: Renderer,
    island: Island,
    dpi: u32,
    /// Time of the previous frame while animating; `None` while idle.
    last_frame: Option<Instant>,
    animating: bool,
    tracking_mouse: bool,
    /// Last hit-test region set on the window, in pixels.
    region: Option<RECT>,
    time_scale: f32,
    stats: FrameStats,
    /// Hidden because a fullscreen app or game is in front.
    gaming: bool,
    /// `None` when gaming mode is turned off in the config.
    _watcher: Option<FullscreenWatcher>,
    /// `None` when media is turned off in the config.
    media: Option<MediaWatcher>,
    /// The song on screen. Outlives the player by [`CLOSED_LINGER_MS`].
    song: Option<NowPlaying>,
    /// What the renderer draws, which lags behind `song` while it fades.
    shown_text: Option<(String, String)>,
    shown_artwork: Option<Arc<Artwork>>,
    /// Where the island goes without the pointer: Compact while music plays.
    rest: State,
    /// `None` when turned off in the config, in gaming mode, or on failure.
    volume_watcher: Option<VolumeWatcher>,
    /// The last known volume; `None` without an audio output.
    volume: Option<Volume>,
    /// `None` when turned off in the config.
    brightness_watcher: Option<BrightnessWatcher>,
    /// The last known brightness, from 0 to 100.
    brightness: Option<u32>,
    /// `None` when turned off in the config.
    monitor: Option<MonitorBrightness>,
    /// The last brightness set with the wheel, from 0 to 100.
    monitor_brightness: Option<u32>,
    /// Wheel movement still short of a notch.
    wheel: i32,
    /// `None` when turned off in the config.
    battery_watcher: Option<BatteryWatcher>,
    /// `None` when turned off in the config, or on failure.
    microphone_watcher: Option<MicrophoneWatcher>,
    /// The app recording, if any.
    recording: Option<String>,
    /// The last known battery status; `None` without a battery.
    battery: Option<Battery>,
    /// The last change of the volume or the brightness, or press of a volume key.
    reported: Option<Report>,
    /// What [`State::Level`] and [`State::Split`] show.
    level: Option<Level>,
    /// `None` when the Windows volume popup isn't being hidden.
    popup: Option<Popup>,
    /// `level` is still shown, or would be without the pointer.
    level_shown: bool,
    /// Files dropped on the island, kept for later.
    shelf: Shelf,
    /// Icons of the files on the shelf, once loaded; `None` without one.
    shelf_icons: HashMap<PathBuf, Option<Artwork>>,
    /// Files whose icons are loading, and where they arrive.
    loading_icons: HashSet<PathBuf>,
    icon_inbox: Arc<Mutex<Icons>>,
    /// Files are being dragged over the island.
    dragging_files: bool,
    /// The shelf's file under the pointer, and the one pressed, with where.
    shelf_hovered: Option<usize>,
    pressed_file: Option<(usize, LPARAM)>,
    /// A file from the shelf is being dragged out.
    dragging_out: bool,
    /// The countdown or stopwatch started from the tray menu.
    timer: Option<Timer>,
    /// The countdown that ended, while the island shows it.
    alert: Option<Reading>,
    /// Interval of the running [`TIMER_MEDIA`], if any.
    media_timer: Option<u32>,
    /// The expanded view's button under the pointer, and the one held down.
    hovered: Option<Button>,
    pressed: Option<Button>,
    tray: tray::Tray,
    config: Config,
    /// Windows' animation effects are off: the island fades instead of moving.
    reduced_motion: bool,
}

/// Debug readout of one animation, printed when it settles.
#[derive(Default)]
#[cfg_attr(not(debug_assertions), allow(dead_code))]
struct FrameStats {
    started: Option<Instant>,
    frames: u32,
    /// When the live spring readout was last printed.
    last_readout: Option<Instant>,
}

/// How often the live spring readout is refreshed while animating.
#[cfg(debug_assertions)]
const LIVE_READOUT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Creates the window and runs the message loop until the app quits.
pub fn run(config: Config) -> Result<()> {
    let hwnd = create_window()?;
    stay_visible_in_peek(hwnd);
    // SAFETY: `hwnd` is the window we just created on this thread.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let renderer = Renderer::new(hwnd, dpi, wants_glass(&config))?;
    place_window(hwnd, dpi, &config.position);
    register_hotkeys(hwnd);
    let tray = tray::Tray::new(hwnd, dpi);
    let reduced = reduced_motion();
    if reduced {
        eprintln!("[motion] reduced (Windows animation effects are off)");
    }
    let watcher = config
        .features
        .gaming_mode
        .then(|| FullscreenWatcher::new(hwnd));
    let gaming = watcher
        .as_ref()
        .and_then(|_| primary_monitor().and_then(|m| fullscreen_reason(hwnd, m)));
    if let Some(reason) = gaming {
        eprintln!("[gaming] on at startup ({reason})");
    }

    let brightness = config
        .features
        .brightness
        .then(|| BrightnessWatcher::new(hwnd));
    let battery = config.features.battery.then(|| BatteryWatcher::new(hwnd));
    let microphone = config
        .features
        .microphone
        .then(|| MicrophoneWatcher::new(hwnd))
        .flatten();
    let media = config
        .features
        .media
        .then(|| MediaWatcher::new(hwnd, gaming.is_some()));

    let mut app = App {
        hwnd,
        renderer,
        island: new_island(&config, reduced),
        dpi,
        last_frame: None,
        animating: false,
        tracking_mouse: false,
        region: None,
        time_scale: 1.0,
        stats: FrameStats::default(),
        gaming: gaming.is_some(),
        _watcher: watcher,
        media,
        song: None,
        shown_text: None,
        shown_artwork: None,
        rest: State::Idle,
        volume_watcher: None,
        volume: None,
        brightness_watcher: brightness,
        brightness: None,
        monitor: config
            .features
            .brightness
            .then(|| MonitorBrightness::new(hwnd)),
        monitor_brightness: None,
        wheel: 0,
        battery_watcher: battery,
        microphone_watcher: microphone,
        recording: None,
        battery: Battery::read(),
        reported: None,
        level: None,
        popup: None,
        level_shown: false,
        shelf: Shelf::default(),
        shelf_icons: HashMap::new(),
        loading_icons: HashSet::new(),
        icon_inbox: Arc::default(),
        dragging_files: false,
        shelf_hovered: None,
        pressed_file: None,
        dragging_out: false,
        timer: None,
        alert: None,
        media_timer: None,
        hovered: None,
        pressed: None,
        tray,
        config,
        reduced_motion: reduced,
    };
    app.watch_volume();
    app.shelf = Shelf::load();
    app.refresh_shelf();
    app.render();
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    let drop_target: IDropTarget = shelf::DropTarget.into();
    // SAFETY: our own window; revoked before the window goes.
    if let Err(error) = unsafe { RegisterDragDrop(hwnd, &drop_target) } {
        eprintln!("[shelf] files can't be dropped: {error}");
    }

    if gaming.is_none() {
        // SAFETY: shows our own window without activating it.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    message_loop();
    // SAFETY: undoes the registration above.
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
    APP.with(|cell| cell.borrow_mut().take());
    Ok(())
}

fn contains(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.right >= inner.right
        && outer.bottom >= inner.bottom
}

fn union(a: &RECT, b: &RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// Whether to draw the glass style: the config asks for it, and Windows'
/// transparency effects are on. Without them the blur would be missing.
fn wants_glass(config: &Config) -> bool {
    config.appearance.style == Style::Glass && transparency_effects()
}

fn transparency_effects() -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: reads one DWORD into a local of that size.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    // On when the value is missing, like Windows.
    result.is_err() || value != 0
}

/// Whether a `WM_SETTINGCHANGE` names this setting.
fn is_setting(lparam: LPARAM, name: &str) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    // SAFETY: for WM_SETTINGCHANGE a non-null lparam is a NUL-terminated
    // string from the sender.
    let text = unsafe { PCWSTR(lparam.0 as *const u16).to_string() };
    text.is_ok_and(|text| text == name)
}

fn message_loop() {
    let mut msg = MSG::default();
    loop {
        let animating = with_app(|app| app.animating).unwrap_or(false);
        if animating {
            // SAFETY: standard non-blocking message pump on this thread.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        return;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            with_app(App::frame);
            if with_app(|app| app.animating).unwrap_or(false) {
                // SAFETY: no handles; returns at the next compositor frame.
                unsafe {
                    DCompositionWaitForCompositorClock(None, FRAME_WAIT_TIMEOUT_MS);
                }
            }
        } else {
            // SAFETY: blocking message pump; 0% CPU until a message arrives.
            unsafe {
                if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Runs `f` on the app unless it is already borrowed (re-entrant message).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut app) => app.as_mut().map(f),
        Err(_) => None,
    })
}

impl App {
    fn set_state(&mut self, state: State) {
        if state == State::Expanded {
            self.prepare_shelf();
        }
        if !self.gaming && self.island.set_state(state, Instant::now()) {
            #[cfg(debug_assertions)]
            eprintln!("[island] → {state:?}");
            self.start_animating();
        }
        self.update_media_timer();
    }

    fn set_pressed(&mut self, pressed: bool) {
        if self.gaming {
            return;
        }
        self.island.set_pressed(pressed, Instant::now());
        self.start_animating();
    }

    fn start_animating(&mut self) {
        if !self.animating {
            self.animating = true;
            self.last_frame = Some(Instant::now());
            self.stats = FrameStats {
                started: Some(Instant::now()),
                ..Default::default()
            };
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |last| (now - last).as_secs_f32())
            .min(MAX_DT);
        self.last_frame = Some(now);
        self.animating = self.island.tick(dt * self.time_scale, now);
        let (artwork, text) = self.island.take_swaps(now);
        if artwork {
            self.upload_artwork();
        }
        if text {
            self.upload_text();
        }
        self.stats.frames += 1;
        self.render();
        #[cfg(debug_assertions)]
        self.print_live_readout(now);
        if !self.animating {
            self.last_frame = None;
            #[cfg(debug_assertions)]
            if let Some(started) = self.stats.started.take() {
                // End the live readout line so it stays as the final values.
                eprintln!();
                let ms = started.elapsed().as_secs_f32() * 1000.0;
                let fps = self.stats.frames as f32 / (ms / 1000.0).max(f32::EPSILON);
                eprintln!(
                    "[anim] settled in {ms:.0} ms, {} frames ({fps:.0} fps)",
                    self.stats.frames
                );
            }
        }
    }

    fn render(&mut self) {
        let frame = self.island.frame();
        let song = self.song.as_ref();
        let media = View {
            playing: song.is_some_and(|song| song.playing),
            progress: song.and_then(|song| song.progress(now_ticks())),
            controls: song.map(|song| song.controls).unwrap_or_default(),
            hovered: self.hovered,
            pressed: self.pressed,
            level: self.shown_level(),
            microphone: self.recording.is_some(),
            shelf_hovered: self.shelf_hovered,
            shelf_drop: self.dragging_files,
        };
        if let Err(error) = self.renderer.draw(&frame, &media) {
            // The GPU device was lost or reset: rebuild everything once.
            eprintln!("[render] {error}; recreating renderer");
            self.renderer.detach();
            match Renderer::new(self.hwnd, self.dpi, wants_glass(&self.config)) {
                Ok(renderer) => {
                    self.renderer = renderer;
                    self.upload_artwork();
                    self.upload_text();
                    let _ = self.renderer.draw(&frame, &media);
                }
                Err(error) => eprintln!("[render] recreate failed: {error}"),
            }
        }
        self.update_region(&frame);
    }

    /// Limits hit testing (and clipping) to the island's bounds, so clicks on
    /// the rest of the canvas reach the windows below.
    ///
    /// Changing it is expensive, so while the island moves it only has to be
    /// big enough: it grows at most once, to where the animation is heading.
    /// [`App::hits_island`] covers the difference.
    fn update_region(&mut self, frame: &Frame) {
        let scale = self.dpi as f32 / 96.0;
        let pixels = |(l, t, r, b): (f32, f32, f32, f32), margin: f32| RECT {
            left: ((l - margin) * scale).floor() as i32,
            top: ((t - margin) * scale).floor() as i32,
            right: ((r + margin) * scale).ceil() as i32,
            bottom: ((b + margin) * scale).ceil() as i32,
        };
        // One pixel of room: the region cuts without antialiasing, and right at
        // the edge it would leave it jagged.
        let mut rect = pixels(frame.bounds(), 96.0 / self.dpi as f32);
        if self.animating {
            let fits = self.region.is_some_and(|region| contains(&region, &rect));
            if fits {
                return;
            }
            let target = pixels(self.island.target_bounds(), OVERSHOOT_MARGIN);
            rect = union(&rect, &target);
        }
        if self.region == Some(rect) {
            return;
        }
        self.region = Some(rect);
        let corner = (frame.radius * frame.scale * scale * 2.0).round() as i32 + 2;
        // SAFETY: the system takes ownership of the region on success.
        unsafe {
            let region = CreateRoundRectRgn(
                rect.left,
                rect.top,
                rect.right + 1,
                rect.bottom + 1,
                corner,
                corner,
            );
            SetWindowRgn(self.hwnd, Some(region), false);
        }
    }

    /// Whether a point of the screen is on the island, and not in the extra
    /// room of the region during an animation.
    fn hits_island(&self, lparam: LPARAM) -> bool {
        let mut point = POINT {
            x: i32::from(lparam.0 as i16),
            y: i32::from((lparam.0 >> 16) as i16),
        };
        // SAFETY: converts a local point for our own window.
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut point);
        }
        let scale = self.dpi as f32 / 96.0;
        let (x, y) = (point.x as f32 / scale, point.y as f32 / scale);
        let (left, top, right, bottom) = self.island.frame().bounds();
        (left..=right).contains(&x) && (top..=bottom).contains(&y)
    }

    /// Switches between springs and fades when Windows' animation effects
    /// setting changes (or the debug hotkey flips it).
    fn set_reduced_motion(&mut self, on: bool) {
        if on == self.reduced_motion {
            return;
        }
        self.reduced_motion = on;
        self.island.set_reduced_motion(on);
        self.update_media_timer();
        eprintln!("[motion] {}", if on { "reduced" } else { "full" });
        self.render();
    }

    /// Re-checks for a fullscreen app and hides or shows the island.
    fn check_gaming(&mut self) {
        // A game being restored from the taskbar is still minimized for a
        // moment; showing the island then would flash it over the game. The
        // delayed re-check decides once the window has its real size.
        if foreground_is_minimized() {
            return;
        }
        let reason = primary_monitor().and_then(|m| fullscreen_reason(self.hwnd, m));
        if reason.is_some() == self.gaming {
            return;
        }
        self.gaming = reason.is_some();
        if let Some(media) = &self.media {
            media.set_paused(self.gaming);
        }
        self.level_shown = false;
        self.watch_volume();
        if let Some(reason) = reason {
            eprintln!("[gaming] on ({reason}): hiding");
            // Hide at once: any frame drawn over a game can cost it latency.
            // SAFETY: hides our own window and cancels our own timer.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                let _ = KillTimer(Some(self.hwnd), TIMER_COLLAPSE);
            }
            self.island = new_island(&self.config, self.reduced_motion);
            // A song change may have been cut short.
            self.upload_artwork();
            self.upload_text();
            self.animating = false;
            self.last_frame = None;
            self.tracking_mouse = false;
            self.hovered = None;
            self.pressed = None;
            self.region = None;
            self.update_media_timer();
            self.render();
        } else {
            eprintln!("[gaming] off: showing");
            // The game may have taken the top of the z-order: claim it back.
            // SAFETY: shows our own window without activating it.
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            // Back to the song from before; the media thread corrects it if
            // something changed during the game.
            self.show_media();
        }
    }

    /// Where the island goes without the pointer.
    fn resting_state(&self) -> State {
        if self.alert.is_some() {
            State::Alert
        } else if self.level_shown || self.timer.is_some() {
            self.level_state()
        } else {
            self.rest
        }
    }

    /// The level to draw: a running timer, unless another level is shown
    /// for a moment.
    fn shown_level(&self) -> Option<Level> {
        if self.level_shown {
            self.level
        } else if let Some(reading) = self.alert {
            Some(Level::Timer(reading))
        } else if let Some(timer) = self.timer {
            Some(Level::Timer(timer.read(Instant::now())))
        } else {
            self.level
        }
    }

    fn start_timer(&mut self, timer: Timer) {
        eprintln!("[timer] started {timer:?}");
        self.end_alert();
        self.timer = Some(timer);
        if !self.level_shown {
            let level = self.shown_level().map_or(0.0, |level| level.fraction());
            self.island.set_level(level, false, Instant::now());
        }
        self.on_clock();
        if !self.tracking_mouse && !self.gaming {
            self.set_state(self.resting_state());
        }
    }

    fn stop_timer(&mut self) {
        eprintln!("[timer] stopped");
        // Kept on screen while it fades out.
        self.level = self.shown_level();
        self.timer = None;
        // SAFETY: cancels our own timer; harmless if it isn't set.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CLOCK);
        }
        if !self.tracking_mouse && !self.gaming {
            self.set_state(self.resting_state());
        }
    }

    /// The timer's clock changed, or it ended.
    fn on_clock(&mut self) {
        let Some(timer) = self.timer else {
            return;
        };
        let now = Instant::now();
        if timer.is_over(now) {
            self.timer = None;
            self.on_timer_done(timer.read(now));
            return;
        }
        // SAFETY: one-shot use of a timer on our own window, set again on
        // each tick. A millisecond late, so the clock has already changed.
        unsafe {
            let wait = timer.next_tick(now).as_millis() as u32 + 1;
            SetTimer(Some(self.hwnd), TIMER_CLOCK, wait, None);
        }
        let shown = !self.level_shown
            && self.alert.is_none()
            && matches!(self.island.state(), State::Level | State::Split);
        if shown && let Some(level) = self.shown_level() {
            self.island.set_level(level.fraction(), false, now);
            if !self.animating {
                self.render();
            }
        }
    }

    fn on_timer_done(&mut self, reading: Reading) {
        eprintln!("[timer] done");
        // SAFETY: cancels our own timer; plays a system sound asynchronously.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CLOCK);
            let _ = PlaySoundW(w!("Notification.Reminder"), None, SND_ALIAS | SND_ASYNC);
        }
        self.level = Some(Level::Timer(reading));
        // During a game the sound is enough.
        if self.gaming {
            return;
        }
        self.alert = Some(reading);
        self.level_shown = false;
        // SAFETY: one-shot timer on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_LEVEL);
            SetTimer(Some(self.hwnd), TIMER_ALERT, ALERT_MS, None);
        }
        self.island.set_level(0.0, false, Instant::now());
        self.set_state(State::Alert);
        self.start_animating();
    }

    /// Stops showing that the countdown ended.
    fn end_alert(&mut self) {
        if self.alert.is_none() {
            return;
        }
        self.alert = None;
        // SAFETY: cancels our own timer.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_ALERT);
        }
        self.set_state(self.resting_state());
    }

    /// How a level is shown: next to the song if there is one, or else in the
    /// main pill.
    fn level_state(&self) -> State {
        if self.song.is_some() && self.rest == State::Compact {
            State::Split
        } else {
            State::Level
        }
    }

    /// Follows the volume, except during games.
    fn watch_volume(&mut self) {
        self.volume_watcher = None;
        self.volume = None;
        self.reported = None;
        if !self.gaming && self.config.features.volume {
            match VolumeWatcher::new(self.hwnd) {
                Ok(watcher) => {
                    self.volume = watcher.volume();
                    self.volume_watcher = Some(watcher);
                }
                Err(error) => eprintln!("[volume] not available: {error}"),
            }
        }
        self.hide_windows_popup();
    }

    /// Hides the Windows popup for the volume and the brightness while the
    /// island replaces it.
    fn hide_windows_popup(&mut self) {
        // Drop the old one first: it would bring the popup back.
        self.popup = None;
        let replaced = self.volume_watcher.is_some() || self.brightness.is_some();
        if !self.gaming && replaced && self.config.features.hide_windows_popup {
            self.popup = Popup::new(self.hwnd);
            if self.popup.is_none() {
                eprintln!("[popup] can't hide the Windows popup");
            }
        }
    }

    /// Explorer showed or hid its popup.
    fn on_popup(&mut self, window: HWND, shown: bool) {
        let Some(popup) = &mut self.popup else {
            return;
        };
        // Also asked when it closes, to forget the keys pressed meanwhile.
        let key_pressed = volume_key_pressed();
        if !shown {
            // Ready for the next one, if this one had to be seen.
            popup.hide();
            return;
        }
        popup.on_shown(window);
        if key_pressed && let Some(volume) = self.volume {
            let level = Level::Volume(volume);
            self.report(level, level);
        }
        // SAFETY: one-shot timer on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_POPUP, POPUP_CHECK_MS, None);
        }
    }

    /// Decides what the popup that just opened is about. If it is nothing the
    /// island can show, it has to be seen.
    fn check_popup(&mut self) {
        let Some(popup) = &mut self.popup else {
            return;
        };
        if !popup.is_shown() {
            return;
        }
        let report = self
            .reported
            .filter(|report| report.at.elapsed() < POPUP_REPORT);
        #[cfg(debug_assertions)]
        eprintln!("[popup] shown for {:?}", report.map(|report| report.to));
        match report {
            // The keys were pressed, even if the volume was at its limit.
            Some(report) if self.island.state() != State::Expanded => self.show_level(report),
            _ => popup.reveal(),
        }
    }

    /// Another output became the default. Its volume is not a change.
    fn on_volume_device_changed(&mut self) {
        if let Some(watcher) = &mut self.volume_watcher {
            self.volume = watcher.follow_default_output();
        }
    }

    fn on_volume_changed(&mut self, volume: Volume) {
        if self.volume_watcher.is_none() {
            return;
        }
        // Forget the key behind this change: it isn't needed.
        volume_key_pressed();
        let before = self.volume.replace(volume).unwrap_or(volume);
        let report = self.report(Level::Volume(before), Level::Volume(volume));
        // Apps often set the volume or the mute to what it already was. With
        // the popup open, it was a key pressed at the limit.
        if before != volume || self.popup_is_shown() {
            #[cfg(debug_assertions)]
            eprintln!("[volume] {}% muted={}", volume.percent(), volume.muted);
            self.on_level_changed(report);
        }
    }

    /// The brightness was read for the first time, or `changed`.
    fn on_brightness(&mut self, percent: u32, changed: bool) {
        let before = self.brightness.replace(percent).unwrap_or(percent);
        if !changed {
            // There is a built-in screen: its popup can be replaced too.
            if self.popup.is_none() {
                self.hide_windows_popup();
            }
            return;
        }
        let report = self.report(Level::Brightness(before), Level::Brightness(percent));
        #[cfg(debug_assertions)]
        eprintln!("[brightness] {percent}%");
        // Windows also changes it by itself, with the light in the room or to
        // save battery. It opens its popup only for the keys; if that happens
        // right after this, `check_popup` takes care of it.
        if self.popup.is_none() || self.popup_is_shown() {
            self.on_level_changed(report);
        }
    }

    /// The wheel turned over the island: changes the monitor's brightness.
    fn on_wheel(&mut self, delta: i32) {
        // Invisible in the expanded view, so not changed there either.
        if self.gaming || self.island.state() == State::Expanded {
            self.wheel = 0;
            return;
        }
        let Some(monitor) = &mut self.monitor else {
            return;
        };
        // Touchpads send fractions of a notch.
        self.wheel += delta;
        let notches = self.wheel / WHEEL_DELTA as i32;
        self.wheel %= WHEEL_DELTA as i32;
        if notches != 0 {
            monitor.step(notches);
        }
    }

    /// The monitor's brightness, as the wheel just set it.
    fn on_monitor_brightness(&mut self, percent: u32) {
        let before = self.monitor_brightness.replace(percent).unwrap_or(percent);
        if self.gaming || self.island.state() == State::Expanded {
            return;
        }
        let report = self.report(Level::Brightness(before), Level::Brightness(percent));
        #[cfg(debug_assertions)]
        eprintln!("[monitor] {percent}%");
        self.show_level(report);
    }

    /// The power status may have changed.
    fn on_battery(&mut self) {
        // Windows sends some of these messages without asking for them.
        if self.battery_watcher.is_none() {
            return;
        }
        let status = Battery::read();
        let before = std::mem::replace(&mut self.battery, status);
        let (Some(before), Some(battery)) = (before, status) else {
            return;
        };
        if !battery.is_news(&before) {
            return;
        }
        eprintln!("[battery] {}% plugged={}", battery.percent, battery.plugged);
        // In the expanded view the pointer is busy with the song, and Windows
        // gives its own low battery warning.
        if !self.gaming && self.island.state() != State::Expanded {
            self.show_level(Report {
                from: Level::Battery(before),
                to: Level::Battery(battery),
                at: Instant::now(),
            });
        }
    }

    /// An app started or stopped recording.
    fn on_microphone(&mut self) {
        let Some(watcher) = &self.microphone_watcher else {
            return;
        };
        let app = watcher.app();
        let started = self.recording.is_none() && app.is_some();
        self.recording.clone_from(&app);
        if let Some(app) = app
            && started
            && !self.gaming
            && self.island.state() != State::Expanded
        {
            self.renderer.set_notice(format!("Microphone · {app}"));
            self.show_level(Report {
                from: Level::Microphone,
                to: Level::Microphone,
                at: Instant::now(),
            });
        } else if !self.animating {
            // Only the dot changed.
            self.render();
        }
    }

    fn popup_is_shown(&self) -> bool {
        self.popup.as_ref().is_some_and(Popup::is_shown)
    }

    /// Remembers a change, for the popup that may come after it.
    fn report(&mut self, from: Level, to: Level) -> Report {
        let report = Report {
            from,
            to,
            at: Instant::now(),
        };
        self.reported = Some(report);
        report
    }

    fn on_level_changed(&mut self, report: Report) {
        if self.gaming {
            return;
        }
        if self.island.state() != State::Expanded {
            self.show_level(report);
        } else if self.popup_is_shown()
            && let Some(popup) = &mut self.popup
        {
            // The expanded view is in use: leave it alone.
            popup.reveal();
        }
    }

    /// Shows a level for a moment. The newest one replaces the previous.
    fn show_level(&mut self, report: Report) {
        let own = matches!(report.to, Level::Battery(_) | Level::Microphone);
        // Windows has no popup for these: an open one is about something
        // else.
        if !own && let Some(popup) = &mut self.popup {
            popup.hide();
        }
        let now = Instant::now();
        let continues = self.level_shown && self.level.is_some_and(|l| l.is_same_kind(&report.to));
        if !continues {
            self.island.set_level(report.from.fraction(), false, now);
        }
        self.island.set_level(report.to.fraction(), true, now);
        self.level = Some(report.to);
        self.level_shown = true;
        // SAFETY: one-shot timer on our own window; each change restarts it.
        unsafe {
            let shown_ms = if own { BATTERY_MS } else { LEVEL_MS };
            SetTimer(Some(self.hwnd), TIMER_LEVEL, shown_ms, None);
        }
        self.set_state(self.level_state());
        self.start_animating();
    }

    fn on_level_over(&mut self) {
        self.level_shown = false;
        if matches!(self.island.state(), State::Level | State::Split) {
            let next = if self.tracking_mouse && self.timer.is_none() {
                State::Compact
            } else {
                self.resting_state()
            };
            // Back to the timer's bar from the level's.
            if let Some(level) = self.shown_level()
                && self.timer.is_some()
            {
                self.island
                    .set_level(level.fraction(), true, Instant::now());
            }
            self.set_state(next);
        }
    }

    /// The song, or whether it is playing, changed.
    fn on_media_changed(&mut self) {
        let song = self.media.as_ref().and_then(MediaWatcher::now_playing);
        if let (Some(new), Some(current)) = (&song, &self.song)
            && new.is_same_song(current)
        {
            // At most the position or the buttons changed.
            self.song = song;
            self.update_media_timer();
            if !self.animating && self.island.state() == State::Expanded {
                self.render();
            }
            return;
        }
        match &song {
            Some(song) if song.artwork.is_some() => eprintln!("[media] {song} (with artwork)"),
            Some(song) => eprintln!("[media] {song}"),
            None => eprintln!("[media] nothing"),
        }
        // SAFETY: one-shot timer on our own window; harmless if it isn't set.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_LINGER);
        }
        let playing = song.as_ref().is_some_and(|song| song.playing);
        if playing {
            self.rest = State::Compact;
        } else {
            let delay = if song.is_some() {
                PAUSED_LINGER_MS
            } else {
                CLOSED_LINGER_MS
            };
            // SAFETY: as above.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_LINGER, delay, None);
            }
        }
        match (song, &mut self.song) {
            (None, Some(old)) => old.playing = false,
            (song, current) => *current = song,
        }
        self.change_song();
        self.show_media();
    }

    /// Nothing has played for a while: shrink, and forget a closed player.
    fn on_linger_over(&mut self) {
        self.rest = State::Idle;
        if self
            .media
            .as_ref()
            .and_then(MediaWatcher::now_playing)
            .is_none()
        {
            self.song = None;
            self.change_song();
        }
        self.show_media();
    }

    /// Moves the view from the song it shows to `song`. The artwork and the
    /// text change separately, because they often arrive separately.
    fn change_song(&mut self) {
        let now = Instant::now();
        let artwork = self.song.as_ref().and_then(|song| song.artwork.as_ref());
        let same_artwork = artwork == self.shown_artwork.as_ref();
        let ready = artwork.is_some();
        let same_text = self.song_text() == self.shown_text;

        if self.gaming || !self.island.shows_content() {
            // Nobody sees it: no need to animate.
            self.island.finish_swaps();
            self.upload_artwork();
            self.upload_text();
            return;
        }
        if same_artwork {
            self.island.keep_artwork(now);
        } else {
            self.island.change_artwork(ready, now);
        }
        if same_text {
            self.island.keep_text(now);
        } else {
            self.island.change_text(now);
        }
        // Without a song the player may leave the expanded view.
        self.update_layout();
        self.start_animating();
    }

    /// Title and artist of the current song.
    fn song_text(&self) -> Option<(String, String)> {
        let song = self.song.as_ref()?;
        Some((song.title.clone(), song.artist.clone()))
    }

    fn upload_artwork(&mut self) {
        self.shown_artwork = self.song.as_ref().and_then(|song| song.artwork.clone());
        if let Err(error) = self.renderer.set_artwork(self.shown_artwork.as_deref()) {
            eprintln!("[render] artwork: {error}");
        }
    }

    fn upload_text(&mut self) {
        self.shown_text = self.song_text();
        let text = self.shown_text.as_ref();
        if let Err(error) = self
            .renderer
            .set_text(text.map(|(title, artist)| (title.as_str(), artist.as_str())))
        {
            eprintln!("[render] text: {error}");
        }
    }

    /// Brings the island in line with `song` and `rest`.
    fn show_media(&mut self) {
        if self.gaming {
            return;
        }
        let playing = self.song.as_ref().is_some_and(|song| song.playing);
        if self.island.set_playing(playing, Instant::now()) {
            self.start_animating();
        }
        // The pointer decides while it is over the island.
        if !self.tracking_mouse {
            self.set_state(self.resting_state());
        }
        self.update_media_timer();
        if !self.animating {
            self.render();
        }
    }

    /// Runs the timer only while the waveform or the progress bar is visible
    /// and moving.
    fn update_media_timer(&mut self) {
        let progressing = self.island.state() == State::Expanded
            && self
                .song
                .as_ref()
                .is_some_and(|song| song.playing && song.timeline.is_some());
        let wanted = if self.gaming {
            None
        } else if self.island.wave_is_moving() {
            Some(WAVE_FRAME_MS)
        } else if progressing {
            Some(PROGRESS_FRAME_MS)
        } else {
            None
        };
        if wanted == self.media_timer {
            return;
        }
        self.media_timer = wanted;
        // SAFETY: timer on our own window.
        unsafe {
            if let Some(interval) = wanted {
                SetTimer(Some(self.hwnd), TIMER_MEDIA, interval, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_MEDIA);
            }
        }
    }

    fn on_media_timer(&mut self) {
        // The frame loop already draws everything while springs animate.
        if !self.animating && self.media_timer.is_some() {
            self.island.advance_wave(Instant::now());
            self.render();
        }
    }

    /// The expanded view's button at a mouse message's position.
    /// Before the expanded view shows: forgets files deleted meanwhile.
    fn prepare_shelf(&mut self) {
        if self.shelf.forget_missing() {
            self.refresh_shelf();
        }
    }

    /// Gives the renderer the shelf as it is now, and starts loading the
    /// icons it doesn't have yet.
    fn refresh_shelf(&mut self) {
        let files = self.shelf.files();
        self.shelf_icons.retain(|file, _| files.contains(file));
        let missing: Vec<PathBuf> = files
            .iter()
            .filter(|file| {
                !self.shelf_icons.contains_key(*file) && !self.loading_icons.contains(*file)
            })
            .cloned()
            .collect();
        if !missing.is_empty() {
            self.loading_icons.extend(missing.iter().cloned());
            load_icons(self.hwnd, missing, Arc::clone(&self.icon_inbox));
        }
        let tiles: Vec<_> = files
            .iter()
            .map(|file| {
                let icon = self.shelf_icons.get(file).and_then(Option::as_ref);
                (display_name(file), icon)
            })
            .collect();
        if let Err(error) = self.renderer.set_shelf(&tiles) {
            eprintln!("[shelf] {error}");
        }
        self.shelf_hovered = None;
        if !self.update_layout() && !self.animating {
            self.render();
        }
    }

    /// What the expanded view shows now.
    fn layout(&self) -> Layout {
        let expanded = &self.config.expanded;
        let player = !(expanded.hide_idle_player && self.song.is_none());
        let shelf = !self.shelf.is_empty() || self.dragging_files;
        Layout::new(&expanded.widgets, player, shelf)
    }

    /// Brings the expanded view in line with [`App::layout`]. Returns whether
    /// it animates.
    fn update_layout(&mut self) -> bool {
        let animates = self.island.set_layout(self.layout(), Instant::now());
        if animates {
            self.start_animating();
        }
        animates
    }

    /// Files can be dropped on the island.
    fn accepts_files(&self) -> bool {
        self.config.expanded.widgets.contains(&Widget::Shelf)
    }

    /// Icons loaded on their thread arrived.
    fn on_shelf_icons(&mut self) {
        let icons = self
            .icon_inbox
            .lock()
            .map(|mut inbox| std::mem::take(&mut *inbox))
            .unwrap_or_default();
        for (file, icon) in icons {
            self.loading_icons.remove(&file);
            self.shelf_icons.insert(file, icon);
        }
        self.refresh_shelf();
    }

    /// Files started or stopped being dragged over the island.
    fn on_drag_files(&mut self, on: bool) {
        if on == self.dragging_files || (on && !self.accepts_files()) {
            return;
        }
        self.dragging_files = on;
        if on {
            self.set_state(State::Expanded);
        }
        self.update_layout();
        if !on && !self.tracking_mouse {
            self.set_state(self.resting_state());
        }
        if !self.animating {
            self.render();
        }
    }

    fn on_files_dropped(&mut self, files: &[PathBuf]) {
        self.dragging_files = false;
        if !files.is_empty() {
            let dropped = self.shelf.add(files);
            eprintln!("[shelf] added {}, {dropped} old ones went", files.len());
            self.refresh_shelf();
        }
        // The pointer is over the island, but Windows doesn't say so after a
        // drop: it shrinks unless the pointer moves on it.
        // SAFETY: one-shot timer on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_COLLAPSE, DROP_LINGER_MS, None);
        }
    }

    /// The shelf's file at a mouse message's position.
    fn file_at(&self, lparam: LPARAM) -> Option<usize> {
        if self.island.state() != State::Expanded {
            return None;
        }
        let scale = self.dpi as f32 / 96.0;
        let x = f32::from(lparam.0 as i16) / scale;
        let y = f32::from((lparam.0 >> 16) as i16) / scale;
        ShelfRow::at(x, y, &self.island.frame(), self.shelf.files().len())
    }

    /// The file to drag out, once the pointer moved far enough with a file
    /// pressed.
    fn file_to_drag(&mut self, lparam: LPARAM) -> Option<PathBuf> {
        let (file, start) = self.pressed_file?;
        let point = |l: LPARAM| (i32::from(l.0 as i16), i32::from((l.0 >> 16) as i16));
        let ((x0, y0), (x, y)) = (point(start), point(lparam));
        // SAFETY: plain queries.
        let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
        if (x - x0).abs() <= dx && (y - y0).abs() <= dy {
            return None;
        }
        self.pressed_file = None;
        self.dragging_out = true;
        self.shelf.files().get(file).cloned()
    }

    /// A file dragged out of the shelf was dropped, or the drag cancelled.
    fn after_drag_out(&mut self) {
        self.dragging_out = false;
        // The drag kept the mouse: Windows says nothing of where it is now.
        self.tracking_mouse = false;
        self.set_shelf_hovered(None);
        // SAFETY: one-shot timer on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_COLLAPSE, DROP_LINGER_MS, None);
        }
    }

    fn set_shelf_hovered(&mut self, hovered: Option<usize>) {
        if hovered != self.shelf_hovered {
            self.shelf_hovered = hovered;
            if !self.animating {
                self.render();
            }
        }
    }

    fn button_at(&self, lparam: LPARAM) -> Option<Button> {
        if self.island.state() != State::Expanded {
            return None;
        }
        let scale = self.dpi as f32 / 96.0;
        let x = f32::from(lparam.0 as i16) / scale;
        let y = f32::from((lparam.0 >> 16) as i16) / scale;
        Button::at(x, y, &self.island.frame())
    }

    fn set_buttons(&mut self, hovered: Option<Button>, pressed: Option<Button>) {
        if (hovered, pressed) == (self.hovered, self.pressed) {
            return;
        }
        self.hovered = hovered;
        self.pressed = pressed;
        if !self.animating {
            self.render();
        }
    }

    fn click(&self, button: Button) {
        let (Some(media), Some(song)) = (&self.media, &self.song) else {
            return;
        };
        let (enabled, command) = match button {
            Button::Previous => (song.controls.previous, Command::Previous),
            Button::PlayPause => (song.controls.play_pause, Command::PlayPause),
            Button::Next => (song.controls.next, Command::Next),
        };
        if enabled {
            media.send(command);
        }
    }

    /// Resolution, monitor layout, primary monitor or work area changed:
    /// move to the (possibly new) primary monitor.
    fn on_display_changed(&mut self) {
        if let Some(watcher) = &mut self.brightness_watcher {
            watcher.start();
        }
        place_window(self.hwnd, self.dpi, &self.config.position);
        // Moving onto a monitor with another scale can send WM_DPICHANGED
        // while the app is still borrowed here, which drops it. Check the
        // window's DPI after the move instead.
        // SAFETY: plain query about our own window.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        if dpi != self.dpi {
            eprintln!("[display] DPI {} -> {dpi} after moving", self.dpi);
            self.on_dpi_changed(dpi);
        } else {
            self.region = None;
            self.render();
        }
    }

    /// Windows' transparency effects may have been turned on or off.
    fn on_transparency_changed(&mut self) {
        if self.config.appearance.style != Style::Glass {
            return;
        }
        if let Err(error) = self.renderer.set_glass(wants_glass(&self.config)) {
            eprintln!("[render] can't switch the glass style: {error}");
        }
        self.render();
    }

    fn on_dpi_changed(&mut self, dpi: u32) {
        self.dpi = dpi.max(96);
        place_window(self.hwnd, self.dpi, &self.config.position);
        self.tray.set_dpi(self.dpi);
        if let Err(error) = self.renderer.set_dpi(self.dpi) {
            eprintln!("[render] DPI change failed: {error}");
        }
        self.region = None;
        self.render();
    }

    /// Rewrites one console line with the live spring values while animating,
    /// throttled so printing doesn't cost frames.
    #[cfg(debug_assertions)]
    fn print_live_readout(&mut self, now: Instant) {
        let due = self
            .stats
            .last_readout
            .is_none_or(|last| now - last >= LIVE_READOUT_INTERVAL);
        if due || !self.animating {
            self.stats.last_readout = Some(now);
            // Fixed-width fields overwrite the previous line without escape codes.
            eprint!("\r[live] {}", self.island.debug_readout());
        }
    }

    #[cfg(debug_assertions)]
    fn on_debug_hotkey(&mut self, id: i32) {
        match id {
            HOTKEY_IDLE => self.set_state(State::Idle),
            HOTKEY_COMPACT => self.set_state(State::Compact),
            HOTKEY_EXPANDED => self.set_state(State::Expanded),
            HOTKEY_REDUCED_MOTION => self.set_reduced_motion(!self.reduced_motion),
            HOTKEY_SLOW_MOTION => {
                self.time_scale = if self.time_scale < 1.0 { 1.0 } else { 0.2 };
                eprintln!("[debug] time scale {}", self.time_scale);
            }
            _ => {}
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled = match msg {
        WM_NCHITTEST => {
            let hit = with_app(|app| app.hits_island(lparam)).unwrap_or(true);
            let code = if hit { HTCLIENT as i32 } else { HTTRANSPARENT };
            return LRESULT(code as isize);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let drag = with_app(|app| {
                if !app.tracking_mouse {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: `track` is a valid, initialized struct for our window.
                    app.tracking_mouse = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
                // SAFETY: cancels our own timer; harmless if it isn't set.
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_COLLAPSE);
                }
                if app.island.state() == State::Idle {
                    app.set_state(State::Compact);
                }
                app.set_buttons(app.button_at(lparam), app.pressed);
                app.set_shelf_hovered(app.file_at(lparam));
                app.file_to_drag(lparam)
            });
            // The drag runs a modal loop, so it starts without borrowing the app.
            if let Some(file) = drag.flatten() {
                shelf::drag_out(hwnd, &file);
                with_app(App::after_drag_out);
            }
            Some(())
        }
        WM_MOUSELEAVE => with_app(|app| {
            app.tracking_mouse = false;
            app.set_buttons(None, None);
            app.set_shelf_hovered(None);
            app.pressed_file = None;
            // SAFETY: one-shot timer on our own window.
            unsafe {
                SetTimer(
                    Some(hwnd),
                    TIMER_COLLAPSE,
                    app.config.behavior.collapse_delay_ms,
                    None,
                );
            }
        }),
        WM_TIMER if wparam.0 == TIMER_COLLAPSE => with_app(|app| {
            // SAFETY: cancels our own timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_COLLAPSE);
            }
            app.set_pressed(false);
            app.set_state(app.resting_state());
        }),
        WM_APPBAR if wparam.0 != ABN_FULLSCREENAPP => None,
        WM_APPBAR | WM_GAMING_CHECK => with_app(|app| {
            app.check_gaming();
            // SAFETY: one-shot timer on our own window; restarting it is fine.
            unsafe {
                SetTimer(Some(hwnd), TIMER_GAMING_RECHECK, GAMING_RECHECK_MS, None);
            }
        }),
        WM_TIMER if wparam.0 == TIMER_GAMING_RECHECK => with_app(|app| {
            // SAFETY: cancels our own timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_GAMING_RECHECK);
            }
            app.check_gaming();
        }),
        WM_MEDIA => with_app(App::on_media_changed),
        WM_VOLUME => with_app(|app| app.on_volume_changed(Volume::from_message(wparam, lparam))),
        WM_VOLUME_DEVICE => with_app(App::on_volume_device_changed),
        WM_MOUSEWHEEL => with_app(|app| app.on_wheel(i32::from((wparam.0 >> 16) as i16))),
        WM_MONITOR_BRIGHTNESS => with_app(|app| app.on_monitor_brightness(wparam.0 as u32)),
        WM_BRIGHTNESS => with_app(|app| app.on_brightness(wparam.0 as u32, lparam.0 != 0)),
        WM_POWERBROADCAST => {
            // SAFETY: posts to our own window. This message is sent, not
            // posted, so the app may be busy right now.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_BATTERY, WPARAM(0), LPARAM(0));
            }
            None
        }
        WM_BATTERY => with_app(App::on_battery),
        WM_MICROPHONE => with_app(App::on_microphone),
        WM_SHELF_ICONS => with_app(App::on_shelf_icons),
        WM_POPUP => with_app(|app| app.on_popup(HWND(wparam.0 as _), lparam.0 != 0)),
        WM_TIMER if wparam.0 == TIMER_POPUP => with_app(|app| {
            // SAFETY: cancels our own timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_POPUP);
            }
            app.check_popup();
        }),
        WM_TIMER if wparam.0 == TIMER_LEVEL => with_app(|app| {
            // SAFETY: cancels our own timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_LEVEL);
            }
            app.on_level_over();
        }),
        WM_TIMER if wparam.0 == TIMER_MEDIA => with_app(App::on_media_timer),
        WM_TIMER if wparam.0 == TIMER_CLOCK => with_app(App::on_clock),
        WM_TIMER if wparam.0 == TIMER_ALERT => with_app(App::end_alert),
        WM_TIMER if wparam.0 == TIMER_LINGER => with_app(|app| {
            // SAFETY: cancels our own timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_LINGER);
            }
            app.on_linger_over();
        }),
        // The menu runs a modal loop, so it is shown without borrowing the app.
        tray::WM_TRAY if tray::opens_menu(lparam) => {
            let timing = with_app(|app| app.timer.is_some()).unwrap_or(false);
            match tray::show_menu(hwnd, timing) {
                Some(tray::Command::Timer(minutes)) => {
                    with_app(|app| app.start_timer(Timer::countdown(minutes, Instant::now())));
                }
                Some(tray::Command::Stopwatch) => {
                    with_app(|app| app.start_timer(Timer::stopwatch(Instant::now())));
                }
                Some(tray::Command::StopTimer) => {
                    with_app(App::stop_timer);
                }
                Some(tray::Command::Settings) => {
                    if let Some(config) = with_app(|app| app.config.clone()) {
                        settings::open(&config);
                    }
                }
                Some(tray::Command::OpenConfig) => tray::open_config(),
                Some(tray::Command::ToggleStartWithWindows) => tray::toggle_start_with_windows(),
                // SAFETY: ends the message loop on this thread.
                Some(tray::Command::Quit) => unsafe { PostQuitMessage(0) },
                None => {}
            }
            Some(())
        }
        WM_LBUTTONDOWN => with_app(|app| {
            if let Some(file) = app.file_at(lparam) {
                app.pressed_file = Some((file, lparam));
                return;
            }
            match app.button_at(lparam) {
                Some(button) => app.set_buttons(app.hovered, Some(button)),
                None => app.set_pressed(true),
            }
        }),
        // The menu runs a modal loop, so it is shown without borrowing the app.
        WM_RBUTTONUP => {
            if let Some(file) = with_app(|app| app.file_at(lparam)).flatten()
                && let Some(command) = shelf::show_menu(hwnd)
            {
                with_app(|app| app.on_file_command(file, command));
            }
            Some(())
        }
        WM_LBUTTONUP => with_app(|app| {
            if let Some((file, _)) = app.pressed_file.take() {
                // Like a button: releasing elsewhere cancels the click.
                if app.file_at(lparam) == Some(file)
                    && let Some(path) = app.shelf.files().get(file)
                {
                    shelf::open(path);
                }
                return;
            }
            if let Some(button) = app.pressed {
                // Like any button: releasing elsewhere cancels the click.
                if app.button_at(lparam) == Some(button) {
                    app.click(button);
                }
                app.set_buttons(app.hovered, None);
                return;
            }
            app.set_pressed(false);
            if app.alert.is_some() {
                app.end_alert();
                return;
            }
            let next = if app.island.state() == State::Expanded {
                State::Compact
            } else {
                State::Expanded
            };
            app.set_state(next);
        }),
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            if id == HOTKEY_QUIT {
                // SAFETY: ends the message loop on this thread.
                unsafe { PostQuitMessage(0) };
                Some(())
            } else {
                #[cfg(debug_assertions)]
                {
                    with_app(|app| app.on_debug_hotkey(id))
                }
                #[cfg(not(debug_assertions))]
                {
                    None
                }
            }
        }
        // Windows minimizes the island when some settings change, such as
        // transparency effects, and a minimized island is gone for good.
        WM_SIZE if wparam.0 == SIZE_MINIMIZED as usize => {
            eprintln!("[window] minimized by Windows; restoring");
            // SAFETY: plain calls on our own window. A window hidden in
            // gaming mode stays hidden.
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
            }
            Some(())
        }
        // Sent with this text when transparency effects are turned on or off.
        WM_SETTINGCHANGE if is_setting(lparam, "ImmersiveColorSet") => {
            with_app(App::on_transparency_changed)
        }
        WM_SETTINGCHANGE if wparam.0 == SPI_SETCLIENTAREAANIMATION.0 as usize => {
            with_app(|app| app.set_reduced_motion(reduced_motion()))
        }
        WM_DPICHANGED => with_app(|app| app.on_dpi_changed((wparam.0 & 0xFFFF) as u32)),
        // The primary monitor changing always changes the work area too.
        WM_DISPLAYCHANGE => with_app(App::on_display_changed),
        WM_SETTINGCHANGE if wparam.0 == SPI_SETWORKAREA.0 as usize => {
            with_app(App::on_display_changed)
        }
        WM_DESTROY => {
            // SAFETY: ends the message loop on this thread.
            unsafe { PostQuitMessage(0) };
            Some(())
        }
        msg if tray::is_taskbar_created(msg) => with_app(|app| {
            app.tray.add();
            // Explorer restarted: its popup is a new window in a new process.
            app.hide_windows_popup();
        }),
        _ => None,
    };
    if handled.is_some() {
        LRESULT(0)
    } else {
        // SAFETY: default handling with the arguments we were given.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

fn create_window() -> Result<HWND> {
    // SAFETY: registers a class whose window procedure lives for the whole
    // program, then creates a window of that class on this thread.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("FloatingIsland");
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            class_name,
            w!("Floating Island"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

/// Hovering a taskbar preview makes Windows turn every other window to glass
/// (Peek). Keeps the island on screen meanwhile.
fn stay_visible_in_peek(hwnd: HWND) {
    let exclude = BOOL(1);
    // SAFETY: sets one BOOL attribute on our own window.
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_EXCLUDED_FROM_PEEK,
            (&raw const exclude).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    if let Err(error) = result {
        eprintln!("[window] could not opt out of Peek: {error}");
    }
}

/// The primary monitor's rectangle in physical pixels.
fn primary_monitor() -> Option<RECT> {
    // SAFETY: plain monitor queries.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some(info.rcMonitor)
    }
}

/// A fresh island in Idle with the springs chosen in the config.
fn new_island(config: &Config, reduced_motion: bool) -> Island {
    let mut island = Island::new(
        config.animation.expand.spring(),
        config.animation.collapse.spring(),
    );
    island.set_reduced_motion(reduced_motion);
    island
}

/// Places the canvas at the top center of the primary monitor, moved by the
/// configured offset (in DIPs).
fn place_window(hwnd: HWND, dpi: u32, offset: &Position) {
    let Some(monitor) = primary_monitor() else {
        return;
    };
    let r = window_rect(monitor, dpi, offset);
    // SAFETY: moves our own window.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
}

/// Where the canvas goes on `monitor` (physical pixels) at `dpi`.
fn window_rect(monitor: RECT, dpi: u32, offset: &Position) -> RECT {
    let (w, h) = canvas_pixels(dpi as f32);
    let (w, h) = (w as i32, h as i32);
    let scale = dpi as f32 / 96.0;
    let left = monitor.left
        + (monitor.right - monitor.left - w) / 2
        + (offset.offset_x * scale).round() as i32;
    let top = monitor.top + (offset.offset_y * scale).round() as i32;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

fn register_hotkeys(hwnd: HWND) {
    let mods: HOT_KEY_MODIFIERS = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    #[allow(unused_mut)]
    let mut keys = vec![(HOTKEY_QUIT, 'Q')];
    #[cfg(debug_assertions)]
    keys.extend([
        (HOTKEY_IDLE, '1'),
        (HOTKEY_COMPACT, '2'),
        (HOTKEY_EXPANDED, '3'),
        (HOTKEY_SLOW_MOTION, 'S'),
        (HOTKEY_REDUCED_MOTION, 'M'),
    ]);
    for (id, key) in keys {
        // SAFETY: registers a hotkey for our own window.
        if unsafe { RegisterHotKey(Some(hwnd), id, mods, key as u32) }.is_err() {
            eprintln!("[hotkey] Ctrl+Alt+{key} is taken by another app");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    fn size(r: RECT) -> (i32, i32) {
        (r.right - r.left, r.bottom - r.top)
    }

    #[test]
    fn centered_at_the_top_at_every_scale() {
        for (dpi, expected) in [(96, (460, 300)), (120, (575, 375)), (144, (690, 450))] {
            let r = window_rect(FULL_HD, dpi, &Position::default());
            assert_eq!(size(r), expected, "dpi {dpi}");
            assert_eq!(r.top, 0);
            // Same gap on both sides (within a pixel of rounding).
            assert!((r.left - (1920 - r.right)).abs() <= 1, "dpi {dpi}: {r:?}");
        }
    }

    #[test]
    fn offset_scales_with_dpi() {
        let offset = Position {
            offset_x: -100.0,
            offset_y: 20.0,
        };
        let at_96 = window_rect(FULL_HD, 96, &offset);
        let at_144 = window_rect(FULL_HD, 144, &offset);
        let centered_144 = window_rect(FULL_HD, 144, &Position::default());
        assert_eq!(at_96.top, 20);
        assert_eq!(at_144.top, 30);
        assert_eq!(at_144.left, centered_144.left - 150);
    }

    #[test]
    fn follows_a_monitor_that_is_not_at_the_origin() {
        // A 4K monitor whose rectangle doesn't start at (0, 0).
        let monitor = RECT {
            left: 1920,
            top: -200,
            right: 1920 + 3840,
            bottom: -200 + 2160,
        };
        let r = window_rect(monitor, 192, &Position::default());
        assert_eq!(size(r), (920, 600));
        assert_eq!(r.top, -200);
        assert_eq!(r.left, 1920 + (3840 - 920) / 2);
    }
}
