# Vinyl Slicer contributor instructions

Read `E:\WEB\AGENTS\AGENTS-GLOBAL.md` when available.

Before UI/UX work, read [docs/ui-design.md](docs/ui-design.md). It describes the
implemented workstation layout, the shared theme, icon and widget modules and the
review checklist. Follow it; new features reuse those components.

Keep audio/CLI behavior unchanged during presentation work. Establish shared
theme, icon and widget code as described in the guide, then reuse it for future
features. Do not scatter one-off styles across feature panels.

Inspect meaningful UI changes visually; report checks that were not run.
Use the detection regression procedure in README.md before and after detection
changes. Never terminate the user's running app to replace a locked executable.

Keep German text in proper UTF-8 German orthography. Never commit credentials,
local toolchain paths, build output or personal audio files.

## Versions and pushes (delegated by the person on 2026-12-07)

The person does not code and has handed version control to the agents: commit
finished work, push `main` to `origin` and publish a new version without asking
each time.

- Offer a new version for every finished change to the program: the next patch
  number (`0.2.1`) for a fix or a small change, the next minor number (`0.3.0`)
  for a new feature or a new look. A change to the text files only is pushed
  without a version.
- To publish: set the number in the `version` line of `Cargo.toml` (the window
  title takes it from there), run `cargo build` so `Cargo.lock` follows, run
  `cargo test`, commit both files, set an annotated tag `vX.Y.Z` ("Vinyl Slicer
  vX.Y.Z") and push `main` and the tag. `release.yml` then builds
  `vinyl-slicer-windows.zip` and attaches it to a GitHub release.
- Never publish a version whose build or tests failed. Say in the summary which
  number was published and what it changes.
- The builder cannot read GitHub's build result from this machine (private
  repository, no GitHub CLI or token). Ask the person to look at the Releases
  page after a new version is published.
