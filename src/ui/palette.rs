//! 配色（与原 C# 版 Palette 及各处颜色常量一一对应）。

pub type Rgb = (u8, u8, u8);

pub const BG: Rgb = (246, 248, 251);
pub const CARD: Rgb = (255, 255, 255);
pub const BORDER: Rgb = (228, 232, 239);
pub const TEXT: Rgb = (47, 52, 62);
pub const TEXT_SOFT: Rgb = (126, 133, 146);
pub const ACCENT: Rgb = (37, 99, 235);
pub const ACCENT_HOVER: Rgb = (29, 78, 216);
pub const ACCENT_DOWN: Rgb = (30, 64, 175);
pub const GREEN: Rgb = (22, 163, 74);
pub const WARN: Rgb = (190, 42, 42);
pub const NOTE: Rgb = (180, 83, 9);
pub const GRAY_FILL: Rgb = (238, 242, 247);
pub const GRAY_HOVER: Rgb = (230, 235, 242);
pub const GRAY_DOWN: Rgb = (221, 227, 236);
pub const DISABLED: Rgb = (214, 220, 229);
pub const WHITE: Rgb = (255, 255, 255);

pub const DISABLED_TEXT: Rgb = (130, 136, 146);
pub const STOP_BORDER: Rgb = (219, 225, 234);
pub const RECORD_BG: Rgb = (222, 236, 255);

pub const PILL_DOT_ACTIVE: Rgb = (22, 163, 74);
pub const PILL_DOT_INACTIVE: Rgb = (150, 157, 168);
pub const PILL_TEXT_ACTIVE: Rgb = (21, 128, 61);
pub const PILL_TEXT_INACTIVE: Rgb = (104, 112, 126);
pub const PILL_BG_ACTIVE: Rgb = (231, 246, 236);
pub const PILL_BG_INACTIVE: Rgb = (240, 242, 246);

/// GDI COLORREF: 0x00BBGGRR
pub const fn colorref(c: Rgb) -> u32 {
    (c.0 as u32) | ((c.1 as u32) << 8) | ((c.2 as u32) << 16)
}

/// GDI+ ARGB: 0xFFRRGGBB
pub const fn argb(c: Rgb) -> u32 {
    0xFF00_0000 | ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | (c.2 as u32)
}
