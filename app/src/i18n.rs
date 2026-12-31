//! Übersetzungen: assets/texts.txt, eine Zeile je Text, Spalten in der Reihenfolge von `ALL`.
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Lang { De, En, Ru, Uk, Pl, Es, Pt, Fr, It, Tr, Ja, Zh }
use Lang::*;

pub const ALL: [(Lang, &str); 12] = [
    (De, "Deutsch"), (En, "English"), (Ru, "Русский"), (Uk, "Українська"), (Pl, "Polski"), (Es, "Español"),
    (Pt, "Português"), (Fr, "Français"), (It, "Italiano"), (Tr, "Türkçe"), (Ja, "日本語"), (Zh, "中文"),
];

fn table() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static T: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    T.get_or_init(|| {
        include_str!("../assets/texts.txt")
            .lines()
            .map(|l| l.trim_end_matches('\r').split('|').collect::<Vec<_>>())
            .filter(|c| c.len() == ALL.len())
            .map(|c| (c[0], c))
            .collect()
    })
}

/// `de` ist der deutsche Text und zugleich der Schlüssel.
pub fn tr(l: Lang, de: &'static str) -> &'static str {
    debug_assert!(table().contains_key(de), "Übersetzung fehlt: {de}");
    table().get(de).map_or(de, |c| c[l as usize])
}

impl Lang {
    pub fn name(self) -> &'static str {
        ALL[self as usize].1
    }
    pub fn code(self) -> String {
        format!("{self:?}")
    }
    /// Komma oder Punkt in Zahlen
    pub fn num(self, s: String) -> String {
        if matches!(self, En | Ja | Zh) { s } else { s.replace('.', ",") }
    }
    /// Sprache der Windows-Oberfläche, sonst Englisch
    pub fn system() -> Lang {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            return match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
                0x07 => De, 0x19 | 0x23 => Ru, 0x22 => Uk, 0x15 => Pl, 0x0a => Es, 0x16 => Pt,
                0x0c => Fr, 0x10 => It, 0x1f => Tr, 0x11 => Ja, 0x04 => Zh, _ => En,
            };
        }
        #[cfg(not(windows))]
        std::env::var("SRS_LANG").ok().and_then(|c| ALL.iter().find(|l| l.0.code() == c)).map_or(En, |l| l.0)
    }
}

/// Sprachauswahl als Aufklappliste, rechtsbündig in `rect`.
pub fn picker(ui: &mut eframe::egui::Ui, rect: eframe::egui::Rect, l: &mut Lang) -> bool {
    use eframe::egui::*;
    let old = *l;
    let mut c = ui.new_child(UiBuilder::new().id_salt("lang").max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    ComboBox::from_id_salt("lang").width(rect.width() - 8.0).height(460.0).selected_text(l.name()).show_ui(&mut c, |ui| {
        for (k, n) in ALL {
            ui.selectable_value(l, k, n);
        }
    });
    *l != old
}
