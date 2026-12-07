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
local toolchain paths, build output or personal audio files. Do not publish a new
release unless the user requests one; publishing permission is not a release request.
