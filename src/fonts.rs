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

/// The registered Japanese font. The bytes are leaked once so [`Self::apply`] can re-register it cheaply.
pub struct Japanese {
    pub path: String,
    data: &'static [u8],
}

impl Japanese {
    /// Registers the font as a fallback of the Proportional and Monospace families.
    /// `y_offset_factor` moves its glyphs down by that fraction of the font size (see [`baseline_gap`]).
    pub fn apply(&self, ctx: &egui::Context, y_offset_factor: f32) {
        let tweak = egui::FontTweak { y_offset_factor, ..Default::default() };
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("japanese".to_owned(), egui::FontData::from_static(self.data).tweak(tweak).into());
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("japanese".to_owned());
        }
        ctx.set_fonts(fonts);
    }
}

/// Installs the configured font, else the first readable system candidate. Returns it, or None.
pub fn install_japanese_font(ctx: &egui::Context, custom: &str) -> Option<Japanese> {
    // A configured font wins; if it cannot be read, fall back to the system candidates.
    let custom = (!custom.is_empty()).then(|| custom.to_string());
    let (path, data) = custom
        .into_iter()
        .chain(CANDIDATES.iter().map(|p| p.to_string()))
        .find_map(|p| std::fs::read(Path::new(&p)).ok().map(|d| (p, d)))?;
    let font = Japanese { path, data: Box::leak(data.into_boxed_slice()) };
    font.apply(ctx, 0.0);
    Some(font)
}

/// How far (in points) a Japanese glyph's baseline sits above the Latin one, as egui laid it out.
/// egui centres a fallback font's whole box on the line, which misplaces fonts whose ascent/descent
/// are lopsided (e.g. Yu Gothic on Windows: 4pt too high). Needs the fonts to be in effect already.
pub fn baseline_gap(ctx: &egui::Context, size: f32) -> f32 {
    let id = egui::FontId::proportional(size);
    let galley = ctx.fonts_mut(|f| f.layout_no_wrap("Aあ".to_string(), id, egui::Color32::WHITE));
    match galley.rows.first().map(|r| r.glyphs.as_slice()) {
        Some([latin, japanese]) => latin.pos.y - japanese.pos.y,
        _ => 0.0,
    }
}

/// Lays out mixed Latin/Japanese text and describes where each glyph's baseline and ascent ended up,
/// to find out why the two scripts do not line up on some platforms.
pub fn report(ctx: &egui::Context, font_used: Option<&str>, size: f32, gap: f32) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "os={} font_used={:?} size={} ppp={} baseline_gap_before_fix={}", std::env::consts::OS, font_used, size, ctx.pixels_per_point(), gap);
    for (name, family) in [("proportional", egui::FontFamily::Proportional), ("monospace", egui::FontFamily::Monospace)] {
        let id = egui::FontId::new(size, family);
        let (row_height, galley) = ctx.fonts_mut(|f| {
            (f.row_height(&id), f.layout_no_wrap("AgxHあ漢ー".to_string(), id.clone(), egui::Color32::WHITE))
        });
        let _ = writeln!(out, "[{name}] row_height={row_height} galley_size={:?}", galley.size());
        for row in &galley.rows {
            for g in &row.glyphs {
                let _ = writeln!(
                    out,
                    "  {:?} baseline_y={:.2} x={:.2} adv={:.2} font_ascent={:.2} font_height={:.2} face_ascent={:.2} face_height={:.2}",
                    g.chr, g.pos.y, g.pos.x, g.advance_width, g.font_ascent, g.font_height, g.font_face_ascent, g.font_face_height
                );
            }
        }
    }
    out
}
