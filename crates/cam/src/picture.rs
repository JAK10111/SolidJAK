//! 28: Bilder vom Teil fürs Einrichteblatt: das Modell von oben, von der Seite und schräg, als
//! kleine PNG-Datei mitten in der Seite, damit das Blatt eine einzige Datei bleibt.

use crate::surface::TriMesh;
use crate::toolpath::P3;

/// Most pixels along the longer side.
const LONG: f64 = 1000.0;
/// Colour of the part, and of its edges.
const PART: [f64; 3] = [150.0, 172.0, 198.0];
const EDGE: [u8; 3] = [38, 50, 66];

/// From where the part is looked at: `right` and `up` on the paper, `eye` towards the viewer.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub right: P3,
    pub up: P3,
    pub eye: P3,
}

/// Von oben, die Vorderkante unten.
pub const TOP: View = View { right: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], eye: [0.0, 0.0, 1.0] };
/// Von rechts: links ist vorne.
pub const SIDE: View = View { right: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], eye: [1.0, 0.0, 0.0] };

/// Schräg von vorne rechts oben.
pub fn corner() -> View {
    let (sa, ca) = 30f64.to_radians().sin_cos();
    let (sb, cb) = 32f64.to_radians().sin_cos();
    View { right: [ca, sa, 0.0], up: [-sa * sb, ca * sb, cb], eye: [sa * cb, -ca * cb, sb] }
}

impl View {
    /// Where `p` is on the paper, mm.
    pub fn at(&self, p: P3) -> [f64; 2] {
        [dot(self.right, p), dot(self.up, p)]
    }
}

/// The part as seen in a [`View`].
#[derive(Clone, Debug)]
pub struct Shot {
    /// The PNG as `data:` address.
    pub address: String,
    /// The paper it covers, mm: lower left corner and size.
    pub min: [f64; 2],
    pub size: [f64; 2],
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The model in `view`. `None`: nothing to see.
pub fn shot(mesh: &TriMesh, view: &View) -> Option<Shot> {
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in mesh.tris.iter().flatten() {
        let q = view.at(*p);
        for i in 0..2 {
            min[i] = min[i].min(q[i]);
            max[i] = max[i].max(q[i]);
        }
    }
    let size = [max[0] - min[0], max[1] - min[1]];
    if !(size[0] > 1e-6 && size[1] > 1e-6 && size[0].is_finite() && size[1].is_finite()) {
        return None;
    }
    let scale = LONG / size[0].max(size[1]);
    let (w, h) = ((size[0] * scale).ceil().max(1.0) as usize, (size[1] * scale).ceil().max(1.0) as usize);
    let mut depth = vec![f64::NEG_INFINITY; w * h];
    let mut face = vec![u32::MAX; w * h];
    let mut light = vec![0.0f64; w * h];
    // Von links oben beleuchtet, wie auf Zeichnungen üblich.
    let lamp = {
        let l: P3 = std::array::from_fn(|k| view.eye[k] + 0.55 * view.up[k] - 0.45 * view.right[k]);
        let n = dot(l, l).sqrt();
        l.map(|c| c / n)
    };
    let known = mesh.faces.len() == mesh.tris.len();
    for (i, t) in mesh.tris.iter().enumerate() {
        let q = t.map(|p| {
            let a = view.at(p);
            [(a[0] - min[0]) * scale, (max[1] - a[1]) * scale, dot(view.eye, p)]
        });
        let area = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]);
        if area.abs() < 1e-9 {
            continue;
        }
        let (u, v): (P3, P3) = (std::array::from_fn(|k| t[1][k] - t[0][k]), std::array::from_fn(|k| t[2][k] - t[0][k]));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        // Ohne Verlass auf die Reihenfolge der Ecken: die Seite, die man sieht.
        let sign = if dot(n, view.eye) < 0.0 { -1.0 } else { 1.0 };
        let shade = 0.45 + 0.6 * (sign * dot(n, lamp) / dot(n, n).sqrt()).max(0.0);
        let span = |k: usize, most: usize| {
            let (a, b) = (q[0][k].min(q[1][k]).min(q[2][k]), q[0][k].max(q[1][k]).max(q[2][k]));
            ((a - 0.5).floor().max(0.0) as usize, ((b + 0.5).ceil().max(0.0) as usize).min(most))
        };
        let ((x0, x1), (y0, y1)) = (span(0, w), span(1, h));
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let edge = |a: P3, b: P3| ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) / area;
                let (c, a, b) = (edge(q[0], q[1]), edge(q[1], q[2]), edge(q[2], q[0]));
                if a < -1e-9 || b < -1e-9 || c < -1e-9 {
                    continue;
                }
                let z = a * q[0][2] + b * q[1][2] + c * q[2][2];
                let at = y * w + x;
                if z > depth[at] {
                    depth[at] = z;
                    face[at] = if known { mesh.faces[i] } else { 0 };
                    light[at] = shade;
                }
            }
        }
    }
    let step = 3.0 / scale;
    // Was tiefer liegt, ist etwas dunkler: von oben sieht man so die Tasche.
    let (far, near) = depth.iter().filter(|d| d.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), d| (a.min(*d), b.max(*d)));
    let deep = |z: f64| if near - far > 1e-6 { 1.0 - 0.35 * (near - z) / (near - far) } else { 1.0 };
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let at = y * w + x;
            if depth[at] == f64::NEG_INFINITY {
                continue;
            }
            // Eine Kante ist, wo die nächste Fläche beginnt oder das Teil aufhört.
            let line = [(1i64, 0i64), (0, 1), (-1, 0), (0, -1)].iter().any(|(dx, dy)| {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    return true;
                }
                let o = ny as usize * w + nx as usize;
                face[o] != face[at] || (depth[o] - depth[at]).abs() > step.max(0.02 * size[0].max(size[1]))
            });
            let px = &mut rgba[at * 4..at * 4 + 4];
            let c = if line { EDGE } else { PART.map(|c| (c * light[at] * deep(depth[at])).clamp(0.0, 255.0) as u8) };
            px[..3].copy_from_slice(&c);
            px[3] = 255;
        }
    }
    Some(Shot { address: format!("data:image/png;base64,{}", base64(&png(&rgba, w, h)?)), min, size: [w as f64 / scale, h as f64 / scale] })
}

fn png(rgba: &[u8], w: usize, h: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(out)
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for k in 0..4 {
            s.push(if k <= c.len() { char::from(LETTERS[(n >> (18 - 6 * k)) as usize & 63]) } else { '=' });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_as_in_the_standard() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }

    /// Ein Keil: von der Seite ein Dreieck, von oben ein Rechteck.
    #[test]
    fn the_part_covers_the_paper_where_it_is() {
        let (a, b, c) = ([0.0, 0.0, 0.0], [0.0, 40.0, 0.0], [0.0, 0.0, 20.0]);
        let far = |p: P3| [60.0, p[1], p[2]];
        let wall = |p: P3, q: P3| [[p, q, far(q)], [p, far(q), far(p)]];
        let mut tris = vec![[a, b, c], [far(a), far(b), far(c)]];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            tris.extend(wall(p, q));
        }
        let mesh = TriMesh::with_faces(tris, vec![0, 1, 2, 2, 3, 3, 4, 4]);
        for (view, size) in [(TOP, [60.0, 40.0]), (SIDE, [40.0, 20.0])] {
            let s = shot(&mesh, &view).unwrap();
            assert_eq!(s.min, [0.0, 0.0]);
            assert!((s.size[0] - size[0]).abs() < 0.1 && (s.size[1] - size[1]).abs() < 0.1, "{:?}", s.size);
            assert!(s.address.starts_with("data:image/png;base64,iVBOR"));
        }
        assert!(shot(&TriMesh::default(), &TOP).is_none());
        let v = corner();
        assert!(dot(v.right, v.up).abs() < 1e-12 && dot(v.up, v.eye).abs() < 1e-12 && dot(v.right, v.eye).abs() < 1e-12);
    }
}
