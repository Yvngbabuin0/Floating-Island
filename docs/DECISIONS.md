# Decision log

Newest first. Each entry says what was decided and why. Change a decision with a
new entry, not by editing an old one.

## 2026-12-11 — M1 implementation choices

- **Hit testing with a window region.** The window covers a fixed canvas; a
  rounded region follows the island's bounds so clicks elsewhere reach the
  windows below. `HTTRANSPARENT` only passes clicks to windows of the same
  thread, and a mouse hook would add latency to all input, which hurts games.
- **One surface, redrawn per frame while animating.** The island is a single
  small shape, so a full redraw is cheaper than managing partial updates.
- **Placeholder content** is drawn into a command list and composited through
  a Gaussian blur, inside a layer masked by the island shape.
- **Quit with Ctrl+Alt+Q** until the tray icon lands in M2.

## 2026-12-11 — Collaboration workflow

- Two long-lived branches: `main` (releases) and `develop` (integration).
- All work happens on short-lived branches from `develop` and merges back through a PR.
- `develop` merges into `main` through a PR when releasing.
- Both branches are protected: PR required, the `Build and lint` CI check must pass and the branch must be up to date, no force-push, no deletion. No approvals are required (a solo owner can't approve their own PRs).
- Commits by the AI assistant (Claude) are authored as the repo owner, with no co-author trailers. Claude never appears as a contributor.
- Everything in English: docs, commits (Conventional Commits) and PRs.

## 2026-12-11 — Product scope for v1

- Position: top center of the primary monitor.
- Interaction: hover and click both expand the island.
- v1 features: media, volume and brightness, battery, gaming mode.
- The first build milestone is an animation-only prototype, to tune motion before features.

## 2026-12-11 — Minimum OS: Windows 11

Gives us `DCompositionWaitForCompositorClock`, native corner and backdrop APIs.
Windows 10 is not supported.

## 2026-12-11 — Resource budget

RAM up to 500 MB is fine and 1 GB is the hard limit. CPU and GPU time are the
real priority: 0% CPU at idle and no interference with games.

## 2026-12-11 — Stack: Rust + windows-rs + DirectComposition + Direct2D

Native performance without a web view or .NET runtime. See
[ARCHITECTURE.md](ARCHITECTURE.md).

## 2026-12-11 — Animation: custom spring engine, Apple-style

DirectComposition keyframe animations can't be interrupted while keeping their
velocity, so we write our own spring engine with SwiftUI-style presets. See
[ANIMATION.md](ANIMATION.md).

## 2026-12-11 — Gaming mode: event-driven detection, instant hide

No polling. Two triggers re-check whether something is fullscreen: the shell's
`ABN_FULLSCREENAPP` notification (we register an AppBar that reserves no
space) and a WinEvent hook on foreground changes. Each check repeats once
after 1 s, because many games go fullscreen a moment after they come to the
front.

The island hides when `SHQueryUserNotificationState` reports Direct3D
fullscreen or presentation mode, or when the foreground window covers the
primary monitor, allowing 4 px of slack per edge: Geometry Dash's borderless
window is 1919 x 1080 on a 1920 x 1080 monitor. Maximized windows with a title bar, the desktop (`Progman`,
`WorkerW`) and cloaked windows don't count, so a taskbar set to auto-hide
doesn't hide the island for every maximized window.

While the foreground window is still minimized (a game being restored from
the taskbar reports a -32000 position for a moment), the island keeps its
current state and waits for the delayed re-check, so it doesn't flash over
the game.

It hides at once, with no fade-out: any frame drawn over a game can add
latency. It comes back in Idle. Debug builds log every check with the
foreground window's class and frame.

## 2026-12-11 — Config: read once, strict, never fatal

`%APPDATA%\FloatingIsland\config.toml`, created with commented defaults on
first run. It is read once at startup: watching the file would mean another
listener for a file that rarely changes, so changes apply on restart (live
reload can come with the tray's "Open config").

Unknown keys are errors (`deny_unknown_fields`) so a typo isn't silently
ignored. Any error falls back to the defaults for the whole file and the
file is never overwritten, so a mistake can't destroy the user's edits.

## 2026-12-11 — Tray icon drawn at runtime

The tray icon is a pill drawn in code (dark fill, light outline, so it reads
on light and dark taskbars) at the small-icon size for the current DPI. No
image file or resource compiler is needed. The menu opens on left or right
click. "Open config" uses the app registered for `.toml` and falls back to
Notepad when there is none (otherwise Windows shows its "Open with" dialog).
The icon is added again when Explorer restarts (`TaskbarCreated`).

## 2026-12-11 — Start with Windows lives in the registry, not the config

Windows already has a Startup apps page (Settings and Task Manager) that
turns entries off through `StartupApproved`. A `start_with_windows` key in
our config would disagree with it as soon as the user used that page, so
the per-user `Run` key is the only source of truth. The tray menu shows a
tick when the `Run` value exists and `StartupApproved` doesn't mark it off,
and turning it on clears that mark. It is off by default and the entry
points to the executable that turned it on.

## 2026-12-11 — The island follows the primary monitor

The island always sits on the primary monitor. On `WM_DISPLAYCHANGE`
(resolution or monitor layout) and on `WM_SETTINGCHANGE` with
`SPI_SETWORKAREA` (which Windows also sends when the primary monitor
changes), it moves back to the top center of the current primary monitor.
If that move lands on a monitor with another scale, it reads the window's
DPI afterwards and redraws at that scale, instead of relying on a
`WM_DPICHANGED` that can arrive while the app is busy. Showing the island on
other monitors stays in the multi-monitor item of the backlog.

## 2026-12-12 — Media sessions are read on a background thread

Reading a song's details is asynchronous and depends on the player
answering, so doing it on the window's thread could freeze an animation.
A `media` thread owns the WinRT objects, sleeps until Windows reports a
change, and posts `WM_MEDIA` only when the song or its playing state really
changed (players often report the same song several times). It follows the
session Windows considers current, the same one the media keys control. In
gaming mode it unsubscribes, and it catches up when the game closes.

## 2026-12-12 — The island stays compact while music plays

While something plays, the island rests in Compact instead of Idle, without
the pointer over it. A paused song stays for 5 s before the island shrinks.
When the player closes it waits 1 s, because some players report nothing for
a moment between two songs and the island would flicker.

The waveform needs constant drawing, which the performance rules avoid. A
30 fps timer keeps it cheap: about 0.5% of the CPU on the development PC
(with a game running), against the 1% budget.

## 2026-12-12 — The volume takes over the pill for a moment

A volume change replaces the compact content for 1.5 s after the last change,
with the same shape, so the island doesn't jump while a key is held. The
expanded view is left alone: it is in use. Changing the output (plugging in
headphones) is not a volume change, so it shows nothing.

Core Audio calls back on its own threads. The callbacks only post a message,
and gaming mode unregisters them.

## 2026-12-12 — The Windows volume popup is minimized, not blocked

Windows has no official way to turn its popup off. The alternative, taking
over the volume keys with a keyboard hook, would add latency to all input.
Instead we find the popup's window, which belongs to Explorer, and minimize
it. Explorer keeps opening and closing it, but nothing appears. The requests
are asynchronous, so a busy Explorer can't freeze the island.

That window may serve other popups too, such as brightness. Each time it
opens, we check whether the volume was reported or a volume key pressed just
before. If not, or if the expanded view is open, the popup is restored, about
0.1 s late. It is also restored in gaming mode and when the island quits. If
the island is killed, the popup stays hidden until the island is started and
closed again, or Explorer restarts.

This relies on undocumented window details (class and styles), so a Windows
update may break it; then both show up. `features.hide_windows_popup` turns
it off.

## 2026-12-12 — Brightness only for built-in screens, and only for the keys

WMI reports brightness changes of built-in screens. Waiting for them blocks,
so a thread does it, and ends at once on a PC without such a screen. External
monitors (DDC/CI) don't report changes: following them would mean asking all
the time, at about 50 ms each on the development PC, so they are left out.

Windows also changes the brightness by itself, with the light in the room or
to save battery. It opens its popup only for the keys, so the island shows
the brightness only when that popup opens. With `hide_windows_popup` off it
isn't watched, and every change is shown.

This was built on a desktop PC and has not been tried on a laptop yet.

## 2026-12-12 — The battery shows up only for news

The island shows the battery for 3 s when the charger is connected or
removed, and when it falls to 20% and 10%. Other changes of the level are
too frequent to interrupt. It uses the same bar as the volume until the split
view exists. Built on a desktop PC; not tried on a real battery yet.

## 2026-12-12 — Which activity goes where

1. The expanded view is in use: nothing interrupts it.
2. A song keeps the main pill. The volume, the brightness or the battery get
   the second bubble, so the song doesn't disappear on every key press.
3. Without a song, they take the main pill.
4. There is room for one of them: the newest replaces the previous.

The main pill doesn't move to make room: it stays centered, and nothing in it
shifts.

## 2026-12-12 — The window region is loose while the island moves

Setting the window region on every frame took a fifth of the animation's CPU.
Now it is set about once per animation, big enough for the whole movement, and
exactly when it stops. Meanwhile the extra room answers `HTTRANSPARENT`, so
the pointer doesn't count as being over the island there.

## 2026-12-13 — Versions and installer

- SemVer, starting at 0.1.0. `Cargo.toml` is the only source of the version. A
  `v*` tag on `main` builds a draft release (see CONTRIBUTING.md).
- Inno Setup: one `.exe`, installed per user, so it needs no administrator
  rights. A portable zip can't start with Windows or uninstall itself, and MSIX
  needs a certificate.
- Starting with Windows is offered on the first install only, unticked. Updates
  never touch it, so they can't undo what the user chose since then.
- The installer closes the island by message instead of killing it, so Windows
  gets its volume popup back. Uninstalling keeps `%APPDATA%\FloatingIsland`.
- The C runtime is linked statically: a clean Windows may not have
  `VCRUNTIME140.dll`.
- Only one island runs per session. A named mutex tells the second one to exit.
- The installer isn't signed, so SmartScreen may warn about it.

## 2026-12-16 — Glass style, with Windows.UI.Composition

Windows 11's Acrylic and Mica turn solid when the window isn't active, and the
island never is. The undocumented blur that some taskbar tools use ignores
the window's shape. Windows.UI.Composition's host backdrop brush does neither:
it keeps blurring an inactive window and can be cut to any shape. So the
renderer moved from DirectComposition to Windows.UI.Composition, which draws
with the same Direct2D surfaces.

- The blur only goes through effects, so `render/effect.rs` implements
  Direct2D's alpha mask and color matrix as composition effects.
- The island is drawn as before, on one surface, but its shape is a 50%
  black tint instead of black. The blur under it is cut out with that same
  surface, its opacity doubled, so it follows the shape exactly, the liquid
  neck included. Glass costs no more than solid.
- Without Windows' transparency effects the blur is missing, so the island
  falls back to solid. It follows that setting while running.
- Windows.UI.Composition sends each frame to the compositor with more work
  than DirectComposition did: animating nonstop takes about 15% more CPU
  than before, in both styles. Splitting and merging nonstop, the costliest
  case, takes about 0.75% of the CPU.
- Drawing only the part of the surface the island covers saved 2–3% of the
  CPU, too little for the bookkeeping, so the whole surface is still drawn.

## 2026-12-16 — The wheel changes the monitor's brightness

External monitors take their brightness over DDC/CI, but never report it, and
asking all the time would break the idle rule. So the island changes it
instead: each notch of the wheel over the island moves it 5%, to multiples of
5. A thread makes the DDC/CI calls (about 50 ms each), starts on the first
scroll and then waits. Notches that come faster than the monitor are added
up. After 3 seconds without scrolling the monitor is read again, since its
own buttons may have changed it. The wheel does nothing in the expanded view,
where the level can't be seen.

## 2026-12-13 — MIT license

Anyone can use, change and share the code as long as they keep the copyright
notice. GPL-3.0 was the alternative, to keep published changes open.

## 2026-12-16 — The island comes back when Windows minimizes it

Turning Windows' transparency effects on or off minimizes the island, which
then never shows again. It isn't a window anyone can restore by hand: it has
no taskbar button. So it restores itself, unless gaming mode hid it.

## 2026-12-16 — Timer and stopwatch

- Started from the tray menu, with preset times (1, 5, 10, 15, 25 and 60
  minutes). The wheel over the island already changes the brightness, and a
  hotkey would be one more to remember.
- A running timer is a level that stays: the same pill and bubble as the
  volume, with the time instead of a percentage. A volume or brightness
  change covers it for a moment, then it comes back.
- Only the start or end time is kept, and the clock is worked out from it,
  so it never drifts. The window wakes once a second, exactly when the
  clock changes: a running timer takes about 0.006% of the CPU.
- When a countdown ends, the island grows with "Time's up" and plays
  Windows' reminder sound, until clicked or for 30 seconds. During a game
  only the sound plays.

## 2026-12-16 — Microphone in use, without the camera

- Windows used to write, for each app, when it last started and stopped
  using the microphone and the camera, under `CapabilityAccessManager` in
  the registry. Since Windows 11 26H2 it no longer does: it keeps them in a
  database that only the system can read.
- The microphone comes from Core Audio instead: every app that records has
  an active session on an input device. Windows tells when sessions and
  devices change, so a thread waits without using the CPU and then looks at
  all the sessions again. That needs a multithreaded COM apartment, so it
  has its own thread.
- The camera has no such API, so it is left out.
- When an app starts recording, the island says which one for 3 seconds,
  like the battery, then keeps an orange dot on the right of the main pill.

## 2026-12-16 — File shelf, part 1: drop, keep and open

- Files dragged onto the island go to a shelf that keeps their paths, not
  copies, in `shelf.txt` next to the config file. It holds 6 files, as many
  as fit in one row; adding more drops the oldest. Files deleted or moved
  meanwhile disappear from it the next time the island expands.
- The row goes under the player, so the expanded view grows by 76 DIPs when
  the shelf has files, or while files are dragged over the island. The
  canvas grew from 220 to 300 DIPs tall for it; animating costs the same.
- Drag and drop needs OLE, so `main` initializes it instead of plain COM.
  The drop asks for a link when the source allows one, since that is what
  the shelf keeps.
- The shell takes 200–400 ms for six thumbnails, which would freeze the
  island as it expands. They load on a thread, from startup and whenever
  the shelf changes, so they are ready before the island opens.

## 2026-12-16 — File shelf, part 2: drag out and share

- Dragging a file out uses the shell's own data object and drag, so it
  looks and behaves as from Explorer. It offers copy and link, never move:
  the shelf would lose a file moved somewhere else. While it lasts, the
  island ignores the file passing over itself.
- Sharing uses `IDataTransferManagerInterop`. Windows only opens the share
  window for the window in front, which the island never is, so it is
  brought forward first; that works because the menu was just used.

## 2026-12-17 — Choosing what the expanded view shows

- The expanded view has two pieces, the player and the shelf.
  `[expanded] widgets` lists the ones to show, top to bottom, and
  `hide_idle_player` leaves the player out while there is no song.
- `island::Layout` says where each piece starts, and the island's height
  follows it: everything that used fixed positions (artwork, title,
  progress, buttons, the shelf's row) now reads them from the layout.
- A piece with nothing to show leaves no gap. With no piece to show, the
  player shows, so clicking the island always opens something.
- Without the shelf in the list, files dragged over the island aren't
  taken.

## 2026-12-17 — The settings window

- Drawn with Direct2D in the island's dark style, as rows of cards like
  Windows 11's Settings: switches, segmented choices, and − / + for numbers.
  A plain window with a dark title bar, on the island's thread.
- It edits a copy of the config. **Save and restart** writes the file and
  restarts the island: most options (the watchers, the style, gaming mode)
  are only read at startup, and restarting takes about 150 ms. The new
  island gets `--after <pid>` and waits for the old one to quit, so the
  hotkey and the single-instance mutex are free.
- The file is written from the default one, with the values replaced, so
  its comments stay. Comments the user added by hand are lost.
- Keyboard: Enter saves and Escape closes; the controls themselves only
  take the mouse for now.
