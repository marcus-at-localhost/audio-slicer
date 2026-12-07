//! Finding the pauses between tracks on a noisy vinyl side.
//!
//! A plain dB gate fails on vinyl because clicks and crackle in the pauses jump over any
//! threshold. The level curve here is made click-proof in three steps:
//! 1. band-limit to 120 Hz - 5 kHz (drops rumble and most hiss, keeps the music body),
//! 2. per 10 ms take the *median* energy of ten 1 ms slices (a click fills one or two),
//! 3. a 250 ms running median over those values (removes pops and short bursts).
//! The threshold then adapts to the side: it sits between the measured groove-noise floor
//! and the typical music level. With a known track count the N-1 most convincing pauses win.

use crate::audio::AudioData;

pub const HOP_S: f64 = 0.01;

pub struct Analysis {
    /// Click-proof band level per 10 ms, in dB.
    pub db: Vec<f32>,
    pub floor_db: f32,
    pub music_db: f32,
}

impl Analysis {
    pub fn threshold(&self, sensitivity: f32) -> f32 {
        self.floor_db + sensitivity * (self.music_db - self.floor_db)
    }
}

#[derive(Clone, PartialEq)]
pub struct Settings {
    /// 0 = find the count automatically.
    pub track_count: u32,
    /// Where the threshold sits between groove noise (0) and music (1).
    pub sensitivity: f32,
    pub min_gap: f32,
    pub min_track: f32,
    /// Seconds of pause kept before a track starts.
    pub pre_roll: f32,
    /// Seconds of pause kept after a track ends (only when pauses are cut away).
    pub post_roll: f32,
    /// true: slices follow each other without a hole (the pause belongs to the track before).
    /// false (default): each track is a region from its first to its last sound, the
    /// pauses are left out - like hand-made iZotope RX regions.
    pub gapless: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            track_count: 0,
            sensitivity: 0.30,
            min_gap: 0.8,
            min_track: 20.0,
            pre_roll: 0.3,
            post_roll: 0.5,
            gapless: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Gap {
    pub start: f64,
    pub end: f64,
    /// Where the music before the pause has died away into the groove noise.
    pub tail_end: f64,
    /// Where the music after the pause rises out of the groove noise.
    pub onset: f64,
    pub confidence: f32,
    score: f32,
}

pub struct Detection {
    pub threshold_db: f32,
    /// Where the music on the side starts (end of the lead-in groove) and ends (run-out).
    pub music_start: f64,
    pub music_end: f64,
    /// Nothing after this belongs to a track (start of a locked run-out groove).
    pub side_limit: f64,
    pub gaps: Vec<Gap>,
    pub note: String,
}

struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn new(highpass: bool, freq: f64, rate: f64) -> Self {
        let w = std::f64::consts::TAU * freq / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = if highpass {
            ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0)
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0)
        };
        Self {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (-2.0 * cos / a0) as f32,
            a2: ((1.0 - alpha) / a0) as f32,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return -90.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * p) as usize]
}

fn running_median(v: &[f32], half: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(v.len());
    let mut win: Vec<f32> = Vec::with_capacity(half * 2 + 1);
    for i in 0..v.len() {
        let a = i.saturating_sub(half);
        let b = (i + half + 1).min(v.len());
        win.clear();
        win.extend_from_slice(&v[a..b]);
        let mid = win.len() / 2;
        win.select_nth_unstable_by(mid, |x, y| x.total_cmp(y));
        out.push(win[mid]);
    }
    out
}

fn running_mean(v: &[f32], half: usize) -> Vec<f32> {
    let mut pre = Vec::with_capacity(v.len() + 1);
    pre.push(0f64);
    for x in v {
        pre.push(pre.last().unwrap() + *x as f64);
    }
    (0..v.len())
        .map(|i| {
            let a = i.saturating_sub(half);
            let b = (i + half + 1).min(v.len());
            ((pre[b] - pre[a]) / (b - a) as f64) as f32
        })
        .collect()
}

pub fn analyse(a: &AudioData) -> Analysis {
    let rate = a.rate as f64;
    let ch = a.channels.max(1);
    let hop = ((rate * HOP_S).round() as usize).max(10);
    let sub = hop / 10;
    let mut hp = Biquad::new(true, 120.0, rate);
    let mut lp = Biquad::new(false, 5000.0, rate);
    let frames = a.frames();
    let nhop = frames / hop;
    let s = &a.samples;
    let mut raw = Vec::with_capacity(nhop);
    let mut parts = [0f64; 10];
    for h in 0..nhop {
        parts.fill(0.0);
        let base = h * hop;
        for i in 0..hop {
            let f = (base + i) * ch;
            let mut m = 0f32;
            for c in 0..ch {
                m += s[f + c];
            }
            let y = lp.run(hp.run(m / ch as f32));
            parts[(i / sub).min(9)] += (y * y) as f64;
        }
        parts.sort_by(|x, y| x.total_cmp(y));
        let e = (parts[4] + parts[5]) / 2.0 / sub as f64;
        raw.push((10.0 * (e + 1e-12).log10()) as f32);
    }
    let med = running_median(&raw, 12);
    let db = running_mean(&med, 4);
    // Stretches muted to digital silence (by a click repair, or before the needle drop)
    // are not the groove noise the pauses sit in.
    let audible: Vec<f32> = db.iter().copied().filter(|&v| v > SILENT_DB).collect();
    let floor_db = noise_floor(&db, if audible.len() > db.len() / 10 { &audible } else { &db });
    let music_db = percentile(&db, 0.60).max(floor_db + 6.0);
    Analysis { db, floor_db, music_db }
}

/// Number of stretches of at least `min_len` frames at or below `lim`, ignoring the first
/// and last 10 s (needle drop, lead-in and run-out are not pauses between tracks).
fn interior_runs(db: &[f32], lim: f32, min_len: usize) -> usize {
    let edge = (10.0 / HOP_S) as usize;
    if db.len() <= 2 * edge {
        return 0;
    }
    let mut runs = 0;
    let mut len = 0;
    for &v in &db[edge..db.len() - edge] {
        if v <= lim {
            len += 1;
        } else {
            if len >= min_len {
                runs += 1;
            }
            len = 0;
        }
    }
    runs + usize::from(len >= min_len)
}

/// The level of the pauses. Usually the quietest 2 % of the side; but when the pauses are
/// short against a long side (a loud, compressed transfer with brief gaps), they are far
/// fewer than 2 %, and that percentile lands in quiet music instead. So a clearly lower
/// level counts as the floor when the side really pauses there again and again.
fn noise_floor(db: &[f32], audible: &[f32]) -> f32 {
    let base = percentile(audible, 0.02);
    // A normal side has its pauses 30 dB and more below the music; within 20 dB the
    // percentile sits in the music, not in a pause.
    if percentile(db, 0.60) - base >= 20.0 {
        return base;
    }
    let mut floor = base;
    for p in [0.01, 0.005, 0.0025, 0.001] {
        let cand = percentile(audible, p);
        // At least three pauses of 0.3 s down there, between the tracks.
        if interior_runs(db, cand + 3.0, 30) >= 3 {
            floor = cand;
        } else {
            break;
        }
    }
    // Only a separate, much quieter level is a different floor; a dB or two lower is the
    // same groove noise.
    if floor < base - 6.0 { floor } else { base }
}

/// Below this the level is digital silence, not groove noise.
const SILENT_DB: f32 = -90.0;
/// A thump, pop or needle noise inside a pause lasts up to this long (10 ms frames); a pause
/// interrupted by one counts as one pause.
const BLIP: usize = 100;

/// Inside a pause [a, b): the first frame where the decaying music has reached the groove
/// noise, and the frame after the last one before the next track rises from it. The
/// threshold crossing alone ends a track too early on a slow fade or a reverb tail.
fn edges(db: &[f32], a: usize, b: usize, floor_db: f32) -> (usize, usize) {
    if b <= a {
        return (a, b);
    }
    // Muted stretches inside the pause must not pull the noise level down.
    let lim = percentile(&db[a..b], 0.3).max(floor_db) + 3.0;
    let tail = (a..b).find(|&i| db[i] <= lim).unwrap_or(a);
    let onset = (a..b).rev().find(|&i| db[i] <= lim).map(|i| i + 1).unwrap_or(b);
    (tail, onset.max(tail))
}

/// A locked run-out groove at the end of the side: the same thump once per revolution
/// (1.8 s at 33 1/3 rpm, 1.33 s at 45 rpm), which a level threshold takes for music.
/// Returns the frame where the first of these thumps starts.
pub fn locked_groove(db: &[f32]) -> Option<usize> {
    let n = db.len();
    let mut best: Option<usize> = None;
    for period in [180usize, 133] {
        if n < period * 5 {
            continue;
        }
        let same = |i: usize| (db[i] - db[i + period]).abs() < 3.0;
        // Walk back from the end while one revolution matches the next.
        let mut misses = (n - 2 * period..n - period).filter(|&i| !same(i)).count();
        if misses > period / 5 {
            continue;
        }
        let mut start = n - 2 * period;
        while start > 0 {
            let i = start - 1;
            misses += usize::from(!same(i));
            misses -= usize::from(!same(i + period));
            if misses > period / 5 {
                break;
            }
            start = i;
        }
        if n - start < period * 4 {
            continue;
        }
        // It must be thumps, not just steady groove noise (a normal run-out pause).
        let rise = |i: usize| db[i + 5] - db[i] >= 15.0;
        let Some(first) = (start..(start + period + 20).min(n - 6)).find(|&i| rise(i)) else { continue };
        if best.is_none_or(|b| first > b) {
            best = Some(first);
        }
    }
    best
}

/// All stretches below `thr`, a pause interrupted by a short blip counted as one.
fn find_gaps(an: &Analysis, thr: f32, min_gap: f32, n: usize) -> Vec<Gap> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        if an.db[i] < thr {
            let a = i;
            while i < n && an.db[i] < thr {
                i += 1;
            }
            runs.push((a, i));
        } else {
            i += 1;
        }
    }
    // (start, end, frames below the threshold)
    let mut groups: Vec<(usize, usize, usize)> = Vec::new();
    for (a, b) in runs {
        match groups.last_mut() {
            Some(g) if a - g.1 < BLIP && (a - g.1 < 25 || (b - a >= 30 && g.2 >= 30)) => {
                g.1 = b;
                g.2 += b - a;
            }
            _ => groups.push((a, b, b - a)),
        }
    }
    // A needle drop or lift-off noise right at the edge of the side.
    for g in groups.iter_mut() {
        if g.0 < BLIP {
            g.0 = 0;
        }
        if n - g.1 < BLIP {
            g.1 = n;
        }
    }
    let min_frames = (min_gap as f64 / HOP_S) as usize;
    groups
        .into_iter()
        .filter(|&(a, b, q)| q >= min_frames || a == 0 || b == n)
        .map(|(a, b, q)| {
            let quiet: Vec<f32> = an.db[a..b].iter().copied().filter(|&v| v < thr).collect();
            let mean = quiet.iter().sum::<f32>() / quiet.len().max(1) as f32;
            let depth = (thr - mean).max(0.0);
            let dur = (q as f64 * HOP_S) as f32;
            let confidence = 0.5 * (dur / 1.5).min(1.0) + 0.5 * (depth / 8.0).min(1.0);
            let (tail, onset) = edges(&an.db, a, b, an.floor_db);
            Gap {
                start: a as f64 * HOP_S,
                end: b as f64 * HOP_S,
                tail_end: tail as f64 * HOP_S,
                onset: onset as f64 * HOP_S,
                confidence,
                score: dur.min(4.0) * depth.max(0.2),
            }
        })
        .collect()
}

/// A cut between two tracks: the next track starts at `pos`, the pause before it began
/// at `gap_start`.
#[derive(Clone, Copy)]
pub struct Placed {
    pub pos: f64,
    pub gap_start: f64,
    pub confidence: f32,
}

/// Music start, music end and cuts, with the pre-/post-roll applied.
pub fn place(d: &Detection, duration: f64, s: &Settings) -> (f64, f64, Vec<Placed>) {
    let start = if d.music_start > 0.0 { (d.music_start - s.pre_roll as f64).max(0.0) } else { 0.0 };
    let end = if d.music_end < duration { (d.music_end + s.post_roll as f64).min(d.side_limit) } else { duration };
    let cuts = d
        .gaps
        .iter()
        .map(|g| Placed {
            // On a short pause the pre-roll takes at most a third of it, so a pause is
            // left between the tracks.
            pos: (g.onset - (s.pre_roll as f64).min((g.onset - g.tail_end) * 0.35)).max(g.tail_end),
            gap_start: g.tail_end,
            confidence: g.confidence,
        })
        .collect();
    (start, end, cuts)
}

/// Track regions (start, end) from the side bounds and the cuts.
pub fn regions(side_start: f64, side_end: f64, cuts: &[(f64, f64)], s: &Settings) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut start = side_start;
    for &(pos, gap_start) in cuts {
        // Same for the post-roll: at most half of what the pre-roll left of the pause.
        let post = (s.post_roll as f64).min((pos - gap_start).max(0.0) * 0.5);
        let end = if s.gapless { pos } else { (gap_start + post).min(pos) };
        out.push((start, end.max(start)));
        start = pos;
    }
    out.push((start, side_end.max(start)));
    out
}

pub fn detect(an: &Analysis, duration: f64, s: &Settings) -> Detection {
    // A locked run-out groove counts as the end of the side.
    let n = locked_groove(&an.db).unwrap_or(an.db.len());
    let side_limit = if n < an.db.len() { n as f64 * HOP_S } else { duration };
    let end_t = n as f64 * HOP_S;
    let mut sens = s.sensitivity;
    let mut min_gap = s.min_gap;
    let mut note = String::new();
    loop {
        let thr = an.threshold(sens);
        let all = find_gaps(an, thr, min_gap, n);
        let mut music_start = 0.0;
        let mut music_end = side_limit;
        let mut inner = Vec::new();
        for g in &all {
            if g.start <= 0.0 {
                music_start = g.onset;
            } else if g.end >= end_t - HOP_S {
                // The last pause touches the end of the side: it ends the last track.
                music_end = g.tail_end;
            } else {
                inner.push(*g);
            }
        }
        // A pause near the end also ends the side when only a short rest (under 15 s,
        // e.g. the run-out groove or a click) follows it.
        if music_end >= side_limit {
            let last_end = inner.iter().filter(|g| side_limit - g.end < 15.0).map(|g| g.end).fold(f64::MIN, f64::max);
            if let Some(last) = inner.iter().find(|g| g.end == last_end) {
                music_end = last.tail_end;
            }
            if last_end > f64::MIN {
                inner.retain(|g| g.end != last_end);
            }
        }
        // Debug output of the found pauses (undocumented, for --debug-levels).
        if std::env::var_os("VINYL_DEBUG_GAPS").is_some() {
            eprintln!("sens {:.2} thr {:.1} music_start {:.2} music_end {:.2} side_limit {:.2}", sens, thr, music_start, music_end, side_limit);
            for g in &all {
                eprintln!("  gap {:.2} .. {:.2} (tail_end {:.2}, onset {:.2}, conf {:.2})", g.start, g.end, g.tail_end, g.onset, g.confidence);
            }
        }
        inner.sort_by(|a, b| b.score.total_cmp(&a.score));
        let min_track = s.min_track as f64;
        let mut chosen: Vec<Gap> = Vec::new();
        for g in inner {
            let c = (g.start + g.end) / 2.0;
            if c - music_start < min_track || music_end - c < min_track {
                continue;
            }
            if chosen.iter().any(|o| ((o.start + o.end) / 2.0 - c).abs() < min_track) {
                continue;
            }
            chosen.push(g);
        }
        let want = s.track_count.saturating_sub(1) as usize;
        let done = s.track_count == 0 || chosen.len() >= want || sens >= 0.75;
        if done {
            if s.track_count > 0 {
                if chosen.len() < want {
                    note = format!(
                        "Only {} of {} pauses found – please set the missing cuts by double-clicking.",
                        chosen.len(),
                        want
                    );
                } else if (sens - s.sensitivity).abs() > 1e-3 {
                    note = format!(
                        "For {} tracks the sensitivity was raised automatically to {:.0} %.",
                        s.track_count,
                        sens * 100.0
                    );
                }
                chosen.truncate(want);
            }
            chosen.sort_by(|a, b| a.start.total_cmp(&b.start));
            return Detection { threshold_db: thr, music_start, music_end, side_limit, gaps: chosen, note };
        }
        sens = (sens + 0.05).min(0.75);
        min_gap = (min_gap * 0.85).max(0.25);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A loud, compressed transfer: quiet passages in the music (-33 dB) take more than
    /// 2 % of the side, the eleven real pauses (-62 dB, 0.8 s each) less. The floor must
    /// be the pauses, or the quiet passages become cuts.
    #[test]
    fn short_deep_pauses_set_the_floor() {
        let track = 15_000; // 150 s
        let mut db = Vec::new();
        for t in 0..12 {
            for i in 0..track {
                // Music around -21 dB with a 3 s quiet passage every 30 s.
                db.push(if i % 3000 < 300 { -33.0 } else { -21.0 + (i % 7) as f32 });
            }
            if t < 11 {
                db.extend(std::iter::repeat_n(-62.0, 80));
            }
        }
        let floor = noise_floor(&db, &db);
        assert!(floor < -55.0, "floor {floor}");
        // A normal side (groove noise 30 dB and more below the music) keeps the plain 2 % floor.
        let normal: Vec<f32> = db.iter().map(|&v| if v == -33.0 { -60.0 } else { v }).collect();
        assert!((noise_floor(&normal, &normal) - percentile(&normal, 0.02)).abs() < 1e-6);
    }

    /// The demo side's real track bounds (see `audio::demo`).
    fn truth() -> Vec<(f64, f64)> {
        let tracks = [32.0, 26.0, 38.0, 22.0, 30.0];
        let gaps = [2.6, 1.3, 3.0, 2.2, 0.0];
        let mut t = 3.5;
        let mut out = Vec::new();
        for (len, gap) in tracks.iter().zip(gaps) {
            out.push((t, t + len));
            t += len + gap;
        }
        out
    }

    #[test]
    fn regions_leave_the_pauses_out() {
        let a = crate::audio::demo();
        let an = analyse(&a);
        let s = Settings::default();
        assert!(!s.gapless, "pauses are left out by default");
        let d = detect(&an, a.duration(), &s);
        let (start, end, cuts) = place(&d, a.duration(), &s);
        let pairs: Vec<(f64, f64)> = cuts.iter().map(|c| (c.pos, c.gap_start)).collect();
        let r = regions(start, end, &pairs, &s);
        let t = truth();
        assert_eq!(r.len(), t.len());
        for (i, ((a, b), (ta, tb))) in r.iter().zip(&t).enumerate() {
            // Starts just before the first sound, never after it.
            assert!(*a <= ta + 0.05 && *a >= ta - 0.8, "track {} start {a:.2} vs {ta:.2}", i + 1);
            // Ends after the last audible sound (track 4 fades out over 5 s, its last
            // second is under the groove noise) and well before the next track.
            let early = if i == 3 { 1.8 } else { 0.25 };
            assert!(*b >= tb - early && *b <= tb + 1.0, "track {} end {b:.2} vs {tb:.2}", i + 1);
            if let Some(&(na, _)) = r.get(i + 1) {
                assert!(na - b > 0.25, "pause between track {} and {} is left out", i + 1, i + 2);
            }
        }
    }
}
