# Contributing

Thanks for helping build Floating Island. Read this before opening a pull
request. Everything in this repository (code, docs, commits, PRs) is in English.

## Building

You need Windows 11 and Rust stable with the MSVC toolchain
(`x86_64-pc-windows-msvc`).

```powershell
cargo run
```

Debug builds open a console with logs and enable the debug hotkeys in
[docs/ANIMATION.md](docs/ANIMATION.md#debug-controls-debug-builds). Only one
island runs at a time, so quit the installed one first. To use another config
file, set `FLOATING_ISLAND_CONFIG` to its path.

## Branches

| Branch | Purpose | How it changes |
|---|---|---|
| `main` | Released, stable code | Only through a PR from `develop` |
| `develop` | Integration branch, always buildable | Only through PRs from work branches |

Both branches are protected: a pull request is required, and force-pushes and
deletions are blocked.

### Work branches

Create every work branch from an up-to-date `develop`. Name it
`<type>/<short-description>` in kebab-case, where `<type>` is one of the commit
types below:

```
feat/spring-engine
fix/hover-flicker
docs/animation-presets
```

```bash
git switch develop
git pull
git switch -c feat/spring-engine
```

## Commits

We use [Conventional Commits](https://www.conventionalcommits.org/):

```
<type>(<optional scope>): <summary in imperative mood>

<optional body: what and why>
```

| Type | Use for |
|---|---|
| `feat` | A new feature |
| `fix` | A bug fix |
| `perf` | A performance improvement |
| `refactor` | Code change that neither fixes a bug nor adds a feature |
| `docs` | Documentation only |
| `test` | Adding or fixing tests |
| `build` | Build system, dependencies, Cargo config |
| `ci` | CI configuration |
| `chore` | Anything else (tooling, cleanup) |

Scopes match the modules: `window`, `render`, `anim`, `island`, `widgets`,
`system`, `config`.

Examples:

```
feat(anim): add interruptible spring with SwiftUI presets
fix(window): keep the island centered after a DPI change
perf(render): skip redraw when no spring is moving
```

### AI-assisted commits

Commits made by the AI assistant (Claude) are authored under the repository
owner's identity, and carry **no** `Co-Authored-By` or other attribution
trailers. Claude must not appear as an author or contributor.

## Pull requests

1. Open the PR against `develop`, never against `main`.
2. Title it like a commit: `<type>(<scope>): <summary>`.
3. Fill in every section of the PR template: **type of change** and a
   **description of what was done**.
4. Keep PRs small and focused on one change.
5. Update the docs in the same PR when behavior or decisions change
   (`docs/DECISIONS.md` for decisions, `ROADMAP.md` for milestone progress).

### Merging

| Into | Strategy |
|---|---|
| `develop` | **Squash and merge.** The PR title becomes the commit message. |
| `main` | **Merge commit** from `develop`, so releases stay traceable. |

## Versions and releases

Versions follow [SemVer](https://semver.org): `MAJOR.MINOR.PATCH`. Until 1.0.0,
a new minor version may change the config file in incompatible ways. The only
place to set the version is `Cargo.toml`; the executable and the installer take
it from there.

To release a version:

1. Set it in `Cargo.toml` through a PR to `develop`.
2. Open a PR from `develop` to `main` and merge it.
3. Tag `main` with `v<version>` and push the tag. The Release workflow builds
   the installer and leaves it in a draft release.
4. Install it, check it, and publish the draft.

To build the installer locally, with
[Inno Setup 6](https://jrsoftware.org/isinfo.php)
(`winget install JRSoftware.InnoSetup`):

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

It ends up in `target\installer`.

## Performance rules

Read the performance rules in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#performance-rules).
In short: no render loop at idle, no polling, and no visible cost in games.
A PR that breaks a rule needs a written justification.

## Code style

- `cargo fmt` before committing.
- `cargo clippy -- -D warnings` must pass.
- Keep `unsafe` blocks small, and add a `// SAFETY:` comment to each.

## Issues

Use the issue templates for bugs and feature requests. Add a `type:` label and,
when it applies, an `area:` label.
