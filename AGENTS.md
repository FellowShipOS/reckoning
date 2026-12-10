# Repository guidance

**Reckoning** is FellowshipOS Desktop's calendar. The plan and Chris's
decisions are in fellowship-desktop's `docs/calendar-plan.md`; how it works is
[docs/design.md](docs/design.md).

- This repository builds and tests on its own. Never make a build, test or CI
  step here need a fellowship-desktop checkout, which is private.
- `reckoning-core` has no window and no Fellowship dependencies.
- Nothing a file holds may be lost. `tests/samples.rs` is the check; keep it
  passing over every sample.
- `main` is the one long-lived branch. One commit, one area, with the area as
  the subject's prefix (`core:`, `app:`, `docs:`).
- `Cargo.lock` is committed and builds use `--locked`. Git dependencies are
  pinned by tag, all from fellowship-libs.

Before work: check `git status --short --branch`, fetch `origin`, and compare
with `origin/main`. Preserve local work; no destructive resets or force-pushes.

Bring new features and policy changes to Chris before starting them.
