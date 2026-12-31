//! Rendern und Speichern als MP3 und/oder WAV.
use crate::decode::{Tags, Track};
use crate::dsp::{Engine, Params};
use mp3lame_encoder::{Bitrate, Builder, FlushGap, InterleavedPcm, Mode, Quality};
use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Job {
    pub mp3: bool,
    pub wav: bool,
    pub mp3_kbps: u32,
    pub wav_bits: u16,
    pub dir: PathBuf,
}

#[derive(Default)]
pub struct Progress {
    pub permille: AtomicU32,
    pub cancel: AtomicBool,
}

#[derive(Debug)]
pub enum ExportError {
    Cancelled,
    Io(String),
}
impl From<std::io::Error> for ExportError {
    fn from(e: std::io::Error) -> Self {
        ExportError::Io(e.to_string())
    }
}

pub fn out_rate(src: u32) -> u32 {
    match src {
        44100 | 48000 => src,
        r if r % 11025 == 0 => 44100,
        _ => 48000,
    }
}

/// „slowed + reverb“, „sped up“ … passend zu den Einstellungen
pub fn suffix(p: &Params) -> String {
    let rev = p.reverb > 0.005;
    match (p.speed, rev) {
        (s, true) if s < 0.995 => "slowed + reverb".into(),
        (s, false) if s < 0.995 => "slowed".into(),
        (s, true) if s > 1.005 => "sped up + reverb".into(),
        (s, false) if s > 1.005 => "sped up".into(),
        (_, true) => "reverb".into(),
        _ => "edit".into(),
    }
}

pub fn render(track: &Arc<Track>, p: Params, rate: u32, pr: &Progress) -> Result<Vec<f32>, ExportError> {
    let mut e = Engine::new(track.clone(), rate, p);
    let est = (track.seconds() / p.clamped().speed as f64 * rate as f64) as usize;
    let mut out: Vec<f32> = Vec::with_capacity((est + rate as usize * 8) * 2);
    let mut buf = vec![0f32; 8192];
    let mut quiet = 0usize;
    let mut tail = 0usize;
    let skip = e.latency() * 2;
    let len = track.len() as f64;
    loop {
        if pr.cancel.load(Ordering::Relaxed) {
            return Err(ExportError::Cancelled);
        }
        e.render(&mut buf);
        out.extend_from_slice(&buf);
        pr.permille.store((e.position() / len * 800.0).clamp(0.0, 800.0) as u32, Ordering::Relaxed);
        if e.source_done() {
            // Nachhall ausklingen lassen
            tail += buf.len() / 2;
            let peak = buf.iter().fold(0f32, |a, x| a.max(x.abs()));
            quiet = if peak < 0.0003 { quiet + buf.len() / 2 } else { 0 };
            if quiet > rate as usize / 5 || tail > rate as usize * 14 {
                break;
            }
        }
    }
    out.drain(..skip.min(out.len()));
    let fade = (rate as usize / 5).min(out.len() / 2);
    let n = out.len() / 2;
    for i in 0..fade {
        let g = (fade - i) as f32 / fade as f32;
        out[(n - fade + i) * 2] *= g;
        out[(n - fade + i) * 2 + 1] *= g;
    }
    Ok(out)
}

fn free_name(dir: &Path, stem: &str, exts: &[&str]) -> String {
    let taken = |s: &str| exts.iter().any(|e| dir.join(format!("{s}.{e}")).exists());
    if !taken(stem) {
        return stem.into();
    }
    (2..).map(|i| format!("{stem} {i}")).find(|s| !taken(s)).unwrap_or_else(|| stem.into())
}

/// Gibt die geschriebenen Dateien zurück.
pub fn export(track: &Arc<Track>, p: Params, job: &Job, pr: &Progress) -> Result<Vec<PathBuf>, ExportError> {
    fs::create_dir_all(&job.dir)?;
    let rate = out_rate(track.rate);
    let pcm = render(track, p, rate, pr)?;
    let mut exts = vec![];
    if job.mp3 {
        exts.push("mp3");
    }
    if job.wav {
        exts.push("wav");
    }
    let suf = suffix(&p);
    let stem = free_name(&job.dir, &format!("{} ({suf})", track.stem()), &exts);
    let mut done = vec![];
    for (i, ext) in exts.iter().enumerate() {
        let fin = job.dir.join(format!("{stem}.{ext}"));
        let tmp = job.dir.join(format!("{stem}.{ext}.part"));
        let base = 800 + 200 * i as u32 / exts.len() as u32;
        let span = 200 / exts.len() as u32;
        let step = |f: f32| {
            pr.permille.store(base + (f * span as f32) as u32, Ordering::Relaxed);
            !pr.cancel.load(Ordering::Relaxed)
        };
        let res = if *ext == "mp3" {
            write_mp3(&tmp, &pcm, rate, job.mp3_kbps, &track.tags, &track.stem(), &suf, step)
        } else {
            write_wav(&tmp, &pcm, rate, job.wav_bits, step)
        };
        if let Err(e) = res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        fs::rename(&tmp, &fin)?;
        done.push(fin);
    }
    pr.permille.store(1000, Ordering::Relaxed);
    Ok(done)
}

fn write_wav(path: &Path, pcm: &[f32], rate: u32, bits: u16, step: impl Fn(f32) -> bool) -> Result<(), ExportError> {
    let io = |e: hound::Error| ExportError::Io(e.to_string());
    let spec = hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: bits, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).map_err(io)?;
    let max = ((1i64 << (bits - 1)) - 1) as f32;
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 - 0.5
    };
    let total = pcm.len().max(1);
    for (i, c) in pcm.chunks(1 << 16).enumerate() {
        if !step((i << 16) as f32 / total as f32) {
            return Err(ExportError::Cancelled);
        }
        for &x in c {
            // Dither nur bei 16 Bit hörbar sinnvoll
            let d = if bits == 16 { rnd() + rnd() } else { 0.0 };
            w.write_sample((x * max + d).round().clamp(-max, max) as i32).map_err(io)?;
        }
    }
    w.finalize().map_err(io)
}

fn id3(tags: &Tags, stem: &str, suf: &str) -> Vec<u8> {
    fn frame(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(body);
    }
    fn text(s: &str) -> Vec<u8> {
        let mut b = vec![1, 0xFF, 0xFE];
        for u in s.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        b
    }
    let mut f = vec![];
    let title = tags.title.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(stem);
    frame(&mut f, b"TIT2", &text(&format!("{title} ({suf})")));
    if let Some(a) = &tags.artist {
        frame(&mut f, b"TPE1", &text(a));
    }
    if let Some((mime, data)) = &tags.cover {
        if data.len() < 8 << 20 {
            let mut b = vec![0];
            b.extend_from_slice(mime.as_bytes());
            b.extend_from_slice(&[0, 3, 0]);
            b.extend_from_slice(data);
            frame(&mut f, b"APIC", &b);
        }
    }
    let n = f.len() as u32;
    let mut out = b"ID3\x03\x00\x00".to_vec();
    out.extend([(n >> 21) & 127, (n >> 14) & 127, (n >> 7) & 127, n & 127].map(|x| x as u8));
    out.extend(f);
    out
}

#[allow(clippy::too_many_arguments)]
fn write_mp3(
    path: &Path, pcm: &[f32], rate: u32, kbps: u32, tags: &Tags, stem: &str, suf: &str,
    step: impl Fn(f32) -> bool,
) -> Result<(), ExportError> {
    let err = |e: &dyn std::fmt::Debug| ExportError::Io(format!("MP3: {e:?}"));
    let br = match kbps {
        128 => Bitrate::Kbps128,
        192 => Bitrate::Kbps192,
        256 => Bitrate::Kbps256,
        _ => Bitrate::Kbps320,
    };
    let mut enc = Builder::new()
        .ok_or_else(|| ExportError::Io("MP3: LAME".into()))?
        .with_num_channels(2).map_err(|e| err(&e))?
        .with_sample_rate(rate).map_err(|e| err(&e))?
        .with_brate(br).map_err(|e| err(&e))?
        .with_mode(Mode::JointStereo).map_err(|e| err(&e))?
        .with_quality(Quality::NearBest).map_err(|e| err(&e))?
        .with_to_write_vbr_tag(true).map_err(|e| err(&e))?
        .build().map_err(|e| err(&e))?;
    let mut w = BufWriter::new(File::create(path)?);
    let head = id3(tags, stem, suf);
    w.write_all(&head)?;
    let total = pcm.len().max(1);
    let mut buf: Vec<u8> = Vec::new();
    for (i, c) in pcm.chunks(1 << 15).enumerate() {
        if !step((i << 15) as f32 / total as f32) {
            return Err(ExportError::Cancelled);
        }
        buf.clear();
        buf.reserve(c.len() + 16384);
        enc.encode_to_vec(InterleavedPcm(c), &mut buf).map_err(|e| err(&e))?;
        w.write_all(&buf)?;
    }
    buf.clear();
    buf.reserve(16384);
    enc.flush_to_vec::<FlushGap>(&mut buf).map_err(|e| err(&e))?;
    w.write_all(&buf)?;
    // Info-Rahmen am Anfang vervollständigen (Länge, lückenloses Abspielen)
    buf.clear();
    buf.reserve(8192);
    if enc.lame_tag_encode_to_vec(&mut buf).is_some() {
        w.seek(SeekFrom::Start(head.len() as u64))?;
        w.write_all(&buf)?;
    }
    w.flush()?;
    Ok(())
}
