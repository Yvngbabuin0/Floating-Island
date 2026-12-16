# Roadmap

Each milestone has exit criteria. A milestone is done when all of them are met
and merged into `develop`.

## M0 — Project setup ✅

- [x] Choose stack ([ARCHITECTURE.md](docs/ARCHITECTURE.md))
- [x] Define the animation approach ([ANIMATION.md](docs/ANIMATION.md))
- [x] Contribution workflow: branches, PR template, issue templates, labels
- [x] Branch protection on `main` and `develop` (PR + passing CI required), `develop` as the default branch
- [x] Cargo project skeleton with the module layout
- [x] CI on `windows-latest`: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo build --release`, `cargo test`

**Exit:** an empty app builds in CI on every PR.

## M1 — Animation prototype ✅

Only the pill and its motion. No real data.

- [x] Topmost, non-activating Win32 window, top center of the primary monitor, Per-Monitor DPI V2
- [x] DirectComposition + Direct2D pipeline
- [x] Squircle geometry with continuous corners
- [x] Spring engine with the `smooth`, `snappy` and `bouncy` presets
- [x] Frame loop paced by `DCompositionWaitForCompositorClock` that stops when springs settle
- [x] State machine with placeholder states: Idle → Compact → Expanded
- [x] Hover expands, click expands fully, leaving collapses; interruptions keep velocity
- [x] Shape-based hit testing (clicks outside the shape pass through)
- [x] Debug hotkeys to trigger states and a live readout of spring values for tuning
- [x] Tuned values recorded in ANIMATION.md

**Exit:** transitions look right by eye at 60 Hz and 144 Hz; 0% CPU when idle.

## M2 — Core shell

- [x] Gaming mode: auto-hide in fullscreen / Direct3D exclusive apps
- [x] Tray icon with Quit and Open config
- [x] TOML config (position offset, presets, feature toggles)
- [x] Start with Windows (optional)
- [x] Reduced motion support
- [x] Monitor changes: resolution, DPI and primary monitor changes

**Exit:** runs all day without noticeable CPU use; never visible over a fullscreen game.

## M3 — Media

- [x] Media session listener (`GlobalSystemMediaTransportControlsSessionManager`)
- [x] Compact view: album art + animated waveform
- [x] Expanded view: title, artist, play/pause, previous, next, progress
- [x] Content transitions: staggered fade, scale and blur

**Exit:** works with Spotify, browsers and the Windows media player.

## M4 — Volume and brightness

- [x] Core Audio volume callback; island shows level on change
- [x] Brightness via WMI (laptops)
- [x] Brightness of external monitors via DDC/CI (stretch)
- [x] Suppress the native Windows OSD

**Exit:** changing volume or brightness shows the island instead of the Windows OSD.

## M5 — Battery and split view

- [x] Battery level and charging events
- [x] "Gooey" split into two bubbles when two activities are active
- [x] Activity priority rules (which one stays in the main bubble)

**Exit:** music + charging show as two bubbles with a smooth split and merge.

## M6 — v1.0 release

- [x] Performance pass against the budgets in ARCHITECTURE.md
- [x] Installer and versioning scheme
- [x] User-facing README with screenshots

## M7 — 0.2.0 release

- [x] Glass style option (instead of Acrylic or Mica, which turn solid on a window that never has focus)
- [x] Brightness of external monitors with the mouse wheel
- [x] Renderer polish: DPI changes, glass under the CPU budget, transparency changes
- [ ] A full day of normal use (music, games, volume, brightness) without problems
- [ ] Publish 0.2.0 with its installer

**Exit:** 0.2.0 is on GitHub Releases, and its installer works on a clean PC.

## M8 — More live activities

- [x] Timer and stopwatch, started from the tray menu; the time shows in the
      pill or in the bubble, and the island grows and plays a sound when a
      timer ends
- [x] Microphone in use, with the app using it
- Camera in use: dropped. Windows has no documented way to tell, and since
  26H2 it no longer writes the registry entries that used to say
- [ ] Bluetooth headphones: connected, and their battery when Windows knows it

**Exit:** each activity shows in compact, expanded and split views, and the
priority rules decide which one gets the main bubble.

## M9 — File shelf

- [x] Drop files on the island to keep them on a shelf
- [x] Drag them out again into any app
- [x] Quick actions: open, show in folder, copy the path
- [x] Share with Windows' share window
- [x] The shelf survives a restart

**Exit:** files dragged from Explorer onto the island can be dropped into
another app later, and the shelf never holds the files themselves, only links.

## M10 — Choose your widgets

- [x] Choose which widgets show in the expanded view, and their order, and
      leave the player out while nothing plays
- [x] A small settings window instead of editing the TOML file by hand

**Exit:** every option in the config file can be changed from the window.

## Later

- Notifications (needs package identity / MSIX). Replying from the island
  isn't possible: Windows lets apps read notifications, not use their buttons.
- Multi-monitor support
- Calendar (also needs package identity) and call indicators
- Clipboard history and an app launcher, if Windows' own (Win+V, search)
  turn out not to be enough
