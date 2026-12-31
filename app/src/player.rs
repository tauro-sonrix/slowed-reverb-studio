//! Echtzeit-Vorschau über die Standard-Audioausgabe.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use engine::{Engine, Params, Track};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
struct Shared {
    engine: Mutex<Option<Engine>>,
    playing: AtomicBool,
    ended: AtomicBool,
    broken: AtomicBool,
    volume: AtomicU32,
    pos: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Player {
    sh: Arc<Shared>,
    stream: Option<cpal::Stream>,
    rate: u32,
    track: Option<Arc<Track>>,
    params: Params,
}

impl Player {
    pub fn new() -> Self {
        Player { sh: Default::default(), stream: None, rate: 48000, track: None, params: Params::default() }
    }

    pub fn set_track(&mut self, t: Option<Arc<Track>>) {
        self.sh.playing.store(false, Relaxed);
        self.sh.pos.store(0f64.to_bits(), Relaxed);
        let e = t.clone().map(|t| Engine::new(t, self.rate, self.params));
        self.track = t;
        let old = std::mem::replace(&mut *lock(&self.sh.engine), e);
        drop(old);
    }
    pub fn set_params(&mut self, p: Params) {
        if p != self.params {
            self.params = p;
            if let Some(e) = lock(&self.sh.engine).as_mut() {
                e.set_params(p);
            }
        }
    }
    pub fn set_volume(&self, v: f32) {
        self.sh.volume.store((v * v).to_bits(), Relaxed);
    }
    pub fn playing(&self) -> bool {
        self.sh.playing.load(Relaxed)
    }
    pub fn position(&self) -> f64 {
        f64::from_bits(self.sh.pos.load(Relaxed))
    }
    pub fn seek(&mut self, frame: f64) {
        let f = frame.max(0.0);
        if let Some(e) = lock(&self.sh.engine).as_mut() {
            e.seek(f);
        }
        self.sh.pos.store(f.to_bits(), Relaxed);
        self.sh.ended.store(false, Relaxed);
    }
    pub fn pause(&self) {
        self.sh.playing.store(false, Relaxed);
    }
    /// Err: keine Audioausgabe verfügbar
    pub fn play(&mut self) -> Result<(), String> {
        let Some(track) = self.track.clone() else { return Ok(()) };
        if self.sh.broken.swap(false, Relaxed) {
            self.stream = None;
        }
        if self.stream.is_none() {
            let (s, rate) = open(self.sh.clone())?;
            if rate != self.rate {
                self.rate = rate;
                let mut e = Engine::new(track.clone(), rate, self.params);
                e.seek(self.position());
                *lock(&self.sh.engine) = Some(e);
            }
            self.stream = Some(s);
        }
        if self.sh.ended.load(Relaxed) || self.position() >= track.len() as f64 - 1.0 {
            self.seek(0.0);
        }
        self.sh.playing.store(true, Relaxed);
        Ok(())
    }
    /// true, wenn das Ausgabegerät während des Abspielens verschwunden ist
    pub fn lost_device(&self) -> bool {
        self.sh.broken.load(Relaxed) && self.playing()
    }
}

fn open(sh: Arc<Shared>) -> Result<(cpal::Stream, u32), String> {
    let dev = cpal::default_host().default_output_device().ok_or("no device")?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
    let rate = cfg.sample_rate();
    let c: cpal::StreamConfig = cfg.clone().into();
    let s = match cfg.sample_format() {
        SampleFormat::F32 => build::<f32>(&dev, c, sh),
        SampleFormat::I16 => build::<i16>(&dev, c, sh),
        SampleFormat::I24 => build::<cpal::I24>(&dev, c, sh),
        SampleFormat::I32 => build::<i32>(&dev, c, sh),
        SampleFormat::U8 => build::<u8>(&dev, c, sh),
        SampleFormat::F64 => build::<f64>(&dev, c, sh),
        f => Err(format!("format {f}")),
    }?;
    s.play().map_err(|e| e.to_string())?;
    Ok((s, rate))
}

fn build<T: SizedSample + FromSample<f32>>(
    dev: &cpal::Device, cfg: cpal::StreamConfig, sh: Arc<Shared>,
) -> Result<cpal::Stream, String> {
    let ch = cfg.channels as usize;
    let ramp = 1.0 / (cfg.sample_rate as f32 * 0.015);
    let mut buf: Vec<f32> = Vec::new();
    let mut gain = 0f32;
    let sh2 = sh.clone();
    dev.build_output_stream(
        cfg,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            let on = sh.playing.load(Relaxed);
            let vol = f32::from_bits(sh.volume.load(Relaxed));
            let n = out.len() / ch.max(1);
            buf.clear();
            buf.resize(n * 2, 0.0);
            if on || gain > 0.0 {
                if let Some(e) = lock(&sh.engine).as_mut() {
                    e.render(&mut buf);
                    if on {
                        sh.pos.store(e.position().to_bits(), Relaxed);
                    }
                    if e.source_done() && on && buf.iter().all(|x| x.abs() < 0.0004) {
                        sh.ended.store(true, Relaxed);
                        sh.playing.store(false, Relaxed);
                    }
                }
            }
            for (f, s) in out.chunks_mut(ch.max(1)).zip(buf.chunks_exact(2)) {
                gain = if on { (gain + ramp).min(1.0) } else { (gain - ramp).max(0.0) };
                let g = gain * vol;
                let (l, r) = (s[0] * g, s[1] * g);
                if f.len() == 1 {
                    f[0] = T::from_sample((l + r) * 0.5);
                } else {
                    for (i, x) in f.iter_mut().enumerate() {
                        *x = T::from_sample(match i { 0 => l, 1 => r, _ => 0.0 });
                    }
                }
            }
        },
        move |e: cpal::Error| {
            use cpal::ErrorKind::*;
            if !matches!(e.kind(), Xrun | RealtimeDenied | DeviceChanged) {
                sh2.broken.store(true, Relaxed);
            }
        },
        None,
    )
    .map_err(|e| e.to_string())
}
