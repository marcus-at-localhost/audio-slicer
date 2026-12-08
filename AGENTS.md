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
- Record every change to the program under `## [Unreleased]` in `CHANGELOG.md`
  (Keep a Changelog: Added / Changed / Fixed / Removed), in plain words for the
  person using the program. The program shows these notes under Updates.
- To publish: set the number in the `version` line of `Cargo.toml` (the window
  title and the update check take it from there), turn `## [Unreleased]` into
  `## [X.Y.Z] - YYYY-MM-DD` (keep an empty `## [Unreleased]` above it and update the
  compare links at the bottom), run `cargo build` so `Cargo.lock` follows, run
  `cargo test` (it fails when the version has no changelog section), commit, set an
  annotated tag `vX.Y.Z` ("Vinyl Slicer vX.Y.Z") and push `main` and the tag.
  `release.yml` then builds `vinyl-slicer-windows.zip`, takes the version's
  changelog section as release text and attaches both to a GitHub release. Never
  mark a release as pre-release or draft unless it must not reach the people
  using the program: the update check ignores those.
- Never publish a version whose build or tests failed. Say in the summary which
  number was published and what it changes.
- The repository is public (since 2026-12-08), so the builder reads GitHub's
  build result itself, without a token:
  `https://api.github.com/repos/marcus-at-localhost/vinyl-slicer/releases` and
  `.../actions/runs` (and the Releases / Actions pages in a signed-out browser).
  After publishing, check that the "Release" run succeeded and that the release
  carries `vinyl-slicer-windows.zip` before calling the version published; if
  the API cannot be reached, ask the person to look at the Releases page.
- Everything in the repository and its history is public. Never commit
  credentials, tokens, local paths or personal files, and keep `.gitignore`
  covering them.

## Commit messages

Every agent writes the message the same way. English. Plain words. The tool
that wrote the commit stays out of the subject and the body.

The subject starts with a type and a colon. Refined GitHub draws that type as
a label on the commit list. Only these types get a label, written in
lowercase: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`,
`build`, `ci`, `chore`, `revert`. A word outside that list, such as `README:`,
stays ordinary text.

```
feat: check for updates (0.4.0)

- What a person using the program would notice.
- What the next agent needs: files, tests, a limit.

Version 0.4.0.
```

- `feat` is a new feature or a new look (the next minor number). `fix` is a
  fix or a small change (the next patch number). `docs` is text only and is
  pushed without a version. `style` means formatting of the code, not the
  look of the program.
- An optional scope sits in parentheses and gets its own label:
  `docs(readme): LosslessCut loads the -proj.llc project file itself`.
- A blank line, then the body. Dash bullets when there are several points.
  First what the person would notice, then the files and tests.
- A published version ends the body with `Version X.Y.Z.` A text-only commit
  ends with `Text only; the program and its version (X.Y.Z) are unchanged.`
- One commit per finished change. Never put credentials, tokens, local paths
  or personal files in the message.
- Write the message to a temporary file and commit with `git commit -F` that
  file, so the line breaks survive PowerShell. A `Co-authored-by` trailer the
  tool adds is fine; it does not replace the body.
