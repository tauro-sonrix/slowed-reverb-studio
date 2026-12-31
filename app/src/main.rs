#![cfg_attr(windows, windows_subsystem = "windows")]
// © 2026 tauro_sonrix und sorito_kun (https://www.youtube.com/@sorito_kun)
mod i18n;
mod player;
mod ui;

use eframe::egui::*;
use engine::decode::LoadError;
use engine::export::{self, ExportError, Job, Progress};
use engine::{Params, Track};
use i18n::{tr as translate, Lang};
use player::Player;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use ui::*;

const NAME: &str = "Slowed Reverb Studio";
const EXTS: &[&str] = &[
    "mp3", "wav", "flac", "ogg", "oga", "opus", "m4a", "aac", "mp4", "mkv", "webm", "mka", "mov", "aiff", "aif", "caf", "mp2",
];

#[derive(Clone, Serialize, Deserialize)]
struct Preset {
    name: String,
    params: Params,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    lang: Lang,
    params: Params,
    presets: Vec<Preset>,
    mp3: bool,
    wav: bool,
    kbps: u32,
    bits: u16,
    dir: PathBuf,
    volume: f32,
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
    base.join("SlowedReverbStudio").join("settings.json")
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: Lang::system(),
            params: Params::default(),
            presets: vec![],
            mp3: true,
            wav: true,
            kbps: 320,
            bits: 24,
            dir: home().join("Music").join(NAME),
            volume: 0.9,
        }
    }
}

impl Settings {
    fn load() -> Self {
        let mut s: Settings =
            std::fs::read(settings_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        s.params = s.params.clamped();
        s.params.volume_db = 0.0;
        s.volume = if s.volume.is_finite() { s.volume.clamp(0.0, 1.0) } else { 0.9 };
        if s.bits != 16 {
            s.bits = 24;
        }
        s
    }
    fn save(&self) {
        let p = settings_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let tmp = p.with_extension("tmp");
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
}

fn builtin() -> Vec<(&'static str, Params)> {
    let n = Params::NEUTRAL;
    vec![
        ("Slowed + Reverb", Params::default()),
        ("Ultra Slowed", Params { speed: 0.7, reverb: 0.5, room: 0.7, bass_db: 3.0, mute: 0.15, ..n }),
        ("Daycore", Params { speed: 0.78, reverb: 0.22, room: 0.4, bass_db: 2.0, ..n }),
        ("Lo-Fi", Params { speed: 0.9, reverb: 0.3, room: 0.35, mute: 0.55, width: 0.8, ..n }),
        ("Nightcore", Params { speed: 1.3, ..n }),
        ("8D", Params { speed: 0.9, reverb: 0.4, room: 0.6, spin: 0.8, ..n }),
    ]
}

enum Msg {
    Loaded(PathBuf, Result<Track, LoadError>),
    Exported(PathBuf, Result<Vec<PathBuf>, String>),
    ExportDone { cancelled: bool },
    Files(Vec<PathBuf>),
    Dir(PathBuf),
}

struct Export {
    prog: Arc<Progress>,
    total: usize,
    done: usize,
}

struct App {
    s: Settings,
    saved: String,
    list: Vec<PathBuf>,
    cur: Option<usize>,
    track: Option<Arc<Track>>,
    loading: bool,
    player: Player,
    original: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    export: Option<Export>,
    status: Option<(String, bool)>,
    last_file: Option<PathBuf>,
    naming: Option<String>,
    contact: bool,
    list_scroll: f32,
}

fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn file_label(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn is_audio(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.contains(&e.to_lowercase().as_str()))
}

impl App {
    fn new(ctx: &Context, files: Vec<PathBuf>) -> Self {
        ui::setup(ctx);
        let (tx, rx) = channel();
        let s = Settings::load();
        let mut a = App {
            saved: serde_json::to_string(&s).unwrap_or_default(),
            s,
            list: vec![],
            cur: None,
            track: None,
            loading: false,
            player: Player::new(),
            original: false,
            tx,
            rx,
            export: None,
            status: None,
            last_file: None,
            naming: None,
            contact: false,
            list_scroll: 0.0,
        };
        a.add(ctx, files);
        a
    }
    fn t(&self, de: &'static str) -> &'static str {
        translate(self.s.lang, de)
    }
    fn say(&mut self, s: impl Into<String>, bad: bool) {
        self.status = Some((s.into(), bad));
    }

    fn add(&mut self, ctx: &Context, files: Vec<PathBuf>) {
        let mut all = vec![];
        for f in files {
            if f.is_dir() {
                let mut v: Vec<_> =
                    std::fs::read_dir(&f).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_audio(p)).collect();
                v.sort();
                all.extend(v);
            } else {
                all.push(f);
            }
        }
        if all.is_empty() {
            return;
        }
        let mut target = None;
        for f in all {
            let i = self.list.iter().position(|x| *x == f).unwrap_or_else(|| {
                self.list.push(f);
                self.list.len() - 1
            });
            target.get_or_insert(i);
        }
        if let Some(i) = target {
            self.select(ctx, i);
        }
    }
    fn select(&mut self, ctx: &Context, i: usize) {
        if self.cur == Some(i) && self.track.is_some() {
            return;
        }
        self.cur = Some(i);
        self.track = None;
        self.player.set_track(None);
        self.loading = true;
        self.status = None;
        let (tx, ctx, p) = (self.tx.clone(), ctx.clone(), self.list[i].clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(|| engine::load(&p)).unwrap_or(Err(LoadError::Unsupported));
            let _ = tx.send(Msg::Loaded(p, r));
            ctx.request_repaint();
        });
    }
    fn remove(&mut self, ctx: &Context, i: usize) {
        self.list.remove(i);
        match self.cur {
            Some(c) if c == i => {
                self.cur = None;
                self.track = None;
                self.loading = false;
                self.player.set_track(None);
                if !self.list.is_empty() {
                    self.select(ctx, i.min(self.list.len() - 1));
                }
            }
            Some(c) if c > i => self.cur = Some(c - 1),
            _ => {}
        }
    }
    fn open_dialog(&self, ctx: &Context) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let label = self.t("Musik und Videos");
        std::thread::spawn(move || {
            if let Some(f) = rfd::FileDialog::new().add_filter(label, EXTS).pick_files() {
                let _ = tx.send(Msg::Files(f));
                ctx.request_repaint();
            }
        });
    }
    fn dir_dialog(&self, ctx: &Context) {
        let (tx, ctx, d) = (self.tx.clone(), ctx.clone(), self.s.dir.clone());
        std::thread::spawn(move || {
            if let Some(f) = rfd::FileDialog::new().set_directory(d).pick_folder() {
                let _ = tx.send(Msg::Dir(f));
                ctx.request_repaint();
            }
        });
    }

    fn start_export(&mut self, ctx: &Context, files: Vec<PathBuf>) {
        let prog = Arc::new(Progress::default());
        self.export = Some(Export { prog: prog.clone(), total: files.len(), done: 0 });
        self.status = None;
        self.last_file = None;
        let job = Job { mp3: self.s.mp3, wav: self.s.wav, mp3_kbps: self.s.kbps, wav_bits: self.s.bits, dir: self.s.dir.clone() };
        let (p, tx, ctx, cur) = (self.s.params, self.tx.clone(), ctx.clone(), self.track.clone());
        let lang = self.s.lang;
        std::thread::spawn(move || {
            let mut cancelled = false;
            for f in files {
                prog.permille.store(0, Relaxed);
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let t = match &cur {
                        Some(t) if t.path == f => t.clone(),
                        _ => Arc::new(engine::load(&f).map_err(|e| ExportError::Io(load_error(lang, &e)))?),
                    };
                    export::export(&t, p, &job, &prog)
                }))
                .unwrap_or_else(|_| Err(ExportError::Io("panic".into())));
                let r = match r {
                    Err(ExportError::Cancelled) => {
                        cancelled = true;
                        break;
                    }
                    Err(ExportError::Io(e)) => Err(e),
                    Ok(v) => Ok(v),
                };
                let _ = tx.send(Msg::Exported(f, r));
                ctx.request_repaint();
            }
            let _ = tx.send(Msg::ExportDone { cancelled });
            ctx.request_repaint();
        });
    }

    fn messages(&mut self, ctx: &Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Files(f) => self.add(ctx, f),
                Msg::Dir(d) => self.s.dir = d,
                Msg::Loaded(p, r) => {
                    if self.cur.and_then(|i| self.list.get(i)) != Some(&p) {
                        continue;
                    }
                    self.loading = false;
                    match r {
                        Ok(t) => {
                            let t = Arc::new(t);
                            self.player.set_track(Some(t.clone()));
                            self.track = Some(t);
                        }
                        Err(e) => {
                            let m = format!("{}: {}", file_label(&p), load_error(self.s.lang, &e));
                            self.say(m, true);
                        }
                    }
                }
                Msg::Exported(f, r) => {
                    if let Some(e) = &mut self.export {
                        e.done += 1;
                    }
                    match r {
                        Ok(v) => self.last_file = v.into_iter().next(),
                        Err(e) => {
                            let m = format!("{}: {}", file_label(&f), e);
                            self.say(m, true);
                        }
                    }
                }
                Msg::ExportDone { cancelled } => {
                    self.export = None;
                    if cancelled {
                        let m = self.t("Export abgebrochen.");
                        self.say(m, false);
                    } else if self.status.is_none() {
                        let m = self.t("Gespeichert.");
                        self.say(m, false);
                    }
                }
            }
        }
    }

    fn toggle_play(&mut self) {
        if self.player.playing() {
            self.player.pause();
        } else if self.track.is_some() && self.player.play().is_err() {
            let m = self.t("Keine Audioausgabe gefunden. Schließ Kopfhörer oder Lautsprecher an und drück noch mal auf Play. Exportieren geht trotzdem.");
            self.say(m, true);
        }
    }

    // ---------- Oberfläche ----------

    fn header(&mut self, ui: &mut Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let y = r.center().y;
        ui.painter().text(pos2(r.left(), y - 8.0), Align2::LEFT_CENTER, NAME, wide(15.0), MIST);
        copyright(ui, pos2(r.left(), y + 12.0));
        let mut x = r.right();
        let label = self.t("Dateien öffnen");
        let w = text_w(ui.painter(), label, body(14.0)) + 28.0;
        let b = Rect::from_min_size(pos2(x - w, y - 17.0), vec2(w, 34.0));
        if button(ui, b, label, Look::Line, true).clicked() {
            self.open_dialog(&ctx);
        }
        x = b.left() - 14.0;
        let b = Rect::from_min_size(pos2(x - 130.0, y - 17.0), vec2(130.0, 34.0));
        if i18n::picker(ui, b, &mut self.s.lang) {
            self.status = None;
        }
        x = b.left() - 4.0;
        let label = self.t("Fehler melden");
        let w = text_w(ui.painter(), label, body(14.0)) + 12.0;
        let b = Rect::from_min_size(pos2(x - w - 10.0, y - 14.0), vec2(w, 28.0));
        if button(ui, b, label, Look::Quiet, true).clicked() {
            self.contact = !self.contact;
        }
    }

    fn stage(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().with_clip_rect(r);
        gradient(&p, r, mix(NIGHT, DUSK, 0.8), PLUM);
        let hover = ui.input(|i| !i.raw.hovered_files.is_empty());
        let mid = r.center();
        let Some(track) = self.track.clone() else {
            if self.loading {
                let s = self.t("Song wird geladen …");
                p.text(mid, Align2::CENTER_CENTER, s, body(17.0), MIST);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            let resp = ui.interact(r, ui.scope_id().with("empty"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.open_dialog(ui.ctx());
            }
            // ruhende Welle als Platzhalter
            let n = (r.width() / 7.0) as i32;
            for i in 0..n {
                let t = i as f32 / n as f32;
                let h = (0.5 + 0.5 * (t * 41.0).sin() * (t * 13.0).cos()) * (t * std::f32::consts::PI).sin();
                let h = 4.0 + h * r.height() * 0.62;
                let c = if hover || resp.hovered() { ROSE } else { HAZE };
                p.rect_filled(
                    Rect::from_center_size(pos2(r.left() + i as f32 * 7.0 + 3.0, mid.y), vec2(3.0, h)),
                    1.5,
                    c.gamma_multiply(if hover { 0.3 } else { 0.13 }),
                );
            }
            p.text(mid - vec2(0.0, 13.0), Align2::CENTER_CENTER, self.t("Zieh Songs hierher"), wide(22.0), MIST);
            let s = self.t("oder klick, um Dateien auszuwählen: MP3, WAV, FLAC, M4A, OGG, Opus, MP4, WebM");
            p.text(mid + vec2(0.0, 20.0), Align2::CENTER_CENTER, s, body(14.0), HAZE);
            return;
        };

        // Die Welle wird so lang gezeichnet, wie der Song nach der Tempoänderung ist.
        let sp = if self.original { 1.0 } else { self.s.params.speed };
        let rv = if self.original { 0.0 } else { self.s.params.reverb };
        let sp = ui.ctx().animate_value_with_time(ui.scope_id().with("sp"), sp, 0.12);
        let rv = ui.ctx().animate_value_with_time(ui.scope_id().with("rv"), rv, 0.12);
        let pad = 26.0;
        let echo_room = 70.0;
        let full = r.width() - 2.0 * pad - echo_room;
        let longest = (1.0 / sp).max(1.0);
        let w = full * (1.0 / sp) / longest;
        let w0 = full / longest;
        let x0 = r.left() + pad;
        let cy = r.center().y - 4.0;
        let amp = (r.height() * 0.5 - 40.0).max(20.0);
        let pos = self.player.position() / track.len().max(1) as f64;
        let head = x0 + w * pos.clamp(0.0, 1.0) as f32;

        let resp = ui.interact(Rect::from_min_max(pos2(x0 - 8.0, r.top()), pos2(x0 + w + 8.0, r.bottom())), ui.scope_id().with("wave"), Sense::click_and_drag());
        if resp.is_pointer_button_down_on() || resp.clicked() {
            if let Some(q) = resp.interact_pointer_pos() {
                let t = ((q.x - x0) / w).clamp(0.0, 0.9999);
                self.player.seek(t as f64 * track.len() as f64);
            }
        }

        let max = track.peaks.iter().fold(0.05f32, |a, p| a.max(p.1.max(-p.0)));
        let step = 4.0;
        let bars = (w / step) as usize;
        let val = |i: usize| {
            let n = track.peaks.len();
            let a = i * n / bars.max(1);
            let b = ((i + 1) * n / bars.max(1)).clamp(a + 1, n);
            track.peaks[a..b].iter().fold((0f32, 0f32), |s, q| (s.0.min(q.0), s.1.max(q.1)))
        };
        // Nachhall: versetzte, verblassende Kopien
        let spread = 5.0 + 9.0 * self.s.params.room;
        for k in (1..=5).rev() {
            let a = rv * (1.0 - k as f32 / 6.5) * 0.42;
            if a < 0.01 {
                continue;
            }
            let c = mix(ROSE, HAZE, k as f32 / 6.0).gamma_multiply(a);
            let shrink = 1.0 - 0.09 * k as f32;
            for i in 0..bars {
                let (lo, hi) = val(i);
                let x = x0 + i as f32 * step + k as f32 * spread;
                p.rect_filled(
                    Rect::from_min_max(pos2(x, cy - hi / max * amp * shrink - 1.0), pos2(x + 2.4, cy - lo / max * amp * shrink + 1.0)),
                    1.0,
                    c,
                );
            }
        }
        for i in 0..bars {
            let (lo, hi) = val(i);
            let x = x0 + i as f32 * step;
            let c = if x < head { ROSE } else { MIST };
            p.rect_filled(Rect::from_min_max(pos2(x, cy - hi / max * amp - 1.0), pos2(x + 2.4, cy - lo / max * amp + 1.0)), 1.0, c);
        }
        p.rect_filled(Rect::from_min_max(pos2(head - 1.0, r.top() + 14.0), pos2(head + 1.0, r.bottom() - 30.0)), 1.0, MIST);

        // Längenvergleich
        let y = r.bottom() - 15.0;
        let secs = track.seconds();
        if (sp - 1.0).abs() > 0.004 {
            let xm = x0 + w0;
            p.add(Shape::dashed_line(&[pos2(xm, r.top() + 14.0), pos2(xm, r.bottom() - 30.0)], Stroke::new(1.0, HAZE), 4.0, 4.0));
            let new = format!("{} {}", self.t("Neu"), clock(secs / sp as f64));
            let old = format!("{} {}", self.t("Original"), clock(secs));
            let (wn, wo) = (text_w(&p, &new, bold(13.0)), text_w(&p, &old, body(13.0)));
            // Beschriftungen dürfen sich nicht überdecken
            let (mut xn, mut xo) = (x0 + w, xm);
            if (xn - xo).abs() < 150.0 {
                if xn > xo { xo = xn - wn - 18.0 } else { xn = xo - wo - 18.0 }
            }
            p.text(pos2(xn, y), Align2::RIGHT_CENTER, new, bold(13.0), MIST);
            p.text(pos2(xo, y), Align2::RIGHT_CENTER, old, body(13.0), HAZE);
        } else {
            p.text(pos2(x0 + w, y), Align2::RIGHT_CENTER, clock(secs), bold(13.0), MIST);
        }
        if hover {
            p.rect_filled(r, 0.0, NIGHT.gamma_multiply(0.75));
            p.text(mid, Align2::CENTER_CENTER, self.t("Loslassen zum Hinzufügen"), wide(22.0), MIST);
        }
    }

    fn transport(&mut self, ui: &mut Ui, r: Rect) {
        let y = r.center().y;
        let ready = self.track.is_some();
        let c = pos2(r.left() + 23.0, y);
        let br = Rect::from_center_size(c, vec2(46.0, 46.0));
        let b = ui.interact(br, ui.scope_id().with("play"), if ready { Sense::click() } else { Sense::hover() });
        let label = self.t("Abspielen oder anhalten (Leertaste)");
        b.widget_info(|| WidgetInfo::labeled(Role::Button, ready, label));
        if b.clicked() {
            self.toggle_play();
        }
        let p = ui.painter();
        let (bg, fg) = if !ready { (DUSK, HAZE) } else if b.hovered() { (MIST, NIGHT) } else { (ROSE, NIGHT) };
        p.circle_filled(c, 23.0, bg);
        if b.has_focus() {
            p.circle_stroke(c, 26.0, Stroke::new(1.5, MIST));
        }
        if self.player.playing() {
            for d in [-5.0, 5.0] {
                p.rect_filled(Rect::from_center_size(c + vec2(d, 0.0), vec2(5.0, 17.0)), 1.5, fg);
            }
        } else {
            p.add(Shape::convex_polygon(vec![c + vec2(-6.0, -9.5), c + vec2(10.5, 0.0), c + vec2(-6.0, 9.5)], fg, Stroke::NONE));
        }
        if ready {
            b.on_hover_text(label);
        }

        // rechts: Lautstärke und Vergleich
        let vr = Rect::from_min_max(pos2(r.right() - 150.0, y - 22.0), pos2(r.right(), y + 16.0));
        let mut v = self.s.volume;
        let f = Fader {
            label: self.t("Lautstärke"),
            value: format!("{:.0} %", v * 100.0),
            min: 0.0,
            max: 1.0,
            step: 0.01,
            default: 0.9,
            origin: 0.0,
            big: false,
            hint: self.t("Nur für die Vorschau, nicht für den Export"),
        };
        fader(ui, vr, f, &mut v);
        self.s.volume = v;
        let label = self.t("Original hören");
        let w = text_w(ui.painter(), label, body(14.0)) + 28.0;
        let or = Rect::from_min_size(pos2(vr.left() - 24.0 - w, y - 17.0), vec2(w, 34.0));
        if button(ui, or, label, if self.original { Look::On } else { Look::Line }, ready).clicked() {
            self.original = !self.original;
        }

        // Titel und Zeit
        let x = r.left() + 62.0;
        let maxw = or.left() - x - 16.0;
        if let Some(t) = &self.track {
            let sp = if self.original { 1.0 } else { self.s.params.speed as f64 };
            let now = self.player.position() / t.rate as f64 / sp;
            let title = t.tags.title.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| t.stem());
            line(ui.painter(), pos2(x, y - 10.0), Align2::LEFT_CENTER, &title, bold(16.0), MIST, maxw);
            let mut sub = format!("{} / {}", clock(now), clock(t.seconds() / sp));
            if let Some(a) = &t.tags.artist {
                sub = format!("{sub}   {a}");
            }
            line(ui.painter(), pos2(x, y + 11.0), Align2::LEFT_CENTER, &sub, body(13.5), HAZE, maxw);
        } else {
            let s = self.t("Noch kein Song geöffnet");
            line(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, s, body(15.0), HAZE, maxw);
        }
    }

    /// Gibt die benötigte Höhe zurück.
    fn presets(&mut self, ui: &mut Ui, r: Rect) -> f32 {
        let mut x = r.left();
        let mut y = r.top();
        let mut all: Vec<(String, Params, Option<usize>)> = builtin().into_iter().map(|(n, p)| (n.into(), p, None)).collect();
        all.extend(self.s.presets.iter().enumerate().map(|(i, p)| (p.name.clone(), p.params.clamped(), Some(i))));
        let mut del = None;
        for (name, p, own) in all {
            let w = (text_w(ui.painter(), &name, body(14.0)) + 26.0).min(220.0);
            if x + w > r.right() {
                x = r.left();
                y += 40.0;
            }
            let b = Rect::from_min_size(pos2(x, y), vec2(w, 32.0));
            let on = self.s.params == p;
            let resp = button(ui, b, &name, if on { Look::On } else { Look::Line }, true);
            if resp.clicked() {
                self.s.params = p;
                self.original = false;
            }
            if let Some(i) = own {
                let d = self.t("Preset löschen");
                resp.context_menu(|ui| {
                    if ui.button(d).clicked() {
                        del = Some(i);
                        ui.close();
                    }
                });
                resp.on_hover_text(self.t("Rechtsklick zum Löschen"));
            }
            x += w + 8.0;
        }
        if let Some(i) = del {
            self.s.presets.remove(i);
        }
        let label = self.t("Preset speichern");
        let w = text_w(ui.painter(), label, body(14.0)) + 20.0;
        if x + w > r.right() {
            x = r.left();
            y += 40.0;
        }
        if button(ui, Rect::from_min_size(pos2(x, y), vec2(w, 32.0)), label, Look::Quiet, true).clicked() {
            self.naming = Some(String::new());
        }
        y + 32.0 - r.top()
    }

    fn controls(&mut self, ui: &mut Ui, r: Rect) {
        let mut p = self.s.params;
        let gap = 44.0;
        let lw = ((r.width() - gap) * 0.42).max(300.0);
        let left = Rect::from_min_size(r.min, vec2(lw, r.height()));
        let right = Rect::from_min_max(pos2(left.right() + gap, r.top()), r.max);
        let lang = self.s.lang;
        let t = |a: &'static str| translate(lang, a);
        let reset = t("Doppelklick setzt zurück");
        let num = |v: String| lang.num(v);
        let f = |label, value, min, max, step, default, origin, big| Fader { label, value, min, max, step, default, origin, big, hint: reset };

        let row = |i: f32| Rect::from_min_size(left.min + vec2(0.0, i * 84.0), vec2(lw, 66.0));
        fader(ui, row(0.0), f(t("Tempo"), num(format!("{:.2}×", p.speed)), 0.5, 1.5, 0.01, 0.85, 1.0, true), &mut p.speed);
        fader(ui, row(1.0), f(t("Hall"), format!("{:.0} %", p.reverb * 100.0), 0.0, 1.0, 0.01, 0.35, 0.0, true), &mut p.reverb);
        check(
            ui,
            pos2(left.left(), left.top() + 182.0),
            t("Tonhöhe trotz Tempo beibehalten"),
            &mut p.keep_pitch,
        );

        let cw = (right.width() - 32.0) / 2.0;
        let cell = |i: usize| {
            Rect::from_min_size(right.min + vec2((i % 2) as f32 * (cw + 32.0), (i / 2) as f32 * 52.0), vec2(cw, 40.0))
        };
        let pc = |v: f32| format!("{:.0} %", v * 100.0);
        let pitch = if p.pitch == 0.0 { "0".into() } else { num(format!("{:+.1}", p.pitch)) };
        fader(ui, cell(0), f(t("Raumgröße"), pc(p.room), 0.0, 1.0, 0.01, 0.5, 0.0, false), &mut p.room);
        fader(ui, cell(1), f(t("Hall-Verzögerung"), format!("{:.0} ms", p.predelay_ms), 0.0, 150.0, 1.0, 20.0, 0.0, false), &mut p.predelay_ms);
        fader(ui, cell(2), f(t("Bass"), if p.bass_db == 0.0 { "0 dB".into() } else { num(format!("+{:.1} dB", p.bass_db)) }, 0.0, 12.0, 0.5, 0.0, 0.0, false), &mut p.bass_db);
        fader(ui, cell(3), f(t("Höhen dämpfen"), pc(p.mute), 0.0, 1.0, 0.01, 0.0, 0.0, false), &mut p.mute);
        fader(ui, cell(4), f(t("Tonhöhe (Halbtöne)"), pitch, -12.0, 12.0, 0.5, 0.0, 0.0, false), &mut p.pitch);
        fader(ui, cell(5), f(t("Stereobreite"), pc(p.width), 0.0, 2.0, 0.01, 1.0, 1.0, false), &mut p.width);
        fader(ui, cell(6), f(t("8D-Bewegung"), pc(p.spin), 0.0, 1.0, 0.01, 0.0, 0.0, false), &mut p.spin);
        let c = cell(7);
        let label = t("Alles zurücksetzen");
        let w = text_w(ui.painter(), label, body(14.0)) + 28.0;
        if button(ui, Rect::from_min_size(c.min + vec2(0.0, 4.0), vec2(w, 32.0)), label, Look::Line, true).clicked() {
            p = Params::default();
        }
        if p != self.s.params {
            self.s.params = p;
            self.original = false;
        }
    }

    fn export_bar(&mut self, ui: &mut Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(r, 0.0, DUSK);
        let r = r.shrink2(vec2(28.0, 0.0));
        let y1 = r.top() + 32.0;
        let y2 = r.top() + 76.0;
        let any = self.s.mp3 || self.s.wav;

        // rechts: Exportieren
        let bw = 210.0;
        let b = Rect::from_min_size(pos2(r.right() - bw, r.top() + 30.0), vec2(bw, 48.0));
        let mut side_w = 0.0;
        if let Some(e) = &self.export {
            side_w = 124.0;
            let pm = e.prog.permille.load(Relaxed) as f32 / 1000.0;
            let f = ((e.done as f32 + pm) / e.total as f32).min(1.0);
            let p = ui.painter();
            p.rect_filled(b, 7.0, NIGHT);
            p.with_clip_rect(Rect::from_min_size(b.min, vec2(b.width() * f, b.height()))).rect_filled(b, 7.0, PLUM);
            let s = if e.total > 1 { format!("{} / {}   {:.0} %", (e.done + 1).min(e.total), e.total, f * 100.0) } else { format!("{:.0} %", f * 100.0) };
            p.text(b.center(), Align2::CENTER_CENTER, s, bold(15.0), MIST);
            let prog = e.prog.clone();
            let c = Rect::from_min_size(pos2(b.left() - 112.0, y2 - 17.0), vec2(100.0, 34.0));
            if button(ui, c, self.t("Abbrechen"), Look::Line, true).clicked() {
                prog.cancel.store(true, Relaxed);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        } else {
            let n = self.list.len();
            let ok = self.track.is_some() && any;
            let label = self.t("Exportieren");
            let hint = if self.track.is_none() {
                self.t("Öffne zuerst einen Song.")
            } else if !any {
                self.t("Wähle MP3 oder WAV aus.")
            } else {
                ""
            };
            let resp = button(ui, b, label, Look::Main, ok);
            if resp.clicked() {
                if let Some(f) = self.cur.and_then(|i| self.list.get(i)).cloned() {
                    self.start_export(&ctx, vec![f]);
                }
            }
            if !hint.is_empty() {
                resp.on_hover_text(hint);
            }
            if n > 1 {
                let s = self.t("Alle {n} exportieren").replace("{n}", &n.to_string());
                let w = text_w(ui.painter(), &s, body(14.0)) + 28.0;
                let c = Rect::from_min_size(pos2(b.left() - w - 12.0, y2 - 17.0), vec2(w, 34.0));
                side_w = w + 16.0;
                if button(ui, c, &s, Look::Line, any).clicked() {
                    self.start_export(&ctx, self.list.clone());
                }
            }
        }

        // Formate
        let mut x = r.left();
        let c = check(ui, pos2(x, y1), "MP3", &mut self.s.mp3);
        x = c.right() + 10.0;
        let combo = |ui: &mut Ui, id: &str, x: f32, w: f32, cur: String, opts: &[(u32, &str)], v: &mut u32| {
            let rr = Rect::from_min_size(pos2(x, y1 - 15.0), vec2(w, 30.0));
            let mut c = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rr).layout(Layout::left_to_right(Align::Center)));
            ComboBox::from_id_salt(id).width(w - 8.0).selected_text(cur).show_ui(&mut c, |ui| {
                for (k, n) in opts {
                    ui.selectable_value(v, *k, *n);
                }
            });
        };
        let k = self.s.kbps;
        combo(ui, "kbps", x, 118.0, format!("{k} kbit/s"), &[(320, "320 kbit/s"), (256, "256 kbit/s"), (192, "192 kbit/s"), (128, "128 kbit/s")], &mut self.s.kbps);
        x += 118.0 + 30.0;
        let c = check(ui, pos2(x, y1), "WAV", &mut self.s.wav);
        x = c.right() + 10.0;
        let mut bits = self.s.bits as u32;
        combo(ui, "bits", x, 92.0, format!("{bits} Bit"), &[(24, "24 Bit"), (16, "16 Bit")], &mut bits);
        self.s.bits = bits as u16;

        // Zielordner oder Meldung
        let maxw = b.left() - 24.0 - r.left() - side_w;
        if let Some((m, bad)) = self.status.clone() {
            let link = self.t("Im Ordner zeigen");
            let link_w = if self.last_file.is_some() { text_w(ui.painter(), link, body(14.0)) + 34.0 } else { 0.0 };
            let mw = maxw - link_w - 36.0;
            let g = line(ui.painter(), pos2(r.left(), y2), Align2::LEFT_CENTER, &m, bold(14.0), if bad { ROSE } else { MIST }, mw);
            if text_w(ui.painter(), &m, bold(14.0)) > mw {
                ui.interact(g, ui.scope_id().with("status"), Sense::hover()).on_hover_text(&m);
            }
            let mut x = g.right() + 8.0;
            if let Some(f) = self.last_file.clone() {
                let l = self.t("Im Ordner zeigen");
                let w = text_w(ui.painter(), l, body(14.0)) + 20.0;
                if button(ui, Rect::from_min_size(pos2(x, y2 - 14.0), vec2(w, 28.0)), l, Look::Line, true).clicked() {
                    reveal(&f);
                }
                x += w + 6.0;
            }
            let w = 28.0;
            if x + w < b.left() && button(ui, Rect::from_min_size(pos2(x, y2 - 14.0), vec2(w, 28.0)), "×", Look::Quiet, true).clicked() {
                self.status = None;
                self.last_file = None;
            }
        } else {
            let l = self.t("Ändern");
            let lw = text_w(ui.painter(), l, body(14.0)) + 20.0;
            let s = format!("{} {}", self.t("Speichern in"), self.s.dir.display());
            let g = line(ui.painter(), pos2(r.left(), y2), Align2::LEFT_CENTER, &s, body(14.0), HAZE, maxw - lw - 8.0);
            if button(ui, Rect::from_min_size(pos2(g.right() + 6.0, y2 - 14.0), vec2(lw, 28.0)), l, Look::Line, true).clicked() {
                self.dir_dialog(&ctx);
            }
        }
    }

    fn queue(&mut self, ui: &mut Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        ui.painter().rect_filled(r, 0.0, mix(NIGHT, Color32::BLACK, 0.18));
        let head = self.t("Songs: {n}").replace("{n}", &self.list.len().to_string());
        ui.painter().text(pos2(r.left() + 20.0, r.top() + 28.0), Align2::LEFT_CENTER, head, bold(15.0), MIST);
        let l = self.t("Leeren");
        let w = text_w(ui.painter(), l, body(14.0)) + 14.0;
        if button(ui, Rect::from_min_size(pos2(r.right() - w - 10.0, r.top() + 14.0), vec2(w, 28.0)), l, Look::Quiet, self.export.is_none()).clicked() {
            self.list.clear();
            self.cur = None;
            self.track = None;
            self.loading = false;
            self.player.set_track(None);
            return;
        }
        let area = Rect::from_min_max(pos2(r.left(), r.top() + 52.0), r.max);
        let rh = 38.0;
        let total = rh * self.list.len() as f32;
        if ui.rect_contains_pointer(area) {
            self.list_scroll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        self.list_scroll = self.list_scroll.clamp(0.0, (total - area.height() + 8.0).max(0.0));
        let (mut pick, mut del) = (None, None);
        for (i, f) in self.list.iter().enumerate() {
            let row = Rect::from_min_size(pos2(area.left(), area.top() + i as f32 * rh - self.list_scroll), vec2(area.width(), rh));
            if row.bottom() < area.top() || row.top() > area.bottom() {
                continue;
            }
            let hit = row.intersect(area);
            let p = ui.painter().with_clip_rect(area);
            let resp = ui.interact(hit, ui.scope_id().with(("q", f)), Sense::click());
            let xr = Rect::from_center_size(pos2(row.right() - 20.0, row.center().y), vec2(26.0, 26.0)).intersect(area);
            let xh = ui.interact(xr, ui.scope_id().with(("qx", f)), Sense::click());
            let on = self.cur == Some(i);
            let hot = resp.hovered() || xh.hovered();
            if on || hot {
                p.rect_filled(row, 0.0, if on { DUSK } else { NIGHT });
            }
            if on {
                p.rect_filled(Rect::from_min_size(row.min, vec2(3.0, rh)), 0.0, ROSE);
            }
            line(&p, pos2(row.left() + 20.0, row.center().y), Align2::LEFT_CENTER, &file_label(f), body(14.0), if on { MIST } else { HAZE }, row.width() - 62.0);
            if hot {
                p.text(xr.center(), Align2::CENTER_CENTER, "×", body(18.0), if xh.hovered() { ROSE } else { HAZE });
            }
            if xh.clicked() && self.export.is_none() {
                del = Some(i);
            } else if resp.clicked() {
                pick = Some(i);
            }
        }
        if let Some(i) = del {
            self.remove(&ctx, i);
        } else if let Some(i) = pick {
            self.select(&ctx, i);
        }
    }

    fn dialogs(&mut self, ctx: &Context) {
        let frame = Frame::new().fill(DUSK).stroke(Stroke::new(1.0, LINE)).corner_radius(10.0).inner_margin(24.0);
        if let Some(mut name) = self.naming.take() {
            let mut keep = true;
            let mut ok = false;
            let title = self.t("Preset speichern");
            let hint = self.t("Name, zum Beispiel Nachtfahrt");
            let (yes, no) = (self.t("Speichern"), self.t("Abbrechen"));
            let m = Modal::new(Id::unique("naming")).frame(frame).show(ctx, |ui| {
                ui.set_width(340.0);
                ui.heading(title);
                let e = ui.add(TextEdit::singleline(&mut name).hint_text(hint).desired_width(f32::INFINITY).char_limit(40).margin(vec2(10.0, 8.0)));
                if e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    ok = true;
                } else if ui.memory(|m| m.focused().is_none()) {
                    e.request_focus();
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ok |= ui.button(yes).clicked();
                    if ui.button(no).clicked() {
                        keep = false;
                    }
                });
            });
            if m.should_close() {
                keep = false;
            }
            let n = name.trim().to_owned();
            if ok && !n.is_empty() {
                self.s.presets.retain(|p| p.name != n);
                self.s.presets.push(Preset { name: n, params: self.s.params });
            } else if keep {
                self.naming = Some(name);
            }
        }
        if self.contact {
            let title = self.t("Fehler melden");
            let txt = self.t("Schreib kurz, was du gemacht hast und was passiert ist. Am besten mit dem Namen der Datei.");
            let close = self.t("Schließen");
            let mut shut = false;
            let m = Modal::new(Id::unique("contact")).frame(frame).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading(title);
                ui.label(txt);
                ui.add_space(4.0);
                ui.hyperlink_to("Telegram: @tauro_sonrix", "https://t.me/tauro_sonrix");
                ui.hyperlink_to("tauro.sonrix@gmail.com", "mailto:tauro.sonrix@gmail.com?subject=Slowed%20Reverb%20Studio");
                ui.hyperlink_to("YouTube: @sorito_kun", CHANNEL);
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Version {}\n{COPYRIGHT}", env!("CARGO_PKG_VERSION"))).color(HAZE));
                shut = ui.button(close).clicked();
            });
            if shut || m.should_close() {
                self.contact = false;
            }
        }
    }
}

fn load_error(l: Lang, e: &LoadError) -> String {
    match e {
        LoadError::Open(m) => format!("{} ({m})", translate(l, "Datei lässt sich nicht öffnen")),
        LoadError::Unsupported => translate(l, "Dieses Format wird nicht unterstützt oder die Datei ist beschädigt.").into(),
        LoadError::NoAudio => translate(l, "In der Datei ist kein Ton.").into(),
    }
}

fn reveal(f: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", f.display())).spawn();
    }
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(f.parent().unwrap_or(f)).spawn();
}

impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        NIGHT.to_normalized_gamma_f32()
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.s.save();
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.messages(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.add(&ctx, dropped);
        }
        if self.naming.is_none() && !self.contact {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
                self.toggle_play();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                self.open_dialog(&ctx);
            }
            if ctx.memory(|m| m.focused().is_none()) {
                let d = ctx.input(|i| i.num_presses(Key::ArrowRight) as f64 - i.num_presses(Key::ArrowLeft) as f64);
                if let (true, Some(t)) = (d != 0.0, &self.track) {
                    let f = (self.player.position() + d * 5.0 * t.rate as f64).clamp(0.0, t.len() as f64 - 1.0);
                    self.player.seek(f);
                }
            }
        }
        if self.player.lost_device() {
            self.player.pause();
            self.toggle_play();
        }

        let full = ctx.content_rect();
        ui.painter().rect_filled(full, 0.0, NIGHT);
        let mut main = full;
        if self.list.len() > 1 {
            let q = Rect::from_min_size(full.min, vec2(230.0, full.height()));
            main.min.x = q.right();
            self.queue(ui, q);
        }
        let m = 28.0;
        let inner = |a: f32, b: f32| Rect::from_min_max(pos2(main.left() + m, a), pos2(main.right() - m, b));
        self.header(ui, inner(main.top(), main.top() + 58.0));
        let bar = Rect::from_min_max(pos2(main.left(), main.bottom() - 108.0), main.max);
        // von unten nach oben: Export, Regler, Presets, Transport; die Welle bekommt den Rest
        let ctl = inner(bar.top() - 222.0, bar.top() - 14.0);
        self.controls(ui, ctl);
        let id = Id::unique("preset_h");
        let ph = ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(32.0);
        let pr = inner(ctl.top() - 24.0 - ph, ctl.top() - 24.0);
        let h = self.presets(ui, pr).round();
        if h != ph {
            ctx.data_mut(|d| d.insert_temp(id, h));
            ctx.request_repaint();
        }
        let tr = inner(pr.top() - 80.0, pr.top() - 16.0);
        self.transport(ui, tr);
        self.stage(ui, Rect::from_min_max(pos2(main.left(), main.top() + 58.0), pos2(main.right(), tr.top() - 6.0)));
        self.export_bar(ui, bar);
        self.dialogs(&ctx);

        self.player.set_params(if self.original { Params::NEUTRAL } else { self.s.params });
        self.player.set_volume(self.s.volume);
        if self.player.playing() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        if !ctx.input(|i| i.pointer.any_down()) {
            let now = serde_json::to_string(&self.s).unwrap_or_default();
            if now != self.saved {
                self.saved = now;
                self.s.save();
            }
        }
    }
}

fn main() {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.exists()).collect();
    let opt = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(NAME)
            .with_inner_size([1120.0, 800.0])
            .with_min_inner_size([1000.0, 680.0])
            .with_icon(ui::icon()),
        centered: true,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(NAME, opt, Box::new(|c| Ok(Box::new(App::new(&c.egui_ctx, files))))) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(NAME)
            .set_description(format!(
                "{}\n\n{e}",
                translate(Lang::system(), "Das Fenster konnte nicht geöffnet werden. Aktualisiere den Grafiktreiber und starte das Programm neu.")
            ))
            .show();
    }
}
