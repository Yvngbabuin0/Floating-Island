# Floating Island

A lightweight, Apple-style "Dynamic Island" for Windows 11, written in Rust.

![The island expanding to show a song, then splitting in two to show the volume](docs/images/demo.webp)

It sits at the top center of the screen, shows what is playing, and replaces
the Windows volume popup. It uses no CPU at rest and hides while you play in
fullscreen.

## What it shows

| | |
|---|---|
| ![Small island with the album art and a waveform](docs/images/compact.png) | **Music** from Spotify, browsers and other media apps. |
| ![Expanded island with the song, its progress and the playback buttons](docs/images/expanded.png) | **Playback controls**: previous, pause and next, with the progress of the song. |
| ![Island split in two, with the volume in the second bubble](docs/images/split.png) | **Volume**, in its own bubble while music plays. |

Also:

- **Glass style**: a dark tint over a blur of what is behind the island,
  instead of black. Turn it on with `style = "glass"` in the settings.

  ![The expanded island in the glass style, over a colorful background](docs/images/glass.png)

- **Timer and stopwatch**, started from the tray menu. The time shows on
  the island, or in its bubble while music plays. When a timer ends, the
  island grows to say so and plays a sound.
- **File shelf**: drag files onto the island to keep them for later. They
  show in a row under the player: click one to open it, drag it into
  another app, or right-click it to share it, show it in its folder, copy
  its path or remove it. The shelf keeps links, not copies, and up to 6
  files.
- **Microphone**: when an app starts recording, the island says which one,
  then keeps an orange dot while it records.
- **Brightness**: on a laptop, when you press its keys. On a monitor, scroll
  the mouse wheel over the island to change it.
- **Battery**, when you connect or remove the charger, and at 20% and 10%.
- **Gaming mode**: it hides while a fullscreen app or game is in front.

## Install

You need a 64-bit PC with Windows 11.

1. Download `FloatingIsland-<version>-setup.exe` from
   [Releases](https://github.com/Yvngbabuin0/Floating-Island/releases).
2. Run it. It doesn't ask for administrator rights.

The installer isn't signed, so Windows may show a "Windows protected your PC"
warning. To continue, choose **More info** and then **Run anyway**.

To update, run the new installer: it closes the island and keeps your
settings. To uninstall, use Settings > Apps > Installed apps. Your settings
stay in `%APPDATA%\FloatingIsland`; delete that folder to remove them too.

## Use

- **Click** the island to expand it, and click it again or move the pointer
  away to shrink it.
- **Scroll** over the island to change the monitor's brightness.
- **Next to the clock** there is a pill icon, maybe under the "Show
  hidden icons" arrow. Its menu has **Timer** (1 to 60 minutes),
  **Stopwatch**, **Stop timer** while one runs, **Settings…**, **Open config
  file**, **Start with
  Windows** and **Quit**.
- **Click** the island to close the "Time's up" message.
- **Ctrl+Alt+Q** also quits.

## Settings

**Settings…** in the icon's menu opens a window with every option. **Save
and restart** writes them and restarts the island, which takes a moment.

![The settings window](docs/images/settings.png)

The options live in a text file, which **Open config file** opens. After
editing it, quit and open the island again to apply the changes.

| Section | Key | Default | What it does |
|---|---|---|---|
| `position` | `offset_x`, `offset_y` | `0`, `0` | Moves the island from the top center of the main monitor |
| `appearance` | `style` | `"solid"` | `"solid"` (black) or `"glass"`. Glass needs Windows' transparency effects on |
| `animation` | `expand`, `collapse` | `"snappy"`, `"smooth"` | Movement: `"smooth"`, `"snappy"` or `"bouncy"` |
| `behavior` | `collapse_delay_ms` | `250` | Wait before shrinking when the pointer leaves |
| `expanded` | `widgets` | `["player", "shelf"]` | What the expanded view shows, top to bottom. Without `"shelf"`, files can't be dropped |
| `expanded` | `hide_idle_player` | `false` | Leave the player out while nothing plays |
| `features` | `gaming_mode` | `true` | Hide in fullscreen apps and games |
| `features` | `media` | `true` | Show what is playing |
| `features` | `volume` | `true` | Show the volume when it changes |
| `features` | `brightness` | `true` | Show the brightness, and change the monitor's with the wheel |
| `features` | `battery` | `true` | Show battery events |
| `features` | `microphone` | `true` | Say when an app starts recording, and show a dot while it does |
| `features` | `hide_windows_popup` | `true` | Hide the Windows popup for what the island shows instead |

A key you leave out keeps its default. If the file has a mistake, the island
runs with all the defaults and doesn't touch the file.

## Known limits

- It only appears on the main monitor.
- The wheel only changes monitors that accept DDC/CI. Most do, but some have it
  off in their own menu. It doesn't follow changes made with the monitor's
  buttons until you scroll again.
- Brightness and battery haven't been tried on a real laptop yet. If something
  fails, please [open an issue](https://github.com/Yvngbabuin0/Floating-Island/issues).

## Development

It uses Win32, WinRT, Windows.UI.Composition and Direct2D through `windows-rs`,
with no web view and no .NET.

| Document | What it covers |
|---|---|
| [CONTRIBUTING.md](CONTRIBUTING.md) | Building, branches, commits and releases |
| [ROADMAP.md](ROADMAP.md) | Milestones |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Stack, performance rules and modules |
| [docs/ANIMATION.md](docs/ANIMATION.md) | How the motion works |
| [docs/DECISIONS.md](docs/DECISIONS.md) | Log of decisions |

## License

[MIT](LICENSE). Not affiliated with Apple or Microsoft.
