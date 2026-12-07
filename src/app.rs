//! The window: waveform with cuts, level curve, settings, track list and export.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2,
};

use crate::audio::{self, AudioData};
use crate::detect::{self, Analysis, HOP_S, Settings};
use crate::discogs;
use crate::export::{self, Format, Slice};
use crate::player::Player;

const PEAK_BLOCK: usize = 256;
/// Width of the start/end marker flags (also their grab area).
const FLAG_W: f32 = 62.0;

const BG: Color32 = Color32::from_rgb(20, 22, 27);
const LANE_BG: Color32 = Color32::from_rgb(27, 30, 37);
const WAVE: Color32 = Color32::from_rgb(86, 190, 196);
const WAVE_DIM: Color32 = Color32::from_rgb(58, 92, 98);
const ACCENT: Color32 = Color32::from_rgb(240, 165, 64);
const SURE: Color32 = Color32::from_rgb(110, 210, 120);
const UNSURE: Color32 = Color32::from_rgb(235, 200, 70);
const WEAK: Color32 = Color32::from_rgb(235, 95, 85);
const MANUAL: Color32 = Color32::from_rgb(120, 160, 255);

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

#[derive(Clone)]
struct Cut {
    /// Where the next track starts.
    pos: f64,
    /// Where the pause before it begins (equals `pos` for hand-set cuts).
    gap_start: f64,
    confidence: f32,
    manual: bool,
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
}

impl SlicerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, screenshot: Option<PathBuf>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(30, 33, 40);
        visuals.window_fill = Color32::from_rgb(30, 33, 40);
        visuals.extreme_bg_color = BG;
        visuals.selection.bg_fill = Color32::from_rgb(150, 98, 30);
        visuals.hyperlink_color = ACCENT;
        cc.egui_ctx.set_visuals(visuals);

        let mut app = Self {
            audio: None,
            peaks: None,
            analysis: None,
            spectro: None,
            // Start in the middle: waveform and spectrogram blended, as in iZotope RX.
            spectro_mix: 0.5,
            settings: Settings::default(),
            applied: Settings::default(),
            threshold_db: -60.0,
            side_start: 0.0,
            side_end: 0.0,
            cuts: Vec::new(),
            start_overrides: Default::default(),
            end_overrides: Default::default(),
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
        };
        if let Some(p) = open {
            app.start_loading(p);
        } else if app.shot.is_some() {
            let a = audio::demo();
            let spectro = Spectro::build(&a);
            let loaded = Loaded { peaks: Peaks::build(&a), analysis: detect::analyse(&a), spectro, audio: a };
            app.set_loaded(loaded);
            app.settings.track_count = 5;
            app.redetect();
            app.player.seek(41.3);
        }
        app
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
        self.loading = Some((name, slot));
    }

    fn load_demo(&mut self) {
        let slot: LoadSlot = Arc::new(Mutex::new(None));
        let out = slot.clone();
        std::thread::spawn(move || {
            let a = audio::demo();
            let spectro = Spectro::build(&a);
            *out.lock().unwrap() = Some(Ok(Loaded { peaks: Peaks::build(&a), analysis: detect::analyse(&a), spectro, audio: a }));
        });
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
        self.status = format!(
            "{}: {} · {} Hz · {} bit · {} channels",
            a.name,
            fmt_time(a.duration()),
            a.rate,
            a.bits,
            a.channels
        );
        self.audio = Some(a);
        self.peaks = Some(l.peaks);
        self.analysis = Some(l.analysis);
        self.spectro = Some(Arc::new(l.spectro));
        self.redetect();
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
                Err(e) => self.status = format!("Error: {e}"),
            }
        }
        let finished = self.export_job.as_ref().map(|j| {
            let j = j.lock().unwrap();
            (j.finished, j.error.clone(), j.total, j.folder.clone())
        });
        if let Some((true, err, total, folder)) = finished {
            self.export_job = None;
            self.status = match err {
                Some(e) => format!("Export abgebrochen: {e}"),
                None => format!("{total} Tracks gespeichert in {}", folder.display()),
            };
        }
    }

    // ------------------------------------------------------------------ detection

    fn redetect(&mut self) {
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

    /// The Discogs API token: saved in the Windows user environment (DISCOGS_TOKEN), the
    /// same place vinylpipe reads it from.
    fn token_ui(&mut self, ui: &mut egui::Ui) {
        match self.token.clone() {
            Some(tok) => {
                ui.horizontal(|ui| {
                    ui.label("API token");
                    ui.label(RichText::new(discogs::mask(&tok)).monospace().color(SURE));
                    if self.token_in_user_env {
                        if ui.small_button("Remove").on_hover_text(format!("Deletes {} from your Windows user environment.", discogs::TOKEN_ENV)).clicked() {
                            self.token_msg = match discogs::remove_token() {
                                Ok(()) => "Token removed.".into(),
                                Err(e) => e,
                            };
                            self.refresh_token();
                        }
                    } else {
                        ui.label(RichText::new("(set outside this program)").weak());
                    }
                });
            }
            None => {
                ui.horizontal(|ui| {
                    ui.label("API token");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.token_input).password(true).hint_text("paste token").desired_width(140.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.add_enabled(!self.token_input.trim().is_empty(), egui::Button::new("Save")).clicked() || enter) && !self.token_input.trim().is_empty() {
                        self.token_msg = match discogs::save_token(&self.token_input) {
                            Ok(()) => {
                                self.token_input.clear();
                                "Token saved in your Windows user environment.".into()
                            }
                            Err(e) => e,
                        };
                        self.refresh_token();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Without a token Discogs answers more slowly.").weak());
                    ui.hyperlink_to("Get a token", "https://www.discogs.com/settings/developers");
                });
            }
        }
        if !self.token_msg.is_empty() {
            ui.label(RichText::new(&self.token_msg).weak());
        }
    }

    fn discogs_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Discogs");
        ui.label(
            RichText::new("Track titles and tags from a Discogs release.").weak(),
        );
        ui.add_space(4.0);
        let busy = self.discogs_job.is_some();
        ui.horizontal(|ui| {
            ui.label("Release");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.discogs_ref)
                    .hint_text("number or web address")
                    .desired_width(150.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add_enabled(!busy, egui::Button::new("Load")).clicked() || enter) && !busy {
                self.start_discogs();
            }
            if busy {
                ui.spinner();
            }
        });
        self.token_ui(ui);
        if !self.discogs_error.is_empty() {
            ui.colored_label(WEAK, &self.discogs_error);
        }
        let mut side_changed = false;
        let mut clear = false;
        let found = self.titles.len();
        let mut set_count = None;
        if let Some(d) = &mut self.discogs {
            ui.label(RichText::new(&d.summary).strong());
            if d.sides.len() > 1 || d.sides.first().is_some_and(|s| !s.0.is_empty()) {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Side in this file");
                    for (k, v) in &d.sides {
                        let name = if k.is_empty() { "–".to_string() } else { k.clone() };
                        if ui.selectable_label(d.side == *k, format!("{name} ({})", v.len())).clicked() && d.side != *k {
                            d.side = k.clone();
                            side_changed = true;
                        }
                    }
                    if d.sides.len() > 1 && ui.selectable_label(d.side == discogs::ALL_SIDES, "all").clicked() && d.side != discogs::ALL_SIDES {
                        d.side = discogs::ALL_SIDES.into();
                        side_changed = true;
                    }
                });
            }
            if ui.small_button("Remove release").clicked() {
                clear = true;
            }
        }
        if side_changed {
            self.apply_discogs_titles();
        }
        if clear {
            self.discogs = None;
            self.renumber_placeholders();
        }
        if let Some(n) = self.discogs_side_count() {
            if n != found {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(UNSURE, format!("Discogs lists {n} tracks, {found} were found."));
                    if ui
                        .small_button(format!("Look for {n} tracks"))
                        .on_hover_text("Sets the track count to the Discogs tracklist and detects again: exactly that many cuts are placed at the clearest pauses.")
                        .clicked()
                    {
                        set_count = Some(n);
                    }
                });
            }
            ui.checkbox(&mut self.discogs_tag, "Tag the slices and name them from Discogs");
            ui.checkbox(&mut self.album_folder, "Album folder: Artist \\ Artist - Year - Album");
            egui::CollapsingHeader::new("Your tags (not on Discogs)").default_open(false).show(ui, |ui| {
                egui::Grid::new("tagopts").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                    ui.label("Encoded by");
                    ui.add(egui::TextEdit::singleline(&mut self.tag_opts.encoded_by).desired_width(150.0));
                    ui.end_row();
                    ui.label("Rating");
                    ui.add(egui::TextEdit::singleline(&mut self.tag_opts.rating).desired_width(40.0));
                    ui.end_row();
                });
            });
        }
        if let Some(n) = set_count {
            self.settings.track_count = n as u32;
            self.redetect();
        }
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
        self.selected = Some(idx);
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
            self.selected = None;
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
        self.status = match export::write_sidecars(&path, &self.album, &self.titled_slices(), self.sidecar) {
            Ok(w) => {
                let mut w = w;
                // The names go beside the side, so the next start finds them again.
                let names_path = export::sidecars(&path).names;
                match export::write_track_names(&names_path, &self.titles) {
                    Ok(()) => w.push(names_path),
                    Err(e) => return self.status = format!("Error: {e}"),
                }
                format!(
                    "Saved: {}",
                    w.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>().join(", ")
                )
            }
            Err(e) => format!("Error: {e}"),
        };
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

        let job = Arc::new(Mutex::new(ExportStatus { total: slices.len(), folder: folder.clone(), ..Default::default() }));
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

    fn cut_color(c: &Cut) -> Color32 {
        if c.manual {
            MANUAL
        } else if c.confidence >= 0.6 {
            SURE
        } else if c.confidence >= 0.35 {
            UNSURE
        } else {
            WEAK
        }
    }

    // ------------------------------------------------------------------ panels

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Vinyl Slicer").size(18.0).strong().color(ACCENT));
            ui.separator();
            if ui.button("Open side …").clicked() {
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Open vinyl side")
                    .add_filter("Audio", &["wav", "flac", "aif", "aiff", "mp3", "ogg", "m4a", "caf", "mka"])
                    .pick_file()
                {
                    self.start_loading(p);
                }
            }
            if ui.button("Demo side").on_hover_text("Artificial vinyl side with crackle, to try the program").clicked() {
                self.load_demo();
            }
            ui.separator();
            let has = self.audio.is_some();
            ui.add_enabled_ui(has, |ui| {
                if ui.button("|<").on_hover_text("Jump to the start of the music").clicked() {
                    self.player.seek(self.side_start);
                }
                let playing = self.player.is_playing();
                if ui.button(if playing { "Pause" } else { "Play" }).on_hover_text("Space bar").clicked() {
                    self.player.toggle();
                }
                ui.label(
                    RichText::new(format!("{} / {}", fmt_time(self.player.position()), fmt_time(self.duration())))
                        .monospace(),
                );
                ui.separator();
                if ui.button("Show all").clicked() {
                    self.show_range(0.0, self.duration());
                }
                if ui.button("Zoom +").clicked() {
                    self.zoom_at(self.view_start + self.view_len / 2.0, 0.5);
                }
                if ui.button("Zoom −").clicked() {
                    self.zoom_at(self.view_start + self.view_len / 2.0, 2.0);
                }
                ui.separator();
                ui.label("Waveform");
                ui.add(egui::Slider::new(&mut self.spectro_mix, 0.0..=1.0).show_value(false).clamping(egui::SliderClamping::Always))
                    .on_hover_text("Blend between the waveform and the spectrogram. Left: waveform only. Right: spectrogram only (as in iZotope RX).");
                ui.label("Spectrogram");
            });
            if let Some(e) = &self.player.error {
                ui.colored_label(WEAK, format!("Playback: {e}"));
            }
        });
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.heading("Detection");
        ui.add_space(2.0);
        ui.label(
            RichText::new("Pauses are found with a click-proof level curve – clicks and crackle in the pauses do not disturb it.")
                .small()
                .weak(),
        );
        ui.add_space(6.0);
        egui::Grid::new("detect").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Track count");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.settings.track_count).range(0..=60));
                ui.label(RichText::new(if self.settings.track_count == 0 { "automatic" } else { "fixed" }).weak());
            })
            .response
            .on_hover_text("If you know the track count (e.g. from Discogs), enter it here: exactly that many cuts are then placed at the clearest pauses. 0 = automatic.");
            ui.end_row();

            ui.label("Sensitivity");
            ui.add(egui::Slider::new(&mut self.settings.sensitivity, 0.05..=0.75).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)))
                .on_hover_text("Where the threshold sits between groove noise (0 %) and typical music level (100 %). Higher = finds dirty pauses too, but more wrong cuts in quiet passages.");
            ui.end_row();

            ui.label("Min. pause");
            ui.add(egui::Slider::new(&mut self.settings.min_gap, 0.25..=5.0).suffix(" s"));
            ui.end_row();

            ui.label("Min. track length");
            ui.add(egui::Slider::new(&mut self.settings.min_track, 5.0..=240.0).suffix(" s"));
            ui.end_row();

            ui.label("Pre-roll before track");
            ui.add(egui::Slider::new(&mut self.settings.pre_roll, 0.0..=2.0).suffix(" s"))
                .on_hover_text("How much pause is kept before the first sound of each track.");
            ui.end_row();

            ui.label("Post-roll");
            ui.add(egui::Slider::new(&mut self.settings.post_roll, 0.0..=4.0).suffix(" s"))
                .on_hover_text("How much is kept after each track fades out, before the pause begins.");
            ui.end_row();

            ui.label("Pauses");
            ui.vertical(|ui| {
                ui.radio_value(&mut self.settings.gapless, false, "leave out (like your RX regions)")
                    .on_hover_text("Each track runs from its first sound (minus pre-roll) to its fade-out (plus post-roll). The pause between belongs to no track; in the CUE file it is INDEX 00.");
                ui.radio_value(&mut self.settings.gapless, true, "gapless (pause stays on the track before)");
            });
            ui.end_row();
        });

        // Placement-only settings need no new detection; the rest does.
        let mut want = self.settings.clone();
        want.gapless = self.applied.gapless;
        if want != self.applied && self.audio.is_some() {
            if self.edited {
                ui.colored_label(UNSURE, "Settings changed – Detect again discards your hand edits.");
            } else {
                self.redetect();
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(self.audio.is_some(), egui::Button::new("Detect again")).clicked() {
                self.redetect();
            }
            if ui.button("Defaults").clicked() {
                let count = self.settings.track_count;
                self.settings = Settings { track_count: count, ..Settings::default() };
            }
        });
        if !self.detect_note.is_empty() {
            ui.add_space(4.0);
            ui.colored_label(UNSURE, &self.detect_note);
        }
        if let Some(an) = &self.analysis {
            ui.add_space(6.0);
            // Counted per track (how sure its start is), so the numbers add up to the track
            // count. The first track starts after the lead-in groove or at the file start;
            // neither is a guess.
            let sure = 1 + self.cuts.iter().filter(|c| !c.manual && c.confidence >= 0.6).count();
            let unsure = self.cuts.iter().filter(|c| !c.manual && c.confidence < 0.6).count();
            let manual = self.cuts.iter().filter(|c| c.manual).count();
            ui.label(RichText::new(format!("{} tracks", self.cuts.len() + 1)).strong().size(16.0));
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(SURE, format!("{sure} sure"));
                ui.colored_label(UNSURE, format!("{unsure} check"));
                if manual > 0 {
                    ui.colored_label(MANUAL, format!("{manual} by hand"));
                }
            });
            ui.label(
                RichText::new(format!(
                    "Groove noise {:.0} dB · Music {:.0} dB · Threshold {:.0} dB",
                    an.floor_db, an.music_db, self.threshold_db
                ))
                .small()
                .weak(),
            );
        }

        ui.add_space(10.0);
        ui.separator();
        self.discogs_panel(ui);

        ui.add_space(10.0);
        ui.separator();
        ui.heading("Cut list");
        ui.label(RichText::new("Saved next to the audio file. The audio itself stays untouched.").weak());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Artist - Album").on_hover_text("Written into the cut list as performer and album title.");
            ui.add(egui::TextEdit::singleline(&mut self.album).desired_width(150.0));
        });
        ui.checkbox(&mut self.sidecar.cue, "CUE file (.cue)");
        ui.checkbox(&mut self.sidecar.llc, "LosslessCut project (-proj.llc)");
        ui.checkbox(&mut self.sidecar.markers, "RX marker list (.txt)")
            .on_hover_text("Same format as the marker export of iZotope RX – the vinylpipe step 'side' keeps working as before.");
        ui.add_space(4.0);
        let has_file = self.audio.as_ref().is_some_and(|a| a.path.is_some());
        let any = self.sidecar.cue || self.sidecar.llc || self.sidecar.markers;
        let r = ui.add_enabled(
            has_file && any,
            egui::Button::new(RichText::new("Save cut list").strong()).min_size(Vec2::new(ui.available_width(), 28.0)),
        );
        if r.clicked() {
            self.save_cut_list();
        }
        if self.audio.is_some() && !has_file {
            ui.label(RichText::new("The demo side has no file to save next to.").weak());
        }

        ui.add_space(10.0);
        ui.separator();
        ui.heading("Track files");
        egui::Grid::new("export").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Format");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.format, Format::Flac, "FLAC");
                ui.selectable_value(&mut self.format, Format::Wav, "WAV");
                let src_ext = self.audio.as_ref().and_then(|a| a.path.as_deref()).and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_ascii_uppercase());
                let orig = match &src_ext {
                    Some(e) => format!("Original ({e})"),
                    None => "Original".into(),
                };
                ui.selectable_value(&mut self.format, Format::Copy, orig)
                    .on_hover_text("Cuts the source file without re-encoding, like LosslessCut: same format, same quality, no conversion.");
            });
            ui.end_row();
            ui.label("Target folder");
            ui.vertical(|ui| {
                let label = self
                    .out_dir
                    .as_ref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_else(|| "(chosen when saving)".into());
                ui.label(RichText::new(label).small());
                if ui.small_button("Change …").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.out_dir = Some(d);
                    }
                }
            });
            ui.end_row();
        });
        let src = self.audio.as_ref().and_then(|a| a.path.clone());
        match self.format {
            Format::Copy => {
                ui.label(
                    RichText::new("No re-encoding: no quality loss and no fades. Cuts snap to the format's frame grid (a few milliseconds for MP3, AAC and Opus).")
                        .weak(),
                );
                if self.ffmpeg.is_none() {
                    ui.colored_label(WEAK, "Needs ffmpeg, which was not found.");
                    if ui.small_button("Choose ffmpeg.exe …").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("ffmpeg", &["exe"]).pick_file() {
                            crate::ffmpeg::remember(&p);
                            self.ffmpeg = crate::ffmpeg::find();
                        }
                    }
                }
                if self.audio.is_some() && src.is_none() {
                    ui.colored_label(WEAK, "The demo side has no file to cut.");
                }
            }
            _ => {
                if let Some(a) = &self.audio {
                    ui.label(RichText::new(format!("{} bit", a.export_bits())).weak());
                }
                if is_lossy(src.as_deref()) {
                    ui.label(
                        RichText::new("The source is lossy: FLAC/WAV keep its sound exactly but make much bigger files. \"Original\" cuts it without re-encoding.")
                            .color(UNSURE),
                    );
                }
                ui.checkbox(&mut self.fades, "Mini fade at the cuts (10 ms)")
                    .on_hover_text("Prevents audible clicks right at the cut.");
            }
        }
        ui.add_space(4.0);
        let busy = self.export_job.is_some();
        let n = self.cuts.len() + 1;
        if ui
            .add_enabled(
                self.audio.is_some() && !busy && (self.format != Format::Copy || (self.ffmpeg.is_some() && src.is_some())),
                egui::Button::new(RichText::new(format!("Save {n} tracks as {}", self.format.ext(src.as_deref()).to_ascii_uppercase())).strong())
                    .min_size(Vec2::new(ui.available_width(), 28.0)),
            )
            .clicked()
        {
            self.start_export();
        }
        if let Some(job) = &self.export_job {
            let j = job.lock().unwrap();
            ui.add(egui::ProgressBar::new(j.done as f32 / j.total.max(1) as f32).text(format!("{} / {}", j.done, j.total)));
        }
    }

    fn track_table(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("Tracks");
            let has_file = self.audio.as_ref().is_some_and(|a| a.path.is_some());
            if ui.add_enabled(has_file, egui::Button::new("Names from file")).on_hover_text("Read track names from the text file beside the side (one line per track, e.g. copied from Discogs)").clicked() {
                self.load_names_from_side();
            }
            ui.label(
                RichText::new("Drag the blue start flag or the orange end flag at the top, or type the times · Double-click in a track = split it · Right-click a start flag = join with the track before · Mouse wheel = zoom")
                    .small()
                    .weak(),
            );
        });
        let slices = self.slices();
        let mut play: Option<(f64, Option<f64>)> = None;
        let mut remove: Option<usize> = None;
        let mut focus: Option<(f64, f64)> = None;
        let mut set_start: Option<(usize, f64)> = None;
        let mut set_end: Option<(usize, f64)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("tracks").striped(true).num_columns(8).spacing([14.0, 4.0]).show(ui, |ui| {
                for h in ["#", "Title", "Start", "End", "Length", "Start found", "", ""] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for (i, (s, e)) in slices.iter().enumerate() {
                    ui.label(RichText::new(format!("{:02}", i + 1)).monospace());
                    ui.add_sized([240.0, 20.0], egui::TextEdit::singleline(&mut self.titles[i]));
                    // Start and end as text fields: "m:ss", "mm:ss" or seconds.
                    let mut start_text = fmt_time_input(*s);
                    let mut end_text = fmt_time_input(*e);
                    if ui.add_sized([62.0, 20.0], egui::TextEdit::singleline(&mut start_text).align(Align2::CENTER_CENTER)).lost_focus() {
                        if let Some(t) = parse_time_input(&start_text) {
                            set_start = Some((i, t));
                        }
                    }
                    if ui.add_sized([62.0, 20.0], egui::TextEdit::singleline(&mut end_text).align(Align2::CENTER_CENTER)).lost_focus() {
                        if let Some(t) = parse_time_input(&end_text) {
                            set_end = Some((i, t));
                        }
                    }
                    ui.label(RichText::new(fmt_time(e - s)).monospace());
                    if i == 0 {
                        let (text, tip) = if *s > 0.05 {
                            (
                                format!("after lead-in ({})", fmt_time_short(*s, 1.0)),
                                "The groove before the music (lead-in) was found; the track starts where the music begins.",
                            )
                        } else {
                            ("at file start".to_string(), "The file starts with the music (no lead-in groove in the file).")
                        };
                        ui.label(RichText::new(text).color(SURE)).on_hover_text(tip);
                    } else {
                        let c = &self.cuts[i - 1];
                        let text = if c.manual {
                            "by hand".to_string()
                        } else {
                            format!("{} ({:.0} %)", if c.confidence >= 0.6 { "after pause" } else { "check pause" }, c.confidence * 100.0)
                        };
                        let selected = self.selected == Some(i - 1);
                        let r = ui.selectable_label(selected, RichText::new(format!("{text}")).color(Self::cut_color(c)));
                        if r.clicked() {
                            self.selected = Some(i - 1);
                            focus = Some((c.pos - 6.0, c.pos + 6.0));
                        }
                    }
                    if ui.small_button("Start").on_hover_text("Play from the track start").clicked() {
                        play = Some((*s, None));
                    }
                    ui.horizontal(|ui| {
                        if i > 0 {
                            if ui.small_button("Transition").on_hover_text("Listen to 4 s before to 4 s after the cut").clicked() {
                                play = Some((s - 4.0, Some(s + 4.0)));
                            }
                            if ui.small_button("x").on_hover_text("Remove cut (join with the previous track)").clicked() {
                                remove = Some(i - 1);
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        });
        if let Some((a, b)) = play {
            self.player.play_range(a, b);
        }
        if let Some(i) = remove {
            self.remove_cut(i);
        }
        if let Some((i, t)) = set_start {
            let slices = self.slices();
            if let Some(r) = slices.get(i) {
                let prev_end = if i == 0 { 0.0 } else { slices.get(i - 1).map(|x| x.1).unwrap_or(0.0) };
                let t = t.max(prev_end).min(r.1 - 0.2).max(0.0);
                self.set_start(i, Some(t));
                self.edited = true;
            }
        }
        if let Some((i, t)) = set_end {
            let slices = self.slices();
            if let Some(r) = slices.get(i) {
                let next_start = slices.get(i + 1).map(|x| x.0).unwrap_or(self.duration());
                let t = t.min(next_start).max(r.0 + 0.2);
                self.set_end(i, Some(t));
                self.edited = true;
            }
        }
        if let Some((a, b)) = focus {
            self.show_range(a, b);
        }
    }

    // ------------------------------------------------------------------ waveform

    fn wave_area(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 4.0, BG);

        if self.audio.is_none() {
            let msg = match &self.loading {
                Some((name, _)) => format!("Loading and analysing {name} …"),
                None => "Drop a vinyl side here (WAV, FLAC, AIFF, MP3 …)\nor choose \"Open side …\" or \"Demo side\" above".into(),
            };
            painter.text(full.center(), Align2::CENTER_CENTER, msg, FontId::proportional(20.0), Color32::from_gray(150));
            if self.loading.is_some() {
                ui.ctx().request_repaint();
            }
            return;
        }

        let overview = Rect::from_min_size(full.min + Vec2::new(8.0, 8.0), Vec2::new(full.width() - 16.0, 46.0));
        let ruler = Rect::from_min_size(Pos2::new(overview.left(), overview.bottom() + 8.0), Vec2::new(overview.width(), 18.0));
        // The lower band takes all the room between the ruler and the bottom edge:
        // the spectrogram fills it, the waveform is drawn over it (see the slider).
        let level = Rect::from_min_max(Pos2::new(overview.left(), ruler.bottom() + 4.0), Pos2::new(overview.right(), full.bottom() - 8.0));
        let wave = level;

        let dur = self.duration();
        self.overview_ui(ui, overview, dur);
        self.clamp_view();
        let (t0, t1) = (self.view_start, self.view_start + self.view_len);
        let x_of = |t: f64| wave.left() + ((t - t0) / (t1 - t0)) as f32 * wave.width();
        let t_of = |x: f32| t0 + ((x - wave.left()) / wave.width()) as f64 * (t1 - t0);

        // Ruler.
        let px_per_s = wave.width() as f64 / (t1 - t0);
        let step = [0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]
            .into_iter()
            .find(|s| s * px_per_s >= 80.0)
            .unwrap_or(1200.0);
        let mut t = (t0 / step).ceil() * step;
        while t <= t1 {
            let x = x_of(t);
            painter.line_segment([Pos2::new(x, ruler.bottom() - 5.0), Pos2::new(x, ruler.bottom())], Stroke::new(1.0, Color32::from_gray(110)));
            painter.text(Pos2::new(x + 3.0, ruler.top()), Align2::LEFT_TOP, fmt_time_short(t, step), FontId::monospace(11.0), Color32::from_gray(140));
            painter.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, level.bottom())], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8)));
            t += step;
        }

        let slices = self.slices();
        for lane in [wave, level] {
            painter.rect_filled(lane, 3.0, LANE_BG);
        }
        // Track backgrounds, pauses and the parts outside the music.
        for (i, (s, e)) in slices.iter().enumerate() {
            let a = x_of(*s).max(wave.left());
            let b = x_of(*e).min(wave.right());
            if b > a {
                let tint = if i % 2 == 0 { Color32::from_rgba_unmultiplied(86, 190, 196, 14) } else { Color32::from_rgba_unmultiplied(240, 165, 64, 12) };
                painter.rect_filled(Rect::from_x_y_ranges(a..=b, wave.y_range()), 0.0, tint);
            }
        }
        let shade = Color32::from_rgba_unmultiplied(0, 0, 0, 120);
        let mut outside = vec![(0.0, self.side_start), (self.side_end, dur)];
        outside.extend(slices.windows(2).map(|w| (w[0].1, w[1].0)));
        for (a, b) in outside {
            let (xa, xb) = (x_of(a).max(wave.left()), x_of(b).min(wave.right()));
            if xb > xa {
                painter.rect_filled(Rect::from_x_y_ranges(xa..=xb, wave.y_range()), 0.0, shade);
            }
        }
        // Detected pauses (from where the pause begins to the cut).
        for c in &self.cuts {
            if c.manual {
                continue;
            }
            let (xa, xb) = (x_of(c.gap_start).max(wave.left()), x_of(c.pos).min(wave.right()));
            if xb > xa {
                let col = Self::cut_color(c);
                painter.rect_filled(Rect::from_x_y_ranges(xa..=xb, level.y_range()), 0.0, col.gamma_multiply(0.18));
            }
        }

        // Lower band: spectrogram (as iZotope RX shows it below the waveform); the
        // waveform is drawn over it unless the slider is at the spectrogram end.
        let show_spec = self.spectro_mix > 0.0;
        let show_wave = self.spectro_mix < 1.0;
        if show_spec {
            self.draw_spectro(ui, level, t0, t1, 1.0);
        }
        if show_wave {
            self.draw_wave(&painter, level, t0, t1, 1.0 - self.spectro_mix);
        }
        self.draw_level(&painter, level, t0, t1);

        // Interaction.
        let resp = ui.interact(Rect::from_min_max(wave.min, level.max), ui.scope_id().with("wave"), Sense::click_and_drag());
        let slices = self.slices();
        let handles: Vec<(Handle, f64)> = slices
            .iter()
            .enumerate()
            .flat_map(|(i, r)| [(Handle::Start(i), r.0), (Handle::End(i), r.1)])
            .collect();
        // The flags are handles too: start flags hang right of their line, end flags left,
        // cut flags sit at the bottom, so close markers can each be grabbed by their flag.
        let flag_rect = |h: Handle, t: f64| -> Rect {
            let x = x_of(t);
            match h {
                Handle::Start(_) => Rect::from_min_size(Pos2::new(x, wave.top() + 2.0), Vec2::new(FLAG_W, 16.0)),
                Handle::End(_) => Rect::from_min_size(Pos2::new(x - FLAG_W, wave.top() + 2.0), Vec2::new(FLAG_W, 16.0)),
            }
        };
        let near = |p: Pos2| -> Option<Handle> {
            if let Some((h, _)) = handles.iter().rev().find(|(h, t)| flag_rect(*h, *t).expand(2.0).contains(p)) {
                return Some(*h);
            }
            handles
                .iter()
                .map(|(h, t)| (*h, (x_of(*t) - p.x).abs()))
                .filter(|(_, d)| *d <= 6.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(h, _)| h)
        };
        let hover = resp.hover_pos().and_then(near);
        if let Some(h) = hover {
            let tip = match h {
                Handle::Start(0) => "Start of track 01 – drag to move".to_string(),
                Handle::Start(i) => format!("Start of track {:02} – drag to move, right-click to join it with track {:02}", i + 1, i),
                Handle::End(i) => format!("End of track {:02} – drag to move", i + 1),
            };
            resp.clone().on_hover_text_at_pointer(tip);
        }
        if hover.is_some() || matches!(self.drag, Some(Drag::Handle(_))) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.drag = Some(match near(p) {
                    Some(h) => Drag::Handle(h),
                    None => Drag::Pan { view_start: self.view_start, x: p.x },
                });
            }
        }
        if resp.dragged() {
            if let (Some(p), Some(d)) = (resp.interact_pointer_pos(), self.drag) {
                let t = t_of(p.x).clamp(0.0, dur);
                match d {
                    Drag::Pan { view_start, x } => {
                        self.view_start = view_start - ((p.x - x) / wave.width()) as f64 * self.view_len;
                        self.clamp_view();
                    }
                    Drag::Handle(Handle::Start(i)) => {
                        // A start marker may not cross the previous end or its own end.
                        let slices = self.slices();
                        let my_end = slices.get(i).map(|r| r.1).unwrap_or(self.side_end);
                        let prev_end = if i == 0 { 0.0 } else { slices.get(i - 1).map(|r| r.1).unwrap_or(0.0) };
                        self.set_start(i, Some(t.max(prev_end).min(my_end - 0.2).max(0.0)));
                        self.selected = Some(i.saturating_sub(1));
                        self.edited = true;
                    }
                    Drag::Handle(Handle::End(i)) => {
                        let slices = self.slices();
                        let my_start = slices.get(i).map(|r| r.0).unwrap_or(self.side_start);
                        let next_start = slices.get(i + 1).map(|r| r.0).unwrap_or(dur);
                        self.set_end(i, Some(t.min(next_start).max(my_start + 0.2)));
                        self.selected = Some(i.saturating_sub(1));
                        self.edited = true;
                    }
                }
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.add_cut(t_of(p.x));
            }
        } else if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match near(p) {
                    Some(Handle::Start(i)) | Some(Handle::End(i)) => {
                        self.selected = Some(i.saturating_sub(1));
                        self.player.seek(self.slices()[i.min(self.slices().len() - 1)].0);
                    }
                    _ => {
                        self.selected = None;
                        let t = t_of(p.x).clamp(0.0, dur);
                        if self.player.is_playing() {
                            self.player.play_range(t, None);
                        } else {
                            self.player.seek(t);
                        }
                    }
                }
            }
        }
        if resp.secondary_clicked() {
            // Right-click on a track start joins the track with the one before it.
            if let Some(Handle::Start(i)) = resp.interact_pointer_pos().and_then(near) {
                if i > 0 {
                    self.remove_cut(i - 1);
                }
            }
        }
        if resp.hovered() {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
            if let Some(p) = resp.hover_pos() {
                if scroll.y != 0.0 {
                    self.zoom_at(t_of(p.x), (-(scroll.y as f64) * 0.003).exp());
                }
                if zoom != 1.0 {
                    self.zoom_at(t_of(p.x), 1.0 / zoom as f64);
                }
            }
            if scroll.x != 0.0 {
                self.view_start -= scroll.x as f64 / px_per_s;
                self.clamp_view();
            }
        }

        // Start and end markers of every track, cut lines and playhead on top.
        let (t0, t1) = (self.view_start, self.view_start + self.view_len);
        let x_of = |t: f64| wave.left() + ((t - t0) / (t1 - t0)) as f32 * wave.width();
        let slices = self.slices();
        for (i, r) in slices.iter().enumerate() {
            for (h, t, col, dir) in [(Handle::Start(i), r.0, MANUAL, 1.0), (Handle::End(i), r.1, ACCENT, -1.0)] {
                let x = x_of(t);
                if !(wave.left()..=wave.right()).contains(&x) {
                    continue;
                }
                let sel = hover == Some(h) || (self.selected == Some(i) && h == Handle::Start(i));
                let w = if sel { 3.0 } else { 2.0 };
                painter.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, level.bottom())], Stroke::new(w, col));
                let flag = Rect::from_min_size(Pos2::new(if dir > 0.0 { x } else { x - FLAG_W }, wave.top() + 2.0), Vec2::new(FLAG_W, 16.0));
                painter.rect_filled(flag, 3.0, col);
                if hover == Some(h) {
                    painter.rect_stroke(flag.expand(1.0), 3.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Outside);
                }
                painter.text(flag.center(), Align2::CENTER_CENTER, format!("{}{}", if dir > 0.0 { "▶ " } else { "◀ " }, fmt_time(t)), FontId::monospace(10.0), Color32::BLACK);
            }
        }
        // Drawn after the spectrogram so it stays readable.
        for (i, (s, e)) in slices.iter().enumerate() {
            // Track number and title at the bottom of its region; the number's colour says
            // how sure the pause before it is (green sure, yellow check, blue by hand).
            let lx = x_of(*s).max(wave.left());
            if lx < wave.right() - 30.0 && x_of(*e) > wave.left() + 10.0 {
                let col = if i == 0 { SURE } else { self.cuts.get(i - 1).map(Self::cut_color).unwrap_or(SURE) };
                let badge = Rect::from_min_size(Pos2::new(lx + 4.0, wave.bottom() - 20.0), Vec2::new(22.0, 18.0));
                painter.rect_filled(badge, 3.0, col);
                painter.text(badge.center(), Align2::CENTER_CENTER, format!("{:02}", i + 1), FontId::monospace(11.0), Color32::BLACK);
                let title = self.titles.get(i).map(String::as_str).unwrap_or("");
                let room = (x_of(*e).min(wave.right()) - badge.right() - 10.0).max(0.0);
                let max_chars = (room / 7.0) as usize;
                if max_chars >= 4 {
                    let shown: String = if title.chars().count() > max_chars { title.chars().take(max_chars - 1).chain(['…']).collect() } else { title.to_string() };
                    painter.text(Pos2::new(badge.right() + 5.0, badge.center().y), Align2::LEFT_CENTER, shown, FontId::proportional(12.0), Color32::from_gray(210));
                }
            }
        }
        let ph = self.player.position();
        let x = x_of(ph);
        if (wave.left()..=wave.right()).contains(&x) {
            painter.line_segment([Pos2::new(x, wave.top()), Pos2::new(x, level.bottom())], Stroke::new(1.5, Color32::WHITE));
        }
        if let Some(p) = resp.hover_pos() {
            let t = t_of(p.x);
            painter.text(Pos2::new(p.x + 8.0, level.top() + 4.0), Align2::LEFT_TOP, fmt_time(t), FontId::monospace(11.0), Color32::from_gray(200));
        }
        painter.text(Pos2::new(level.right() - 6.0, level.bottom() - 4.0), Align2::RIGHT_BOTTOM, "Level (click-proof)", FontId::proportional(11.0), Color32::from_gray(140));
    }

    /// The spectrogram in the wave lane as one image (not single cells, which would be
    /// far too many draw calls): one pixel column per visible time slice, logarithmic
    /// frequency scale (low at the bottom), colours like iZotope RX.
    fn draw_spectro(&self, ui: &mut egui::Ui, rect: Rect, t0: f64, t1: f64, alpha: f32) {
        let Some(sp) = &self.spectro else { return };
        if alpha <= 0.0 || rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let cols = rect.width().max(1.0) as usize;
        let rows = rect.height().max(1.0) as usize;
        let mut pixels = vec![Color32::TRANSPARENT; cols * rows];
        for px in 0..cols {
            let ta = t0 + (t1 - t0) * px as f64 / cols as f64;
            let tb = t0 + (t1 - t0) * (px + 1) as f64 / cols as f64;
            let ca = (ta / SPEC_HOP_S) as usize;
            let cb = ((tb / SPEC_HOP_S) as usize).clamp(ca + 1, sp.cols);
            for py in 0..rows {
                // Row 0 of the picture is the top = highest frequency.
                let b = ((rows - 1 - py) as f64 * (sp.rows - 1) as f64 / (rows - 1).max(1) as f64).round() as usize;
                let mut v = f32::MIN;
                for c in ca..cb {
                    v = v.max(sp.db[c * sp.rows + b]);
                }
                if v <= -90.0 {
                    continue;
                }
                pixels[py * cols + px] = Self::spectro_color(v, (alpha * 255.0).round() as u8);
            }
        }
        let image = egui::ColorImage::new([cols, rows], pixels);
        let texture = ui.ctx().load_texture("spectrogram", image, egui::TextureOptions::NEAREST);
        let uv = egui::Rect::from_min_max(egui::Pos2::new(0.0, 0.0), egui::Pos2::new(1.0, 1.0));
        ui.painter_at(rect).image(texture.id(), rect, uv, Color32::WHITE);
        // Frequency labels on the left edge.
        ui.painter_at(rect).text(Pos2::new(rect.left() + 6.0, rect.bottom() - 4.0), Align2::LEFT_BOTTOM, "100 Hz", FontId::proportional(10.0), Color32::from_gray(200));
        ui.painter_at(rect).text(Pos2::new(rect.left() + 6.0, rect.top() + 4.0), Align2::LEFT_TOP, "10 kHz", FontId::proportional(10.0), Color32::from_gray(200));
    }

    fn spectro_color(v: f32, alpha: u8) -> Color32 {
        let c = Spectro::color(v);
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
    }

    fn overview_ui(&mut self, ui: &mut egui::Ui, rect: Rect, dur: f64) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 3.0, LANE_BG);
        let Some(peaks) = &self.peaks else { return };
        let Some(a) = &self.audio else { return };
        let n = peaks.data.len();
        let cols = rect.width().max(1.0) as usize;
        let mid = rect.center().y;
        let h = rect.height() / 2.0 - 2.0;
        for px in 0..cols {
            let b0 = px * n / cols;
            let b1 = ((px + 1) * n / cols).max(b0 + 1).min(n);
            let (mut lo, mut hi) = (0f32, 0f32);
            for p in &peaks.data[b0..b1] {
                lo = lo.min(p[0]);
                hi = hi.max(p[1]);
            }
            let x = rect.left() + px as f32 + 0.5;
            painter.line_segment([Pos2::new(x, mid - hi * h), Pos2::new(x, mid - lo * h)], Stroke::new(1.0, WAVE_DIM));
        }
        let x_of = |t: f64| rect.left() + (t / dur) as f32 * rect.width();
        for c in &self.cuts {
            let x = x_of(c.pos);
            painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.5, Self::cut_color(c)));
        }
        let view = Rect::from_x_y_ranges(x_of(self.view_start)..=x_of(self.view_start + self.view_len).max(x_of(self.view_start) + 3.0), rect.y_range());
        painter.rect_filled(view, 2.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18));
        painter.rect_stroke(view, 2.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
        let px = x_of(self.player.position());
        painter.line_segment([Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())], Stroke::new(1.0, Color32::WHITE));
        let _ = a;
        let resp = ui.interact(rect, ui.scope_id().with("overview"), Sense::click_and_drag());
        if resp.clicked() || resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                let t = ((p.x - rect.left()) / rect.width()) as f64 * dur;
                self.view_start = t - self.view_len / 2.0;
                self.clamp_view();
            }
        }
    }

    fn draw_wave(&self, painter: &egui::Painter, rect: Rect, t0: f64, t1: f64, alpha: f32) {
        let (Some(a), Some(peaks)) = (&self.audio, &self.peaks) else { return };
        let wave_col = Color32::from_rgba_unmultiplied(WAVE.r(), WAVE.g(), WAVE.b(), (alpha * 255.0).round() as u8);
        let rate = a.rate as f64;
        let ch = a.channels;
        let frames = a.frames();
        let mid = rect.center().y;
        let h = rect.height() / 2.0 - 4.0;
        let cols = rect.width().max(1.0) as usize;
        painter.line_segment([Pos2::new(rect.left(), mid), Pos2::new(rect.right(), mid)], Stroke::new(1.0, Color32::from_gray(50)));
        let mut prev: Option<Pos2> = None;
        let per_px = (t1 - t0) * rate / cols as f64;
        for px in 0..cols {
            let fa = ((t0 + (t1 - t0) * px as f64 / cols as f64) * rate).max(0.0) as usize;
            let fb = ((t0 + (t1 - t0) * (px + 1) as f64 / cols as f64) * rate) as usize;
            if fa >= frames {
                break;
            }
            let fb = fb.clamp(fa + 1, frames);
            let x = rect.left() + px as f32 + 0.5;
            if per_px < 2.0 {
                // Very close zoom: draw the sample curve.
                let v = a.samples[fa * ch..fa * ch + ch].iter().sum::<f32>() / ch as f32;
                let p = Pos2::new(x, mid - v * h);
                if let Some(q) = prev {
                    painter.line_segment([q, p], Stroke::new(1.5, wave_col));
                }
                prev = Some(p);
                continue;
            }
            let (mut lo, mut hi) = (0f32, 0f32);
            if fb - fa >= PEAK_BLOCK * 2 {
                for p in &peaks.data[fa / PEAK_BLOCK..(fb / PEAK_BLOCK).min(peaks.data.len())] {
                    lo = lo.min(p[0]);
                    hi = hi.max(p[1]);
                }
            } else {
                for v in &a.samples[fa * ch..fb * ch] {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
            }
            painter.line_segment([Pos2::new(x, mid - hi * h), Pos2::new(x, mid - lo * h - 0.5)], Stroke::new(1.0, wave_col));
        }
    }

    fn draw_level(&self, painter: &egui::Painter, rect: Rect, t0: f64, t1: f64) {
        let Some(an) = &self.analysis else { return };
        let lo = an.floor_db - 8.0;
        let hi = (an.music_db + 12.0).max(lo + 30.0);
        let y_of = |db: f32| rect.bottom() - ((db - lo) / (hi - lo)).clamp(0.0, 1.0) * rect.height();
        let cols = rect.width().max(1.0) as usize;
        let n = an.db.len();
        let mut pts = Vec::with_capacity(cols);
        for px in 0..cols {
            let ia = ((t0 + (t1 - t0) * px as f64 / cols as f64) / HOP_S) as usize;
            let ib = ((t0 + (t1 - t0) * (px + 1) as f64 / cols as f64) / HOP_S) as usize;
            if ia >= n {
                break;
            }
            let ib = ib.clamp(ia + 1, n);
            let v = an.db[ia..ib].iter().copied().fold(f32::MIN, f32::max);
            pts.push(Pos2::new(rect.left() + px as f32 + 0.5, y_of(v)));
        }
        painter.add(Shape::line(pts, Stroke::new(1.5, Color32::from_rgb(170, 200, 210))));
        let yf = y_of(an.floor_db);
        painter.extend(Shape::dashed_line(&[Pos2::new(rect.left(), yf), Pos2::new(rect.right(), yf)], Stroke::new(1.0, Color32::from_gray(110)), 4.0, 4.0));
        painter.text(Pos2::new(rect.left() + 140.0, yf - 2.0), Align2::LEFT_BOTTOM, format!("Groove noise {:.0} dB", an.floor_db), FontId::proportional(11.0), Color32::from_gray(140));
        let yt = y_of(self.threshold_db);
        painter.line_segment([Pos2::new(rect.left(), yt), Pos2::new(rect.right(), yt)], Stroke::new(1.5, ACCENT));
        painter.text(Pos2::new(rect.left() + 140.0, yt - 2.0), Align2::LEFT_BOTTOM, format!("Threshold {:.0} dB", self.threshold_db), FontId::proportional(11.0), ACCENT);
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(p) = dropped.into_iter().next() {
            self.start_loading(p);
        }
        if self.audio.is_none() || ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let (space, del, m, home) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::Delete),
                i.key_pressed(egui::Key::M),
                i.key_pressed(egui::Key::Home),
            )
        });
        if space {
            self.player.toggle();
        }
        if del {
            if let Some(i) = self.selected {
                self.remove_cut(i);
            }
        }
        if m {
            self.add_cut(self.player.position());
        }
        if home {
            self.player.seek(self.side_start);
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
        let ctx = ui.ctx().clone();
        self.poll_jobs();
        self.handle_input(&ctx);

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(4.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.loading.is_some() || self.export_job.is_some() {
                    ui.spinner();
                }
                ui.label(RichText::new(&self.status).small());
            });
        });
        egui::Panel::left("settings").resizable(false).exact_size(320.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.settings_panel(ui));
        });
        if self.audio.is_some() {
            egui::Panel::bottom("tracks").resizable(true).default_size(250.0).show(ui, |ui| self.track_table(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| self.wave_area(ui));

        if self.player.is_playing() || self.loading.is_some() || self.export_job.is_some() {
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


/// Short time for the editable fields: "m:ss" (no hundredths).
fn fmt_time_input(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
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