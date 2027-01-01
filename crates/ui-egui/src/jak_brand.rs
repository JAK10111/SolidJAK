//! Solid JAK's mark: JAK's cut-out picture (cube and face), drawn in the app bar, on the
//! starting page and in About. Kept as raw 256 × 256 RGBA (`assets/solidjak/mark_256.rgba`) and
//! uploaded once per size (32, 64, 128 or 256 px, averaged down on the CPU so small marks stay
//! sharp without mipmaps).

use egui::{Color32, Pos2, Rect, Vec2, pos2};

const SIDE: usize = 256;
const MARK: &[u8] = include_bytes!("../../../assets/solidjak/mark_256.rgba");

/// The picture averaged down to `side` (a divisor of 256), straight RGBA.
fn scaled(side: usize) -> Option<Vec<u8>> {
    if MARK.len() != SIDE * SIDE * 4 || side == 0 || !SIDE.is_multiple_of(side) {
        return None;
    }
    let k = SIDE / side;
    let mut out = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0u32; 4];
            for sy in y * k..(y + 1) * k {
                for sx in x * k..(x + 1) * k {
                    let i = (sy * SIDE + sx) * 4;
                    let p = MARK.get(i..i + 4)?;
                    let a = u32::from(p[3]);
                    for c in 0..3 {
                        sum[c] += u32::from(p[c]) * a;
                    }
                    sum[3] += a;
                }
            }
            let n = (k * k) as u32;
            let un = |c: u32| if sum[3] > 0 { (c / sum[3]).min(255) as u8 } else { 0 };
            out.extend_from_slice(&[un(sum[0]), un(sum[1]), un(sum[2]), (sum[3] / n).min(255) as u8]);
        }
    }
    Some(out)
}

/// The mark's texture for drawing `pixels` physical pixels wide.
pub fn texture(ctx: &egui::Context, pixels: f32) -> Option<egui::TextureHandle> {
    let side = [32usize, 64, 128, 256].into_iter().find(|s| *s as f32 >= pixels).unwrap_or(SIDE);
    let id = egui::Id::unique("solidjak_mark").with(side);
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([side, side], &scaled(side)?);
    let t = ctx.load_texture(format!("solidjak_mark_{side}"), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    Some(t)
}

/// Draws the mark `size` points tall, centred on `center`.
pub fn paint(painter: &egui::Painter, center: Pos2, size: f32) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    if let Some(t) = texture(painter.ctx(), size * painter.ctx().pixels_per_point()) {
        painter.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}

/// The mark as a widget, `size` points square.
pub fn image(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint(ui.painter(), rect.center(), size);
    response
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mark_scales_to_every_size_with_a_transparent_background() {
        for side in [32, 64, 128, 256] {
            let px = super::scaled(side).expect("mark data");
            assert_eq!(px.len(), side * side * 4);
            assert_eq!(px[3], 0, "transparent corner at {side}");
            assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] > 250 && p[2].saturating_sub(p[0]) > 60), "blue cube at {side}");
        }
        assert!(super::scaled(3).is_none());
    }
}
