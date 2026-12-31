#![cfg_attr(windows, windows_subsystem = "windows")]
// © 2026 tauro_sonrix und sorito_kun (https://www.youtube.com/@sorito_kun)
//! Eigener Installer. Aufbau der Setup-Datei:
//! [dieses Programm][Programmdaten, deflate][u64 Länge][u64 Größe entpackt]["SRSPACK1"]
//! Bei der Installation wird nur der erste Teil als Uninstall.exe abgelegt.
#[path = "../../app/src/ui.rs"]
#[allow(dead_code)]
mod ui;
#[path = "../../app/src/i18n.rs"]
mod i18n;
#[cfg_attr(not(windows), path = "sys_stub.rs")]
mod sys;

use eframe::egui::*;
use i18n::{tr as translate, Lang};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use ui::*;

pub const NAME: &str = "Slowed Reverb Studio";
pub const EXE: &str = "SlowedReverbStudio.exe";
pub const UNINST: &str = "Uninstall.exe";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAGIC: &[u8; 8] = b"SRSPACK1";

pub struct Pack {
    pub stub: Vec<u8>,
    pub app: Option<Vec<u8>>,
}

fn unpack(mut b: Vec<u8>) -> Result<Pack, String> {
    let n = b.len();
    if n < 24 || &b[n - 8..] != MAGIC {
        return Ok(Pack { stub: b, app: None });
    }
    let num = |a: usize| u64::from_le_bytes(b[a..a + 8].try_into().unwrap()) as usize;
    let (len, size) = (num(n - 24), num(n - 16));
    let start = n.checked_sub(24 + len).ok_or("Setup")?;
    let mut app = Vec::with_capacity(size.min(1 << 28));
    flate2::read::DeflateDecoder::new(&b[start..n - 24]).read_to_end(&mut app).map_err(|e| e.to_string())?;
    if app.len() != size || !app.starts_with(b"MZ") {
        return Err("Setup-Datei beschädigt".into());
    }
    b.truncate(start);
    Ok(Pack { stub: b, app: Some(app) })
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Ask,
    Work,
    Done,
}

struct App {
    lang: Lang,
    uninstall: Option<PathBuf>,
    dir: PathBuf,
    installed: Option<PathBuf>,
    desktop: bool,
    menu: bool,
    launch: bool,
    settings: bool,
    step: Step,
    error: Option<String>,
    rx: Option<Receiver<Result<(), sys::Fail>>>,
    drx: Option<Receiver<PathBuf>>,
    shown: f32,
}

impl App {
    fn t(&self, de: &'static str) -> &'static str {
        translate(self.lang, de)
    }
    fn explain(&self, f: &sys::Fail) -> String {
        match f {
            sys::Fail::Running => self
                .t("Slowed Reverb Studio läuft noch. Schließ das Programm und versuch es noch mal.")
                .into(),
            sys::Fail::Denied(p) => format!(
                "{} {}",
                self.t("Keine Schreibrechte. Wähle einen anderen Ordner als"),
                p.display()
            ),
            sys::Fail::Other(e) => format!("{} {e}", self.t("Das hat nicht geklappt:")),
        }
    }
    fn start(&mut self, ctx: &Context) {
        self.error = None;
        self.step = Step::Work;
        self.shown = 0.0;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        let lang = self.lang;
        let (un, dir, desk, menu, set) = (self.uninstall.clone(), self.dir.clone(), self.desktop, self.menu, self.settings);
        std::thread::spawn(move || {
            let r = match un {
                Some(d) => sys::uninstall(&d, set),
                None => do_install(&dir, desk, menu, Some(lang)),
            };
            let _ = tx.send(r);
            ctx.request_repaint();
        });
    }
}

fn do_install(dir: &Path, desk: bool, menu: bool, lang: Option<Lang>) -> Result<(), sys::Fail> {
    let me = std::env::current_exe().and_then(std::fs::read).map_err(|e| sys::Fail::Other(e.to_string()))?;
    let pack = unpack(me).map_err(sys::Fail::Other)?;
    let app = pack.app.ok_or_else(|| sys::Fail::Other("Setup-Datei unvollständig".into()))?;
    sys::install(dir, &app, &pack.stub, desk, menu)?;
    if let Some(l) = lang {
        // Beim ersten Start spricht das Programm die im Setup gewählte Sprache
        sys::first_settings(&format!("{{\"lang\":\"{}\"}}", l.code()));
    }
    Ok(())
}

impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        NIGHT.to_normalized_gamma_f32()
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(Ok(d)) = self.drx.as_ref().map(|r| r.try_recv()) {
            // Immer einen eigenen Unterordner benutzen
            self.dir = if d.file_name().is_some_and(|n| n == NAME) { d } else { d.join(NAME) };
        }
        if self.step == Step::Work {
            // Der Balken läuft sichtbar durch, auch wenn das Kopieren kaum Zeit braucht
            self.shown = (self.shown + ctx.input(|i| i.stable_dt).min(0.05) * 1.6).min(1.0);
            if self.shown >= 1.0 {
                if let Some(Ok(r)) = self.rx.as_ref().map(|r| r.try_recv()) {
                    self.rx = None;
                    match r {
                        Ok(()) => self.step = Step::Done,
                        Err(f) => {
                            self.error = Some(self.explain(&f));
                            self.step = Step::Ask;
                        }
                    }
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }

        let full = ctx.content_rect();
        let p = ui.painter().clone();
        p.rect_filled(full, 0.0, NIGHT);
        let top = Rect::from_min_size(full.min, vec2(full.width(), 150.0));
        gradient(&p, top, mix(NIGHT, DUSK, 0.8), PLUM);
        // Verklingende Welle; während der Installation zeigt sie den Fortschritt
        let n = (top.width() / 6.0) as i32;
        let prog = match self.step {
            Step::Ask => 0.0,
            Step::Work => self.shown,
            Step::Done => 1.0,
        };
        for i in 0..n {
            let t = i as f32 / n as f32;
            let env = (-t * 2.6).exp() * (t * 26.0).min(1.0);
            let h = 5.0 + 108.0 * env * (0.35 + 0.65 * ((t * 58.0).sin() * (t * 21.0 + 0.6).cos()).abs());
            let c = if t < prog { ROSE } else { MIST.gamma_multiply(0.28) };
            p.rect_filled(Rect::from_center_size(pos2(top.left() + i as f32 * 6.0 + 3.0, top.center().y), vec2(3.0, h)), 1.5, c);
        }

        let l = full.left() + 32.0;
        let w = full.width() - 64.0;
        let lr = Rect::from_min_size(pos2(full.right() - 32.0 - 130.0, 182.0 - 17.0), vec2(130.0, 34.0));
        if i18n::picker(ui, lr, &mut self.lang) {
            self.error = None;
        }
        p.text(pos2(l, 182.0), Align2::LEFT_CENTER, NAME, wide(19.0), MIST);

        let un = self.uninstall.is_some();
        let upd = self.installed.is_some();
        let sub = match (self.step, un) {
            (Step::Ask, true) => self.t("Das Programm wird von diesem PC entfernt. Deine exportierten Songs bleiben erhalten."),
            (Step::Ask, false) if upd => self.t("Das Programm ist schon installiert und wird aktualisiert."),
            (Step::Ask, false) => self.t("Macht aus deinen Songs Slowed-and-Reverb-Versionen, als MP3 und WAV."),
            (Step::Work, true) => self.t("Wird entfernt …"),
            (Step::Work, false) => self.t("Wird installiert …"),
            (Step::Done, true) => self.t("Slowed Reverb Studio wurde entfernt."),
            (Step::Done, false) => self.t("Fertig installiert."),
        };
        line(&p, pos2(l, 214.0), Align2::LEFT_CENTER, sub, body(14.0), HAZE, w);

        let by = full.bottom() - 32.0 - 44.0;
        let main = Rect::from_min_size(pos2(full.right() - 32.0 - 190.0, by), vec2(190.0, 44.0));
        let side = Rect::from_min_size(pos2(main.left() - 122.0, by), vec2(110.0, 44.0));
        match self.step {
            Step::Ask if un => {
                let s = self.t("Auch meine Einstellungen und Presets löschen");
                check(ui, pos2(l, 256.0), s, &mut self.settings);
            }
            Step::Ask => {
                p.text(pos2(l, 252.0), Align2::LEFT_CENTER, self.t("Ordner"), bold(14.0), MIST);
                let ch = self.t("Ändern");
                let cw = text_w(&p, ch, body(14.0)) + 28.0;
                let fr = Rect::from_min_size(pos2(l, 268.0), vec2(w - cw - 10.0, 36.0));
                p.rect_filled(fr, 7.0, DUSK);
                let d = self.dir.display().to_string();
                line(&p, pos2(fr.left() + 12.0, fr.center().y), Align2::LEFT_CENTER, &d, body(14.0), MIST, fr.width() - 24.0);
                if button(ui, Rect::from_min_size(pos2(fr.right() + 10.0, 268.0), vec2(cw, 36.0)), ch, Look::Line, true).clicked() {
                    let (tx, rx) = channel();
                    self.drx = Some(rx);
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            let _ = tx.send(d);
                            ctx.request_repaint();
                        }
                    });
                }
                let a = self.t("Symbol auf dem Desktop");
                let b = self.t("Eintrag im Startmenü");
                let r = check(ui, pos2(l, 334.0), a, &mut self.desktop);
                check(ui, pos2(r.right() + 28.0, 334.0), b, &mut self.menu);
            }
            Step::Done if !un => {
                let s = self.t("Slowed Reverb Studio jetzt starten");
                check(ui, pos2(l, 256.0), s, &mut self.launch);
            }
            _ => {}
        }
        copyright(ui, pos2(l, full.bottom() - 14.0));
        if let Some(e) = &self.error {
            let g = p.layout(e.clone(), bold(14.0), ROSE, main.left() - l - 140.0);
            p.galley(pos2(l, main.center().y - g.size().y / 2.0), g, ROSE);
        }
        let close = |ctx: &Context| ctx.send_viewport_cmd(ViewportCommand::Close);
        match self.step {
            Step::Ask => {
                let s = if un { self.t("Deinstallieren") } else if upd { self.t("Aktualisieren") } else { self.t("Installieren") };
                if button(ui, main, s, Look::Main, true).clicked() {
                    self.start(&ctx);
                }
                if button(ui, side, self.t("Abbrechen"), Look::Quiet, true).clicked() {
                    close(&ctx);
                }
            }
            Step::Done => {
                if button(ui, main, self.t("Fertig"), Look::Main, true).clicked() {
                    if !un && self.launch {
                        let _ = std::process::Command::new(self.dir.join(EXE)).current_dir(&self.dir).spawn();
                    }
                    close(&ctx);
                }
            }
            Step::Work => {}
        }
    }
}

fn main() {
    // Uninstall.exe                     → kopiert sich nach %TEMP% und startet von dort
    // <temp>.exe /uninstall <Ordner>    → entfernt das Programm
    // /S                                → ohne Fenster; /D <Ordner> → Zielordner
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a.eq_ignore_ascii_case(f));
    let after = |f: &str| args.iter().position(|a| a.eq_ignore_ascii_case(f)).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let silent = has("/S");
    let me = std::env::current_exe().unwrap_or_default();
    if me.file_name().is_some_and(|n| n.eq_ignore_ascii_case(UNINST)) && !has("/uninstall") {
        sys::relaunch(&me, silent);
        return;
    }
    let uninstall = after("/uninstall");
    let installed = sys::installed_dir();
    let dir = after("/D").or_else(|| installed.clone()).unwrap_or_else(sys::default_dir);
    if silent {
        let r = match &uninstall {
            Some(d) => sys::uninstall(d, false),
            None => do_install(&dir, true, true, None),
        };
        if uninstall.is_some() {
            sys::remove_self(&me);
        }
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }
    let title = if uninstall.is_some() { "Slowed Reverb Studio – Deinstallation" } else { "Slowed Reverb Studio – Setup" };
    let is_un = uninstall.is_some();
    let app = App {
        lang: Lang::system(),
        uninstall,
        dir,
        installed,
        desktop: true,
        menu: true,
        launch: true,
        settings: false,
        step: Step::Ask,
        error: None,
        rx: None,
        drx: None,
        shown: 0.0,
    };
    let opt = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([640.0, 460.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(ui::icon()),
        centered: true,
        ..Default::default()
    };
    let r = eframe::run_native("srs-setup", opt, Box::new(|c| {
        ui::setup(&c.egui_ctx);
        Ok(Box::new(app))
    }));
    if let Err(e) = r {
        rfd::MessageDialog::new().set_title(NAME).set_description(format!("{e}")).show();
    }
    if is_un {
        sys::remove_self(&me);
    }
}
