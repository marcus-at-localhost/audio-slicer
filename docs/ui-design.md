# Vinyl Slicer UI design contract

Status: implemented on 2026-12-07. The workstation layout is the live interface, built
from the shared components in `src/ui/` (theme, icons, widgets). New features reuse them
and follow the review checklist at the end. `design/vinyl-slicer-ui.html` in the
project workspace was only an information-layout sketch and is not the visual target.

## Product and task

Vinyl Slicer is a desktop audio tool. The main task is to open a side, check and adjust
its track boundaries, add names or metadata, and save cut lists or export tracks.
Preserve the CLI as an independent, supported way to use the same engine.

## Information hierarchy

- The waveform and track list are the main workspace. One selection is shared by the
  waveform, the track table and the inspector; selecting in one shows the track in the
  others (the table scrolls, the waveform view follows).
- The file name and transport belong at the top. Keep transport positions stable.
- "Save & export" is the one visually dominant action in the editor. It opens the save
  options in the inspector and never overwrites files by itself.
- Detection tuning, Discogs and output options are three labelled, collapsible groups
  in the inspector on the right. Do not add every new feature to the toolbar.
- Saving cut lists (CUE, RX and LosslessCut) and exporting audio files are different
  operations and stay in separate parts of the "Save & export" group.
- Common tasks need no wizard. The inspector can be hidden (toolbar button) and every
  group can collapse; nothing is lost when it does.

## Layout

- **Toolbar** (stable, 48 px): Open, Demo, transport (jump to the music start, play or
  pause, position / length), zoom (in, out, fit), the View menu, Undo and Redo (icon
  buttons; the tooltip names the step they take back or bring again, disabled with
  "Nothing to undo yet"), the inspector toggle and the primary "Save & export" button
  on the right. Below 1040 logical px the time shows the position only and Fit / View
  lose their labels (icon with tooltip); below 820 px Open and Demo lose theirs too.
  Nothing is clipped at the 960 px minimum or at 150 % UI zoom.
- **Workspace**: overview of the whole side with the visible range, time ruler, flag
  strip, waveform lane and track labels underneath; the track table below, resizable
  by dragging the divider between them. The lane's standard view is the View menu's
  **Both** (waveform and spectrogram blended half and half) with the detection
  overlay on: level curve, groove noise, threshold and pause shading. This is the
  person's choice of 2026-12-07; "Wave", "Spectrum" and switching the overlay off
  stay in the View menu.
- **Inspector** (right, resizable 290-520 px, default 340): the selected track, then
  the groups "Detection", "Titles & Discogs", "Save & export" and, last and closed by
  default, "Updates" (this version, "Check for updates", the daily automatic check,
  and when a newer version exists: Download, Skip this version and its release notes).
- **Status bar**: on the left what the program is doing or found (errors in red with
  the error symbol), on the right the facts of the loaded file. Left of the facts, a
  newer version found by the update check is announced ("Version X available", update
  tone); a click opens the inspector at the Updates group. Nothing else interrupts:
  no dialog, no pop-up.

## Visual system

- One dark studio palette; semantic roles live in `src/ui/theme.rs` (`color::*`): canvas,
  surface, raised surface, field, lane, dividers and borders; text, strong text,
  secondary text; one accent for the primary action, selection and keyboard focus;
  selected fills; success, warning, error; manual (hand-set boundary); track start
  (teal) and track end (orange); waveform, level curve, threshold and playhead.
- Status colours always come with a symbol and a text (`widgets::Tone` + `status` /
  `note`), never with colour alone. `Tone::Update` (accent and the download symbol)
  marks a newer version of the program.
- A track start is a pennant pointing right, a track end a pennant pointing left: they
  differ by shape and direction, not by colour alone. The selected track's flags and
  the hovered flag show their time; the inspector shows the prominent times of the
  selected track. Not every analysis annotation is drawn over the waveform by default.
- Type scale (`theme::size`): 14 px body, 12 px secondary text, 16 px section titles,
  13 / 11.5 px monospace for times and numbers (tabular digits in the mono face).
  Text is never shrunk to make it fit; a narrow column drops secondary detail
  (the track table drops the length column, then the bracketed percentage).
- Spacing scale (`theme::space`): 4, 8, 12, 16, 24, 32. Control height 28 px, table rows
  32 px (`theme::metric`); labels in the inspector use a 112 px label column.
- New raw colours, font sizes or one-off button styles need a design reason and an
  entry in `theme.rs`.

## Icons

- One bundled family: Lucide (lucide-static 1.88.0, ISC licence, see
  `assets/LUCIDE-LICENSE.txt`). A subset with the used icons is `assets/lucide-subset.ttf`
  and is installed as a fallback font by `theme::apply`, so an icon is plain text in the
  same string as its label and takes the text's colour and size.
- `src/ui/icons.rs` lists the code points. To add an icon: find its code point in
  lucide-static's `lucide.ttf`, add the glyph to the subset (fontTools `pyftsubset`
  with the code points listed in `icons.rs`), and add a constant.
- Important actions show the icon plus a visible label (`icons::label`). Icon-only
  controls have a tooltip and an accessible name (`widgets::icon_button`). No emoji,
  platform-dependent Unicode glyphs or network downloads.

## Shared controls (`src/ui/widgets.rs`)

- Actions: `primary` / `primary_wide` (accent fill), `button` / `button_wide`
  (secondary), `icon_button` (icon only), `row_icon_button` (table rows, framed when
  hovered or focused), `toggle` (on/off), `segmented` (one choice out of a few).
- Structure: `section_header` (collapsible group with icon, title and summary),
  `section_title`, `subheading`, `property` (label column + control), `toolbar_divider`.
- Messages: `status` (symbol + text in a tone), `note` (wrapped), `hint` (secondary
  text), `busy` (spinner + text).
- Fields: `committed_field` applies its text only on Enter or when the field is left;
  Escape cancels. Used for the times in the table and the inspector.

## Interaction rules

- Shortcuts stay as before and are listed in the table's "Shortcuts" tooltip: Space,
  Home, M, Delete, Up / Down, Esc, and since 2026-12-08 Ctrl+Z (undo) and Ctrl+Y /
  Ctrl+Shift+Z (redo). `handle_input` ignores them while a text field has the focus.
  Keyboard focus is drawn with the accent outline on text fields and the pressed /
  focused widget stroke on buttons and headers.
- Every change to the cut list is one step of the edit history (`src/history.rs`):
  a drag of a flag records its step when the drag ends (putting it back is no step),
  a typed time, a split, a join, a title, a new detection and titles from Discogs or
  the names file record at once; one slider drag with automatic detections is one
  step. Undo / redo also restores the detection settings of that state, so nothing
  detects again on its own afterwards. Esc during a drag puts the flag back.
  The status bar says "Undone: …" / "Redone: …" with the step's name.
- Flags have a 62 px grab area and boundary lines a 6 px one, independent of their
  drawn size.
- Loading, Discogs and export show their progress next to the operation (spinner in the
  status bar, progress bar in the export group). Unavailable actions are disabled with
  a reason in their tooltip.
- Errors appear as a red note with the error symbol where they happen and in the status
  bar. Overwrites are confirmed; the existing overwrite protections stay.
- The Discogs token is masked and stored in the Windows user environment, never in a
  project file. Screenshots use the synthetic demo side only.
- Network work (Discogs, the update check) runs on a background thread and wakes the
  window when it is done; the window never waits for it. The automatic update check
  stays silent when it fails (it tries again an hour later); a check started with
  the button shows its error in the group. `--screenshot` never goes on the network.
- Links open in the standard browser through `SlicerApp::open_link` (also egui's own
  `hyperlink_to`, routed there each frame), only for http and https addresses.
- Minimum window 960 x 600, normal 1440 x 900, enlarged UI zoom: the toolbar becomes
  compact (see Layout), the track table drops the length column below 780 px and then
  shortens the status texts, the inspector keeps its 290 px minimum width and scrolls.

## Implementation boundary

- `src/ui/theme.rs` (semantic colours, type scale, spacing, metrics, fonts, the egui
  style), `src/ui/icons.rs` (icon code points), `src/ui/widgets.rs` (shared controls)
  are presentation only.
- `src/app.rs` holds the state and operations (loading, detection, boundaries, Discogs,
  export) and the layout skeleton (panels). `src/app/panels.rs` draws toolbar, status
  bar, empty state, inspector and track table; `src/app/wave.rs` the waveform workspace;
  `src/app/updates.rs` the Updates group, the status bar note and the link routing.
- `src/update.rs` asks GitHub for the releases (ETag cache, settings, version
  comparison, release notes to plain lines) and knows nothing about the window.
- `src/history.rs` keeps the states of the cut list for Undo / Redo; it is generic
  and tested on its own, `SlicerApp` saves a `Doc` (cut list, titles, detection
  settings) in it and records a step after every edit.
- Decoding, detection, playback, tagging and export stay in their own modules and are
  not changed by presentation work.

## Review screenshots

`vinyl-slicer --screenshot FILE.png` opens the window without taking focus, draws the
demo side with track 3 selected and saves the picture (1440 x 900). For design review
these environment variables select other states, without which nothing changes:

- `VINYL_SLICER_SHOT_SIZE=960x600` (minimum window)
- `VINYL_SLICER_SHOT_ZOOM=1.5` (enlarged UI zoom; 0.5-3)
- `VINYL_SLICER_SHOT_STATE` (comma separated): `empty`, `loading`, `error`, `none`
  (no selection), `gap` (timeline zoomed onto the longest pause, playhead in the
  gap, the track after it selected), `detection` (detection group open, save group closed; level curve
  and spectrogram on, which is the standard view since 2026-12-07), `export` (export
  running), `results` (cut list error and finished export), `history` (a start flag
  moved and undone again: both toolbar steps enabled, the status bar says
  "Undone: …"),
  `focus` (title field focused; egui paints keyboard focus only in a window that has
  the system focus, which a check window never has, so this state pretends it has),
  `update` (a made-up newer version: the status bar note and the open Updates group
  with example release notes; no network).

## Adding a feature

1. State the user task, how often it occurs and where it belongs in the workflow
   (track section, a group in the inspector, or the toolbar – explain any permanent
   new toolbar control).
2. Reuse the shared components, icons and semantic styles; extend the shared system
   instead of styling the feature on its own.
3. Check the empty, loaded, selected, busy, error and disabled states the feature
   affects, its keyboard operation and the minimum window size.
4. Capture and look at the changed screen with the demo side (normal, 960 x 600,
   zoom 1.5, and the state in question). A nonblank screenshot alone is not enough;
   report anything not inspected.
5. Run the checks for the behaviour changed. UI-only changes need the tests and the
   build; a detection change also runs the reference audio regression in README.md.
6. If the design system changes, update this guide in the same change.

## Review checklist for a UI change

- [ ] One accent; no new raw colours outside `theme.rs`; status colours with symbol and text.
- [ ] Icons from the bundled Lucide subset, with labels on important actions.
- [ ] Toolbar, table and inspector at 1440 x 900, 960 x 600 and zoom 1.5 without
      clipping or shrunk text.
- [ ] Start and end flags differ by shape; the selected track is visibly selected in the
      waveform, the table and the inspector.
- [ ] Keyboard focus visible; Enter / Escape / Tab / arrow keys behave in the fields.
- [ ] Empty, loading, error and busy states show an understandable message.
- [ ] Tests and debug build run; `docs/ui-design.md` updated when the system changed.
