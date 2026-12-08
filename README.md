# Vinyl Slicer

Vinyl Slicer finds the pauses between the tracks of a vinyl side and writes a cut
list, so you no longer have to set the markers in iZotope RX by hand.

It is one program with two faces: a window for checking and correcting the cuts by
hand, and a command line for whole folders in one go.

## Download

Get the latest `vinyl-slicer-windows.zip` from the
[Releases page](https://github.com/marcus-at-localhost/audio-slicer/releases)
(under the release marked "Latest"; no sign-in needed), unzip it and double-click
`vinyl-slicer.exe`. It needs nothing else — no installer, no extra files. Windows
may warn about an unknown publisher the first time ("More info" → "Run anyway"),
because the program is not code-signed.

## Updates

The Updates group at the bottom of the inspector shows the program's version.
**Check for updates** asks GitHub at once whether a newer version is published; the
window stays usable while it asks. With **Check automatically (once a day)** (on
from the start) the program asks by itself in the background, at most once a day, and
a note in the status bar announces a newer version. A click on it opens the group with
what changed in every newer version, a **Download** button that opens the release page
in the browser, and **Skip this version** for a version you do not want.

To update: download `vinyl-slicer-windows.zip` from the release page, close Vinyl
Slicer and unpack the new `vinyl-slicer.exe` over the old one. The program never
downloads or installs anything by itself.

What the check sends and keeps: one request to `api.github.com` for the list of
releases of this repository, with the program's version in the `User-Agent` — no
file names, no settings, no token. The answer is kept in
`%LOCALAPPDATA%\vinyl-slicer\github-releases.json` and the settings (on/off, last
check, a skipped version) in `%APPDATA%\vinyl-slicer\updates.txt`. A repeated check
only asks whether the list changed (ETag), which GitHub answers without counting it
against its limit of 60 anonymous requests per hour.

Every version's changes are listed in [CHANGELOG.md](CHANGELOG.md).

## Audio formats and ffmpeg

Vinyl Slicer opens WAV, FLAC, AIFF, MP3, M4A/AAC and Ogg Vorbis by itself. ffmpeg
is **optional** and only needed for two things:

- **opening other formats** such as Opus or WMA (ffmpeg decodes them for the program);
- **"Original" export**: cutting the source file without re-encoding, like LosslessCut.
  An MP3 stays an MP3, an M4A stays an M4A, with no quality loss and no conversion.
  The cuts snap to the format's frame grid (a few milliseconds for MP3, AAC and Opus),
  and there are no fades. Discogs tags are written into the slices too.

ffmpeg is not included. The program looks for `ffmpeg.exe` next to
`vinyl-slicer.exe`, then on the PATH; you can also pick it with "Choose ffmpeg.exe …"
(remembered). Windows builds are available at <https://www.gyan.dev/ffmpeg/builds/>.

For a lossy source (MP3, M4A, Opus …) the export starts on "Original". FLAC/WAV export
from a lossy source keeps its sound exactly, but the files get much bigger and sound no
better.

## How the detection works

A simple dB threshold is unreliable on vinyl: crackle and clicks in the pauses jump
over any fixed level. Vinyl Slicer therefore builds a *click-proof* level curve:

1. The audio is band-limited to 120 Hz – 5 kHz (drops rumble and most hiss, keeps the
   music body).
2. Per 10 ms the *median* energy of ten 1 ms slices is taken — a click fills only one
   or two of them.
3. A 250 ms running median over those values removes pops and short bursts.

The threshold then adapts to the side: it sits between the measured groove-noise floor
and the typical music level. If you know the track count (e.g. from Discogs), enter it,
and the N-1 most convincing pauses win.

On 16 real sides the detection found 181 of 182 track starts and 180 of 182 track
ends within ±1.5 s (mean deviation 0.18 s / 0.25 s).

## The window

Start the program without arguments (double-click). You get:

- **Toolbar:** open a side, the demo side, play/pause with the position, zoom (in,
  out, fit), the View menu (waveform, spectrogram, or both blended — the standard
  view —, plus the detection overlay), Undo and Redo, a toggle for the inspector and
  **Save & export**.
- **Waveform:** the whole side as an overview with the visible range, a time ruler
  and the waveform. Every track has a start flag (teal, pointing right) and an end
  flag (orange, pointing left); each track is one marked region, as in iZotope RX or
  LosslessCut. Pauses are shaded, the selected track is tinted. The standard view
  blends the waveform with the spectrogram (colours like iZotope RX: blue = quiet,
  red = loud; low frequencies at the bottom) and shows the click-proof level curve
  with the threshold. The View menu switches to the waveform alone or the
  spectrogram alone, or hides the level curve.
- **Track table:** title (editable), start and end as text fields ("m:ss", "h:mm:ss"
  or seconds), length, how the start was found, and buttons to play the track or its
  transition and to join it with the previous one.
- **Inspector on the right:** the selected track (title, start, end, length, play,
  transition, split, join) and three collapsible groups: **Detection** (track count,
  sensitivity, minimum pause, minimum track length, pre-roll, post-roll, and whether
  pauses are left out – default, like your RX regions – or kept), **Titles & Discogs**
  and **Save & export** (cut lists next to the audio file; track files in the format
  of your choice).

Keyboard and mouse:

| Action | How |
| --- | --- |
| Play / pause | Space bar or the button |
| Split a track | Double-click into it, or M at the playhead |
| Move a boundary | Drag the teal start flag or the orange end flag, or type the time in the table or the inspector |
| Join two tracks | Right-click the start flag of the later one, the join button in its table row, or Delete |
| Listen to a track | Play button in the table row or the inspector (plays from the track start) |
| Listen to a transition | Headphones button (4 s before to 4 s after the start) |
| Zoom | Mouse wheel over the waveform |
| Select a track | Click into it in the waveform or on its table row |
| Undo / redo | Ctrl+Z / Ctrl+Y (or Ctrl+Shift+Z), or the two arrows in the toolbar |

Files can also be dragged into the window.

### Undo

Every change to the cut list is kept, so nothing is lost by trying: dragging a flag,
typing a time, splitting, joining, renaming a track, "Detect again", the titles from
Discogs or from the names file. Ctrl+Z steps back, Ctrl+Y (or Ctrl+Shift+Z) forward;
the tooltips of the toolbar arrows name the step. A new change after an undo drops the
steps that were undone. Esc while you drag a flag puts it back where it was.

The history belongs to the side that is open (up to 200 steps) and lives only in the
program: nothing is written to disk until you save, and opening another side starts a
new history. "Detect again" therefore no longer loses your hand edits for good.

### Loading times

The spectrogram is computed once when a side is loaded, in a background thread. A
37-minute side takes about 2–3 seconds. The level curve and the cuts are ready at the
same moment.

## Track names

Names come from a text file beside the side, one line per track:

```
01. Walking In Jerusalem
02. The Glory Road
03. I'll Live On
```

The file is called `<name>-tracks.txt` (the same name as the audio file, with
`-tracks.txt` instead of `.flac`). Numbering like "01." or "1)" is dropped; a tab
followed by a time or comment is ignored. Empty lines are skipped.

When you save the cut list, the names are written back to this file (only when they
changed), so the next start finds them again.

## Discogs titles and tags

In the left panel under **Discogs**, enter the release number (e.g. `25004809`) or
paste its discogs.com address and press **Load**. The program then:

- uses all tracks of the release, unless the file name names a side ("… Side B",
  "… - B", "(B)"); buttons switch to one side;
- puts the track titles of that side into the track table and "Artist - Album" into
  the cut list (CUE / LosslessCut);
- warns when Discogs lists a different track count, with a button that looks for
  exactly that many tracks;
- when saving the tracks as FLAC, writes a full tag set (ALBUM, ARTIST, DATE, TRACKNUMBER over the whole album — side B continues
  after side A —, ORGANIZATION, GENRE, STYLE, DISCOGS_* …) and names the files
  `NN - Artist - Title.flac`. Optional: an album folder
  `Artist\Artist - Year - Album` inside the target folder.

Titles you edit in the track table win over the Discogs title. "Encoded by" and
the rating are not on Discogs; set them under "Your tags" — they
are remembered. WAV files get the Discogs names but no tags.

The API token is the `DISCOGS_TOKEN` variable in your Windows user environment. Paste it in the Discogs panel and press Save to store it there; "Remove"
deletes it again. Without a token Discogs is still asked, only slower. Downloaded releases are cached in
`VINYLPIPE_CACHE` if set, else in `%LOCALAPPDATA%\vinyl-slicer\discogs-cache`.

Command line: `--discogs 25004809 [--side B] --split tracks`.

## Saving the result

### Cut list beside the side (no re-encoding)

Tick what you need and press "Save cut list" (the files go next to the audio file):

- **CUE file (.cue)** — foobar2000 shows the side as tracks; LosslessCut can import it.
- **LosslessCut project (<name>-proj.llc)** — LosslessCut loads it when the side is
  opened, then exports the segments without re-encoding.
- **RX marker list (.txt)** — the same format as the iZotope RX marker export.

The names file `<name>-tracks.txt` is written beside them.

### Tracks as files

Choose FLAC or WAV and a target folder, then press "Save N tracks as …". A
10 ms fade at every cut avoids audible clicks.

## The command line

The same program works without the window. Open a terminal in the folder of the
.exe and pass one or more sides or folders:

```
vinyl-slicer SIDE.flac
vinyl-slicer FOLDER
vinyl-slicer A.flac B.flac --markers --split tracks --names names.txt
```

Without an output option, the CUE file and the RX marker list are written beside
each side. Existing files are skipped unless `--force` is given.

| Option | Meaning |
| --- | --- |
| `--cue` | write `<name>.cue` |
| `--llc` | write `<name>-proj.llc` |
| `--markers` | write `<name>.txt` (RX marker list) |
| `--split DIR` | also write the tracks as files into DIR (relative: beside the side) |
| `--format flac\|wav` | format for `--split` (default flac) |
| `--names FILE` | track names, one per line; without it `<name>-tracks.txt` beside the side is used |
| `--print` | only show the result, write nothing |
| `--force` | overwrite existing files |
| `--tracks N` | expected track count; 0 = automatic |
| `--sensitivity P` | threshold between groove noise (0) and music (100), default 30 |
| `--min-gap S` | shortest pause in seconds (default 0.8) |
| `--min-track S` | shortest track in seconds (default 20) |
| `--pre-roll S` | pause kept before each track start (default 0.3) |
| `--post-roll S` | tail kept after each track end (default 0.5) |
| `--keep-gaps` | gapless: the pause belongs to the track before (default: left out) |
| `--gui` | open the side in the window instead |
| `--screenshot FILE.png` | start, draw, save a picture of the window and exit (for checks) |

Dragging a file onto the .exe does the same as passing it on the command line.

If a `<name>.txt` RX marker list exists beside the side, every run compares the found
cuts with it and prints the deviation per track plus a total hit rate.

## CUE files

A CUE file has no end time for a track: every track runs until the next track begins
(the last one until the end of the audio file). The pauses between and after the tracks
are therefore part of the track before them when a player reads the CUE file — that
is how the CUE format works, not a mistake in the cut list. `INDEX 01` is the start of
the track; `INDEX 00` marks where the pause before it begins. If you want the tracks
without the pauses, use "Save tracks as files" (FLAC or WAV): these files end where
the music ends. LosslessCut's project file also uses the real ends, so exporting from
LosslessCut gives clean tracks too.

## What does not work (yet)

- Tracks that flow into each other without a pause (a segue) cannot be found by
  level; set a cut by hand there (double-click).
- Very short pieces (under about 30 s) with short pauses may need a hand-set cut.
- LosslessCut loading the `-proj.llc` on its own is documented by LosslessCut (a
  project file named `<name>-proj.llc` beside the media file is loaded when the file
  is opened), but it was not tested here with your installed version; if the segments
  do not appear, import the `.cue` there.

## Building from source

Requires Rust 1.95 or newer (required by eframe).

```
cargo build --release
```

The program is then at `target/release/vinyl-slicer.exe` (or double-click
`build-release.cmd`). `cargo test` runs the tests.

The window title shows the program's version: `Vinyl Slicer v` followed by the number
from the `version` line in `Cargo.toml` (for example `Vinyl Slicer v0.4.0` for this
release) — the one place to change it. A compiled program takes the number in when
it is built, so change the line first and build afterwards.

Dependencies: eframe/egui (window), cpal (playback), symphonia (decoding), hound (WAV),
flacenc (FLAC), rfd (file dialogs), ureq (Discogs and the update check), png (screenshot). The edit history
(`src/history.rs`) has no dependencies.

### Checking the detection after a change

Run the command line on a folder of sides that have a hand-made RX marker list
(`<name>.txt`) beside them, with `--print` so nothing is written:

```
vinyl-slicer FOLDER --print
```

The last lines compare every found track start and end with the marker lists. Note the
totals before a change to the detection and compare them after it; on the reference set
(29 sides) they were: track count right on 28, starts 292 of 300, ends 291 of 300 (±1.5 s).

## Releases

Every version tag that starts with `v` (for example `v0.1.0`) makes GitHub Actions
build the Windows program and attach `vinyl-slicer-windows.zip` to a new release.
Set the same number in the `version` line of `Cargo.toml` before you set the tag:
the built program shows that number in its window title.

Each finished change to the program gets a new version: the next third number for
a fix (for example `v0.2.1`), the next second number for a new feature or a new
look (for example `v0.3.0`).

Before the tag, move the changes from `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md)
into a section `## [X.Y.Z] - YYYY-MM-DD`. That section becomes the text of the GitHub
release and is what the program shows under Updates; the release build stops when it
is missing, and `cargo test` checks that the version in `Cargo.toml` has one.

## License

MIT — see [LICENSE](LICENSE).
