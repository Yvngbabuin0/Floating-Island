# Animation

The goal is motion that feels like Apple's Dynamic Island. Six things create
that feel.

## 1. Springs, not timed curves

We don't use fixed-duration easing curves. Every animated property is driven by
a damped spring, configured with the same parameters as SwiftUI:

| Preset | `duration` | `bounce` | Use |
|---|---|---|---|
| `smooth` | 0.5 s | 0 | Collapsing, subtle changes |
| `snappy` | 0.4 s | 0.15 | Expanding on hover or click |
| `bouncy` | 0.5 s | 0.3 | A new activity appears (music, timer) |

Conversion to physics, with mass = 1:

```
stiffness = (2π / duration)²
damping   = 4π · (1 − bounce) / duration
```

### Why our own engine

DirectComposition's built-in animations are keyframe based. They can't be
interrupted while keeping their velocity. That property is the core of Apple's
fluidity: if the pointer leaves mid-expansion, the shape reverses with its
current momentum instead of jumping. Our engine keeps position and velocity
per property, and a new target only changes where the spring pulls.

### Integration

- Fixed-step semi-implicit Euler (or an analytic solution for the
  damped-oscillator case), sub-stepped to stay stable at any refresh rate.
- A spring is *settled* when both `|velocity|` and `|target − position|` are
  below an epsilon. When every spring settles, the frame loop stops.

## 2. One spring per property, staggered

- **Shape first:** width, height and corner radius.
- **Content follows 60–90 ms later:** opacity 0 → 1, scale 0.92 → 1 and a
  blur of about 8 px that clears to 0.
- **Collapse is the reverse:** content fades out quickly, then the shape shrinks.

The short blur on incoming content is a big part of the "Apple" look.

When the song changes, the artwork and the text are replaced separately: the
old one fades out in 120 ms, then the new one fades in from scale 0.85 and a
6 px blur. The text follows 60 ms after the artwork. Many players send the
artwork a moment after the title, so the old one waits up to 600 ms for it
before giving way to the music note.

## 3. Continuous corners (squircle)

Apple's corners are not circular arcs. Their curvature changes continuously,
close to a superellipse. We build them as an `ID2D1PathGeometry` from cubic
Béziers (the same approach as Figma's "corner smoothing"). In pill mode the
radius is half the height.

## 4. The "gooey" split

When two activities run at once, the island splits into two bubbles that
stretch apart like liquid. This is the classic *metaballs* technique, done on
the GPU with Direct2D effects:

1. Draw both shapes.
2. Apply `GaussianBlur`.
3. Apply `ColorMatrix` with an alpha threshold to get sharp edges back.

The blur goes from 0 up to 6 px and back to 0 just before the bubble stops, so
both shapes are exact at rest and the effect costs nothing then. The threshold
is 0.4 instead of 0.5: the neck lasts longer, and the shapes swell about 1 px.
With reduced motion the bubble fades in place.

## 5. Micro-interactions

| Interaction | Effect |
|---|---|
| Hover | Scale 1.00 → 1.03 (`snappy`) |
| Press | Squash to 0.97, then rebound |
| Expand | Soft, low-opacity shadow that grows with the shape |
| Color | Pure black pill, like the iPhone. Optional glass: a dark tint over a blur of what is behind. |

## 6. Frame pacing

- During animation, frames are paced by `DCompositionWaitForCompositorClock`
  (Windows 11). That runs at the monitor's real refresh rate (60, 120, 144,
  240 Hz) without tearing or drift.
- The frame loop exists **only while a spring is moving**.
- The media waveform is the exception: it moves as long as music plays, so a
  30 fps timer drives it instead of the frame loop. It only runs while the
  compact view is on screen and something is playing. The progress bar in the
  expanded view uses the same timer at 4 fps. It is decorative and
  doesn't follow the sound.
- If Windows animation effects are turned off (`SPI_GETCLIENTAREAANIMATION`,
  Settings > Accessibility > Visual effects), we replace springs with short
  opacity fades: the shape takes its new size at once, content fades in and
  out over about 0.2 s with no scale or blur, there is no press squash and the
  waveform stays still.
  The island follows the setting live through `WM_SETTINGCHANGE`.

## Tuning

The first milestone (M1 in the [roadmap](../ROADMAP.md)) is a prototype that
only animates the pill between states, so we can tune these values by eye
before building features. Record the final values here.

### Tuned values (M1)

Reviewed by eye on 2026-12-11 and kept as they were.

All values live in `src/island/mod.rs` and `src/anim/mod.rs`.

| State | Width × height (DIP) | Corner radius |
|---|---|---|
| Idle | 126 × 36 | 18 (pill) |
| Compact (hover) | 240 × 40 | 20 (pill) |
| Level (volume, brightness, battery) | 240 × 40 | 20 (pill) |
| Split | 240 × 40, and a 40 px bubble 8 px to the right | 20 |
| Expanded (click) | 400 × 180 | 44, smoothing 0.6 |

| Transition | Value |
|---|---|
| Shape, expanding | `snappy` (0.4 s, bounce 0.15) |
| Shape, collapsing | `smooth` (0.5 s), starts 40 ms after the content fades |
| Content out | 0.15 s, no bounce |
| Content in | starts 80 ms after the shape; opacity and blur 0.35 s, scale `snappy` |
| Content start | scale 0.92, blur 8 DIP |
| Press | squash to 0.97 with `snappy`, rebound with `bouncy` |
| Collapse after pointer leaves | 250 ms |

### Debug controls (debug builds)

| Keys | Action |
|---|---|
| Ctrl+Alt+1 / 2 / 3 | Force Idle / Compact / Expanded |
| Ctrl+Alt+S | Toggle slow motion (0.2×) |
| Ctrl+Alt+M | Toggle reduced motion (as if Windows animation effects were off) |
| Ctrl+Alt+Q | Quit (also in release builds) |

The console prints every state change and, when an animation settles, how
long it took and the frame rate it ran at. While an animation runs, a `[live]`
line refreshes about 20 times a second with each spring's value and velocity
(`w`/`h`/`r` shape, `press`, and content `op`acity, `cs` scale and `blur`).
When the animation settles, that line stays with the final values.
