# Architecture

## Stack

| Layer | Choice | Why |
|---|---|---|
| Language | Rust, `x86_64-pc-windows-msvc` | Native speed, no garbage collector (no CPU spikes), memory safety. |
| OS bindings | [`windows-rs`](https://github.com/microsoft/windows-rs) | Microsoft's official crate. Direct access to Win32 and WinRT. |
| Window | Plain Win32 | Full control over window styles. No framework overhead. |
| Composition | Windows.UI.Composition | The DWM composites our visuals, and can blur what is behind them for the glass style. Paced by the compositor clock. |
| Drawing | Direct2D + DirectWrite | GPU-accelerated vector shapes, effects (blur, color matrix) and sharp text. |
| Animation | Our own spring engine (`anim/`) | Interruptible, velocity-preserving springs. See [ANIMATION.md](ANIMATION.md). |
| Config | TOML (`serde` + `toml`) | Lightweight and editable by hand. |
| Minimum OS | Windows 11 (build 22000+) | Gives us `DCompositionWaitForCompositorClock`, native rounded corners and system backdrops. |

### Rejected options

| Option | Reason |
|---|---|
| Electron | Chromium per process, high idle CPU and GPU cost. |
| Tauri | Runs on WebView2 (Edge processes). The web render loop is hard to make truly idle. |
| WinUI 3 / WPF | .NET runtime and GC pauses; slower startup. |
| C++ / C++/WinRT | Same performance as Rust. We chose Rust for memory safety and tooling. |

## Window setup

- Extended styles: `WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP`.
  - `TOOLWINDOW`: no taskbar button and no Alt+Tab entry.
  - `NOACTIVATE`: clicking the island never steals focus from the game or app.
  - `NOREDIRECTIONBITMAP`: Windows.UI.Composition owns the window content.
- `DWMWA_EXCLUDED_FROM_PEEK`: the island stays on screen while a taskbar
  preview turns the other windows to glass.
- Placement: top center of the **primary monitor**, DPI-aware (Per-Monitor V2).
- Input: hit testing follows the island's current shape. Clicks outside the
  shape pass through to the window below.

## Interaction

| Input | Result |
|---|---|
| Hover | Expands to the compact preview of the active activity |
| Click | Expands to the full view with controls |
| Click on a control | Previous, play/pause or next. Releasing elsewhere cancels it |
| Mouse leaves / click outside | Collapses back |

## Performance rules

These rules are requirements, not suggestions. A PR that breaks them needs a
written justification.

1. **Event driven.** With nothing to do, the main thread blocks in
   `GetMessage`. There is no render loop.
2. **Render only while animating.** A frame loop runs only while at least one
   spring is in motion, paced by `DCompositionWaitForCompositorClock`. It stops
   as soon as every spring settles. The media waveform uses a 30 fps timer
   instead, only while it is visible and something is playing.
3. **No polling.** Use OS callbacks (Core Audio, media sessions, power
   notifications). If polling cannot be avoided, run it at 1 Hz or slower and
   pause it in gaming mode.
4. **Gaming mode.** When the foreground window covers the whole monitor, or
   `SHQueryUserNotificationState` reports fullscreen or Direct3D, the island
   hides and stops listening for non-essential events. A topmost window over a
   borderless game can break independent flip and add latency.
5. **Budgets.**

   | Metric | Target |
   |---|---|
   | CPU at idle | 0% |
   | CPU while animating | under 1% |
   | RAM | under 500 MB (hard limit 1 GB) |
   | Startup | under 200 ms to first frame |

   Measured on 2026-12-12 in release, on a Ryzen 5 5600G at 165 Hz and 100%
   scale, as a share of the whole CPU:

   | Case | Result |
   |---|---|
   | At rest | 0.00% |
   | Music playing, compact | 0.17% |
   | Expanding and collapsing nonstop | 0.7–0.8% |
   | Splitting and merging nonstop | 0.92% |
   | RAM (working set) | 30–72 MB |
   | Startup | 107–145 ms |

## Module layout

```
src/
├── main.rs      // startup and message loop
├── window/      // topmost Win32 window, input and the frame loop
├── render/      // Direct2D: squircle geometry, gooey effect, text
├── anim/        // spring engine, presets, compositor-clock scheduler
├── island/      // state machine: Idle → Compact → Expanded → Split
├── widgets/     // media, volume, brightness, battery, timer, microphone, shelf (each emits events)
├── system/      // fullscreen and gaming-mode detection
└── config/      // TOML configuration
```

### Data flow

```
widgets/ ──events──▶ island/ (state machine) ──target shape──▶ anim/ (springs)
                                                                   │
system/ ──gaming mode on/off──▶ island/                            ▼
                                                     render/ ──▶ Windows.UI.Composition
```

- Widgets only emit events. They never draw or animate.
- The state machine decides the target shape and content.
- The animation engine always moves from the *current* state toward the
  target, so every transition can be interrupted.

## System APIs per feature

| Feature | API |
|---|---|
| Media | `GlobalSystemMediaTransportControlsSessionManager` (WinRT) |
| Volume | Core Audio: `IAudioEndpointVolume` with `IAudioEndpointVolumeCallback` |
| Brightness | WMI `WmiMonitorBrightness` (laptops) / DDC/CI (external monitors) |
| Battery | `RegisterPowerSettingNotification`, `GetSystemPowerStatus` |
| Fullscreen detection | `SHQueryUserNotificationState`, foreground window vs. monitor rect |
| Reduced motion | `SPI_GETCLIENTAREAANIMATION` |
