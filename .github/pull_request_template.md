<!-- Title format: <type>(<scope>): <summary>   e.g. feat(anim): add spring presets -->
<!-- Target branch: develop (only release PRs from develop target main) -->

## Type of change

<!-- Check exactly one. -->

- [ ] `feat` — new feature
- [ ] `fix` — bug fix
- [ ] `perf` — performance improvement
- [ ] `refactor` — no behavior change
- [ ] `docs` — documentation only
- [ ] `test` — tests only
- [ ] `build` / `ci` / `chore` — tooling, dependencies, CI
- [ ] `release` — `develop` → `main`

## Description

<!-- What was done. List the concrete changes. -->

-

## Why

<!-- The problem this solves or the goal it moves forward. Link issues: Closes #... -->

## How it was tested

<!-- Steps, hardware/refresh rate if relevant, screenshots or recordings for visual changes. -->

## Checklist

- [ ] Branch is based on `develop` and the PR targets `develop`
- [ ] Title follows Conventional Commits
- [ ] `cargo fmt` and `cargo clippy -- -D warnings` pass
- [ ] Respects the performance rules (no idle render loop, no polling, gaming mode untouched)
- [ ] Docs updated if needed (`ROADMAP.md`, `docs/DECISIONS.md`, other docs)
