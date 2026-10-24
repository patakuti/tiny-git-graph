//! Registers a system Japanese font as a fallback so CJK text is not garbled.

use eframe::egui;
use std::path::Path;

#[cfg(target_os = "linux")]
const CANDIDATES: &[&str] = &[
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
    "/usr/share/fonts/truetype/takao-gothic/TakaoGothic.ttf",
];

// Unverified on a real Windows machine; to be confirmed in M5.
#[cfg(windows)]
const CANDIDATES: &[&str] = &[
    "C:\\Windows\\Fonts\\YuGothM.ttc",
    "C:\\Windows\\Fonts\\meiryo.ttc",
    "C:\\Windows\\Fonts\\msgothic.ttc",
];

#[cfg(not(any(target_os = "linux", windows)))]
const CANDIDATES: &[&str] = &[];

/// Installs the configured font, else the first readable system candidate. Returns the path used, or None.
pub fn install_japanese_font(ctx: &egui::Context, custom: &str) -> Option<String> {
    // A configured font wins; if it cannot be read, fall back to the system candidates.
    let custom = (!custom.is_empty()).then(|| custom.to_string());
    let (path, data) = custom
        .into_iter()
        .chain(CANDIDATES.iter().map(|p| p.to_string()))
        .find_map(|p| std::fs::read(Path::new(&p)).ok().map(|d| (p, d)))?;
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("japanese".to_owned(), egui::FontData::from_owned(data).into());
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push("japanese".to_owned());
    }
    ctx.set_fonts(fonts);
    Some(path)
}
