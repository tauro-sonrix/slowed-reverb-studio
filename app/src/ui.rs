//! Farben, Schriften und die wenigen eigenen Bedienelemente.
use eframe::egui::{self, *};
use std::sync::Arc;

pub const NIGHT: Color32 = Color32::from_rgb(0x1B, 0x27, 0x40);
pub const DUSK: Color32 = Color32::from_rgb(0x28, 0x37, 0x58);
pub const LINE: Color32 = Color32::from_rgb(0x43, 0x55, 0x7E);
pub const MIST: Color32 = Color32::from_rgb(0xE4, 0xE8, 0xF4);
pub const HAZE: Color32 = Color32::from_rgb(0xA3, 0xB1, 0xD1);
pub const ROSE: Color32 = Color32::from_rgb(0xF4, 0xAB, 0xB8);
pub const PLUM: Color32 = Color32::from_rgb(0x5E, 0x46, 0x74);

pub fn body(s: f32) -> FontId {
    FontId::new(s, FontFamily::Proportional)
}
pub fn bold(s: f32) -> FontId {
    FontId::new(s, FontFamily::Name("bold".into()))
}
pub fn wide(s: f32) -> FontId {
    FontId::new(s, FontFamily::Name("wide".into()))
}

pub fn setup(ctx: &Context) {
    let mut f = FontDefinitions::empty();
    macro_rules! font { ($n:literal) => {
        f.font_data.insert($n.into(), Arc::new(FontData::from_static(include_bytes!(concat!("../assets/", $n, ".ttf")))));
    } }
    font!("onest-latin-400");
    font!("onest-cyrillic-400");
    font!("onest-latin-ext-400");
    font!("onest-latin-600");
    font!("onest-latin-ext-600");
    font!("onest-cyrillic-600");
    font!("unbounded-latin-500");
    font!("unbounded-latin-ext-500");
    font!("unbounded-cyrillic-500");
    // Für Songtitel mit Zeichen außerhalb von Latein und Kyrillisch
    let mut extra = vec![];
    if let Some(w) = std::env::var_os("WINDIR") {
        for n in ["segoeui.ttf", "msyh.ttc", "YuGothM.ttc", "msgothic.ttc", "malgun.ttf", "seguisym.ttf"] {
            if let Ok(b) = std::fs::read(std::path::Path::new(&w).join("Fonts").join(n)) {
                f.font_data.insert(n.into(), Arc::new(FontData::from_owned(b)));
                extra.push(n.to_string());
            }
        }
    }
    let fam = |a: &str, b: &str| {
        let mut v = vec![a.to_string(), a.replace("latin", "latin-ext"), b.to_string()];
        v.extend(extra.clone());
        v
    };
    f.families.insert(FontFamily::Proportional, fam("onest-latin-400", "onest-cyrillic-400"));
    f.families.insert(FontFamily::Monospace, fam("onest-latin-400", "onest-cyrillic-400"));
    f.families.insert(FontFamily::Name("bold".into()), fam("onest-latin-600", "onest-cyrillic-600"));
    f.families.insert(FontFamily::Name("wide".into()), fam("unbounded-latin-500", "unbounded-cyrillic-500"));
    ctx.set_fonts(f);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.dark_mode = true;
        v.panel_fill = NIGHT;
        v.window_fill = DUSK;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = NIGHT;
        v.override_text_color = Some(MIST);
        v.hyperlink_color = ROSE;
        v.selection.bg_fill = PLUM;
        v.selection.stroke = Stroke::new(1.0, MIST);
        for w in [&mut v.widgets.inactive, &mut v.widgets.noninteractive, &mut v.widgets.open] {
            w.bg_fill = DUSK;
            w.weak_bg_fill = DUSK;
            w.bg_stroke = Stroke::new(1.0, LINE);
        }
        for w in [&mut v.widgets.hovered, &mut v.widgets.active] {
            w.bg_fill = LINE;
            w.weak_bg_fill = LINE;
            w.bg_stroke = Stroke::new(1.0, HAZE);
        }
        s.text_styles.insert(TextStyle::Body, body(14.0));
        s.text_styles.insert(TextStyle::Button, body(14.0));
        s.text_styles.insert(TextStyle::Heading, bold(18.0));
        s.spacing.button_padding = vec2(12.0, 7.0);
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.interaction.selectable_labels = false;
    });
}

/// Einzeiliger Text, der bei Platzmangel mit „…“ endet.
pub fn line(p: &Painter, pos: Pos2, a: Align2, s: &str, f: FontId, c: Color32, max: f32) -> Rect {
    let mut j = text::LayoutJob::simple_singleline(s.to_owned(), f, c);
    j.wrap.max_width = max.max(8.0);
    j.wrap.max_rows = 1;
    j.wrap.break_anywhere = true;
    let g = p.layout_job(j);
    let r = a.anchor_size(pos, g.size());
    p.galley(r.min, g, c);
    r
}

pub fn text_w(p: &Painter, s: &str, f: FontId) -> f32 {
    p.layout_no_wrap(s.to_owned(), f, MIST).size().x
}

fn focus_ring(ui: &Ui, r: &Response, rect: Rect, rad: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), rad + 3.0, Stroke::new(1.5, MIST), StrokeKind::Outside);
    }
}

pub const COPYRIGHT: &str = "© 2026 tauro_sonrix, YouTube @sorito_kun";
pub const CHANNEL: &str = "https://www.youtube.com/@sorito_kun";

/// Urheberzeile, Klick öffnet den YouTube-Kanal.
pub fn copyright(ui: &mut Ui, left_center: Pos2) {
    let f = body(12.0);
    let w = text_w(ui.painter(), COPYRIGHT, f.clone());
    let rect = Rect::from_min_size(left_center - vec2(0.0, 9.0), vec2(w, 18.0));
    let r = ui.interact(rect, ui.scope_id().with("copyright"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let c = if r.hovered() { ROSE } else { HAZE };
    ui.painter().text(left_center, Align2::LEFT_CENTER, COPYRIGHT, f, c);
    focus_ring(ui, &r, rect, 3.0);
    r.widget_info(|| WidgetInfo::labeled(Role::Link, true, COPYRIGHT));
    if r.clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(CHANNEL));
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Main,
    Line,
    Quiet,
    On,
}

pub fn button(ui: &mut Ui, rect: Rect, s: &str, look: Look, enabled: bool) -> Response {
    let id = ui.scope_id().with(("btn", s, rect.min.x as i32, rect.min.y as i32));
    let r = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && (r.hovered() || r.is_pointer_button_down_on());
    let (bg, fg, st) = match look {
        Look::Main if !enabled => (LINE, HAZE, Stroke::NONE),
        Look::Main => (if hot { MIST } else { ROSE }, NIGHT, Stroke::NONE),
        Look::Line => (if hot { DUSK } else { Color32::TRANSPARENT }, MIST, Stroke::new(1.0, LINE)),
        Look::Quiet => (Color32::TRANSPARENT, if hot { MIST } else { HAZE }, Stroke::NONE),
        Look::On => (PLUM, MIST, Stroke::new(1.0, ROSE)),
    };
    ui.painter().rect(rect, 7.0, bg, st, StrokeKind::Inside);
    let font = if look == Look::Main { bold(15.0) } else { body(14.0) };
    line(ui.painter(), rect.center(), Align2::CENTER_CENTER, s, font, fg, rect.width() - 8.0);
    focus_ring(ui, &r, rect, 7.0);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, s));
    if enabled { r.on_hover_cursor(CursorIcon::PointingHand) } else { r }
}

pub fn check(ui: &mut Ui, pos: Pos2, s: &str, on: &mut bool) -> Rect {
    let w = 26.0 + text_w(ui.painter(), s, body(14.0));
    let rect = Rect::from_min_size(pos2(pos.x, pos.y - 13.0), vec2(w, 26.0));
    let r = ui.interact(rect, ui.scope_id().with(("chk", s)), Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    let b = Rect::from_center_size(pos2(pos.x + 9.0, pos.y), vec2(18.0, 18.0));
    let p = ui.painter();
    if *on {
        p.rect_filled(b, 4.0, ROSE);
        p.line(vec![b.min + vec2(4.5, 9.5), b.min + vec2(7.8, 12.8), b.min + vec2(13.8, 5.6)], Stroke::new(2.0, NIGHT));
    } else {
        p.rect_stroke(b, 4.0, Stroke::new(1.5, if r.hovered() { MIST } else { HAZE }), StrokeKind::Inside);
    }
    p.text(pos2(pos.x + 26.0, pos.y), Align2::LEFT_CENTER, s, body(14.0), MIST);
    focus_ring(ui, &r, rect, 4.0);
    let v = *on;
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, v, s));
    rect
}

pub struct Fader<'a> {
    pub label: &'a str,
    pub value: String,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub default: f32,
    /// Ausgangspunkt der farbigen Spur
    pub origin: f32,
    pub big: bool,
    pub hint: &'a str,
}

/// Regler: ziehen, Pfeiltasten, Doppelklick setzt zurück.
pub fn fader(ui: &mut Ui, rect: Rect, f: Fader, v: &mut f32) -> bool {
    let before = *v;
    let id = ui.scope_id().with(("fader", f.label));
    let ty = rect.bottom() - if f.big { 16.0 } else { 11.0 };
    let knob = if f.big { 11.0 } else { 7.5 };
    let (x0, x1) = (rect.left() + knob, rect.right() - knob);
    let hit = Rect::from_min_max(pos2(rect.left(), ty - knob - 4.0), pos2(rect.right(), ty + knob + 4.0));
    let r = ui.interact(hit, id, Sense::click_and_drag());
    if r.is_pointer_button_down_on() {
        r.request_focus();
        if let Some(p) = r.interact_pointer_pos() {
            let t = ((p.x - x0) / (x1 - x0)).clamp(0.0, 1.0);
            *v = ((f.min + t * (f.max - f.min)) / f.step).round() * f.step;
        }
    }
    if r.double_clicked() {
        *v = f.default;
    }
    if r.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { horizontal_arrows: true, ..Default::default() }));
        let d = ui.input(|i| i.num_presses(Key::ArrowRight) as f32 - i.num_presses(Key::ArrowLeft) as f32);
        if d != 0.0 {
            *v = ((*v / f.step).round() + d) * f.step;
        }
    }
    *v = v.clamp(f.min, f.max);
    let x = |a: f32| x0 + (a - f.min) / (f.max - f.min) * (x1 - x0);
    let p = ui.painter();
    let hot = r.hovered() || r.dragged() || r.has_focus();
    if f.big {
        p.text(pos2(rect.left(), rect.top() + 14.0), Align2::LEFT_CENTER, f.label, bold(16.0), MIST);
        p.text(pos2(rect.right(), rect.top() + 14.0), Align2::RIGHT_CENTER, &f.value, wide(26.0), ROSE);
    } else {
        let w = text_w(p, &f.value, bold(13.5));
        line(p, pos2(rect.left(), rect.top() + 9.0), Align2::LEFT_CENTER, f.label, body(13.5), HAZE, rect.width() - w - 10.0);
        p.text(pos2(rect.right(), rect.top() + 9.0), Align2::RIGHT_CENTER, &f.value, bold(13.5), MIST);
    }
    let h = if f.big { 6.0 } else { 4.0 };
    let bar = |a: f32, b: f32| Rect::from_min_max(pos2(a.min(b), ty - h / 2.0), pos2(a.max(b), ty + h / 2.0));
    p.rect_filled(bar(rect.left(), rect.right()), h / 2.0, LINE);
    let from = if f.origin > f.min { x(f.origin) } else { rect.left() };
    p.rect_filled(bar(from, x(*v)), h / 2.0, ROSE);
    if f.origin > f.min {
        p.rect_filled(Rect::from_center_size(pos2(x(f.origin), ty), vec2(2.0, h + 8.0)), 1.0, HAZE);
    }
    p.circle_filled(pos2(x(*v), ty), if hot { knob + 1.0 } else { knob }, MIST);
    if r.has_focus() {
        p.circle_stroke(pos2(x(*v), ty), knob + 4.0, Stroke::new(1.5, ROSE));
    }
    let (val, lab) = (*v as f64, f.label.to_owned());
    r.widget_info(|| WidgetInfo::slider(true, val, lab.clone()));
    if !f.hint.is_empty() && !r.dragged() {
        r.on_hover_text(f.hint);
    }
    *v != before
}

pub fn gradient(p: &Painter, r: Rect, a: Color32, b: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), a);
    m.colored_vertex(r.right_top(), a);
    m.colored_vertex(r.right_bottom(), b);
    m.colored_vertex(r.left_bottom(), b);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub fn icon() -> egui::IconData {
    let d = png::Decoder::new(std::io::Cursor::new(&include_bytes!("../assets/icon.png")[..]));
    let mut r = d.read_info().expect("icon");
    let mut b = vec![0; 256 * 256 * 4];
    r.next_frame(&mut b).expect("icon");
    egui::IconData { rgba: b, width: 256, height: 256 }
}
