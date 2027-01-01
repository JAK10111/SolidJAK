//! Solid JAK's app icon (JAK's dark cube-and-face picture with the blue glow, on a rounded
//! square), shared by the desktop window and the CLI's icon export. The picture is kept as raw
//! 512 × 512 RGBA (`solidjak_icon_512.rgba`, made from `assets/solidjak/app_icon_512.png`) and
//! scaled to the size asked for by averaging (smaller) or bilinear filtering (larger).

/// Side of the stored picture, pixels.
const SIDE: usize = 512;
/// The stored picture, straight (not premultiplied) RGBA, row by row from the top.
const ICON: &[u8] = include_bytes!("solidjak_icon_512.rgba");

/// The icon at `size` × `size` pixels, straight RGBA.
pub fn rgba(size: usize) -> Result<Vec<u8>, String> {
    if !(1..=2048).contains(&size) {
        return Err("icon size must be 1..=2048".into());
    }
    if ICON.len() != SIDE * SIDE * 4 {
        return Err("icon data is damaged".into());
    }
    let px = |x: usize, y: usize| -> [f32; 4] {
        let i = (y.min(SIDE - 1) * SIDE + x.min(SIDE - 1)) * 4;
        match ICON.get(i..i + 4) {
            // Premultiplied while averaging, so transparent pixels don't darken the edge.
            Some(&[r, g, b, a]) => {
                let a = f32::from(a) / 255.0;
                [f32::from(r) * a, f32::from(g) * a, f32::from(b) * a, a]
            }
            _ => [0.0; 4],
        }
    };
    let mut out = Vec::with_capacity(size * size * 4);
    let scale = SIDE as f32 / size as f32;
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.0f32; 4];
            if scale >= 1.0 {
                // Average the source pixels this pixel covers.
                let (x0, x1) = ((x as f32 * scale) as usize, (((x + 1) as f32 * scale).ceil() as usize).max(1));
                let (y0, y1) = ((y as f32 * scale) as usize, (((y + 1) as f32 * scale).ceil() as usize).max(1));
                let mut n = 0.0;
                for sy in y0..y1.min(SIDE) {
                    for sx in x0..x1.min(SIDE) {
                        let p = px(sx, sy);
                        for k in 0..4 {
                            sum[k] += p[k];
                        }
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    for v in &mut sum {
                        *v /= n;
                    }
                }
            } else {
                // Bilinear between the four nearest source pixels.
                let fx = ((x as f32 + 0.5) * scale - 0.5).max(0.0);
                let fy = ((y as f32 + 0.5) * scale - 0.5).max(0.0);
                let (ix, iy) = (fx as usize, fy as usize);
                let (tx, ty) = (fx - ix as f32, fy - iy as f32);
                for (sx, sy, w) in [(ix, iy, (1.0 - tx) * (1.0 - ty)), (ix + 1, iy, tx * (1.0 - ty)), (ix, iy + 1, (1.0 - tx) * ty), (ix + 1, iy + 1, tx * ty)] {
                    let p = px(sx, sy);
                    for k in 0..4 {
                        sum[k] += p[k] * w;
                    }
                }
            }
            let a = sum[3];
            let un = |c: f32| if a > 0.0 { (c / a).round().clamp(0.0, 255.0) as u8 } else { 0 };
            out.extend_from_slice(&[un(sum[0]), un(sum[1]), un(sum[2]), (a * 255.0).round().clamp(0.0, 255.0) as u8]);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_has_transparent_corners_and_its_blue_at_window_and_package_sizes() {
        for size in [16, 24, 32, 48, 64, 128, 256, 512, 1024] {
            let pixels = super::rgba(size).expect("valid size");
            assert_eq!(pixels.len(), size * size * 4);
            let all = pixels.as_chunks::<4>().0;
            assert_eq!(all[0][3], 0, "rounded corner at {size}");
            assert!(all.iter().any(|p| p[3] == 255 && p[2] > p[0] + 60), "blue at {size}");
        }
        assert!(super::rgba(0).is_err());
        assert!(super::rgba(2049).is_err());
    }
}
