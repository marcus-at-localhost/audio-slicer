//! Simple preview playback through the default output device.

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

struct Shared {
    samples: Arc<Vec<f32>>,
    channels: usize,
    rate: u32,
    /// Position in source frames.
    pos: f64,
    playing: bool,
    stop_at: Option<f64>,
}

pub struct Player {
    shared: Arc<Mutex<Shared>>,
    stream: Option<cpal::Stream>,
    pub error: Option<String>,
}

impl Player {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared {
                samples: Arc::new(Vec::new()),
                channels: 2,
                rate: 44_100,
                pos: 0.0,
                playing: false,
                stop_at: None,
            })),
            stream: None,
            error: None,
        }
    }

    pub fn set_audio(&mut self, samples: Arc<Vec<f32>>, channels: usize, rate: u32) {
        let mut s = self.shared.lock().unwrap();
        s.samples = samples;
        s.channels = channels.max(1);
        s.rate = rate;
        s.pos = 0.0;
        s.playing = false;
        s.stop_at = None;
    }

    fn ensure_stream(&mut self) -> bool {
        if self.stream.is_some() {
            return true;
        }
        match open_stream(self.shared.clone()) {
            Ok(st) => {
                self.stream = Some(st);
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    /// Seconds.
    pub fn position(&self) -> f64 {
        let s = self.shared.lock().unwrap();
        s.pos / s.rate as f64
    }

    pub fn is_playing(&self) -> bool {
        self.shared.lock().unwrap().playing
    }

    pub fn seek(&mut self, t: f64) {
        let mut s = self.shared.lock().unwrap();
        s.pos = t.max(0.0) * s.rate as f64;
        s.stop_at = None;
    }

    pub fn play_range(&mut self, from: f64, to: Option<f64>) {
        if !self.ensure_stream() {
            return;
        }
        let mut s = self.shared.lock().unwrap();
        s.pos = from.max(0.0) * s.rate as f64;
        s.stop_at = to.map(|t| t * s.rate as f64);
        s.playing = true;
    }

    pub fn toggle(&mut self) {
        if self.is_playing() {
            self.shared.lock().unwrap().playing = false;
        } else if self.ensure_stream() {
            let mut s = self.shared.lock().unwrap();
            s.stop_at = None;
            s.playing = true;
        }
    }

}

fn open_stream(shared: Arc<Mutex<Shared>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("Kein Audioausgang gefunden")?;
    let cfg = device.default_output_config().map_err(|e| e.to_string())?;
    let format = cfg.sample_format();
    let config: StreamConfig = cfg.into();
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, shared),
        SampleFormat::I16 => build::<i16>(&device, config, shared),
        SampleFormat::U16 => build::<u16>(&device, config, shared),
        SampleFormat::I32 => build::<i32>(&device, config, shared),
        SampleFormat::F64 => build::<f64>(&device, config, shared),
        other => return Err(format!("Ausgabeformat {other} wird nicht unterstützt")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T>(device: &cpal::Device, config: StreamConfig, shared: Arc<Mutex<Shared>>) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let out_rate = config.sample_rate as f64;
    let out_ch = config.channels as usize;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut s = shared.lock().unwrap();
                let step = s.rate as f64 / out_rate;
                let ch = s.channels;
                let frames = s.samples.len() / ch;
                for frame in data.chunks_mut(out_ch) {
                    let (mut l, mut r) = (0f32, 0f32);
                    if s.playing {
                        let p = s.pos;
                        let i = p as usize;
                        if i + 1 >= frames || s.stop_at.is_some_and(|e| p >= e) {
                            s.playing = false;
                        } else {
                            let k = (p - i as f64) as f32;
                            let at = |f: usize, c: usize| s.samples[f * ch + c.min(ch - 1)];
                            l = at(i, 0) * (1.0 - k) + at(i + 1, 0) * k;
                            r = at(i, 1) * (1.0 - k) + at(i + 1, 1) * k;
                            s.pos += step;
                        }
                    }
                    for (c, out) in frame.iter_mut().enumerate() {
                        let v = match c {
                            0 => l,
                            1 => r,
                            _ => 0.0,
                        };
                        *out = T::from_sample(if out_ch == 1 { (l + r) / 2.0 } else { v });
                    }
                }
            },
            |e| eprintln!("audio: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
