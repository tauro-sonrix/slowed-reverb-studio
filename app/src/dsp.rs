//! Effektkette: Tempo/Tonhöhe → Bass/Höhen → Hall → Breite → 8D → Lautstärke → Limiter
use crate::decode::Track;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    /// 0.5 – 1.5
    pub speed: f32,
    /// Halbtöne, zusätzlich zur Tempoänderung
    pub pitch: f32,
    /// true: Tonhöhe bleibt trotz Tempoänderung gleich
    pub keep_pitch: bool,
    pub reverb: f32,
    pub room: f32,
    pub predelay_ms: f32,
    pub bass_db: f32,
    /// 0 = offen, 1 = stark gedämpft
    pub mute: f32,
    /// 0 = mono, 1 = original, 2 = breit
    pub width: f32,
    pub spin: f32,
    pub volume_db: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            speed: 0.85,
            pitch: 0.0,
            keep_pitch: false,
            reverb: 0.35,
            room: 0.5,
            predelay_ms: 20.0,
            bass_db: 0.0,
            mute: 0.0,
            width: 1.0,
            spin: 0.0,
            volume_db: 0.0,
        }
    }
}

impl Params {
    pub const NEUTRAL: Params = Params {
        speed: 1.0,
        pitch: 0.0,
        keep_pitch: false,
        reverb: 0.0,
        room: 0.5,
        predelay_ms: 20.0,
        bass_db: 0.0,
        mute: 0.0,
        width: 1.0,
        spin: 0.0,
        volume_db: 0.0,
    };
    pub fn clamped(mut self) -> Self {
        fn c(v: f32, a: f32, b: f32, d: f32) -> f32 {
            if v.is_finite() { v.clamp(a, b) } else { d }
        }
        self.speed = c(self.speed, 0.5, 1.5, 1.0);
        self.pitch = c(self.pitch, -12.0, 12.0, 0.0);
        self.reverb = c(self.reverb, 0.0, 1.0, 0.0);
        self.room = c(self.room, 0.0, 1.0, 0.5);
        self.predelay_ms = c(self.predelay_ms, 0.0, 150.0, 20.0);
        self.bass_db = c(self.bass_db, 0.0, 12.0, 0.0);
        self.mute = c(self.mute, 0.0, 1.0, 0.0);
        self.width = c(self.width, 0.0, 2.0, 1.0);
        self.spin = c(self.spin, 0.0, 1.0, 0.0);
        self.volume_db = c(self.volume_db, -24.0, 6.0, 0.0);
        self
    }
    /// Verhältnis, mit dem die Tonhöhe verschoben wird
    pub fn pitch_ratio(&self) -> f32 {
        (if self.keep_pitch { 1.0 } else { self.speed }) * (self.pitch / 12.0).exp2()
    }
    fn towards(&mut self, t: &Params, k: f32) {
        macro_rules! s { ($($f:ident),*) => { $(
            self.$f += (t.$f - self.$f) * k;
            if (t.$f - self.$f).abs() < 1e-4 { self.$f = t.$f; }
        )* } }
        s!(speed, pitch, reverb, room, predelay_ms, bass_db, mute, width, spin, volume_db);
        self.keep_pitch = t.keep_pitch;
    }
}

// ---------- Quelle: Zeitdehnung (WSOLA) + Resampling (Sinc) ----------

const LOBES: usize = 16;
const PHASES: usize = 512;

fn sinc_table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        let n = LOBES * PHASES;
        (0..n + 2)
            .map(|i| {
                let x = i as f64 / PHASES as f64;
                if i == 0 {
                    return 1.0;
                }
                if i >= n {
                    return 0.0;
                }
                let s = (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x);
                let u = x / LOBES as f64;
                // Blackman-Harris
                let c = |k: f64| (std::f64::consts::PI * k * u).cos();
                let w = 0.35875 + 0.48829 * c(1.0) + 0.14128 * c(2.0) + 0.01168 * c(3.0);
                (s * w) as f32
            })
            .collect()
    })
}

struct Source {
    t: Arc<Track>,
    hop: usize,
    search: i64,
    /// Soll-Leseposition
    want: f64,
    /// nächstes Sample, das nahtlos anschließt
    next: i64,
    bl: Vec<f32>,
    br: Vec<f32>,
    /// Leseposition im Puffer
    pos: f64,
    advance: f64,
}

impl Source {
    fn new(t: Arc<Track>) -> Self {
        let r = t.rate as usize;
        let mut s = Source {
            hop: (r * 40 / 1000).max(64),
            search: (r * 14 / 1000) as i64,
            t,
            want: 0.0,
            next: 0,
            bl: vec![],
            br: vec![],
            pos: 0.0,
            advance: 1.0,
        };
        s.seek(0);
        s
    }
    fn seek(&mut self, frame: i64) {
        self.want = frame as f64;
        self.next = frame;
        self.bl.clear();
        self.br.clear();
        // Vorlauf für den Sinc-Kern mit echten Samples füllen
        let pre = 128;
        for i in 0..pre {
            let (a, b) = self.at(frame - pre + i);
            self.bl.push(a);
            self.br.push(b);
        }
        self.pos = pre as f64;
    }
    #[inline]
    fn at(&self, i: i64) -> (f32, f32) {
        if i < 0 || i as usize >= self.t.l.len() {
            (0.0, 0.0)
        } else {
            (self.t.l[i as usize], self.t.r[i as usize])
        }
    }
    #[inline]
    fn mono(&self, i: i64) -> f32 {
        let (a, b) = self.at(i);
        a + b
    }
    fn position(&self) -> f64 {
        (self.want - (self.bl.len() as f64 - self.pos) * self.advance).max(0.0)
    }
    fn done(&self) -> bool {
        self.position() >= self.t.len() as f64 + 64.0
    }
    fn similarity(&self, cand: i64, step: usize) -> f32 {
        let (mut xy, mut yy) = (0f32, 1e-6f32);
        let mut i = 0;
        while i < self.hop {
            let x = self.mono(self.next + i as i64);
            let y = self.mono(cand + i as i64);
            xy += x * y;
            yy += y * y;
            i += step;
        }
        xy / yy.sqrt()
    }
    fn fill(&mut self) {
        if self.pos > 16384.0 {
            let cut = self.pos as usize - 256;
            self.bl.drain(..cut);
            self.br.drain(..cut);
            self.pos -= cut as f64;
        }
        let hop = self.hop as i64;
        if (self.advance - 1.0).abs() < 1e-5 {
            for i in 0..hop {
                let (a, b) = self.at(self.next + i);
                self.bl.push(a);
                self.br.push(b);
            }
            self.next += hop;
            self.want = self.next as f64;
            return;
        }
        let base = self.want.round() as i64;
        let mut best = (f32::MIN, base);
        let mut d = -self.search;
        while d <= self.search {
            let s = self.similarity(base + d, 4);
            if s > best.0 {
                best = (s, base + d);
            }
            d += 4;
        }
        let c = best.1;
        best.0 = f32::MIN;
        for d in -3..=3 {
            let s = self.similarity(c + d, 1);
            if s > best.0 {
                best = (s, c + d);
            }
        }
        let cand = best.1;
        for i in 0..hop {
            let w = 0.5 - 0.5 * (PI * (i as f32 + 0.5) / hop as f32).cos();
            let (a0, b0) = self.at(self.next + i);
            let (a1, b1) = self.at(cand + i);
            self.bl.push(a0 + (a1 - a0) * w);
            self.br.push(b0 + (b1 - b0) * w);
        }
        self.next = cand + hop;
        self.want += hop as f64 * self.advance;
    }
    /// step: Quell-Samples pro Ausgabe-Sample, stretch: Vorschub der Zeitdehnung
    fn next(&mut self, step: f64, stretch: f64) -> (f32, f32) {
        self.advance = stretch;
        let cut = (0.96 / step.max(1.0)).min(0.96) as f32;
        let half = (LOBES as f32 / cut).ceil() as usize;
        while (self.pos as usize) + half + 2 > self.bl.len() {
            self.fill();
        }
        let tab = sinc_table();
        let i0 = self.pos as usize;
        let fr = (self.pos - i0 as f64) as f32;
        let scale = cut * PHASES as f32;
        let lim = (LOBES * PHASES) as f32;
        let (mut a, mut b) = (0f32, 0f32);
        let start = (i0 + 1).saturating_sub(half);
        let end = i0 + half + 1;
        let (sl, sr) = (&self.bl[start..end], &self.br[start..end]);
        let mut off = (start as i64 - i0 as i64) as f32 - fr;
        for (x, y) in sl.iter().zip(sr) {
            let p = off.abs() * scale;
            if p < lim {
                let k = p as usize;
                let f = p - k as f32;
                let w = tab[k] + (tab[k + 1] - tab[k]) * f;
                a += x * w;
                b += y * w;
            }
            off += 1.0;
        }
        self.pos += step;
        (a * cut, b * cut)
    }
}

// ---------- Filter ----------

#[derive(Default, Clone, Copy)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; 2],
}
impl Biquad {
    fn run(&mut self, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
    fn set(&mut self, b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) {
        self.b = [b0 / a0, b1 / a0, b2 / a0];
        self.a = [a1 / a0, a2 / a0];
    }
    fn low_shelf(&mut self, sr: f32, f: f32, db: f32) {
        let a = 10f32.powf(db / 40.0);
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let al = s / 2.0 * 2f32.sqrt();
        let q = 2.0 * a.sqrt() * al;
        self.set(
            a * ((a + 1.0) - (a - 1.0) * c + q),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - q),
            (a + 1.0) + (a - 1.0) * c + q,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - q,
        );
    }
    fn low_pass(&mut self, sr: f32, f: f32) {
        let (s, c) = (2.0 * PI * f.min(sr * 0.45) / sr).sin_cos();
        let al = s / 1.414;
        self.set((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al);
    }
    fn high_pass(&mut self, sr: f32, f: f32) {
        let (s, c) = (2.0 * PI * f / sr).sin_cos();
        let al = s / 1.414;
        self.set((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al);
    }
}

// ---------- Hall ----------

struct Delay {
    b: Vec<f32>,
    w: usize,
}
impl Delay {
    fn new(n: usize) -> Self {
        Delay { b: vec![0.0; n.next_power_of_two()], w: 0 }
    }
    #[inline]
    fn push(&mut self, x: f32) {
        self.b[self.w] = x;
        self.w = (self.w + 1) & (self.b.len() - 1);
    }
    /// d >= 1 Samples zurück
    #[inline]
    fn read(&self, d: f32) -> f32 {
        let i = d as usize;
        let f = d - i as f32;
        let m = self.b.len() - 1;
        let a = self.b[self.w.wrapping_sub(i) & m];
        let b = self.b[self.w.wrapping_sub(i + 1) & m];
        a + (b - a) * f
    }
}

const LINE_MS: [f32; 8] = [31.7, 37.9, 42.3, 47.9, 53.9, 61.3, 69.1, 79.7];
const DIFF_MS: [[f32; 4]; 2] = [[4.77, 6.93, 10.71, 13.37], [4.31, 7.37, 11.27, 12.61]];

struct Reverb {
    sr: f32,
    pre: [Delay; 2],
    diff: Vec<[Delay; 4]>,
    line: Vec<Delay>,
    lp: [f32; 8],
    lfo: [f32; 8],
    hp: Biquad,
    gains: [f32; 8],
    lens: [f32; 8],
    drive: f32,
    rt: f32,
}

impl Reverb {
    fn new(sr: f32) -> Self {
        let ms = |m: f32| (m * sr / 1000.0) as usize + 8;
        let mut hp = Biquad::default();
        hp.high_pass(sr, 170.0);
        let mut r = Reverb {
            sr,
            pre: [Delay::new(ms(160.0)), Delay::new(ms(160.0))],
            diff: DIFF_MS.iter().map(|d| std::array::from_fn(|i| Delay::new(ms(d[i])))).collect(),
            line: LINE_MS.iter().map(|m| Delay::new(ms(m * 1.8 + 2.0))).collect(),
            lp: [0.0; 8],
            lfo: std::array::from_fn(|i| i as f32 / 8.0),
            hp,
            gains: [0.0; 8],
            lens: [0.0; 8],
            drive: 1.0,
            rt: 1.0,
        };
        r.tune(0.5);
        r
    }
    fn tune(&mut self, room: f32) {
        self.rt = 0.9 + 6.6 * room * room + 1.2 * room;
        let size = 0.7 + 0.95 * room;
        let mut e = 0.0;
        for i in 0..8 {
            let d = LINE_MS[i] * size;
            self.lens[i] = d * self.sr / 1000.0;
            self.gains[i] = 10f32.powf(-3.0 * d / 1000.0 / self.rt);
            e += 1.0 - self.gains[i] * self.gains[i];
        }
        // gleiche Lautheit bei jeder Raumgröße
        self.drive = (e / 8.0).sqrt();
    }
    #[inline]
    fn run(&mut self, l: f32, r: f32, pre_ms: f32) -> (f32, f32) {
        let pd = pre_ms * self.sr / 1000.0 + 1.0;
        let mut inp = [0f32; 2];
        for (c, x) in [l, r].into_iter().enumerate() {
            self.pre[c].push(self.hp.run(c, x) + 1e-20);
            let mut v = self.pre[c].read(pd);
            for (k, a) in self.diff[c].iter_mut().enumerate() {
                let d = DIFF_MS[c][k] * self.sr / 1000.0;
                let o = a.read(d);
                let u = v + 0.62 * o;
                a.push(u);
                v = o - 0.62 * u;
            }
            inp[c] = v * self.drive;
        }
        let damp = 1.0 - (-2.0 * PI * 5200.0 / self.sr).exp();
        let mut y = [0f32; 8];
        for i in 0..8 {
            self.lfo[i] += (0.23 + 0.09 * i as f32) / self.sr;
            if self.lfo[i] >= 1.0 {
                self.lfo[i] -= 1.0;
            }
            // Dreieck-LFO, ±0,25 ms: nimmt dem Nachhall das Metallische
            let tri = (self.lfo[i] * 4.0 - 2.0).abs() - 1.0;
            let v = self.line[i].read(self.lens[i] + 0.00025 * self.sr * (1.0 + tri) + 1.0);
            self.lp[i] += (v - self.lp[i]) * damp;
            y[i] = self.lp[i] * self.gains[i];
        }
        let out = (
            y[0] - y[2] + y[4] - y[6],
            y[1] - y[3] + y[5] - y[7],
        );
        // Hadamard 8×8
        for s in [1usize, 2, 4] {
            for i in 0..8 {
                if i & s == 0 {
                    let (a, b) = (y[i], y[i | s]);
                    y[i] = a + b;
                    y[i | s] = a - b;
                }
            }
        }
        for i in 0..8 {
            self.line[i].push(y[i] * 0.353_553_4 + inp[i & 1]);
        }
        // Seitenanteil anheben, damit der Hall um die Musik herum liegt
        let (m, s) = ((out.0 + out.1) * 0.25, (out.0 - out.1) * 0.42);
        (m + s, m - s)
    }
}

// ---------- Limiter ----------

struct Limiter {
    n: usize,
    d: VecDeque<(f32, f32)>,
    q: VecDeque<(u64, f32)>,
    hist: VecDeque<f32>,
    sum: f64,
    t: u64,
    rel: f32,
    env: f32,
}
const CEIL: f32 = 0.944; // −0,5 dBFS
impl Limiter {
    fn new(sr: f32) -> Self {
        let n = (sr * 0.005) as usize;
        Limiter {
            n,
            d: vec![(0.0, 0.0); n].into(),
            q: VecDeque::with_capacity(n + 2),
            hist: vec![1.0; n].into(),
            sum: n as f64,
            t: 0,
            rel: 1.0 - (-1.0 / (sr * 0.12)).exp(),
            env: 1.0,
        }
    }
    #[inline]
    fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let p = l.abs().max(r.abs());
        let g = if p > CEIL { CEIL / p } else { 1.0 };
        while self.q.back().is_some_and(|x| x.1 >= g) {
            self.q.pop_back();
        }
        self.q.push_back((self.t, g));
        while self.q.front().is_some_and(|x| x.0 + (self.n as u64) < self.t) {
            self.q.pop_front();
        }
        self.t += 1;
        let min = self.q.front().map_or(1.0, |x| x.1);
        self.env = (self.env + (1.0 - self.env) * self.rel).min(min);
        self.hist.push_back(self.env);
        self.sum += self.env as f64 - self.hist.pop_front().unwrap_or(1.0) as f64;
        self.d.push_back((l, r));
        let (a, b) = self.d.pop_front().unwrap_or((0.0, 0.0));
        let g = (self.sum / self.n as f64) as f32;
        ((a * g).clamp(-CEIL, CEIL), (b * g).clamp(-CEIL, CEIL))
    }
}

// ---------- Engine ----------

const BLOCK: usize = 32;

pub struct Engine {
    src: Source,
    out_rate: u32,
    target: Params,
    cur: Params,
    bass: Biquad,
    lp: Biquad,
    rev: Reverb,
    lim: Limiter,
    spin_t: f32,
    k: f32,
    wet: f32,
    ltp: f32,
}

impl Engine {
    pub fn new(track: Arc<Track>, out_rate: u32, p: Params) -> Self {
        let sr = out_rate as f32;
        let p = p.clamped();
        let mut e = Engine {
            src: Source::new(track),
            out_rate,
            target: p,
            cur: p,
            bass: Biquad::default(),
            lp: Biquad::default(),
            rev: Reverb::new(sr),
            lim: Limiter::new(sr),
            spin_t: 0.0,
            k: 1.0 - (-(BLOCK as f32) / (sr * 0.06)).exp(),
            wet: 0.0,
            ltp: 0.0,
        };
        e.retune();
        e
    }
    pub fn set_params(&mut self, p: Params) {
        self.target = p.clamped();
    }
    pub fn seek(&mut self, frame: f64) {
        let max = self.src.t.len() as f64;
        self.src.seek(frame.clamp(0.0, max) as i64);
    }
    /// Position in Quell-Samples
    pub fn position(&self) -> f64 {
        self.src.position()
    }
    pub fn source_done(&self) -> bool {
        self.src.done()
    }
    pub fn latency(&self) -> usize {
        self.lim.n
    }
    fn retune(&mut self) {
        let sr = self.out_rate as f32;
        self.bass.low_shelf(sr, 110.0, self.cur.bass_db);
        // 20 kHz … 1,4 kHz, logarithmisch
        self.lp.low_pass(sr, 20000.0 * (1400f32 / 20000.0).powf(self.cur.mute));
        self.ltp = (self.cur.mute * 20.0).min(1.0);
        self.rev.tune(self.cur.room);
        self.wet = self.cur.reverb.powf(1.3) * 1.5;
    }
    /// Füllt `out` mit verschachteltem Stereo.
    pub fn render(&mut self, out: &mut [f32]) {
        let ratio = self.src.t.rate as f64 / self.out_rate as f64;
        for chunk in out.chunks_mut(BLOCK * 2) {
            if self.cur != self.target {
                let t = self.target;
                self.cur.towards(&t, self.k);
                self.retune();
            }
            let p = self.cur;
            let pr = p.pitch_ratio() as f64;
            let stretch = if !p.keep_pitch && p.pitch == 0.0 { 1.0 } else { p.speed as f64 / pr };
            let dry = 1.0 - 0.45 * p.reverb;
            let vol = 10f32.powf(p.volume_db / 20.0);
            for f in chunk.chunks_exact_mut(2) {
                let (mut l, mut r) = self.src.next(pr * ratio, stretch);
                l = self.bass.run(0, l);
                r = self.bass.run(1, r);
                let (fl, fr) = (self.lp.run(0, l), self.lp.run(1, r));
                l += (fl - l) * self.ltp;
                r += (fr - r) * self.ltp;
                let (wl, wr) = self.rev.run(l, r, p.predelay_ms);
                l = l * dry + wl * self.wet;
                r = r * dry + wr * self.wet;
                let (m, s) = ((l + r) * 0.5, (l - r) * 0.5 * p.width);
                l = m + s;
                r = m - s;
                self.spin_t += 1.0 / (self.out_rate as f32 * 9.0);
                if self.spin_t >= 1.0 {
                    self.spin_t -= 1.0;
                }
                if p.spin > 0.0 {
                    let th = (2.0 * PI * self.spin_t).sin() * 0.88 * p.spin;
                    let (sn, cs) = ((th + 1.0) * PI / 4.0).sin_cos();
                    let m = (l + r) * 0.5;
                    l = (l + (m - l) * 0.6 * p.spin) * cs * 1.414;
                    r = (r + (m - r) * 0.6 * p.spin) * sn * 1.414;
                }
                let (a, b) = self.lim.run(l * vol, r * vol);
                f[0] = a;
                f[1] = b;
            }
        }
    }
}
