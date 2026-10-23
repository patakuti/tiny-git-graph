use eframe::egui::Color32;

/// Lane colors, indexed by `GraphRow` color modulo the length.
const LANE_COLORS: [Color32; 8] = [
    Color32::from_rgb(0x4f, 0xa8, 0xff),
    Color32::from_rgb(0xe0, 0x6c, 0x75),
    Color32::from_rgb(0x98, 0xc3, 0x79),
    Color32::from_rgb(0xe5, 0xc0, 0x7b),
    Color32::from_rgb(0xc6, 0x78, 0xdd),
    Color32::from_rgb(0x56, 0xb6, 0xc2),
    Color32::from_rgb(0xd1, 0x9a, 0x66),
    Color32::from_rgb(0xbe, 0x50, 0x46),
];

pub fn lane_color(index: u8) -> Color32 {
    LANE_COLORS[index as usize % LANE_COLORS.len()]
}

pub const LABEL_HEAD: Color32 = Color32::from_rgb(0xd1, 0x7a, 0x1f);
pub const LABEL_LOCAL: Color32 = Color32::from_rgb(0x3b, 0x8a, 0x4a);
pub const LABEL_REMOTE: Color32 = Color32::from_rgb(0x3a, 0x6e, 0xb5);
pub const LABEL_TAG: Color32 = Color32::from_rgb(0x9a, 0x80, 0x1f);
pub const HEAD_ROW_TINT: Color32 = Color32::from_rgba_premultiplied(0x30, 0x20, 0x08, 0x30);
