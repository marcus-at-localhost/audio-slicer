//! Command line mode: find the tracks of one or more sides and write cut lists beside them.

use std::path::{Path, PathBuf};

use crate::app::fmt_time;
use crate::audio;
use crate::detect::{self, Settings};
use crate::discogs;
use crate::export::{self, Format, SidecarChoice, Slice};

pub const HELP: &str = "\
Vinyl Slicer - finds the pauses of a vinyl side and writes a cut list.

Usage:
  vinyl-slicer                         open the window
  vinyl-slicer --gui SIDE.wav          open the side in the window
  vinyl-slicer SIDE.wav [...] [options]
  vinyl-slicer FOLDER [...] [options]  all audio files in the folder (not recursive)

Without an output option, the CUE file and the RX marker list are written beside
the side. Dropping a file onto the .exe does the same.

Output:
  --cue                CUE file <name>.cue (foobar2000, LosslessCut import)
  --llc                LosslessCut project <name>-proj.llc (LosslessCut loads it by itself)
  --markers            RX marker list <name>.txt (like the iZotope RX export)
  --split DIR          also write the tracks as files into DIR
                       (a relative DIR lies beside the side)
  --format F          format for --split: flac (default), wav, or copy = the
                       source format cut without re-encoding (needs ffmpeg)
  --names FILE         track names, one line per track (e.g. copied from Discogs);
                       without it, <name>-tracks.txt beside the side is read if it
                       exists; the names go into the CUE file, the project and the file names
  --discogs REF        Discogs release (ID, [r123] or URL): titles from Discogs, and the
                       --split FLAC files get the full Discogs tag set and are named
                       \"NN - Artist - Title\"; token from DISCOGS_TOKEN
  --side X             vinyl side of the release in this file (A, B, ...); default: from
                       the file name (\"... Side B\", \"... - B\"), else all tracks
  --print              only show the result, write nothing
  --force              overwrite existing files (otherwise they are skipped)

Detection:
  --tracks N           expected track count (e.g. from Discogs); 0 = automatic
  --sensitivity P      threshold between groove noise (0) and music (100), default 30
  --min-gap S          shortest pause in seconds (default 0.8)
  --min-track S        shortest track in seconds (default 20)
  --pre-roll S         pause kept before each track start (default 0.3)
  --post-roll S        tail kept after each track end (default 0.5)
  --keep-gaps          cut gapless: the pause stays on the track before
                       (default: pauses left out, like hand-made RX regions)

If an RX marker list (<name>.txt) lies beside the side, every detected track start and
end is compared with it (columns \"Start/End vs RX\").
";

const AUDIO_EXT: &[&str] = &["wav", "flac", "aif", "aiff", "mp3", "ogg", "m4a", "caf", "mka"];

pub struct Options {
    pub inputs: Vec<PathBuf>,
    pub settings: Settings,
    pub choice: SidecarChoice,
    pub split: Option<PathBuf>,
    pub format: Format,
    pub print_only: bool,
    pub force: bool,
    /// Track names, one per line: the "<name>-tracks.txt" beside the side unless given.
    pub names: Option<PathBuf>,
    /// Discogs release to take titles and tags from.
    pub discogs: Option<u64>,
    /// Vinyl side of that release ("A", "B", ...); None = guess.
    pub side: Option<String>,
    /// Undocumented: print the analysis level curve between two times (seconds).
    pub debug_levels: Option<(f64, f64)>,
}

/// What `main` should do with the command line.
pub enum Mode {
    Gui { open: Option<PathBuf>, screenshot: Option<PathBuf> },
    Cli(Options),
    Help,
}

pub fn parse(args: Vec<String>) -> Result<Mode, String> {
    let mut o = Options {
        inputs: Vec::new(),
        settings: Settings::default(),
        choice: SidecarChoice { cue: false, llc: false, markers: false },
        split: None,
        format: Format::Flac,
        print_only: false,
        force: false,
        names: None,
        discogs: None,
        side: None,
        debug_levels: None,
    };
    let mut gui = false;
    let mut screenshot = None;
    let mut it = args.into_iter();
    fn num(it: &mut impl Iterator<Item = String>, name: &str) -> Result<f32, String> {
        let v = it.next().ok_or(format!("{name} needs a value"))?;
        v.replace(',', ".").parse().map_err(|_| format!("{name}: {v:?} is not a number"))
    }
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" | "/?" => return Ok(Mode::Help),
            "--gui" => gui = true,
            "--screenshot" => screenshot = Some(PathBuf::from(it.next().ok_or("--screenshot needs a file")?)),
            "--cue" => o.choice.cue = true,
            "--llc" => o.choice.llc = true,
            "--markers" => o.choice.markers = true,
            "--split" => o.split = Some(PathBuf::from(it.next().ok_or("--split needs a folder")?)),
            "--format" => {
                o.format = match it.next().as_deref().map(str::to_ascii_lowercase).as_deref() {
                    Some("flac") => Format::Flac,
                    Some("wav") => Format::Wav,
                    Some("copy" | "original") => Format::Copy,
                    _ => return Err("--format: flac, wav or copy".into()),
                }
            }
            "--print" | "--dry-run" => o.print_only = true,
            "--force" => o.force = true,
            "--names" => o.names = Some(PathBuf::from(it.next().ok_or("--names needs a file")?)),
            "--discogs" => {
                let v = it.next().ok_or("--discogs needs a release ID or URL")?;
                o.discogs = Some(crate::discogs::parse_release_ref(&v).ok_or(format!("--discogs: {v:?} is not a Discogs release"))?);
            }
            "--side" => o.side = Some(it.next().ok_or("--side needs a letter")?.trim().to_ascii_uppercase()),
            "--tracks" => o.settings.track_count = num(&mut it, "--tracks")?.max(0.0) as u32,
            "--sensitivity" => {
                let v = num(&mut it, "--sensitivity")?;
                o.settings.sensitivity = (if v > 1.0 { v / 100.0 } else { v }).clamp(0.05, 0.75);
            }
            "--min-gap" => o.settings.min_gap = num(&mut it, "--min-gap")?.max(0.1),
            "--min-track" => o.settings.min_track = num(&mut it, "--min-track")?.max(1.0),
            "--pre-roll" => o.settings.pre_roll = num(&mut it, "--pre-roll")?.max(0.0),
            "--post-roll" => o.settings.post_roll = num(&mut it, "--post-roll")?.max(0.0),
            "--debug-levels" => {
                let from = num(&mut it, "--debug-levels")? as f64;
                let to = num(&mut it, "--debug-levels")? as f64;
                o.debug_levels = Some((from, to));
            }
            "--drop-gaps" => o.settings.gapless = false,
            "--keep-gaps" | "--gapless" => o.settings.gapless = true,
            s if s.starts_with("--") => return Err(format!("Unknown option {s} (help: --help)")),
            _ => o.inputs.push(PathBuf::from(a)),
        }
    }
    if screenshot.is_some() || gui || o.inputs.is_empty() {
        return Ok(Mode::Gui { open: o.inputs.into_iter().next(), screenshot });
    }
    if !(o.choice.cue || o.choice.llc || o.choice.markers) {
        o.choice = SidecarChoice { cue: true, llc: false, markers: true };
    }
    Ok(Mode::Cli(o))
}

fn expand(inputs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in inputs {
        if p.is_dir() {
            let mut files: Vec<PathBuf> = std::fs::read_dir(p)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|f| {
                    f.is_file()
                        && f.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| AUDIO_EXT.contains(&e.to_ascii_lowercase().as_str()))
                })
                .collect();
            files.sort();
            out.extend(files);
        } else {
            out.push(p.clone());
        }
    }
    out
}

/// Totals of the comparison with existing RX marker lists.
#[derive(Default)]
struct Score {
    sides: usize,
    regions: usize,
    hits: usize,
    abs_sum: f64,
    end_hits: usize,
    end_abs_sum: f64,
    count_ok: usize,
}

pub fn run(o: Options) -> i32 {
    let files = expand(&o.inputs);
    if files.is_empty() {
        eprintln!("No audio files found.");
        return 2;
    }
    let mut failed = 0;
    let mut score = Score::default();
    let release = match o.discogs.map(load_release) {
        Some(Err(e)) => {
            eprintln!("Discogs: {e}");
            return 1;
        }
        Some(Ok(r)) => Some(r),
        None => None,
    };
    for f in &files {
        if let Err(e) = side(f, &o, release.as_ref(), &mut score) {
            eprintln!("  ERROR: {e}");
            failed += 1;
        }
    }
    if score.sides > 0 {
        println!(
            "\nComparison with existing RX marker lists: {} sides, track count right on {}\n  Track starts: {} of {} found (±1.5 s), mean deviation {:.2} s\n  Track ends:   {} of {} found (±1.5 s), mean deviation {:.2} s",
            score.sides,
            score.count_ok,
            score.hits,
            score.regions,
            score.abs_sum / score.hits.max(1) as f64,
            score.end_hits,
            score.regions,
            score.end_abs_sum / score.end_hits.max(1) as f64
        );
    }
    if failed > 0 { 1 } else { 0 }
}

/// The difference with the smallest magnitude.
fn nearest(d: impl Iterator<Item = f64>) -> f64 {
    d.fold(f64::INFINITY, |m, d| if d.abs() < m.abs() { d } else { m })
}

/// A Discogs release ready for tagging: summary, album name, tags per track, sides.
struct Loaded {
    summary: String,
    album: String,
    tags: Vec<discogs::Tags>,
    sides: Vec<(String, Vec<usize>)>,
}

fn load_release(id: u64) -> Result<Loaded, String> {
    let client = discogs::Client::new();
    if !client.has_token() {
        println!("Note: no {} set - Discogs is asked without a token (slower rate limit).", discogs::TOKEN_ENV);
    }
    let rel = discogs::fetch(&client, id)?;
    let opts = discogs::AlbumOptions { added: discogs::now_added(), ..discogs::load_options() };
    let l = Loaded {
        summary: discogs::summary(&rel.json),
        album: discogs::album_name(&rel.json),
        tags: discogs::build_album_tags(&rel, &opts),
        sides: discogs::sides(&rel.json),
    };
    println!("Discogs release {id}: {} ({} tracks)", l.summary, l.tags.len());
    Ok(l)
}

fn side(path: &Path, o: &Options, release: Option<&Loaded>, score: &mut Score) -> Result<(), String> {
    println!("\n{}", path.display());
    let a = audio::load(path)?;
    let an = detect::analyse(&a);
    if let Some((from, to)) = o.debug_levels {
        let line: Vec<String> = (((from / detect::HOP_S) as usize)..((to / detect::HOP_S) as usize).min(an.db.len()))
            .step_by(10)
            .map(|i| format!("{}:{:.0}", fmt_time(i as f64 * detect::HOP_S), an.db[i]))
            .collect();
        let locked = detect::locked_groove(&an.db).map(|i| fmt_time(i as f64 * detect::HOP_S));
        println!("  floor {:.1} music {:.1} locked groove {:?}\n  {}", an.floor_db, an.music_db, locked, line.join(" "));
        return Ok(());
    }
    let d = detect::detect(&an, a.duration(), &o.settings);
    let (start, end, cuts) = detect::place(&d, a.duration(), &o.settings);
    let pairs: Vec<(f64, f64)> = cuts.iter().map(|c| (c.pos, c.gap_start)).collect();
    let regions = detect::regions(start, end, &pairs, &o.settings);
    let mut slices: Vec<Slice> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| Slice { start: r.0, end: r.1, title: format!("Track {:02}", i + 1) })
        .collect();

    println!(
        "  {} · {} Hz · {} bit · {} channels · groove noise {:.0} dB · music {:.0} dB · threshold {:.0} dB",
        fmt_time(a.duration()),
        a.rate,
        a.bits,
        a.channels,
        an.floor_db,
        an.music_db,
        d.threshold_db
    );
    if !d.note.is_empty() {
        println!("  Note: {}", d.note);
    }

    let paths = export::sidecars(path);
    // Track names: --names FILE, else the list beside the side.
    let names = o
        .names
        .as_deref()
        .map(|p| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display())))
        .unwrap_or_else(|| std::fs::read_to_string(&paths.names).map_err(|_| String::new()));
    match names {
        Ok(text) => {
            let names = export::parse_track_names(&text);
            let n = names.len().min(slices.len());
            for (s, name) in slices.iter_mut().zip(&names).take(n) {
                s.title = name.clone();
            }
            if n > 0 {
                println!("  {} track names taken from {}", n, o.names.as_deref().unwrap_or(&paths.names).display());
            }
        }
        Err(e) if !e.is_empty() => eprintln!("  Warning: track names not readable: {e}"),
        Err(_) => {}
    }
    // Discogs: titles of the matching side; the --split files get the full tag set.
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut slice_tags: Vec<Option<discogs::Tags>> = vec![None; slices.len()];
    if let Some(r) = release {
        let side = o.side.clone().unwrap_or_else(|| discogs::guess_side(&r.sides, &stem));
        let titles = discogs::side_titles(&r.tags, &r.sides, &side);
        let label = if side.is_empty() || side == discogs::ALL_SIDES { "all tracks".to_string() } else { format!("side {side}") };
        println!("  Discogs {label}: {} tracks, detected {}", titles.len(), slices.len());
        if titles.len() != slices.len() {
            println!("  Warning: track count differs - try --tracks {}", titles.len());
        }
        for (s, t) in slices.iter_mut().zip(&titles) {
            s.title = t.clone();
        }
        let names: Vec<String> = slices.iter().map(|s| s.title.clone()).collect();
        slice_tags = discogs::slice_tags(&r.tags, &r.sides, &side, &names);
    }
    let reference = std::fs::read_to_string(&paths.markers).ok().and_then(|t| export::parse_rx_markers(&t).ok());
    println!(
        "  #   {:>10}  {:>10}  {:>9}  Start found{}",
        "Start",
        "End",
        "Length",
        if reference.is_some() { "     Start vs RX  End vs RX" } else { "" }
    );
    for (i, s) in slices.iter().enumerate() {
        let cut = if i == 0 {
            if s.start > 0.05 { "after lead-in".to_string() } else { "at file start".to_string() }
        } else {
            let c = cuts[i - 1].confidence;
            format!("{} ({:.0} %)", if c >= 0.6 { "after pause" } else { "CHECK pause" }, c * 100.0)
        };
        let delta = reference
            .as_ref()
            .map(|r| {
                let d = nearest(r.iter().map(|x| s.start - x.0));
                let e = nearest(r.iter().map(|x| s.end - x.1));
                format!("  {d:+8.2} s    {e:+8.2} s")
            })
            .unwrap_or_default();
        println!(
            "  {:02}  {:>10}  {:>10}  {:>9}  {:<18}{}",
            i + 1,
            fmt_time(s.start),
            fmt_time(s.end),
            fmt_time(s.end - s.start),
            cut,
            delta
        );
    }
    if let Some(r) = &reference {
        let deltas: Vec<f64> = r
            .iter()
            .map(|x| slices.iter().map(|s| s.start - x.0).fold(f64::INFINITY, |m, d| if d.abs() < m.abs() { d } else { m }))
            .collect();
        let hits: Vec<f64> = deltas.iter().copied().filter(|d| d.abs() <= 1.5).collect();
        let end_hits: Vec<f64> = r
            .iter()
            .map(|x| nearest(slices.iter().map(|s| s.end - x.1)))
            .filter(|d| d.abs() <= 1.5)
            .collect();
        score.end_hits += end_hits.len();
        score.end_abs_sum += end_hits.iter().map(|d| d.abs()).sum::<f64>();
        score.sides += 1;
        score.regions += r.len();
        score.hits += hits.len();
        score.abs_sum += hits.iter().map(|d| d.abs()).sum::<f64>();
        if r.len() == slices.len() {
            score.count_ok += 1;
        }
        println!(
            "  RX marker list: {} regions, detected {} tracks, {} starts and {} ends found",
            r.len(),
            slices.len(),
            hits.len(),
            end_hits.len()
        );
    }

    if o.print_only {
        return Ok(());
    }
    let mut choice = o.choice;
    for (flag, p) in [(&mut choice.cue, &paths.cue), (&mut choice.llc, &paths.llc), (&mut choice.markers, &paths.markers)] {
        if *flag && p.exists() && !o.force {
            println!("  skipped, exists already (--force overwrites): {}", p.display());
            *flag = false;
        }
    }
    let name = release.map(|r| r.album.clone()).unwrap_or(stem);
    for w in export::write_sidecars(path, &name, &slices, choice)? {
        println!("  written: {}", w.display());
    }
    if !o.print_only {
        // Never replace a hand-kept names file silently: only write it when it is new
        // or the names really changed.
        let titles: Vec<String> = slices.iter().map(|s| s.title.clone()).collect();
        let changed = !paths.names.exists() || std::fs::read_to_string(&paths.names).map(|t| export::parse_track_names(&t) != titles).unwrap_or(true);
        if changed {
            export::write_track_names(&paths.names, &titles)?;
            println!("  written: {}", paths.names.display());
        }
    }
    if let Some(dir) = &o.split {
        let dir = if dir.is_relative() { path.parent().unwrap_or(Path::new(".")).join(dir) } else { dir.clone() };
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (i, s) in slices.iter().enumerate() {
            let tags = slice_tags[i].as_ref();
            let out = dir.join(export::named_slice(i, s, tags, &o.format.ext(Some(path))));
            if out.exists() && !o.force {
                println!("  skipped, exists already: {}", out.display());
                continue;
            }
            export::write_slice(&a, s, i + 1, slices.len(), o.format, 0.01, tags, &out)?;
            println!("  written: {}", out.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_side_end_to_end() {
        let dir = std::env::temp_dir().join("vinyl-slicer-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("The Testers - Demo.wav");
        let a = audio::demo();
        let spec = hound::WavSpec { channels: 2, sample_rate: a.rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&wav, spec).unwrap();
        for v in a.samples.iter() {
            w.write_sample((v * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();

        let Mode::Cli(o) = parse(vec![wav.display().to_string()]).unwrap() else { panic!("expected CLI mode") };
        assert_eq!(run(o), 0);
        let cue = std::fs::read_to_string(dir.join("The Testers - Demo.cue")).unwrap();
        assert_eq!(cue.matches("TRACK ").count(), 5, "{cue}");
        assert!(cue.contains("PERFORMER \"The Testers\""));
        // Default output: CUE file and RX marker list, no LosslessCut project.
        assert!(!dir.join("The Testers - Demo-proj.llc").exists());
        let rx = export::parse_rx_markers(&std::fs::read_to_string(dir.join("The Testers - Demo.txt")).unwrap()).unwrap();
        assert_eq!(rx.len(), 5);
        let Mode::Cli(o) = parse(vec![wav.display().to_string(), "--llc".into()]).unwrap() else { panic!() };
        assert_eq!(run(o), 0);
        let llc = std::fs::read_to_string(dir.join("The Testers - Demo-proj.llc")).unwrap();
        assert_eq!(llc.matches("\"start\"").count(), 5);
        // A second run must not replace the files without --force.
        let before = std::fs::metadata(dir.join("The Testers - Demo.cue")).unwrap().modified().unwrap();
        let Mode::Cli(o) = parse(vec![dir.display().to_string(), "--markers".into()]).unwrap() else { panic!() };
        assert_eq!(run(o), 0);
        assert_eq!(std::fs::metadata(dir.join("The Testers - Demo.cue")).unwrap().modified().unwrap(), before);
        // The marker list now exists and is used as reference.
        let Mode::Cli(o) = parse(vec![wav.display().to_string(), "--print".into()]).unwrap() else { panic!() };
        assert_eq!(run(o), 0);
        // Track names from a file: they land in the CUE sheet and the slice file names.
        let names = dir.join("names.txt");
        std::fs::write(&names, "01. First One\nSecond One\n3) Third One\nFourth One\n5. Fifth One\n").unwrap();
        let split = dir.join("slices");
        let args = vec![wav.display().to_string(), "--names".into(), names.display().to_string(), "--split".into(), split.display().to_string(), "--force".into()];
        let Mode::Cli(o) = parse(args).unwrap() else { panic!() };
        assert_eq!(run(o), 0);
        let cue = std::fs::read_to_string(dir.join("The Testers - Demo.cue")).unwrap();
        assert!(cue.contains("TITLE \"First One\""), "{cue}");
        assert!(cue.contains("TITLE \"Fifth One\""), "{cue}");
        assert!(split.join("03 - Third One.flac").exists());
        let written = std::fs::read_to_string(dir.join("The Testers - Demo-tracks.txt")).unwrap();
        assert_eq!(written, "First One\r\nSecond One\r\nThird One\r\nFourth One\r\nFifth One\r\n");
        // Without --names the list beside the side is read.
        std::fs::remove_file(&names).unwrap();
        let Mode::Cli(o) = parse(vec![wav.display().to_string(), "--print".into()]).unwrap() else { panic!() };
        assert_eq!(run(o), 0);
        // A names file with fewer lines than tracks: the rest keeps "Track NN".
        std::fs::write(&paths_placeholder(&dir), "Only One\n").unwrap();
        let Mode::Cli(o) = parse(vec![wav.display().to_string(), "--print".into()]).unwrap() else { panic!() };
        assert_eq!(run(o), 0);
    }

    fn paths_placeholder(dir: &Path) -> PathBuf {
        dir.join("The Testers - Demo-tracks.txt")
    }
}
