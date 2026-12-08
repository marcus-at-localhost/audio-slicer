# Changelog

Every published version of Vinyl Slicer and what it changes, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
version numbers [Semantic Versioning](https://semver.org/): the third number for a
fix, the second for a new feature or a new look.

The section of a version becomes the text of its GitHub release, and the program
shows it under Updates ("What changed"). Write it for the person using the program,
not for developers.

## [Unreleased]

## [0.4.1] - 2026-12-08

### Changed

- The downloaded package includes the current guide, with a picture of the demo side zoomed into a pause between two tracks.

## [0.4.0] - 2026-12-08

### Added

- **Check for updates**: the new Updates group in the inspector shows this version,
  asks GitHub for a newer one at the press of a button and lists what changed.
  The window stays usable while it asks.
- Automatic check in the background, at most once a day (on by default, can be
  switched off in the Updates group). A newer version is announced in the status
  bar; a click on the note opens the Updates group. "Skip this version" silences
  the note for that version.
- "Download" opens the release page in the browser. The program never downloads or
  installs anything by itself.
- This change log. Each release on GitHub now carries the notes of its version.

### Fixed

- Links in the program (for example "Get a token" for Discogs) now open in the
  browser; before, clicking them did nothing.

## [0.3.0] - 2026-12-08

### Added

- Undo (Ctrl+Z) and Redo (Ctrl+Y or Ctrl+Shift+Z) for every change to the cut
  list: dragged flags, typed times, splits, joins, titles, a new detection and the
  titles from Discogs or a names file. The toolbar buttons name the step they take
  back.

## [0.2.0] - 2026-12-07

### Changed

- New workstation look: dark studio theme, icons, one shared selection for the
  waveform, the track table and the inspector.
- The waveform shows the spectrogram blended in, with the detection overlay on.
- The window title shows the version number.

## [0.1.0] - 2026-12-07

### Added

- Finds the pauses between the tracks of a vinyl side, also when the pauses
  crackle and hiss.
- Flags to move each track start and end by hand, split and join tracks.
- Saves cut lists next to the side: CUE, iZotope RX marker list and LosslessCut
  project.
- Exports the tracks as FLAC, WAV or cut from the original without re-encoding
  (with ffmpeg), tagged with titles from Discogs.
- Command line for the same steps without the window.

[Unreleased]: https://github.com/marcus-at-localhost/vinyl-slicer/compare/v0.4.1...HEAD
[0.4.1]: https://github.com/marcus-at-localhost/vinyl-slicer/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/marcus-at-localhost/vinyl-slicer/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/marcus-at-localhost/vinyl-slicer/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/marcus-at-localhost/vinyl-slicer/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/marcus-at-localhost/vinyl-slicer/releases/tag/v0.1.0
