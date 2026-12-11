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

## Pending

- Versioning scheme and release process.
- License.
