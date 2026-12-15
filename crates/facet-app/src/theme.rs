//! Koma's Midnight Ink, from `lanzone-reader/design/tokens.v1.json` (themes.midnightInk, desktop scales).
//! Accent means focus, selection and progress only; surfaces stay matte.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub const CANVAS: Color32 = Color32::from_rgb(0x0E, 0x10, 0x15);
pub const SURFACE: Color32 = Color32::from_rgb(0x17, 0x1A, 0x22);
pub const ELEVATED: Color32 = Color32::from_rgb(0x22, 0x26, 0x33);
pub const SEPARATOR: Color32 = Color32::from_rgb(0x2B, 0x30, 0x40);
pub const ACCENT: Color32 = Color32::from_rgb(0x5A, 0xC8, 0xFA);
pub const FRESH: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
pub const WARNING: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
pub const TEXT: Color32 = Color32::from_rgb(0xF5, 0xF6, 0xFA);
pub const TEXT_2: Color32 = Color32::from_rgb(0x9B, 0xA3, 0xB4);
pub const TRACK: Color32 = Color32::from_rgb(0x2F, 0x35, 0x45);

/// A stroke with an explicit f32 width.
pub fn line(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

/// accentSoft: rgba(90, 200, 250, 0.16)
pub fn accent_soft() -> Color32 {
    ACCENT.gamma_multiply(0.16)
}
/// accentBorder: rgba(90, 200, 250, 0.35)
pub fn accent_border() -> Color32 {
    ACCENT.gamma_multiply(0.35)
}
/// A quiet tint of a status colour for banner backgrounds.
pub fn tint(c: Color32) -> Color32 {
    c.gamma_multiply(0.14)
}

// tokens: radii.desktop, spacing.desktop
pub const R_CONTROL: u8 = 8;
pub const R_CARD: u8 = 10;
pub const SP_MD: f32 = 12.0;
pub const SP_LG: f32 = 16.0;
pub const SP_XL: f32 = 24.0;

/// Smallest side of anything tappable (pen and finger).
pub const TARGET: f32 = 44.0;

pub const SIZE_DISPLAY: f32 = 24.0;
pub const SIZE_SECTION: f32 = 18.0;
pub const SIZE_BODY: f32 = 16.0;
pub const SIZE_META: f32 = 13.0;

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Heading, FontId::new(SIZE_DISPLAY, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(SIZE_BODY, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(SIZE_BODY, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(SIZE_META, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace)),
    ]
    .into();
    let sp = &mut style.spacing;
    sp.interact_size = egui::vec2(TARGET, TARGET);
    sp.button_padding = egui::vec2(SP_LG, 10.0);
    sp.item_spacing = egui::vec2(SP_MD, SP_MD);
    sp.slider_width = 340.0;
    sp.slider_rail_height = 10.0;
    sp.icon_width = 26.0;
    sp.scroll.floating = false;
    sp.scroll.bar_width = 12.0;
    sp.scroll.foreground_color = false;

    let mut v = egui::Visuals::dark();
    v.panel_fill = CANVAS;
    v.window_fill = SURFACE;
    v.extreme_bg_color = CANVAS;
    v.faint_bg_color = SURFACE;
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARNING;
    v.error_fg_color = DANGER;
    v.selection.bg_fill = accent_soft();
    v.selection.stroke = line(1.0, ACCENT);
    let r = CornerRadius::same(R_CONTROL);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = line(1.0, SEPARATOR);
    w.noninteractive.fg_stroke = line(1.0, TEXT);
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = TRACK;
    w.inactive.weak_bg_fill = ELEVATED;
    w.inactive.bg_stroke = line(1.0, SEPARATOR);
    w.inactive.fg_stroke = line(1.5, TEXT);
    w.inactive.corner_radius = r;
    // Hover exists for mouse users only; nothing depends on it.
    w.hovered.bg_fill = TRACK;
    w.hovered.weak_bg_fill = SEPARATOR;
    w.hovered.bg_stroke = line(1.0, accent_border());
    w.hovered.fg_stroke = line(1.5, TEXT);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = TRACK;
    w.active.weak_bg_fill = TRACK;
    w.active.bg_stroke = line(1.5, ACCENT);
    w.active.fg_stroke = line(1.5, TEXT);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;
    w.open = w.active;
    style.visuals = v;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midnight_ink_canvas_and_quiet_sky_accent() {
        assert_eq!(CANVAS, Color32::from_rgb(0x0E, 0x10, 0x15));
        assert_eq!(ACCENT, Color32::from_rgb(0x5A, 0xC8, 0xFA));
    }

    #[test]
    fn no_banned_hex_anywhere_in_the_app_sources() {
        // The four banned terracotta values, split so this file does not contain them either.
        let banned = [["8F", "3B", "26"], ["73", "30", "1F"], ["BF", "45", "20"], ["F0", "8A", "59"]];
        // Every source file, including the ones in sub-directories (src/ui/).
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut files = 0;
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                files += 1;
                let text = std::fs::read_to_string(&path).unwrap().to_uppercase().replace("0X", "").replace([',', ' ', '_'], "");
                for b in &banned {
                    assert!(!text.contains(&b.concat()), "banned colour {} in {}", b.concat(), path.display());
                }
            }
        }
        assert!(files >= 12, "the walk found the sources ({files} files)");
        let palette = [CANVAS, SURFACE, ELEVATED, SEPARATOR, ACCENT, FRESH, WARNING, DANGER, TEXT, TEXT_2, TRACK];
        for c in palette {
            let hex = format!("{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
            assert!(!banned.iter().any(|b| b.concat() == hex));
        }
    }
}
