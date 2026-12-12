# Floating Island

A lightweight, Apple-style "Dynamic Island" for Windows 11, written in Rust.

It sits at the top center of the screen, expands on hover and click with fluid
spring animations, and gets out of the way when you play: it hides
automatically in fullscreen games so it never costs you frames.

> **Status:** M1, animation prototype. See the [roadmap](ROADMAP.md).

## Goals

- **Low impact.** 0% CPU at idle, no render loop unless something is animating,
  and auto-hide in fullscreen apps and games. The RAM budget is relaxed
  (under 500 MB is fine, never over 1 GB), but CPU and GPU time are what we
  optimize.
- **Apple-quality motion.** Interruptible spring physics, continuous
  (squircle) corners, staggered content transitions and a "gooey" split
  effect.
- **Native.** Rust + Win32/WinRT through `windows-rs`, with DirectComposition
  and Direct2D. No web view and no .NET runtime.

## v1 features

- Media: album art, playback controls and a simple waveform
- Volume and brightness (replaces the Windows OSD)
- Battery
- Gaming mode (auto-hide in fullscreen)

## Documentation

| Document | What it covers |
|---|---|
| [ROADMAP.md](ROADMAP.md) | Milestones and their exit criteria |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Stack, performance rules and module layout |
| [docs/ANIMATION.md](docs/ANIMATION.md) | How we reproduce Apple's motion |
| [docs/DECISIONS.md](docs/DECISIONS.md) | Log of project decisions |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Branches, commits and pull requests |

## Requirements

- Windows 11 (build 22000 or later)
- Rust stable, MSVC toolchain (`x86_64-pc-windows-msvc`)

## Running

```bash
cargo run
```

Debug builds open a console with logs and enable the debug hotkeys described
in [docs/ANIMATION.md](docs/ANIMATION.md#debug-controls-debug-builds).
The island adds a pill icon to the notification area (Windows 11 puts new
icons under the "Show hidden icons" arrow; drag it to the taskbar to keep it
visible). Click it for **Open config**, **Start with Windows** and **Quit**.
**Ctrl+Alt+Q** also quits.

**Start with Windows** is off by default. It adds the island to the per-user
`Run` registry key, so it also shows up in Windows' Startup apps page
(Settings > Apps > Startup, or Task Manager), and the menu's tick follows
what you set there.

## Configuration

On first run the island creates `%APPDATA%\FloatingIsland\config.toml` with
every option, its default and a comment explaining it (see
[src/config/default.toml](src/config/default.toml)):

| Section | Key | Default | What it does |
|---|---|---|---|
| `position` | `offset_x`, `offset_y` | `0`, `0` | Moves the island from the top center, in DIPs |
| `animation` | `expand`, `collapse` | `"snappy"`, `"smooth"` | Spring preset: `smooth`, `snappy` or `bouncy` |
| `behavior` | `collapse_delay_ms` | `250` | Wait before collapsing after the pointer leaves |
| `features` | `gaming_mode` | `true` | Hide in fullscreen apps and games |
| `features` | `media` | `true` | Follow what is playing in Spotify, browsers and other media apps |

**Open config** in the tray menu opens the file in the app registered for
`.toml` files, or in Notepad. Changes apply on the next start. Missing keys keep their default. If the file
has a mistake (a misspelled key, an unknown preset, a wrong type), the island
logs where it is and runs with the defaults, without changing the file. To use
another file, set `FLOATING_ISLAND_CONFIG` to its path.
