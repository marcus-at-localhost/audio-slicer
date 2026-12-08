//! The window's state and the operations on it: loading, detection, track boundaries,
//! Discogs and export. The workstation layout itself is drawn in `panels` (toolbar,
//! inspector, track table, status bar) and `wave` (waveform workspace), with the shared
//! components of `crate::ui`.

mod panels;
mod updates;
mod wave;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32};

use crate::audio::{self, AudioData};
use crate::detect::{self, Analysis, Settings};
use crate::discogs;
use crate::export::{self, Format, Slice};
use crate::history::History;
use crate::player::Player;
use crate::ui::widgets::Tone;

const PEAK_BLOCK: usize = 256;

pub struct Peaks {
    data: Vec<[f32; 2]>,
}

impl Peaks {
    fn build(a: &AudioData) -> Self {
        let ch = a.channels;
        let data = a
            .samples
            .chunks(PEAK_BLOCK * ch)
            .map(|block| {
                let mut lo = 0f32;
                let mut hi = 0f32;
                for v in block {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
                [lo, hi]
            })
            .collect();
        Self { data }
    }
}

struct Loaded {
    audio: AudioData,
    peaks: Peaks,
    analysis: Analysis,
    spectro: Spectro,
}

/// In-place radix-2 fast Fourier transform (length must be a power of two).
fn fft_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    if n <= 1 || !n.is_power_of_two() {
        return;
    }
    // Bit-reversal permutation.
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = (i as u32).reverse_bits() >> (32 - bits);
        let j = j as usize;
        if j > i {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let mut cr = 1f32;
            let mut ci = 0f32;
            for k in 0..len / 2 {
                let ur = re[i + k];
                let ui = im[i + k];
                let vr = re[i + k + len / 2] * cr - im[i + k + len / 2] * ci;
                let vi = re[i + k + len / 2] * ci + im[i + k + len / 2] * cr;
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + len / 2] = ur - vr;
                im[i + k + len / 2] = ui - vi;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// A spectrogram over the whole side (as iZotope RX shows it below the waveform):
/// one column per time slice, one row per frequency band, logarithmic in frequency
/// (30 Hz - 16 kHz) and in level, so hiss, crackle and the music body are all visible.
struct Spectro {
    /// Columns (time) x rows (frequency); row 0 = highest frequency.
    cols: usize,
    rows: usize,
    db: Vec<f32>,
}

/// Number of rows (frequency bands, logarithmically spaced).
const SPEC_ROWS: usize = 128;
/// Seconds per spectrogram column.
const SPEC_HOP_S: f64 = 0.05;

impl Spectro {
    fn build(a: &AudioData) -> Self {
        let rate = a.rate as f64;
        let ch = a.channels.max(1);
        let hop = ((rate * SPEC_HOP_S).round() as usize).max(1);
        let cols = a.frames() / hop + 1;
        let rows = SPEC_ROWS;
        let f_min = 30.0f64;
        let f_max = (16_000.0f64).min(rate * 0.45);
        let band_of = move |f: f64| -> Option<usize> {
            if f < f_min || f > f_max {
                return None;
            }
            let x = (f / f_min).log2() / (f_max / f_min).log2();
            Some(((1.0 - x) * (rows - 1) as f64).round() as usize)
        };
        let mut db = vec![-100f32; cols * rows];
        // A power of two, so the fast Fourier transform can be used.
        let win_len = 2048usize.min(1usize << (hop * 4).max(2).ilog2());
        let hann: Vec<f32> = (0..win_len).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / win_len as f64).cos()) as f32).collect();
        let mut re = vec![0f32; win_len];
        let mut im = vec![0f32; win_len];
        // Which output bins belong to which log-spaced band (prepared once).
        let mut band_bins: Vec<Vec<usize>> = vec![Vec::new(); rows];
        for k in 0..win_len / 2 {
            let f = k as f64 * rate / win_len as f64;
            if let Some(b) = band_of(f) {
                band_bins[b].push(k);
            }
        }
        let mut band_energy = vec![0f64; rows];
        let s = &a.samples;
        for c in 0..cols {
            let base = c * hop;
            if base + win_len > a.frames() {
                break;
            }
            // Windowed mono mix of this slice.
            for n in 0..win_len {
                let f = (base + n) * ch;
                let mut m = 0f32;
                for k in 0..ch {
                    m += s[f + k];
                }
                re[n] = m / ch as f32 * hann[n];
                im[n] = 0.0;
            }
            fft_in_place(&mut re, &mut im);
            band_energy.fill(0.0);
            for (b, bins) in band_bins.iter().enumerate() {
                if bins.is_empty() {
                    continue;
                }
                let mut e = 0f64;
                for &k in bins {
                    e += (re[k] * re[k] + im[k] * im[k]) as f64;
                }
                band_energy[b] = e / bins.len() as f64;
            }
            for (b, e) in band_energy.iter().enumerate() {
                if *e > 0.0 {
                    db[c * rows + b] = (10.0 * (e + 1e-12).log10()) as f32;
                }
            }
        }
        let max = db.iter().copied().fold(f32::MIN, f32::max).max(-40.0);
        for v in db.iter_mut() {
            *v -= max;
        }
        Self { cols, rows, db }
    }

    /// Colour of one cell, like RX: blue (quiet) -> cyan -> green -> yellow -> red (loud).
    fn color(v: f32) -> Color32 {
        let t = (1.0 + v / 80.0).clamp(0.0, 1.0);
        let (r, g, b) = if t < 0.25 {
            let k = t / 0.25;
            (10.0 + 10.0 * k, 20.0 + 100.0 * k, 90.0 + 120.0 * k)
        } else if t < 0.5 {
            let k = (t - 0.25) / 0.25;
            (20.0 + 20.0 * k, 120.0 + 110.0 * k, 210.0 - 100.0 * k)
        } else if t < 0.75 {
            let k = (t - 0.5) / 0.25;
            (40.0 + 200.0 * k, 230.0 - 40.0 * k, 110.0 - 60.0 * k)
        } else {
            let k = (t - 0.75) / 0.25;
            (240.0 + 15.0 * k, 190.0 - 110.0 * k, 50.0 - 20.0 * k)
        };
        Color32::from_rgb(r as u8, g as u8, b as u8)
    }
}

type LoadSlot = Arc<Mutex<Option<Result<Loaded, String>>>>;

#[derive(Clone, PartialEq)]
struct Cut {
    /// Where the next track starts.
    pos: f64,
    /// Where the pause before it begins (equals `pos` for hand-set cuts).
    gap_start: f64,
    confidence: f32,
    manual: bool,
}

/// Label of the history step made when the detection runs on its own because a
/// setting changed; such steps are coalesced, so one slider drag is one step.
const AUTO_DETECT: &str = "Detection settings changed";

/// Everything Undo restores: the cut list with its titles, whether it was edited
/// by hand, and the detection settings and threshold that produced it.
#[derive(Clone, PartialEq)]
struct Doc {
    cuts: Vec<Cut>,
    start_overrides: BTreeMap<usize, f64>,
    end_overrides: BTreeMap<usize, f64>,
    side_start: f64,
    side_end: f64,
    titles: Vec<String>,
    album: String,
    edited: bool,
    settings: Settings,
    applied: Settings,
    threshold_db: f32,
    detect_note: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    /// Start marker of track i (0-based).
    Start(usize),
    /// End marker of track i (0-based).
    End(usize),
}

#[derive(Clone, Copy)]
enum Drag {
    Handle(Handle),
    Pan { view_start: f64, x: f32 },
}

#[derive(Default)]
struct ExportStatus {
    done: usize,
    total: usize,
    error: Option<String>,
    finished: bool,
    folder: PathBuf,
}

/// A loaded Discogs release and the side of it that this file holds.
struct DiscogsState {
    release: discogs::Release,
    summary: String,
    album: String,
    sides: Vec<(String, Vec<usize>)>,
    side: String,
}

type DiscogsSlot = Arc<Mutex<Option<Result<discogs::Release, String>>>>;

struct Shot {
    path: PathBuf,
    frame: u32,
    requested: bool,
    slot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
}

pub struct SlicerApp {
    audio: Option<Arc<AudioData>>,
    peaks: Option<Peaks>,
    analysis: Option<Analysis>,
    spectro: Option<Arc<Spectro>>,
    /// 0 = waveform only, 1 = spectrogram only; in between both are blended.
    spectro_mix: f32,
    settings: Settings,
    applied: Settings,
    threshold_db: f32,
    side_start: f64,
    side_end: f64,
    cuts: Vec<Cut>,
    /// Hand-moved start markers per track (track index -> time).
    start_overrides: std::collections::BTreeMap<usize, f64>,
    /// Hand-moved end markers per track (track index -> time).
    end_overrides: std::collections::BTreeMap<usize, f64>,
    /// Every state of the cut list since the side was loaded (Undo / Redo).
    history: History<Doc>,
    titles: Vec<String>,
    album: String,
    edited: bool,
    selected: Option<usize>,
    detect_note: String,
    view_start: f64,
    view_len: f64,
    drag: Option<Drag>,
    player: Player,
    loading: Option<(String, LoadSlot)>,
    format: Format,
    out_dir: Option<PathBuf>,
    sidecar: export::SidecarChoice,
    fades: bool,
    export_job: Option<Arc<Mutex<ExportStatus>>>,
    status: String,
    shot: Option<Shot>,
    discogs_ref: String,
    discogs_job: Option<DiscogsSlot>,
    discogs: Option<DiscogsState>,
    discogs_error: String,
    /// Current Discogs token and whether it lives in the user environment (removable here).
    token: Option<String>,
    token_in_user_env: bool,
    token_input: String,
    token_msg: String,
    tag_opts: discogs::AlbumOptions,
    /// Write the Discogs tags into the FLAC slices and name them "NN - Artist - Title".
    discogs_tag: bool,
    /// Put the slices into "<Artist>\<Artist> - <Year> - <Album>" inside the target folder.
    album_folder: bool,
    /// ffmpeg for cutting without re-encoding (None = not found).
    ffmpeg: Option<PathBuf>,

    // Presentation state of the workstation layout (not saved, no effect on output).
    /// Level curve, threshold and pause shading over the waveform.
    show_level: bool,
    show_inspector: bool,
    open_detect: bool,
    open_discogs: bool,
    open_save: bool,
    /// Scroll the inspector to the save group once (toolbar "Save & export").
    scroll_to_save: bool,
    /// Scroll the track table to this row once (selection made in the waveform).
    scroll_table_to: Option<usize>,
    /// Settings were changed after hand edits; detection waits for "Detect again".
    settings_pending: bool,
    /// Why the last file could not be opened.
    load_error: Option<String>,
    cutlist_result: Option<Result<String, String>>,
    export_result: Option<Result<String, String>>,
    /// Give the inspector's title field keyboard focus once (screenshot review).
    focus_title_once: bool,
    /// Screenshot review only: egui paints keyboard focus only in a window that has the
    /// system focus, and the check window never has it. This pretends it has, so the
    /// focus outline and cursor can be inspected in a picture.
    emulate_focus: bool,
    /// The Updates group is open.
    open_updates: bool,
    /// Check for updates: settings, the last answer and the running check.
    updates: updates::Updates,
}

impl SlicerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, screenshot: Option<PathBuf>) -> Self {
        crate::ui::theme::apply(&cc.egui_ctx);

        let mut app = Self::fresh(screenshot);
        if let Some(p) = open {
            app.start_loading(p);
        } else if app.shot.is_some() {
            app.screenshot_state(&cc.egui_ctx);
        }
        app
    }

    /// A window before anything is loaded.
    fn fresh(screenshot: Option<PathBuf>) -> Self {
        // The review picture never goes on the network and ignores saved update state.
        let offline = screenshot.is_some();
        Self {
            audio: None,
            peaks: None,
            analysis: None,
            spectro: None,
            // The standard view ("Both" in the View menu): the waveform blended with the
            // spectrogram, with the detection overlay on it.
            spectro_mix: 0.5,
            settings: Settings::default(),
            applied: Settings::default(),
            threshold_db: -60.0,
            side_start: 0.0,
            side_end: 0.0,
            cuts: Vec::new(),
            start_overrides: Default::default(),
            end_overrides: Default::default(),
            history: History::new(),
            titles: Vec::new(),
            album: String::new(),
            edited: false,
            selected: None,
            detect_note: String::new(),
            view_start: 0.0,
            view_len: 1.0,
            drag: None,
            player: Player::new(),
            loading: None,
            format: Format::Flac,
            out_dir: None,
            sidecar: export::SidecarChoice { cue: true, llc: false, markers: true },
            fades: true,
            export_job: None,
            status: "Open an audio file or drop it into the window.".into(),
            discogs_ref: String::new(),
            discogs_job: None,
            discogs: None,
            discogs_error: String::new(),
            token: discogs::env_token(),
            token_in_user_env: discogs::user_token().is_some(),
            token_input: String::new(),
            token_msg: String::new(),
            tag_opts: discogs::load_options(),
            discogs_tag: true,
            album_folder: false,
            ffmpeg: crate::ffmpeg::find(),
            shot: screenshot.map(|path| Shot {
                path,
                frame: 0,
                requested: false,
                slot: Arc::new(Mutex::new(None)),
            }),
            show_level: true,
            show_inspector: true,
            open_detect: false,
            open_discogs: false,
            open_save: true,
            scroll_to_save: false,
            scroll_table_to: None,
            settings_pending: false,
            load_error: None,
            cutlist_result: None,
            export_result: None,
            focus_title_once: false,
            emulate_focus: false,
            open_updates: false,
            updates: updates::Updates::new(offline),
        }
    }

    /// The demo state that `--screenshot` captures. For design review,
    /// VINYL_SLICER_SHOT_STATE picks other states (comma separated: empty, loading,
    /// error, none, gap, detection, export, results, focus) and VINYL_SLICER_SHOT_ZOOM
    /// an enlarged UI scale; see docs/ui-design.md. Without them nothing changes.
    fn screenshot_state(&mut self, ctx: &egui::Context) {
        let states = std::env::var("VINYL_SLICER_SHOT_STATE").unwrap_or_default().to_ascii_lowercase();
        let has = |s: &str| states.split(',').any(|x| x.trim() == s);
        if let Some(z) = std::env::var("VINYL_SLICER_SHOT_ZOOM").ok().and_then(|z| z.trim().parse::<f32>().ok()) {
            ctx.set_zoom_factor(z.clamp(0.5, 3.0));
        }
        if has("empty") {
            return;
        }
        if has("loading") {
            self.loading = Some(("Side A.flac".into(), Arc::new(Mutex::new(None))));
            self.status = "Loading and analysing Side A.flac …".into();
            return;
        }
        if has("error") {
            let e = "Side A.mp4: no audio track found that can be decoded.".to_string();
            self.status = format!("Error: {e}");
            self.load_error = Some(e);
            return;
        }
        let a = audio::demo();
        let spectro = Spectro::build(&a);
        let loaded = Loaded { peaks: Peaks::build(&a), analysis: detect::analyse(&a), spectro, audio: a };
        self.set_loaded(loaded);
        self.settings.track_count = 5;
        self.redetect("Detected again");
        self.player.seek(41.3);
        if !has("none") {
            self.selected = Some(2);
        }
        if has("gap") {
            // The timeline is zoomed onto the longest pause, with music on both
            // sides, so a picture can show the two flags and the shaded gap.
            let zoom = self.cuts.iter().enumerate().max_by(|(_, a), (_, b)| {
                (a.pos - a.gap_start).partial_cmp(&(b.pos - b.gap_start)).unwrap_or(std::cmp::Ordering::Equal)
            }).map(|(i, cut)| (i, cut.gap_start, cut.pos));
            if let Some((i, gap_start, pos)) = zoom {
                let pad = 7.0;
                self.show_range(gap_start - pad, pos + pad);
                self.player.seek((gap_start + pos) * 0.5);
                self.selected = Some(i + 1);
            }
        }
        if has("history") {
            // A moved start flag, taken back: the status bar says so and both
            // toolbar steps are available.
            let s = self.slices().get(2).map(|r| r.0).unwrap_or(41.3);
            self.set_start(2, Some(s + 0.4));
            self.edited = true;
            self.record("Start flag of track 03 moved");
            self.undo();
        }
        if has("detection") {
            self.open_detect = true;
            self.open_discogs = true;
            self.open_save = false;
            self.show_level = true;
            self.spectro_mix = 0.5;
        }
        if has("export") {
            self.open_save = true;
            self.scroll_to_save = true;
            self.export_job = Some(Arc::new(Mutex::new(ExportStatus { done: 2, total: 5, ..Default::default() })));
        }
        if has("results") {
            self.open_save = true;
            self.scroll_to_save = true;
            self.cutlist_result = Some(Err("Demo.cue: access denied".into()));
            self.export_result = Some(Ok("5 tracks saved in D:\\Music\\Demo".into()));
        }
        if has("focus") {
            self.focus_title_once = true;
            self.emulate_focus = true;
        }
        if has("update") {
            // A newer version was found by the background check: the note in the status
            // bar and the open Updates group with its release notes (no network).
            self.open_save = false;
            self.open_updates = true;
            self.updates.scroll_to = true;
            self.updates.prefs.last_check = 1_796_720_400; // 2026-12-08 09:00 UTC
            self.updates.found = Some(updates::demo_found());
        }
    }

    // ------------------------------------------------------------------ loading

    fn start_loading(&mut self, path: PathBuf) {
        let slot: LoadSlot = Arc::new(Mutex::new(None));
        let out = slot.clone();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        std::thread::spawn(move || {
            let r = audio::load(&path).map(|audio| {
                let spectro = Spectro::build(&audio);
                Loaded { peaks: Peaks::build(&audio), analysis: detect::analyse(&audio), spectro, audio }
            });
            *out.lock().unwrap() = Some(r);
        });
        self.status = format!("Loading and analysing {name} …");
        self.load_error = None;
        self.loading = Some((name, slot));
    }

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open vinyl side")
            .add_filter("Audio", &["wav", "flac", "aif", "aiff", "mp3", "ogg", "opus", "m4a", "caf", "mka", "wma"])
            .pick_file()
        {
            self.start_loading(p);
        }
    }

    fn load_demo(&mut self) {
        let slot: LoadSlot = Arc::new(Mutex::new(None));
        let out = slot.clone();
        std::thread::spawn(move || {
            let a = audio::demo();
            let spectro = Spectro::build(&a);
            *out.lock().unwrap() = Some(Ok(Loaded { peaks: Peaks::build(&a), analysis: detect::analyse(&a), spectro, audio: a }));
        });
        self.load_error = None;
        self.status = "Loading the demo side …".into();
        self.loading = Some(("Demo".into(), slot));
    }

    fn set_loaded(&mut self, l: Loaded) {
        let a = Arc::new(l.audio);
        self.player.set_audio(a.samples.clone(), a.channels, a.rate);
        self.view_start = 0.0;
        self.view_len = a.duration().max(0.1);
        self.titles.clear();
        self.edited = false;
        self.selected = None;
        self.load_error = None;
        self.cutlist_result = None;
        self.export_result = None;
        self.album = a
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Demo".into());
        self.out_dir = a.path.as_ref().map(|p| p.with_extension(""));
        // Lossy sources (MP3, AAC, Opus ...) are best cut without re-encoding.
        if is_lossy(a.path.as_deref()) && self.ffmpeg.is_some() {
            self.format = Format::Copy;
        } else if self.format == Format::Copy && a.path.is_none() {
            self.format = Format::Flac;
        }
        self.audio = Some(a);
        self.peaks = Some(l.peaks);
        self.analysis = Some(l.analysis);
        self.spectro = Some(Arc::new(l.spectro));
        self.redetect("Detected");
        // The file's facts stand on the right of the status bar; this says what was found.
        let tracks = self.cuts.len() + 1;
        let (_, unsure, _) = self.track_counts();
        self.status = if unsure > 0 { format!("{tracks} tracks found, {unsure} starts to check") } else { format!("{tracks} tracks found") };
        // Track names beside the side ("<name>-tracks.txt"), one per line.
        let names_path = self.audio.as_ref().and_then(|a| a.path.as_deref()).map(export::sidecars).map(|s| s.names);
        if let Some(p) = names_path {
            if let Ok(text) = std::fs::read_to_string(&p) {
                let names = export::parse_track_names(&text);
                if !names.is_empty() {
                    let n = names.len().min(self.titles.len());
                    self.titles[..n].clone_from_slice(&names[..n]);
                    self.status.push_str(&format!(" · {} track names taken from {}", n, p.file_name().unwrap().to_string_lossy()));
                }
            }
        }
        // The history belongs to this side: the state as loaded is the first one.
        self.history.reset(self.doc());
    }

    fn poll_jobs(&mut self) {
        let fetched = self.discogs_job.as_ref().and_then(|slot| slot.lock().unwrap().take());
        if let Some(r) = fetched {
            self.discogs_job = None;
            match r {
                Ok(rel) => self.set_release(rel),
                Err(e) => self.discogs_error = e,
            }
        }
        let done = self.loading.as_ref().and_then(|(_, slot)| slot.lock().unwrap().take());
        if let Some(r) = done {
            self.loading = None;
            match r {
                Ok(l) => self.set_loaded(l),
                Err(e) => {
                    self.status = format!("Error: {e}");
                    self.load_error = Some(e);
                }
            }
        }
        let finished = self.export_job.as_ref().map(|j| {
            let j = j.lock().unwrap();
            (j.finished, j.error.clone(), j.total, j.folder.clone())
        });
        if let Some((true, err, total, folder)) = finished {
            self.export_job = None;
            let result = match err {
                Some(e) => Err(format!("Export stopped: {e}")),
                None => Ok(format!("{total} tracks saved in {}", folder.display())),
            };
            self.status = match &result {
                Ok(m) => m.clone(),
                Err(e) => format!("Error: {e}"),
            };
            self.export_result = Some(result);
        }
    }

    /// Detects again when a detection setting changed, unless that would replace
    /// hand edits; then "Detect again" is offered instead. (Undo brings replaced
    /// edits back, but they should not vanish behind a slider.)
    fn sync_detection(&mut self) {
        let mut want = self.settings.clone();
        want.gapless = self.applied.gapless;
        self.settings_pending = false;
        if want != self.applied && self.audio.is_some() {
            if self.edited {
                self.settings_pending = true;
            } else {
                self.redetect(AUTO_DETECT);
            }
        }
    }

    // ------------------------------------------------------------------ detection

    /// Finds the pauses again; `why` names the step in the history.
    fn redetect(&mut self, why: &str) {
        let (Some(a), Some(an)) = (&self.audio, &self.analysis) else { return };
        let d = detect::detect(an, a.duration(), &self.settings);
        let (start, end, cuts) = detect::place(&d, a.duration(), &self.settings);
        self.threshold_db = d.threshold_db;
        self.side_start = start;
        self.side_end = end;
        self.cuts = cuts
            .iter()
            .map(|c| Cut { pos: c.pos, gap_start: c.gap_start, confidence: c.confidence, manual: false })
            .collect();
        self.detect_note = d.note;
        self.applied = self.settings.clone();
        self.edited = false;
        self.selected = None;
        self.start_overrides.clear();
        self.end_overrides.clear();
        self.fit_titles();
        self.apply_discogs_titles();
        let doc = self.doc();
        if why == AUTO_DETECT {
            self.history.coalesce(doc, why);
        } else {
            self.history.commit(doc, why);
        }
    }

    // ------------------------------------------------------------------ Discogs

    fn start_discogs(&mut self) {
        let Some(id) = discogs::parse_release_ref(&self.discogs_ref) else {
            self.discogs_error = "Enter a Discogs release number (e.g. 25004809) or paste its web address.".into();
            return;
        };
        let slot: DiscogsSlot = Arc::new(Mutex::new(None));
        let out = slot.clone();
        std::thread::spawn(move || {
            let r = discogs::fetch(&discogs::Client::new(), id);
            *out.lock().unwrap() = Some(r);
        });
        self.discogs_error.clear();
        self.discogs_job = Some(slot);
    }

    fn file_stem(&self) -> String {
        self.audio
            .as_ref()
            .and_then(|a| a.path.as_ref())
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn set_release(&mut self, release: discogs::Release) {
        let sides = discogs::sides(&release.json);
        let side = discogs::guess_side(&sides, &self.file_stem());
        self.discogs = Some(DiscogsState {
            summary: discogs::summary(&release.json),
            album: discogs::album_name(&release.json),
            sides,
            side,
            release,
        });
        self.apply_discogs_titles();
        self.record("Titles from Discogs");
    }

    /// Track titles of the chosen side into the track table, the album into "Artist - Album".
    fn apply_discogs_titles(&mut self) {
        let Some(d) = &self.discogs else { return };
        let tags = discogs::build_album_tags(&d.release, &self.tag_opts);
        let titles = discogs::side_titles(&tags, &d.sides, &d.side);
        self.album = d.album.clone();
        for (t, name) in self.titles.iter_mut().zip(&titles) {
            *t = name.clone();
        }
    }

    /// Tracks of the chosen side, or None without a release.
    fn discogs_side_count(&self) -> Option<usize> {
        let d = self.discogs.as_ref()?;
        Some(d.sides.iter().find(|(k, _)| *k == d.side).map(|(_, v)| v.len()).unwrap_or_else(|| d.sides.iter().map(|(_, v)| v.len()).sum()))
    }

    /// Discogs tags per slice (None for slices beyond the side's tracklist).
    fn slice_tags(&self, added: &str) -> Vec<Option<discogs::Tags>> {
        match (&self.discogs, self.discogs_tag) {
            (Some(d), true) => {
                let opts = discogs::AlbumOptions { added: added.to_string(), ..self.tag_opts.clone() };
                let tags = discogs::build_album_tags(&d.release, &opts);
                discogs::slice_tags(&tags, &d.sides, &d.side, &self.titles)
            }
            _ => vec![None; self.titles.len()],
        }
    }

    fn refresh_token(&mut self) {
        self.token = discogs::env_token();
        self.token_in_user_env = discogs::user_token().is_some();
    }

    fn fit_titles(&mut self) {
        let n = self.cuts.len() + 1;
        self.titles.truncate(n);
        while self.titles.len() < n {
            self.titles.push(format!("Track {:02}", self.titles.len() + 1));
        }
    }

    /// Track regions (start, end) as the marker list of iZotope RX or LosslessCut has them:
    /// every track has a start and an end marker of its own.
    fn slices(&self) -> Vec<(f64, f64)> {
        let cuts: Vec<(f64, f64)> = self.cuts.iter().map(|c| (c.pos, c.gap_start)).collect();
        let r = detect::regions(self.side_start, self.side_end, &cuts, &self.settings);
        // A hand-moved end marker (see `Drag::Handle(Handle::End)`) is stored as an
        // override; the automatic region bounds are only the starting point.
        let mut out = r;
        for (i, e) in self.end_overrides.iter() {
            if let Some(x) = out.get_mut(*i) { x.1 = *e; }
        }
        for (i, s) in self.start_overrides.iter() {
            if let Some(x) = out.get_mut(*i) { x.0 = *s; }
        }
        // A track never runs into the next one.
        for i in 1..out.len() {
            let next = out[i].0;
            let prev = &mut out[i - 1];
            prev.1 = prev.1.min(next).max(prev.0);
        }
        out
    }

    /// Moves the start of track `i`. A track starts at its cut (the numbered flag at the
    /// bottom), so the cut moves along; the first track starts at the side start.
    fn set_start(&mut self, i: usize, t: Option<f64>) {
        self.start_overrides.remove(&i);
        let Some(t) = t else { return };
        if i == 0 {
            self.side_start = t;
        } else if let Some(c) = self.cuts.get_mut(i - 1) {
            c.pos = t;
            c.gap_start = c.gap_start.min(t);
        }
    }

    /// Stores a hand-moved end marker; `None` clears the override.
    fn set_end(&mut self, i: usize, t: Option<f64>) {
        self.end_overrides.retain(|k, _| *k != i);
        if let Some(t) = t {
            self.end_overrides.insert(i, t);
        }
    }

    // ------------------------------------------------------------------ undo / redo

    /// The cut list as it is now: what a history step saves.
    fn doc(&self) -> Doc {
        Doc {
            cuts: self.cuts.clone(),
            start_overrides: self.start_overrides.clone(),
            end_overrides: self.end_overrides.clone(),
            side_start: self.side_start,
            side_end: self.side_end,
            titles: self.titles.clone(),
            album: self.album.clone(),
            edited: self.edited,
            settings: self.settings.clone(),
            applied: self.applied.clone(),
            threshold_db: self.threshold_db,
            detect_note: self.detect_note.clone(),
        }
    }

    fn restore(&mut self, d: &Doc) {
        self.cuts = d.cuts.clone();
        self.start_overrides = d.start_overrides.clone();
        self.end_overrides = d.end_overrides.clone();
        self.side_start = d.side_start;
        self.side_end = d.side_end;
        self.titles = d.titles.clone();
        self.album = d.album.clone();
        self.edited = d.edited;
        self.settings = d.settings.clone();
        self.applied = d.applied.clone();
        self.threshold_db = d.threshold_db;
        self.detect_note = d.detect_note.clone();
        self.selected = self.selected.filter(|i| *i <= self.cuts.len());
    }

    /// Records the cut list as a new step (nothing happens when it did not change).
    fn record(&mut self, label: impl Into<String>) {
        let doc = self.doc();
        self.history.commit(doc, label);
    }

    /// Records a step after a flag was dragged. Dragging a flag and putting it
    /// back where it was is no step; only "edited" would differ then, so that flag
    /// goes back to the value before the drag.
    fn record_drag(&mut self, label: impl Into<String>) {
        let mut doc = self.doc();
        if let Some(cur) = self.history.current() {
            doc.edited = cur.edited;
            if doc == *cur {
                self.edited = cur.edited;
                return;
            }
        }
        self.history.commit(doc, label);
    }

    fn undo(&mut self) {
        let step = self.history.undo().map(|(d, l)| (d.clone(), l.to_owned()));
        if let Some((d, label)) = step {
            self.restore(&d);
            self.status = format!("Undone: {label}");
        }
    }

    fn redo(&mut self) {
        let step = self.history.redo().map(|(d, l)| (d.clone(), l.to_owned()));
        if let Some((d, label)) = step {
            self.restore(&d);
            self.status = format!("Redone: {label}");
        }
    }

    fn add_cut(&mut self, t: f64) {
        if t <= self.side_start + 0.2 || t >= self.side_end - 0.2 {
            return;
        }
        if self.cuts.iter().any(|c| (c.pos - t).abs() < 0.2) {
            return;
        }
        let idx = self.cuts.iter().position(|c| c.pos > t).unwrap_or(self.cuts.len());
        self.cuts.insert(idx, Cut { pos: t, gap_start: t, confidence: 1.0, manual: true });
        self.titles.insert(idx + 1, format!("Track {:02}", idx + 2));
        // Track indices after the split move up by one; the split track keeps its start
        // and gets the new cut as its end.
        self.shift_overrides(idx + 1, true);
        self.set_end(idx, None);
        self.renumber_placeholders();
        self.edited = true;
        self.selected = Some(idx + 1);
        self.record(format!("Split at {}", fmt_time(t)));
    }

    /// Track indices >= `from` move up (insert) or down (remove) in both override maps.
    fn shift_overrides(&mut self, from: usize, up: bool) {
        let fix = |m: &mut std::collections::BTreeMap<usize, f64>| {
            if up {
                let keys: Vec<usize> = m.keys().copied().filter(|k| *k >= from).collect();
                for k in keys.into_iter().rev() {
                    let v = m.remove(&k).unwrap();
                    m.insert(k + 1, v);
                }
            } else {
                let keys: Vec<usize> = m.keys().copied().filter(|k| *k > from).collect();
                for k in keys {
                    let v = m.remove(&k).unwrap();
                    m.insert(k - 1, v);
                }
                m.remove(&from);
            }
        };
        fix(&mut self.start_overrides);
        fix(&mut self.end_overrides);
    }

    fn remove_cut(&mut self, i: usize) {
        if i < self.cuts.len() {
            self.cuts.remove(i);
            self.titles.remove(i + 1);
            // The two tracks become one: keep the earlier start and the later end.
            let end = self.slices().get(i + 1).map(|r| r.1);
            if let Some(e) = end {
                self.set_end(i, Some(e));
            }
            self.shift_overrides(i + 1, false);
            self.renumber_placeholders();
            self.edited = true;
            // The joined track stays selected.
            self.selected = Some(i);
            self.record(format!("Tracks {:02} and {:02} joined", i + 1, i + 2));
        }
    }

    fn renumber_placeholders(&mut self) {
        for (i, names) in self.titles.iter_mut().enumerate() {
            if names.starts_with("Track ") && names[6..].chars().all(|c| c.is_ascii_digit()) {
                *names = format!("Track {:02}", i + 1);
            }
        }
    }

    /// Reads the track names beside the side into the title column.
    fn load_names_from_side(&mut self) {
        let Some(p) = self.audio.as_ref().and_then(|a| a.path.as_deref()).map(export::sidecars).map(|s| s.names) else { return };
        match std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display())).and_then(|t| {
            let names = export::parse_track_names(&t);
            if names.is_empty() { Err(format!("{} contains no track names", p.display())) } else { Ok(names) }
        }) {
            Ok(names) => {
                let n = names.len().min(self.titles.len());
                self.titles[..n].clone_from_slice(&names[..n]);
                self.status = format!("{} track names taken from {}", n, p.display());
                self.record("Track names from file");
            }
            Err(e) => self.status = format!("No track names read: {e}"),
        }
    }

    // ------------------------------------------------------------------ export

    fn titled_slices(&self) -> Vec<Slice> {
        self.slices()
            .iter()
            .zip(&self.titles)
            .map(|(r, t)| Slice { start: r.0, end: r.1, title: t.clone() })
            .collect()
    }

    fn confirm_overwrite(existing: &[String]) -> bool {
        if existing.is_empty() {
            return true;
        }
        let list = existing.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
        let more = if existing.len() > 8 { format!("\n… and {} more", existing.len() - 8) } else { String::new() };
        rfd::MessageDialog::new()
            .set_title("Overwrite files?")
            .set_description(format!("These files exist and will be replaced:\n\n{list}{more}"))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
    }

    /// CUE / LosslessCut project / RX marker list beside the side; nothing is re-encoded.
    fn save_cut_list(&mut self) {
        let Some(path) = self.audio.as_ref().and_then(|a| a.path.clone()) else { return };
        let paths = export::sidecars(&path);
        let existing: Vec<String> = paths
            .chosen(self.sidecar)
            .into_iter()
            .filter(|p| p.exists())
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        if !Self::confirm_overwrite(&existing) {
            return;
        }
        let result = match export::write_sidecars(&path, &self.album, &self.titled_slices(), self.sidecar) {
            Ok(w) => {
                let mut w = w;
                // The names go beside the side, so the next start finds them again.
                let names_path = export::sidecars(&path).names;
                match export::write_track_names(&names_path, &self.titles) {
                    Ok(()) => {
                        w.push(names_path);
                        Ok(format!(
                            "Saved: {}",
                            w.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>().join(", ")
                        ))
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Err(e) => Err(e.to_string()),
        };
        self.status = match &result {
            Ok(m) => m.clone(),
            Err(e) => format!("Error: {e}"),
        };
        self.cutlist_result = Some(result);
    }

    fn start_export(&mut self) {
        let Some(a) = self.audio.clone() else { return };
        let folder = match &self.out_dir {
            Some(d) => d.clone(),
            None => match rfd::FileDialog::new().set_title("Target folder for the tracks").pick_folder() {
                Some(d) => {
                    self.out_dir = Some(d.clone());
                    d
                }
                None => return,
            },
        };
        let slices = self.titled_slices();
        let tags = self.slice_tags(&discogs::now_added());
        if self.discogs.is_some() && self.discogs_tag {
            discogs::save_options(&self.tag_opts);
        }
        let folder = match (self.album_folder, tags.iter().flatten().next()) {
            (true, Some(t)) => folder.join(discogs::album_dir(t)),
            _ => folder,
        };
        let format = self.format;
        let ext = format.ext(a.path.as_deref());
        let names: Vec<String> = slices.iter().enumerate().map(|(i, s)| export::named_slice(i, s, tags[i].as_ref(), &ext)).collect();
        let existing: Vec<String> = names
            .iter()
            .map(|n| folder.join(n))
            .filter(|p| p.exists())
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        if !Self::confirm_overwrite(&existing) {
            return;
        }

        let slices_len = slices.len();
        let job = Arc::new(Mutex::new(ExportStatus { total: slices_len, folder: folder.clone(), ..Default::default() }));
        let status = job.clone();
        let fade = if self.fades { 0.01 } else { 0.0 };
        std::thread::spawn(move || {
            let fail = |e: String| {
                let mut s = status.lock().unwrap();
                s.error = Some(e);
                s.finished = true;
            };
            if let Err(e) = std::fs::create_dir_all(&folder) {
                return fail(format!("Folder {} cannot be created: {e}", folder.display()));
            }
            let total = slices.len();
            for (i, s) in slices.iter().enumerate() {
                let path = folder.join(&names[i]);
                if let Err(e) = export::write_slice(&a, s, i + 1, total, format, fade, tags[i].as_ref(), &path) {
                    return fail(format!("{}: {e}", path.display()));
                }
                status.lock().unwrap().done = i + 1;
            }
            status.lock().unwrap().finished = true;
        });
        self.export_job = Some(job);
        self.export_result = None;
        self.status = format!("Exporting {} tracks …", slices_len);
    }

    // ------------------------------------------------------------------ view helpers

    fn duration(&self) -> f64 {
        self.audio.as_ref().map(|a| a.duration()).unwrap_or(1.0)
    }

    fn clamp_view(&mut self) {
        let dur = self.duration();
        self.view_len = self.view_len.clamp(0.05, dur.max(0.05));
        self.view_start = self.view_start.clamp(0.0, (dur - self.view_len).max(0.0));
    }

    fn zoom_at(&mut self, t: f64, factor: f64) {
        let rel = (t - self.view_start) / self.view_len;
        self.view_len *= factor;
        self.clamp_view();
        self.view_start = t - rel * self.view_len;
        self.clamp_view();
    }

    fn show_range(&mut self, a: f64, b: f64) {
        self.view_len = (b - a).max(0.05);
        self.view_start = a;
        self.clamp_view();
    }

    /// How sure the start of track `i` is: tone, short text and an explanation.
    /// The first track starts after the lead-in groove or at the file start; neither
    /// is a guess. The others start after a detected pause or where the person put them.
    fn track_status(&self, i: usize, start: f64) -> (Tone, String, &'static str) {
        if i == 0 {
            return if start > 0.05 {
                (
                    Tone::Success,
                    format!("after lead-in ({})", fmt_time_short(start, 1.0)),
                    "The groove before the music (lead-in) was found; the track starts where the music begins.",
                )
            } else {
                (Tone::Success, "at file start".into(), "The file starts with the music (no lead-in groove in the file).")
            };
        }
        match self.cuts.get(i - 1) {
            Some(c) if c.manual => (Tone::Manual, "by hand".into(), "You set this start by hand."),
            Some(c) if c.confidence >= 0.6 => (
                Tone::Success,
                format!("after pause ({:.0} %)", c.confidence * 100.0),
                "A clear pause was found before this track.",
            ),
            Some(c) => (
                Tone::Warning,
                format!("check pause ({:.0} %)", c.confidence * 100.0),
                "The pause before this track is unclear. Listen to the transition and move the start if needed.",
            ),
            None => (Tone::Neutral, String::new(), ""),
        }
    }

    /// Track counts by how sure their start is (sure, to check, by hand); they add
    /// up to the track count.
    fn track_counts(&self) -> (usize, usize, usize) {
        let sure = 1 + self.cuts.iter().filter(|c| !c.manual && c.confidence >= 0.6).count();
        let unsure = self.cuts.iter().filter(|c| !c.manual && c.confidence < 0.6).count();
        let manual = self.cuts.iter().filter(|c| c.manual).count();
        (sure, unsure, manual)
    }

    /// Selects a track everywhere (waveform, table, inspector). From the table the
    /// waveform follows if the track start is out of view; from the waveform the
    /// table scrolls to the row.
    fn select_track(&mut self, i: Option<usize>, from_table: bool) {
        let n = self.cuts.len() + 1;
        self.selected = i.filter(|i| *i < n);
        let Some(i) = self.selected else { return };
        if from_table {
            if let Some((s, _)) = self.slices().get(i).copied() {
                if s < self.view_start || s > self.view_start + self.view_len {
                    self.view_start = s - self.view_len * 0.25;
                    self.clamp_view();
                }
            }
        } else {
            self.scroll_table_to = Some(i);
        }
    }

    /// The track that contains time `t` (none in pauses or outside the music).
    fn track_at(&self, t: f64) -> Option<usize> {
        self.slices().iter().position(|(s, e)| t >= *s && t <= *e)
    }

    /// Applies a start time typed into the table or the inspector.
    fn type_start(&mut self, i: usize, text: &str) {
        let Some(t) = parse_time_input(text) else {
            self.status = format!("\"{text}\" is not a time. Use m:ss, h:mm:ss or seconds.");
            return;
        };
        let slices = self.slices();
        if let Some(r) = slices.get(i) {
            let prev_end = if i == 0 { 0.0 } else { slices.get(i - 1).map(|x| x.1).unwrap_or(0.0) };
            let t = t.max(prev_end).min(r.1 - 0.2).max(0.0);
            self.set_start(i, Some(t));
            self.edited = true;
            self.record(format!("Start of track {:02} set to {}", i + 1, fmt_time(t)));
        }
    }

    /// Applies an end time typed into the table or the inspector.
    fn type_end(&mut self, i: usize, text: &str) {
        let Some(t) = parse_time_input(text) else {
            self.status = format!("\"{text}\" is not a time. Use m:ss, h:mm:ss or seconds.");
            return;
        };
        let slices = self.slices();
        if let Some(r) = slices.get(i) {
            let next_start = slices.get(i + 1).map(|x| x.0).unwrap_or(self.duration());
            let t = t.min(next_start).max(r.0 + 0.2);
            self.set_end(i, Some(t));
            self.edited = true;
            self.record(format!("End of track {:02} set to {}", i + 1, fmt_time(t)));
        }
    }

    /// Joins track `i` with the one before it (removes its start).
    fn join_with_previous(&mut self, i: usize) {
        if i > 0 {
            self.remove_cut(i - 1);
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(p) = dropped.into_iter().next() {
            self.start_loading(p);
        }
        // Never take keys away from a text field or another focused control.
        if self.audio.is_none() || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let (space, del, m, home, up, down, esc, undo, redo) = ctx.input(|i| {
            let z = i.key_pressed(egui::Key::Z);
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::Delete),
                i.key_pressed(egui::Key::M),
                i.key_pressed(egui::Key::Home),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Escape),
                // Ctrl+Z goes back, Ctrl+Y or Ctrl+Shift+Z forward (Cmd on a Mac).
                i.modifiers.ctrl && z && !i.modifiers.shift,
                i.modifiers.ctrl && (i.key_pressed(egui::Key::Y) || (z && i.modifiers.shift)),
            )
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if space {
            self.player.toggle();
        }
        if del {
            if let Some(i) = self.selected {
                self.join_with_previous(i);
            }
        }
        if m {
            self.add_cut(self.player.position());
        }
        if home {
            self.player.seek(self.side_start);
        }
        let n = self.cuts.len() + 1;
        if up {
            let i = self.selected.map(|i| i.saturating_sub(1)).unwrap_or(0);
            self.select_track(Some(i), true);
            self.scroll_table_to = Some(i);
        }
        if down {
            let i = self.selected.map(|i| (i + 1).min(n - 1)).unwrap_or(0);
            self.select_track(Some(i), true);
            self.scroll_table_to = Some(i);
        }
        if esc {
            if self.drag.is_some() {
                // A dragged flag goes back to where it was before the drag.
                let back = self.history.current().cloned();
                self.drag = None;
                if let Some(d) = back {
                    self.restore(&d);
                }
            } else {
                self.selected = None;
            }
        }
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else { return };
        shot.frame += 1;
        ctx.request_repaint();
        if shot.frame >= 120 && !shot.requested {
            shot.requested = true;
            let slot = shot.slot.clone();
            ctx.request_screenshot(move |img| *slot.lock().unwrap() = Some(img));
        }
        let img = shot.slot.lock().unwrap().take();
        if let Some(img) = img {
            if let Err(e) = save_png(&shot.path, &img) {
                eprintln!("screenshot: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for SlicerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        use crate::ui::theme::{color, metric};
        use egui::{Frame, Margin};
        let ctx = ui.ctx().clone();
        if self.emulate_focus {
            ctx.input_mut(|i| i.focused = true);
        }
        self.poll_jobs();
        self.poll_updates(&ctx);
        self.sync_detection();
        self.handle_input(&ctx);

        egui::Panel::top("toolbar")
            .exact_size(48.0)
            .frame(Frame::new().fill(color::SURFACE).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status")
            .exact_size(28.0)
            .frame(Frame::new().fill(color::SURFACE).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| self.status_bar(ui));
        if self.show_inspector {
            egui::Panel::right("inspector")
                .resizable(true)
                .default_size(metric::INSPECTOR_W)
                .size_range(metric::INSPECTOR_MIN_W..=metric::INSPECTOR_MAX_W)
                .frame(Frame::new().fill(color::SURFACE).inner_margin(Margin { left: 12, right: 4, top: 0, bottom: 0 }))
                .show(ui, |ui| self.inspector(ui));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if self.audio.is_some() {
                egui::Panel::bottom("tracks")
                    .resizable(true)
                    .default_size(260.0)
                    .size_range(140.0..=640.0)
                    .frame(Frame::new().fill(color::SURFACE).inner_margin(Margin { left: 12, right: 12, top: 6, bottom: 0 }))
                    .show(ui, |ui| self.track_table(ui));
                self.wave_area(ui);
            } else {
                self.empty_state(ui);
            }
        });
        self.drop_overlay(&ctx);
        self.route_links(&ctx);

        if self.player.is_playing() || self.loading.is_some() || self.export_job.is_some() || self.discogs_job.is_some() || self.updates.job.is_some() {
            ctx.request_repaint();
        }
        self.screenshot_step(&ctx);
    }
}

fn save_png(path: &Path, img: &egui::ColorImage) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.resolution()[0] as u32, img.resolution()[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&bytes).map_err(|e| e.to_string())
}


/// Reads a time typed by hand: "m:ss", "h:mm:ss", "ss" or "ss.s".
fn parse_time_input(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let nums: Vec<f64> = parts.iter().map(|p| p.trim().parse::<f64>().ok()).collect::<Option<Vec<f64>>>()?;
    Some(match nums.len() {
        1 => nums[0],
        2 => nums[0] * 60.0 + nums[1],
        3 => nums[0] * 3600.0 + nums[1] * 60.0 + nums[2],
        _ => return None,
    })
}

pub fn fmt_time(t: f64) -> String {
    let t = t.max(0.0);
    let cs = (t * 100.0).round() as u64;
    let (m, s, c) = (cs / 6000, (cs / 100) % 60, cs % 100);
    if m >= 60 {
        format!("{}:{:02}:{:02}.{:02}", m / 60, m % 60, s, c)
    } else {
        format!("{m}:{s:02}.{c:02}")
    }
}

fn fmt_time_short(t: f64, step: f64) -> String {
    if step < 1.0 {
        fmt_time(t)
    } else {
        let s = t.round() as u64;
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Lossy formats by file extension.
fn is_lossy(path: Option<&Path>) -> bool {
    path.and_then(|p| p.extension())
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "mp3" | "m4a" | "aac" | "mp4" | "ogg" | "oga" | "opus" | "wma" | "mka" | "webm"))
}

#[cfg(test)]
mod tests {
    use super::SlicerApp;
    use crate::{audio, detect};
    use std::sync::Arc;

    #[test]
    fn a_new_window_starts_in_the_both_view_with_the_detection_overlay() {
        let app = SlicerApp::fresh(None);
        // The View menu shows "Both" for every blend strictly between waveform and spectrogram.
        assert!(app.spectro_mix > 0.0 && app.spectro_mix < 1.0, "spectro_mix = {}", app.spectro_mix);
        assert!(app.show_level, "the level curve, threshold and pauses belong to the standard view");
    }

    /// A window with the analysed demo side, as after loading a file (no window and
    /// no sound device: nothing is played).
    fn demo_app() -> SlicerApp {
        let mut app = SlicerApp::fresh(None);
        let a = audio::demo();
        let an = detect::analyse(&a);
        app.audio = Some(Arc::new(a));
        app.analysis = Some(an);
        app.redetect("Detected");
        app.history.reset(app.doc());
        app
    }

    /// A time inside the second track, far from its boundaries.
    fn inside_second_track(app: &SlicerApp) -> f64 {
        let (s, e) = app.slices()[1];
        (s + e) / 2.0
    }

    #[test]
    fn a_moved_start_flag_comes_back_with_undo_and_forward_with_redo() {
        let mut app = demo_app();
        let before = app.slices()[2].0;
        assert!(!app.history.can_undo(), "a freshly detected side has nothing to undo");
        // What a drag of the start flag does: move, then record when the drag ends.
        app.set_start(2, Some(before + 1.0));
        app.edited = true;
        app.record_drag("Start flag of track 03 moved");
        assert_eq!(app.slices()[2].0, before + 1.0);
        assert!(app.history.can_undo() && !app.history.can_redo());
        assert_eq!(app.history.undo_label(), Some("Start flag of track 03 moved"));

        app.undo();
        assert_eq!(app.slices()[2].0, before, "the flag is where it was");
        assert!(!app.edited, "nothing is edited any more");
        assert_eq!(app.status, "Undone: Start flag of track 03 moved");
        assert!(!app.history.can_undo() && app.history.can_redo());
        assert_eq!(app.history.redo_label(), Some("Start flag of track 03 moved"));

        app.redo();
        assert_eq!(app.slices()[2].0, before + 1.0);
        assert_eq!(app.status, "Redone: Start flag of track 03 moved");
        app.undo();
        app.undo();
        assert!(!app.history.can_undo(), "nothing before the detected state");
    }

    #[test]
    fn a_split_and_a_join_are_steps() {
        let mut app = demo_app();
        let n = app.cuts.len();
        app.add_cut(inside_second_track(&app));
        assert_eq!(app.cuts.len(), n + 1);
        app.undo();
        assert_eq!(app.cuts.len(), n, "the split is taken back");
        app.redo();
        assert_eq!(app.cuts.len(), n + 1, "and comes back");
        // The new track is selected: joining it with the previous one removes the cut.
        let i = app.selected.unwrap();
        app.join_with_previous(i);
        assert_eq!(app.cuts.len(), n);
        assert_eq!(app.history.undo_label(), Some(format!("Tracks {:02} and {:02} joined", i, i + 1).as_str()));
        app.undo();
        assert_eq!(app.cuts.len(), n + 1);
    }

    #[test]
    fn undo_of_a_new_detection_bring_the_hand_edits_back() {
        let mut app = demo_app();
        let n = app.cuts.len();
        let t = inside_second_track(&app);
        app.add_cut(t);
        let old = app.settings.clone();
        app.settings.sensitivity += 0.1;
        app.redetect("Detected again");
        assert_eq!(app.cuts.len(), n, "the detection knows nothing of the hand-set cut");
        assert!(!app.edited);

        app.undo();
        assert_eq!(app.cuts.len(), n + 1, "the hand-set cut is back");
        assert_eq!(app.cuts.iter().find(|c| c.manual).map(|c| c.pos), Some(t));
        assert!(app.edited);
        assert!(app.settings == old, "the settings of that state are back too, so nothing detects again on its own");
        assert!(app.applied == old);
        app.redo();
        assert_eq!(app.cuts.len(), n);
    }

    #[test]
    fn many_automatic_detections_from_one_slider_drag_are_one_step() {
        let mut app = demo_app();
        let before = app.slices().iter().map(|r| r.0).collect::<Vec<_>>();
        app.settings.min_gap += 0.3;
        app.sync_detection();
        app.settings.min_gap += 0.3;
        app.sync_detection();
        app.settings.min_gap += 0.3;
        app.sync_detection();
        app.undo();
        assert_eq!(app.slices().iter().map(|r| r.0).collect::<Vec<_>>(), before, "one undo goes back to before the slider");
        assert!(!app.history.can_undo());
    }

    #[test]
    fn putting_a_dragged_flag_back_is_no_step() {
        let mut app = demo_app();
        let p = app.slices()[2].0;
        app.set_start(2, Some(p + 0.5));
        app.edited = true;
        app.set_start(2, Some(p));
        app.record_drag("Start flag of track 03 moved");
        assert!(!app.history.can_undo(), "the flag is where it was");
        assert!(!app.edited, "and nothing counts as edited");
    }

    #[test]
    fn titles_are_steps_too_and_a_change_after_undo_drops_the_redo_steps() {
        let mut app = demo_app();
        app.titles[1].push_str(" (live)");
        app.record("Title of track 02 changed");
        app.undo();
        assert!(!app.titles[1].ends_with(" (live)"));

        let n = app.cuts.len();
        let (s, e) = app.slices()[1];
        app.add_cut(s + (e - s) * 0.3);
        app.undo();
        app.add_cut(s + (e - s) * 0.6);
        assert!(!app.history.can_redo(), "the undone split gives way to the new one");
        assert_eq!(app.cuts.len(), n + 1);
        app.undo();
        assert_eq!(app.cuts.len(), n);
    }
}
