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

## Later (post v1)

- Notifications (needs package identity / MSIX)
- [x] Glass style option (instead of Acrylic or Mica, which turn solid on a window that never has focus)
- Multi-monitor support
- Timers, calendar, call indicators
