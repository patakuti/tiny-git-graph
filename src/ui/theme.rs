use eframe::egui::Color32;

/// Lane colors per theme, indexed by `GraphRow` color modulo the length.
const LANE_COLORS_DARK: [Color32; 8] = [
    Color32::from_rgb(0x4f, 0xa8, 0xff),
    Color32::from_rgb(0xe0, 0x6c, 0x75),
    Color32::from_rgb(0x98, 0xc3, 0x79),
    Color32::from_rgb(0xe5, 0xc0, 0x7b),
    Color32::from_rgb(0xc6, 0x78, 0xdd),
    Color32::from_rgb(0x56, 0xb6, 0xc2),
    Color32::from_rgb(0xd1, 0x9a, 0x66),
    Color32::from_rgb(0xbe, 0x50, 0x46),
];

/// Darker, more saturated variants that stay visible on a light background.
const LANE_COLORS_LIGHT: [Color32; 8] = [
    Color32::from_rgb(0x1a, 0x6f, 0xd0),
    Color32::from_rgb(0xc2, 0x30, 0x42),
    Color32::from_rgb(0x2e, 0x8b, 0x3a),
    Color32::from_rgb(0xb0, 0x7a, 0x00),
    Color32::from_rgb(0x8e, 0x3f, 0xb0),
    Color32::from_rgb(0x0f, 0x8a, 0x9a),
    Color32::from_rgb(0xa8, 0x5c, 0x1a),
    Color32::from_rgb(0x9c, 0x2a, 0x20),
];

pub fn lane_color(index: u8, dark: bool) -> Color32 {
    let palette = if dark { &LANE_COLORS_DARK } else { &LANE_COLORS_LIGHT };
    palette[index as usize % palette.len()]
}

pub fn head_row_tint(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgba_premultiplied(0x30, 0x20, 0x08, 0x30)
    } else {
        Color32::from_rgba_premultiplied(0x40, 0x2c, 0x08, 0x40)
    }
}

// Label backgrounds carry white text, so they are dark enough for both themes.
pub const LABEL_HEAD: Color32 = Color32::from_rgb(0xd1, 0x7a, 0x1f);
pub const LABEL_LOCAL: Color32 = Color32::from_rgb(0x3b, 0x8a, 0x4a);
pub const LABEL_REMOTE: Color32 = Color32::from_rgb(0x3a, 0x6e, 0xb5);
pub const LABEL_TAG: Color32 = Color32::from_rgb(0x9a, 0x80, 0x1f);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_cover_all_lane_colors_and_wrap() {
        for dark in [true, false] {
            assert_eq!(lane_color(0, dark), lane_color(8, dark));
            assert_ne!(lane_color(0, dark), lane_color(1, dark));
        }
        assert_ne!(lane_color(0, true), lane_color(0, false));
    }
}
