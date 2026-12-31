use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTag};

#[derive(Default, Clone)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub cover: Option<(String, Vec<u8>)>,
}

pub struct Track {
    pub path: PathBuf,
    pub rate: u32,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub tags: Tags,
    /// (min, max) je Abschnitt, für die Wellenform
    pub peaks: Vec<(f32, f32)>,
}

pub const PEAKS: usize = 1600;

#[derive(Debug, Clone, PartialEq)]
pub enum LoadError {
    Open(String),
    Unsupported,
    NoAudio,
}

impl Track {
    pub fn new(path: PathBuf, rate: u32, l: Vec<f32>, r: Vec<f32>, tags: Tags) -> Self {
        let n = l.len();
        let peaks = (0..PEAKS)
            .map(|i| {
                let a = i * n / PEAKS;
                let b = ((i + 1) * n / PEAKS).max(a + 1).min(n);
                let mut lo = 0f32;
                let mut hi = 0f32;
                for k in a..b {
                    let m = 0.5 * (l[k] + r[k]);
                    lo = lo.min(m);
                    hi = hi.max(m);
                }
                (lo, hi)
            })
            .collect();
        Track { path, rate, l, r, tags, peaks }
    }
    pub fn len(&self) -> usize {
        self.l.len()
    }
    pub fn is_empty(&self) -> bool {
        self.l.is_empty()
    }
    pub fn seconds(&self) -> f64 {
        self.len() as f64 / self.rate as f64
    }
    pub fn stem(&self) -> String {
        self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Track".into())
    }
}

fn collect(rev: &MetadataRevision, tags: &mut Tags) {
    for t in &rev.media.tags {
        match &t.std {
            Some(StandardTag::TrackTitle(s)) => tags.title = Some(s.to_string()),
            Some(StandardTag::Artist(s)) => tags.artist = Some(s.to_string()),
            _ => {}
        }
    }
    if tags.cover.is_none() {
        if let Some(v) = rev.media.visuals.first() {
            let png = v.data.starts_with(&[0x89, b'P', b'N', b'G']);
            let jpg = v.data.starts_with(&[0xFF, 0xD8]);
            if png || jpg {
                let mime = if png { "image/png" } else { "image/jpeg" };
                tags.cover = Some((mime.into(), v.data.to_vec()));
            }
        }
    }
}

fn codecs() -> &'static CodecRegistry {
    static R: OnceLock<CodecRegistry> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        r.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        r
    })
}

pub fn load(path: &Path) -> Result<Track, LoadError> {
    let file = File::open(path).map_err(|e| LoadError::Open(e.to_string()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|_| LoadError::Unsupported)?;

    let track = format.default_track(TrackType::Audio).ok_or(LoadError::NoAudio)?;
    let id = track.id;
    let total = track.num_frames;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(LoadError::NoAudio)?.clone();
    let mut dec = codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|_| LoadError::Unsupported)?;

    let (mut l, mut r) = (Vec::new(), Vec::new());
    if let Some(n) = total {
        // Angaben aus der Datei nur begrenzt vertrauen
        let n = (n as usize).min(48_000 * 60 * 30);
        l.reserve(n);
        r.reserve(n);
    }
    let mut rate = params.sample_rate.unwrap_or(0);
    let mut buf: Vec<f32> = Vec::new();
    while let Ok(Some(p)) = format.next_packet() {
        if p.track_id != id {
            continue;
        }
        match dec.decode(&p) {
            Ok(a) => {
                let ch = a.spec().channels().count();
                rate = a.spec().rate();
                if ch == 0 {
                    continue;
                }
                buf.resize(a.samples_interleaved(), 0.0);
                a.copy_to_slice_interleaved(&mut buf);
                for f in buf.chunks_exact(ch) {
                    let (a, b) = match ch {
                        1 => (f[0], f[0]),
                        2 => (f[0], f[1]),
                        // Mehrkanal: L R C LFE Ls Rs … auf Stereo mischen
                        _ => {
                            let c = f[2] * 0.707;
                            let (mut x, mut y) = (f[0] + c, f[1] + c);
                            if ch >= 6 {
                                x += f[4] * 0.707;
                                y += f[5] * 0.707;
                            }
                            (x * 0.6, y * 0.6)
                        }
                    };
                    l.push(if a.is_finite() { a } else { 0.0 });
                    r.push(if b.is_finite() { b } else { 0.0 });
                }
            }
            Err(Error::DecodeError(_)) => {}
            Err(_) => break,
        }
    }
    if l.is_empty() || rate == 0 {
        return Err(LoadError::NoAudio);
    }
    let mut tags = Tags::default();
    {
        let mut md = format.metadata();
        loop {
            if let Some(rev) = md.current() {
                collect(rev, &mut tags);
            }
            if md.pop().is_none() {
                break;
            }
        }
    }
    Ok(Track::new(path.to_path_buf(), rate, l, r, tags))
}
