//! The pen picture on the Pen page: a Blender render (`art/render_pen_hero.py`, packed by `art/pack_hero.py`),
//! one mask and one soft glow per part so the page can light a part in the theme's accent, and where each part
//! sits in the picture.

use eframe::egui::{self, pos2, ColorImage, Pos2, Rect, TextureHandle, TextureOptions};

include!("../assets/hero/hero.rs");

static BASE: &[u8] = include_bytes!("../assets/hero/base.png");
/// (mask, glow) per part, in `pen::Hotspot::ALL` order.
static PARTS: [(&[u8], &[u8]); 4] = [
    (include_bytes!("../assets/hero/tip.png"), include_bytes!("../assets/hero/tip-glow.png")),
    (include_bytes!("../assets/hero/side.png"), include_bytes!("../assets/hero/side-glow.png")),
    (include_bytes!("../assets/hero/eraser.png"), include_bytes!("../assets/hero/eraser-glow.png")),
    (include_bytes!("../assets/hero/top.png"), include_bytes!("../assets/hero/top-glow.png")),
];

#[derive(Clone)]
pub struct Hero {
    pub base: TextureHandle,
    pub parts: [(TextureHandle, TextureHandle); 4],
}

fn colour(bytes: &[u8]) -> ColorImage {
    let img = image::load_from_memory(bytes).expect("embedded pen picture decodes").to_rgba8();
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

/// A mask as white with the mask as alpha, so drawing it with a tint paints that colour where the part is.
fn mask(bytes: &[u8]) -> ColorImage {
    let img = image::load_from_memory(bytes).expect("embedded pen mask decodes").to_luma8();
    let rgba: Vec<u8> = img.as_raw().iter().flat_map(|a| [*a, *a, *a, *a]).collect();
    ColorImage::from_rgba_premultiplied([img.width() as usize, img.height() as usize], &rgba)
}

/// The textures, decoded once and kept by the egui context.
pub fn get(ctx: &egui::Context) -> Hero {
    let id = egui::Id::new("facet-hero-textures");
    if let Some(h) = ctx.data(|d| d.get_temp::<Hero>(id)) {
        return h;
    }
    let tex = |name: &str, image: ColorImage| ctx.load_texture(name, image, TextureOptions::LINEAR);
    let hero = Hero { base: tex("pen", colour(BASE)), parts: PARTS.map(|(m, g)| (tex("pen-part", mask(m)), tex("pen-glow", mask(g)))) };
    ctx.data_mut(|d| d.insert_temp(id, hero.clone()));
    hero
}

/// The largest rectangle of the picture's shape that fits `room`, centred in it.
pub fn fit(room: Rect) -> Rect {
    let w = room.width().min(room.height() * ASPECT).max(1.0);
    Rect::from_center_size(room.center(), egui::vec2(w, w / ASPECT))
}

/// Where part `i` is pointed at, in a picture drawn at `rect`.
pub fn anchor(rect: Rect, i: usize) -> Pos2 {
    pos2(rect.left() + ANCHORS[i][0] * rect.width(), rect.top() + ANCHORS[i][1] * rect.height())
}

/// The area part `i` covers, in a picture drawn at `rect`.
pub fn part_box(rect: Rect, i: usize) -> Rect {
    let [x0, y0, x1, y1] = BOXES[i];
    Rect::from_min_max(pos2(rect.left() + x0 * rect.width(), rect.top() + y0 * rect.height()), pos2(rect.left() + x1 * rect.width(), rect.top() + y1 * rect.height()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_and_its_masks_are_one_size_and_every_part_is_inside_it() {
        let base = colour(BASE);
        assert!((base.size[0] as f32 / base.size[1] as f32 - ASPECT).abs() < 0.01);
        for (i, (m, g)) in PARTS.iter().enumerate() {
            assert_eq!(mask(m).size, base.size, "mask {i}");
            assert_eq!(mask(g).size, base.size, "glow {i}");
            let [x, y] = ANCHORS[i];
            let [x0, y0, x1, y1] = BOXES[i];
            assert!(x0 < x1 && y0 < y1 && x0 >= 0.0 && y1 <= 1.0);
            assert!((x0 - 0.02..=x1 + 0.02).contains(&x) && (y0 - 0.02..=y1 + 0.02).contains(&y), "anchor {i} sits on its part");
        }
    }

    #[test]
    fn the_picture_fits_any_room_without_stretching() {
        for (w, h) in [(1000.0, 200.0), (300.0, 900.0), (640.0, 210.0)] {
            let room = Rect::from_min_size(pos2(10.0, 20.0), egui::vec2(w, h));
            let r = fit(room);
            assert!(room.expand(0.01).contains_rect(r));
            assert!((r.width() / r.height() - ASPECT).abs() < 0.01);
        }
        let r = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1000.0, 1000.0 / ASPECT));
        assert!(part_box(r, 0).contains(anchor(r, 0)));
    }
}
