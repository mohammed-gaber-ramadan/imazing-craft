use eframe::egui::{self, Color32, FontId, Vec2};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
static ARABIC: AtomicBool = AtomicBool::new(false);
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum Theme {
    #[default]
    Light,
    Dark,
    System,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub theme: Theme,
    pub arabic: bool,
    pub tile_size: f32,
    pub companions: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: Theme::Light,
            arabic: false,
            tile_size: 205.,
            companions: true,
        }
    }
}
impl Preferences {
    fn path() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("Stillport/preferences.json"))
    }
    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|s| serde_json::from_slice(&s).ok())
            .map(|mut p: Self| {
                p.tile_size = p.tile_size.clamp(150., 300.);
                p
            })
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let p = Self::path().ok_or("Windows settings folder unavailable")?;
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(
            p,
            serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
    pub fn apply(&self, ctx: &egui::Context) {
        ARABIC.store(self.arabic, Ordering::Relaxed);
        let dark = match self.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Dark),
        };
        let mut style = (*ctx.style()).clone();
        style.visuals = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        style.visuals.override_text_color = Some(if dark {
            Color32::from_rgb(231, 237, 247)
        } else {
            Color32::from_rgb(31, 43, 64)
        });
        style.visuals.panel_fill = if dark {
            Color32::from_rgb(16, 22, 33)
        } else {
            Color32::from_rgb(245, 247, 251)
        };
        style.visuals.window_fill = if dark {
            Color32::from_rgb(25, 33, 47)
        } else {
            Color32::WHITE
        };
        style.visuals.extreme_bg_color = if dark {
            Color32::from_rgb(19, 27, 40)
        } else {
            Color32::WHITE
        };
        style.visuals.selection.bg_fill = Color32::from_rgb(52, 109, 235);
        style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, Color32::WHITE);
        for w in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            w.corner_radius = egui::CornerRadius::same(7);
        }

        style.visuals.widgets.inactive.bg_fill = if dark {
            Color32::from_rgb(34, 43, 59)
        } else {
            Color32::from_rgb(249, 250, 253)
        };
        style.visuals.widgets.inactive.weak_bg_fill = style.visuals.widgets.inactive.bg_fill;
        style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(
            1_f32,
            if dark {
                Color32::from_rgb(65, 77, 98)
            } else {
                Color32::from_rgb(212, 219, 230)
            },
        );
        style.visuals.widgets.hovered.bg_fill = if dark {
            Color32::from_rgb(48, 63, 86)
        } else {
            Color32::from_rgb(231, 239, 254)
        };
        style.visuals.widgets.hovered.weak_bg_fill = style.visuals.widgets.hovered.bg_fill;
        style.visuals.widgets.hovered.bg_stroke =
            egui::Stroke::new(1_f32, Color32::from_rgb(103, 148, 244));
        style.visuals.widgets.active.bg_stroke =
            egui::Stroke::new(2_f32, Color32::from_rgb(103, 148, 244));
        style.visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(7);
        style.visuals.widgets.open.corner_radius = egui::CornerRadius::same(7);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.bar_width = 10.;
        style.spacing.scroll.foreground_color = true;
        style.spacing.scroll.handle_min_length = 40.;
        style.spacing.item_spacing = Vec2::new(10., 10.);
        style.spacing.button_padding = Vec2::new(14., 9.);
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(14.));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(14.));
        ctx.set_style(style);
    }
}
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, path) in [
        ("arabic", "C:/Windows/Fonts/tahoma.ttf"),
        ("segoe", "C:/Windows/Fonts/segoeui.ttf"),
    ] {
        if let Ok(data) = std::fs::read(path) {
            fonts.font_data.insert(
                name.into(),
                std::sync::Arc::new(egui::FontData::from_owned(data)),
            );
            fonts
                .families
                .get_mut(&egui::FontFamily::Proportional)
                .unwrap()
                .insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
}
pub fn raw_tr(text: &str) -> String {
    if !ARABIC.load(Ordering::Relaxed) {
        return text.into();
    }
    static DICT: std::sync::OnceLock<std::collections::HashMap<String, String>> =
        std::sync::OnceLock::new();
    let dict =
        DICT.get_or_init(|| serde_json::from_str(include_str!("translations.json")).unwrap());
    dict.get(text)
        .map(String::as_str)
        .unwrap_or(text)
        .to_owned()
}
pub fn tr(text: &str) -> String {
    display(&raw_tr(text))
}
pub fn export_message(text: &str) -> String {
    if let Some(rest) = text.strip_prefix("Incomplete stream:") {
        return format!("{}: {}", tr("Incomplete stream"), rest);
    }
    for prefix in [
        "An identical file is already at this destination. ",
        "Source and prior destination match. ",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            return format!("{}{}", tr(prefix), tr(rest));
        }
    }
    tr(text)
}
/// Contextual presentation forms for egui's non-shaping text renderer.
/// Latin filenames and numbers keep their reading order inside Arabic labels.
pub fn display(text: &str) -> String {
    if !text.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c)) {
        return text.into();
    }
    text.lines().map(shape).collect::<Vec<_>>().join("\n")
}
fn shape(text: &str) -> String {
    let chars: Vec<_> = text.chars().collect();
    let form = |c: char| -> Option<[char; 4]> {
        FORMS.iter().find(|(base, _)| *base == c).map(|(_, f)| *f)
    };
    let mut out = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        if let Some(f) = form(c) {
            let prev = i
                .checked_sub(1)
                .and_then(|j| form(chars[j]))
                .is_some_and(|p| p[2] != '\0' && f[1] != '\0');
            let next = chars
                .get(i + 1)
                .and_then(|c| form(*c))
                .is_some_and(|n| f[2] != '\0' && n[1] != '\0');
            let shaped = f[match (prev, next) {
                (true, true) => 3,
                (true, false) => 1,
                (false, true) => 2,
                _ => 0,
            }];
            out.push(if shaped == '\0' { c } else { shaped });
        } else {
            out.push(c);
        }
    }
    out.reverse();
    let mut start = 0;
    while start < out.len() {
        if out[start].is_ascii_alphanumeric() {
            let mut end = start + 1;
            while end < out.len()
                && (out[end].is_ascii_alphanumeric() || "._-/+ ".contains(out[end]))
            {
                end += 1;
            }
            while out[end - 1] == ' ' {
                end -= 1;
            }
            out[start..end].reverse();
            start = end;
        } else {
            start += 1;
        }
    }
    out.into_iter().collect()
}
include!("arabic_forms.rs");
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_multiword_latin_names_in_arabic_help() {
        let label = display("شغّل اختصار Album Details Generic على iPhone.");
        assert!(label.contains("Album Details Generic"), "{label}");
    }
    #[test]
    fn shapes_arabic_preserves_latin() {
        assert_eq!(display("IMG_1234.JPG"), "IMG_1234.JPG");
        let s = display("الصور 123");
        assert!(s.contains("123"));
        assert!(!s.contains('ص'));
    }
    #[test]
    fn preferences_roundtrip() {
        let p = Preferences {
            arabic: true,
            theme: Theme::Dark,
            ..Default::default()
        };
        let json = serde_json::to_vec(&p).unwrap();
        let restored: Preferences = serde_json::from_slice(&json).unwrap();
        assert!(restored.arabic);
        assert!(restored.theme == Theme::Dark);
    }
}
