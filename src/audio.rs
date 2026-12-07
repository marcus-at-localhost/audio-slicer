//! Decoding audio files and building the demo side.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

pub struct AudioData {
    pub rate: u32,
    pub channels: usize,
    /// Bit depth of the source; slices are written with 16 or 24 bits accordingly.
    pub bits: u32,
    /// Interleaved samples in -1..1.
    pub samples: Arc<Vec<f32>>,
    pub name: String,
    pub path: Option<PathBuf>,
}

impl AudioData {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    pub fn duration(&self) -> f64 {
        self.frames() as f64 / self.rate as f64
    }

    /// Bit depth used when writing slices.
    pub fn export_bits(&self) -> u32 {
        if self.bits <= 16 { 16 } else { 24 }
    }
}

/// Opens an audio file with the built-in decoder; formats it cannot read (Opus, WMA,
/// ...) are decoded with ffmpeg when it is installed.
pub fn load(path: &Path) -> Result<AudioData, String> {
    match load_native(path) {
        Ok(a) => Ok(a),
        Err(native) => match crate::ffmpeg::decode(path) {
            Ok((rate, channels, samples)) => Ok(AudioData {
                rate,
                channels,
                // Lossy sources: the decoder gives more than 16 bits of detail.
                bits: 24,
                samples: Arc::new(samples),
                name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                path: Some(path.to_path_buf()),
            }),
            Err(e) if e == "ffmpeg not found" => Err(format!("{native} - install ffmpeg to open this format")),
            Err(e) => Err(format!("{native}; {e}")),
        },
    }
}

fn load_native(path: &Path) -> Result<AudioData, String> {
    let file = File::open(path).map_err(|e| format!("Datei kann nicht geöffnet werden: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("Audioformat nicht erkannt: {e}"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("Keine Audiospur in der Datei gefunden")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("Keine Audiospur in der Datei gefunden")?
        .clone();
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &Default::default())
        .map_err(|e| format!("Codec wird nicht unterstützt: {e}"))?;

    let bits = params.bits_per_sample.unwrap_or(16);
    let mut rate = params.sample_rate.unwrap_or(44_100);
    let mut channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(2);
    let mut samples: Vec<f32> = Vec::new();
    let mut tmp: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(e) => {
                if samples.is_empty() {
                    return Err(format!("Lesefehler: {e}"));
                }
                break;
            }
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                rate = buf.spec().rate();
                channels = buf.spec().channels().count();
                tmp.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut tmp);
                samples.extend_from_slice(&tmp);
            }
            Err(Error::DecodeError(_)) => {}
            Err(e) => {
                if samples.is_empty() {
                    return Err(format!("Dekodierfehler: {e}"));
                }
                break;
            }
        }
    }
    if samples.is_empty() || channels == 0 {
        return Err("Die Datei enthält keine Audiodaten".into());
    }
    Ok(AudioData {
        rate,
        channels,
        bits,
        samples: Arc::new(samples),
        name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        path: Some(path.to_path_buf()),
    })
}

/// Small xorshift generator so the demo is the same on every start.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

/// A synthetic vinyl side: lead-in groove, five tracks with crackly pauses, a quiet
/// passage and a fade-out, and a run-out groove with a click every revolution.
pub fn demo() -> AudioData {
    let rate = 44_100u32;
    let sr = rate as f32;
    let lead_in = 3.5f32;
    let tracks = [32.0f32, 26.0, 38.0, 22.0, 30.0];
    let gaps = [2.6f32, 1.3, 3.0, 2.2];
    let run_out = 7.0f32;
    let total = lead_in + tracks.iter().sum::<f32>() + gaps.iter().sum::<f32>() + run_out;
    let n = (total * sr) as usize;
    let mut l = vec![0f32; n];
    let mut r = vec![0f32; n];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);

    // Music.
    let roots = [110.0f32, 130.81, 98.0, 146.83, 123.47];
    let mut t0 = lead_in;
    for (k, len) in tracks.iter().enumerate() {
        let start = (t0 * sr) as usize;
        let count = (len * sr) as usize;
        let root = roots[k];
        let bpm = 96.0 + 14.0 * k as f32;
        let beat = 60.0 / bpm;
        for i in 0..count {
            let t = i as f32 / sr;
            let bar = (t / (beat * 4.0)) as usize;
            let chord = [1.0f32, 1.25, 1.5, 0.75][bar % 4];
            let f = root * chord;
            let mut s = 0.0;
            for (h, a) in [(1.0f32, 0.30f32), (1.5, 0.16), (2.0, 0.12), (3.0, 0.05)] {
                s += a * (std::f32::consts::TAU * f * h * t + 0.2 * (t * 5.0).sin()).sin();
            }
            let bt = t % beat;
            let kick = 0.55 * (-bt * 18.0).exp() * (std::f32::consts::TAU * 55.0 * bt).sin();
            let hat_t = (t + beat / 2.0) % beat;
            let hat = 0.07 * (-hat_t * 60.0).exp() * rng.next();
            let mut env = 1.0f32;
            env *= (t / 0.03).min(1.0);
            // Track 3: a quiet passage in the middle, which must not become a cut.
            if k == 2 && (16.0..19.0).contains(&t) {
                env *= 0.12;
            }
            // Track 4: a long fade-out into the pause.
            if k == 3 && t > len - 5.0 {
                env *= ((len - t) / 5.0).powf(2.0);
            }
            if k != 3 && t > len - 0.4 {
                env *= (len - t) / 0.4;
            }
            let v = (s + kick + hat) * 0.55 * env;
            let pan = 0.08 * (t * 0.7).sin();
            l[start + i] += v * (1.0 - pan);
            r[start + i] += v * (1.0 + pan);
        }
        t0 += len + gaps.get(k).copied().unwrap_or(0.0);
    }

    // Surface noise everywhere: hiss, rumble, crackle and big clicks.
    let mut lp_l = 0f32;
    let mut lp_r = 0f32;
    let mut rumble = 0f32;
    let mut click_l = 0f32;
    let mut click_r = 0f32;
    let rev = 60.0 / 33.333;
    let run_out_start = total - run_out;
    for i in 0..n {
        let t = i as f32 / sr;
        lp_l += 0.35 * (rng.next() - lp_l);
        lp_r += 0.35 * (rng.next() - lp_r);
        rumble += 0.002 * (rng.next() - rumble);
        if rng.unit() < 9.0 / sr {
            click_l += 0.03 + 0.06 * rng.unit();
        }
        if rng.unit() < 9.0 / sr {
            click_r += 0.03 + 0.06 * rng.unit();
        }
        if rng.unit() < 0.7 / sr {
            let big = 0.25 + 0.45 * rng.unit();
            click_l += big;
            click_r += big * 0.8;
        }
        if t > run_out_start && ((t - run_out_start) % rev) < 1.0 / sr {
            click_l += 0.35;
            click_r += 0.3;
        }
        let groove = if t < lead_in - 0.3 || t > run_out_start + 0.5 { 1.6 } else { 1.0 };
        l[i] += 0.006 * groove * lp_l + 0.4 * rumble + click_l * rng.next().signum();
        r[i] += 0.006 * groove * lp_r + 0.4 * rumble + click_r * rng.next().signum();
        click_l *= 0.55;
        click_r *= 0.55;
    }

    let mut samples = Vec::with_capacity(n * 2);
    for i in 0..n {
        samples.push(l[i].clamp(-1.0, 1.0));
        samples.push(r[i].clamp(-1.0, 1.0));
    }
    AudioData {
        rate,
        channels: 2,
        bits: 16,
        samples: Arc::new(samples),
        name: "Demo-Seite (künstlich erzeugt)".into(),
        path: None,
    }
}
