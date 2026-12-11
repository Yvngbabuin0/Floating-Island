# Roadmap

Each milestone has exit criteria. A milestone is done when all of them are met
and merged into `develop`.

## M0 — Project setup

- [x] Choose stack ([ARCHITECTURE.md](docs/ARCHITECTURE.md))
- [x] Define the animation approach ([ANIMATION.md](docs/ANIMATION.md))
- [x] Contribution workflow: branches, PR template, issue templates, labels
- [ ] Branch protection on `main` and `develop`, and `develop` as the default branch (repo owner, in GitHub settings)
- [ ] Cargo project skeleton with the module layout
- [ ] CI on `windows-latest`: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo build --release`, `cargo test`

**Exit:** an empty app builds in CI on every PR.

## M1 — Animation prototype

Only the pill and its motion. No real data.

- [ ] Topmost, non-activating Win32 window, top center of the primary monitor, Per-Monitor DPI V2
- [ ] DirectComposition + Direct2D pipeline
- [ ] Squircle geometry with continuous corners
- [ ] Spring engine with the `smooth`, `snappy` and `bouncy` presets
- [ ] Frame loop paced by `DCompositionWaitForCompositorClock` that stops when springs settle
- [ ] State machine with placeholder states: Idle → Compact → Expanded
- [ ] Hover expands, click expands fully, leaving collapses; interruptions keep velocity
- [ ] Shape-based hit testing (clicks outside the shape pass through)
- [ ] Debug hotkeys to trigger states and a live readout of spring values for tuning
- [ ] Tuned values recorded in ANIMATION.md

**Exit:** transitions look right by eye at 60 Hz and 144 Hz; 0% CPU when idle.

## M2 — Core shell

- [ ] Gaming mode: auto-hide in fullscreen / Direct3D exclusive apps
- [ ] Tray icon with Quit and Open config
- [ ] TOML config (position offset, presets, feature toggles)
- [ ] Start with Windows (optional)
- [ ] Reduced motion support
- [ ] Monitor changes: resolution, DPI and primary monitor changes

**Exit:** runs all day without noticeable CPU use; never visible over a fullscreen game.

## M3 — Media

- [ ] Media session listener (`GlobalSystemMediaTransportControlsSessionManager`)
- [ ] Compact view: album art + animated waveform
- [ ] Expanded view: title, artist, play/pause, previous, next, progress
- [ ] Content transitions: staggered fade, scale and blur

**Exit:** works with Spotify, browsers and the Windows media player.

## M4 — Volume and brightness

- [ ] Core Audio volume callback; island shows level on change
- [ ] Brightness via WMI (laptops); DDC/CI for external monitors (stretch)
- [ ] Suppress the native Windows OSD

**Exit:** changing volume or brightness shows the island instead of the Windows OSD.

## M5 — Battery and split view

- [ ] Battery level and charging events
- [ ] "Gooey" split into two bubbles when two activities are active
- [ ] Activity priority rules (which one stays in the main bubble)

**Exit:** music + charging show as two bubbles with a smooth split and merge.

## M6 — v1.0 release

- [ ] Performance pass against the budgets in ARCHITECTURE.md
- [ ] Installer and versioning scheme (to be decided)
- [ ] User-facing README with screenshots

## Later (post v1)

- Notifications (needs package identity / MSIX)
- Acrylic or Mica style option
- Multi-monitor support
- Timers, calendar, call indicators
