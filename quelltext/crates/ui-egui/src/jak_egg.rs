//! 26 (JAK): das Easter Egg. Siebenmal auf das Logo in „Über Solid JAK“ klicken: der blaue
//! Würfel zerspringt, setzt sich wieder zusammen, die Figur zwinkert, ein Fenster fragt nach dem
//! Passwort und zeigt dann ein Bild. Nur Zeichnen und Lesen eigener Dateien: Modell, Bahnen und
//! G-Code kommen hier nicht vor, und ohne die sieben Klicks passiert nichts.
//!
//! 31: Im Programm steckt kein Bild. Nur wer eines im eigenen Datenordner liegen hat
//! (`solidjak/bild.bin`, AES-256-GCM, Schlüssel mit Argon2id aus dem Passwort), wird nach dem
//! Film nach dem Passwort gefragt; bei allen anderen endet er mit dem Zwinkern.
//!
//! Alle Maße im 1024er-Raster des Programmsymbols, wie im freigegebenen Entwurf.

use egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, TextureHandle, pos2, vec2};

use crate::ui_kit;

const FULL: &[u8] = include_bytes!("../../../assets/solidjak/egg/full.webp");
const FACE: &[u8] = include_bytes!("../../../assets/solidjak/egg/face.webp");
const HALO: &[u8] = include_bytes!("../../../assets/solidjak/egg/halo.webp");
const CUBE: &[u8] = include_bytes!("../../../assets/solidjak/egg/cube.webp");
const CRACKS: &[u8] = include_bytes!("../../../assets/solidjak/egg/cracks.webp");

const CLICKS: u32 = 7;

/// Ablauf nach dem letzten Klick (ms).
const HOLD: f32 = 380.0;
const BURST: f32 = 1150.0;
const DRIFT: f32 = 1750.0;
const BACK: f32 = 3000.0;
const ZOOM: f32 = 3900.0;
const WINK: f32 = 4250.0;
const OPEN: f32 = 5000.0;
const OUT: f32 = 5700.0;
const END: f32 = 6200.0;

struct Shard {
    at: [f32; 2],
    fly: [f32; 2],
    turn: f32,
    grow: f32,
    late: f32,
    far: f32,
    cell: &'static [[f32; 2]],
}

/// Die Splitter: Mitte, Flug (x, y), Drehung, Größe, Verzögerung, Abstand vom Treffer, Umriss.
#[rustfmt::skip]
const SHARDS: &[Shard] = &[
    Shard { at: [448.629, 520.19], fly: [-225.922, 127.535], turn: -2.037, grow: 0.852, late: 0.026, far: 173.853, cell: &[[445.645, 557.417], [433.081, 562.143], [426.994, 509.484], [452.91, 478.35], [478.336, 465.401], [505.715, 491.785]] },
    Shard { at: [276.604, 689.081], fly: [-102.23, 159.282], turn: -2.158, grow: 1.204, late: 0.303, far: 260.135, cell: &[[245.347, 900.0], [110.0, 900.0], [110.0, 782.041], [171.043, 710.379], [257.74, 654.144], [312.058, 688.306], [300.522, 805.775]] },
    Shard { at: [429.341, 599.654], fly: [-131.834, 132.415], turn: -1.31, grow: 1.256, late: 0.078, far: 213.335, cell: &[[381.209, 678.024], [392.201, 611.173], [433.081, 562.143], [445.645, 557.417], [446.372, 617.072]] },
    Shard { at: [486.206, 296.344], fly: [-212.628, -197.176], turn: -0.341, grow: 1.255, late: 0.248, far: 229.209, cell: &[[590.0, 198.652], [590.0, 261.299], [510.695, 345.464], [453.52, 327.386], [486.513, 230.263]] },
    Shard { at: [295.92, 655.084], fly: [-109.434, 217.636], turn: -1.931, grow: 0.923, late: 0.258, far: 225.121, cell: &[[312.058, 688.306], [257.74, 654.144], [302.615, 610.562], [334.811, 611.294]] },
    Shard { at: [435.16, 151.493], fly: [-143.414, -375.468], turn: 1.872, grow: 1.132, late: 0.039, far: 309.571, cell: &[[365.396, 80.0], [509.088, 80.0], [466.236, 187.769], [393.357, 185.375]] },
    Shard { at: [429.081, 470.28], fly: [-186.295, 25.659], turn: -1.45, grow: 0.809, late: 0.087, far: 135.22, cell: &[[452.91, 478.35], [426.994, 509.484], [397.901, 522.672], [409.414, 432.429], [438.783, 419.671]] },
    Shard { at: [187.82, 505.053], fly: [-356.761, 130.982], turn: -0.085, grow: 1.495, late: 0.024, far: 134.972, cell: &[[110.0, 672.27], [110.0, 536.655], [191.624, 449.774], [235.897, 479.57]] },
    Shard { at: [411.814, 554.623], fly: [-156.962, 154.251], turn: -2.182, grow: 0.755, late: 0.132, far: 167.432, cell: &[[426.994, 509.484], [433.081, 562.143], [392.201, 611.173], [366.22, 576.637], [372.53, 558.103], [397.901, 522.672]] },
    Shard { at: [295.066, 368.247], fly: [-108.978, -236.098], turn: 1.866, grow: 1.333, late: 0.244, far: 61.949, cell: &[[281.578, 324.87], [290.748, 320.503], [322.012, 381.763], [267.818, 420.735], [261.459, 350.037]] },
    Shard { at: [200.606, 339.182], fly: [-318.069, -219.19], turn: 2.035, grow: 1.351, late: 0.212, far: 134.636, cell: &[[110.0, 80.0], [228.258, 80.0], [230.789, 365.08], [218.616, 380.051], [110.0, 383.746]] },
    Shard { at: [319.242, 337.053], fly: [-120.657, -326.57], turn: -0.409, grow: 1.123, late: 0.158, far: 94.918, cell: &[[343.811, 375.19], [322.012, 381.763], [290.748, 320.503], [329.68, 287.764], [362.649, 285.735], [353.422, 358.281]] },
    Shard { at: [448.587, 785.946], fly: [-160.763, 229.189], turn: 0.727, grow: 1.225, late: 0.233, far: 385.715, cell: &[[590.0, 588.026], [590.0, 658.034], [445.729, 825.963], [426.293, 787.185], [461.292, 705.667]] },
    Shard { at: [376.071, 501.777], fly: [-216.769, 203.601], turn: 2.148, grow: 1.079, late: 0.156, far: 104.588, cell: &[[329.505, 503.064], [341.266, 467.233], [401.678, 427.846], [409.414, 432.429], [397.901, 522.672], [372.53, 558.103]] },
    Shard { at: [316.221, 258.571], fly: [-150.107, -407.822], turn: -0.626, grow: 0.809, late: 0.11, far: 172.194, cell: &[[313.895, 80.0], [364.308, 80.0], [329.68, 287.764], [290.748, 320.503], [281.578, 324.87]] },
    Shard { at: [525.857, 152.257], fly: [-197.074, -315.109], turn: 1.048, grow: 1.466, late: 0.252, far: 357.984, cell: &[[509.088, 80.0], [590.0, 80.0], [590.0, 198.652], [486.513, 230.263], [462.536, 214.846], [466.236, 187.769]] },
    Shard { at: [420.701, 821.748], fly: [-115.864, 170.066], turn: 1.313, grow: 0.828, late: 0.293, far: 409.921, cell: &[[408.501, 900.0], [329.112, 900.0], [426.293, 787.185], [445.729, 825.963]] },
    Shard { at: [356.388, 237.474], fly: [-149.792, -364.504], turn: 0.93, grow: 1.152, late: 0.142, far: 200.614, cell: &[[364.308, 80.0], [365.396, 80.0], [393.357, 185.375], [369.156, 276.144], [362.649, 285.735], [329.68, 287.764]] },
    Shard { at: [291.716, 436.442], fly: [-378.798, 176.376], turn: 1.644, grow: 0.953, late: 0.22, far: 10.494, cell: &[[333.848, 452.059], [259.292, 491.404], [241.524, 475.881], [267.818, 420.735], [322.012, 381.763], [343.811, 375.19]] },
    Shard { at: [278.006, 519.378], fly: [-164.031, 217.406], turn: -1.375, grow: 1.192, late: 0.074, far: 92.045, cell: &[[239.413, 593.943], [259.292, 491.404], [333.848, 452.059], [341.266, 467.233], [329.505, 503.064], [319.982, 518.431]] },
    Shard { at: [399.039, 289.588], fly: [-198.071, -332.401], turn: -0.713, grow: 1.262, late: 0.281, far: 171.826, cell: &[[353.422, 358.281], [362.649, 285.735], [369.156, 276.144], [456.035, 222.682], [403.151, 328.884]] },
    Shard { at: [352.128, 640.526], fly: [-114.614, 155.716], turn: 1.852, grow: 0.751, late: 0.042, far: 216.884, cell: &[[392.201, 611.173], [381.209, 678.024], [348.271, 748.532], [300.522, 805.775], [312.058, 688.306], [334.811, 611.294], [366.22, 576.637]] },
    Shard { at: [439.54, 303.363], fly: [-144.919, -213.223], turn: 0.849, grow: 1.423, late: 0.055, far: 188.436, cell: &[[486.513, 230.263], [453.52, 327.386], [425.007, 356.006], [403.151, 328.884], [456.035, 222.682], [462.536, 214.846]] },
    Shard { at: [387.35, 379.953], fly: [-200.701, -149.77], turn: 0.879, grow: 0.881, late: 0.037, far: 100.671, cell: &[[401.678, 427.846], [341.266, 467.233], [333.848, 452.059], [343.811, 375.19], [353.422, 358.281], [403.151, 328.884], [425.007, 356.006]] },
    Shard { at: [168.424, 423.239], fly: [-369.626, -55.575], turn: 1.372, grow: 1.194, late: 0.24, far: 131.75, cell: &[[191.624, 449.774], [110.0, 536.655], [110.0, 383.746], [218.616, 380.051]] },
    Shard { at: [406.917, 221.075], fly: [-130.862, -221.645], turn: 0.945, grow: 1.466, late: 0.175, far: 234.693, cell: &[[369.156, 276.144], [393.357, 185.375], [466.236, 187.769], [462.536, 214.846], [456.035, 222.682]] },
    Shard { at: [331.556, 566.545], fly: [-148.852, 248.247], turn: 0.891, grow: 1.3, late: 0.191, far: 140.144, cell: &[[334.811, 611.294], [302.615, 610.562], [319.982, 518.431], [329.505, 503.064], [372.53, 558.103], [366.22, 576.637]] },
    Shard { at: [224.842, 544.596], fly: [-186.401, 125.987], turn: 0.498, grow: 0.919, late: 0.186, far: 137.044, cell: &[[171.043, 710.379], [110.0, 782.041], [110.0, 672.27], [235.897, 479.57], [241.524, 475.881], [259.292, 491.404], [239.413, 593.943]] },
    Shard { at: [436.302, 659.84], fly: [-132.244, 156.589], turn: 0.528, grow: 1.222, late: 0.26, far: 267.216, cell: &[[590.0, 582.344], [590.0, 588.026], [461.292, 705.667], [348.271, 748.532], [381.209, 678.024], [446.372, 617.072]] },
    Shard { at: [463.9, 433.093], fly: [-209.743, -35.73], turn: -1.968, grow: 1.268, late: 0.13, far: 163.93, cell: &[[478.336, 465.401], [452.91, 478.35], [438.783, 419.671], [509.954, 346.703]] },
    Shard { at: [514.353, 416.691], fly: [-231.53, -60.852], turn: 1.341, grow: 0.828, late: 0.294, far: 214.765, cell: &[[590.0, 261.299], [590.0, 477.278], [505.715, 491.785], [478.336, 465.401], [509.954, 346.703], [510.695, 345.464]] },
    Shard { at: [235.942, 421.761], fly: [-392.373, -75.518], turn: -0.33, grow: 1.4, late: 0.253, far: 64.586, cell: &[[261.459, 350.037], [267.818, 420.735], [241.524, 475.881], [235.897, 479.57], [191.624, 449.774], [218.616, 380.051], [230.789, 365.08]] },
    Shard { at: [286.118, 588.563], fly: [-161.345, 282.33], turn: 1.576, grow: 0.893, late: 0.23, far: 159.17, cell: &[[302.615, 610.562], [257.74, 654.144], [171.043, 710.379], [239.413, 593.943], [319.982, 518.431]] },
    Shard { at: [451.004, 367.967], fly: [-152.06, -119.547], turn: 1.974, grow: 1.466, late: 0.018, far: 163.249, cell: &[[438.783, 419.671], [409.414, 432.429], [401.678, 427.846], [425.007, 356.006], [453.52, 327.386], [510.695, 345.464], [509.954, 346.703]] },
    Shard { at: [406.935, 781.587], fly: [-114.521, 145.462], turn: 1.939, grow: 1.402, late: 0.306, far: 367.49, cell: &[[329.112, 900.0], [245.347, 900.0], [300.522, 805.775], [348.271, 748.532], [461.292, 705.667], [426.293, 787.185]] },
    Shard { at: [466.703, 838.239], fly: [-121.353, 176.421], turn: -2.069, grow: 1.102, late: 0.179, far: 440.964, cell: &[[590.0, 658.034], [590.0, 900.0], [408.501, 900.0], [445.729, 825.963]] },
    Shard { at: [260.089, 291.5], fly: [-153.907, -238.659], turn: -0.084, grow: 0.92, late: 0.018, far: 144.135, cell: &[[228.258, 80.0], [313.895, 80.0], [281.578, 324.87], [261.459, 350.037], [230.789, 365.08]] },
    Shard { at: [462.651, 572.803], fly: [-132.541, 83.611], turn: 0.569, grow: 1.101, late: 0.259, far: 216.444, cell: &[[590.0, 477.278], [590.0, 582.344], [446.372, 617.072], [445.645, 557.417], [505.715, 491.785]] },
];

/// Oberes Lid offen und geschlossen.
const LID_OPEN: [[f32; 2]; 7] = [[608.0, 408.0], [618.0, 402.5], [632.0, 399.5], [650.0, 399.5], [665.0, 403.0], [680.0, 411.0], [691.0, 421.0]];
const LID_SHUT: [[f32; 2]; 7] = [[608.0, 409.0], [620.0, 411.5], [634.0, 415.0], [648.0, 418.0], [662.0, 419.0], [678.0, 419.5], [691.0, 424.0]];

/// Was gerade zu sehen ist.
#[derive(Default)]
enum Step {
    /// Logo, noch keine sieben Klicks oder der Film läuft.
    #[default]
    Logo,
    /// Das Passwortfenster.
    Ask {
        text: String,
        wrong: Option<f64>,
        fresh: bool,
    },
    Picture(TextureHandle),
}

/// Zustand, solange „Über Solid JAK“ offen ist.
#[derive(Default)]
pub struct Egg {
    clicks: u32,
    /// Zeit des letzten Klicks (s).
    clicked: f64,
    step: Step,
    logo: Option<TextureHandle>,
    layers: Option<[TextureHandle; 4]>,
    /// Das verschlüsselte Bild, beim siebten Klick gelesen.
    picture: Option<Vec<u8>>,
}

impl std::fmt::Debug for Egg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Egg").field("clicks", &self.clicks).finish_non_exhaustive()
    }
}

fn clamp(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn seg(t: f32, a: f32, b: f32) -> f32 {
    clamp((t - a) / (b - a))
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

fn ease(x: f32) -> f32 {
    if x < 0.5 { 4.0 * x * x * x } else { 1.0 - (2.0 - 2.0 * x).powi(3) / 2.0 }
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

fn alpha(k: f32) -> Color32 {
    Color32::from_white_alpha((clamp(k) * 255.0).round() as u8)
}

fn load(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let i = image::load_from_memory(bytes).map_err(|e| log::warn!("Bild {name} nicht lesbar: {e}")).ok()?.to_rgba8();
    let image = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw());
    Some(ctx.load_texture(format!("solidjak_egg_{name}"), image, egui::TextureOptions::LINEAR))
}

/// Größte Bilddatei, die gelesen wird.
const MOST: u64 = 20 * 1024 * 1024;

/// Das verschlüsselte Bild dieses Rechners, wenn es eins gibt.
fn picture() -> Option<Vec<u8>> {
    let file = solidcraft_engine::recovery::data_dir()?.join("solidjak").join("bild.bin");
    std::fs::metadata(&file).ok().filter(|m| m.is_file() && m.len() <= MOST)?;
    std::fs::read(file).ok()
}

/// Das Bild, wenn das Passwort stimmt.
fn unlock(picture: &[u8], password: &str) -> Option<Vec<u8>> {
    use aes_gcm::aead::{Aead as _, KeyInit as _, Payload};
    let (salt, rest) = picture.split_at_checked(16)?;
    let (nonce, data) = rest.split_at_checked(12)?;
    let mut key = [0u8; 32];
    let params = argon2::Params::new(64 * 1024, 3, 1, Some(32)).ok()?;
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(password.trim().as_bytes(), salt, &mut key)
        .ok()?;
    let nonce: [u8; 12] = nonce.try_into().ok()?;
    aes_gcm::Aes256Gcm::new_from_slice(&key).ok()?.decrypt(&nonce.into(), Payload { msg: data, aad: b"SolidJAK" }).ok()
}

/// Vom Raster des Logos auf den Bildschirm.
#[derive(Clone, Copy)]
struct View {
    origin: Pos2,
    k: f32,
}

impl View {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.k
    }
}

/// Wo eine Stelle des Rasters in den Bildern liegt (1040 Punkte, 4 Rand).
fn uv(x: f32, y: f32) -> Pos2 {
    pos2((x + 4.0) / 1040.0, (y + 4.0) / 1040.0)
}

fn whole(p: &egui::Painter, t: &TextureHandle, v: View, k: f32) {
    if k > 0.0 {
        p.image(t.id(), Rect::from_two_pos(v.at(-4.0, -4.0), v.at(1036.0, 1036.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), alpha(k));
    }
}

impl Egg {
    /// Das Logo im Fenster „Über Solid JAK“, `side` Punkte groß auf einer schwarzen Fläche so breit wie
    /// das Fenster.
    pub fn logo(&mut self, ui: &mut egui::Ui, side: f32) {
        let (stage, _) = ui.allocate_exact_size(vec2(ui.available_width().max(side), side), egui::Sense::hover());
        let rect = Rect::from_center_size(stage.center(), vec2(side, side));
        let r = ui.interact(rect, ui.scope_id().with("jak_logo"), egui::Sense::click());
        crate::scenario::publish_target("about:logo", rect);
        let now = ui.input(|i| i.time);
        if self.logo.is_none() {
            self.logo = load(ui.ctx(), "full", FULL);
        }
        if r.clicked() && self.clicks < CLICKS && matches!(self.step, Step::Logo) {
            if self.layers.is_none() {
                let l = |n, b| load(ui.ctx(), n, b);
                self.layers = l("face", FACE).zip(l("halo", HALO)).zip(l("cube", CUBE).zip(l("cracks", CRACKS))).map(|((a, b), (c, d))| [a, b, c, d]);
            }
            self.clicks += 1;
            if self.clicks == CLICKS {
                self.picture = picture();
            }
            self.clicked = now;
        }
        let since = ((now - self.clicked) * 1000.0) as f32;
        let film = self.clicks >= CLICKS;
        if film && since > END && matches!(self.step, Step::Logo) {
            if self.picture.is_some() {
                self.step = Step::Ask { text: String::new(), wrong: None, fresh: true };
            } else {
                self.clicks = 0;
            }
        }
        if self.clicks > 0 && since < if film { END + 60.0 } else { 400.0 } {
            ui.ctx().request_repaint();
        }
        // Splitter und Nahaufnahme dürfen die ganze schwarze Fläche füllen.
        let p = ui.painter_at(stage);
        p.rect_filled(stage, 8.0, Color32::BLACK);
        self.draw(&p, rect, since, now);
    }

    fn draw(&self, p: &egui::Painter, rect: Rect, since: f32, now: f64) {
        let Some(full) = &self.logo else { return };
        let t = if self.clicks >= CLICKS { since } else { -1.0 };
        let unit = rect.width() / 1040.0;
        let dip = if self.clicks > 0 && since < 260.0 { 1.0 - 0.045 * (clamp(since / 260.0) * std::f32::consts::PI).sin() } else { 1.0 };
        let shake = if (0.0..HOLD).contains(&t) {
            9.0
        } else if since < 200.0 && self.clicks > 4 {
            self.clicks as f32 - 3.0
        } else {
            0.0
        };
        // Zittern: zwei schnelle Schwingungen, die nicht im Takt sind.
        let (sx, sy) = ((now * 173.0).sin() as f32 * 0.8 * shake, (now * 211.0).cos() as f32 * 0.8 * shake);
        let z = if t < 0.0 { 0.0 } else { ease(seg(t, BACK + 350.0, ZOOM)) - ease(seg(t, OUT - 400.0, END)) };
        let k = dip * 0.96 * (1.0 + z * 1.05);
        let v = View {
            origin: rect.min + vec2(520.0 - mix(512.0, 625.0, z) * k + sx, mix(500.0, 520.0, z) - mix(495.0, 455.0, z) * k + sy) * unit,
            k: k * unit,
        };
        let Some([face, halo, cube, cracks]) = &self.layers else {
            whole(p, full, v, 1.0);
            return;
        };
        let apart = t >= HOLD && t < BACK;
        if apart {
            whole(p, face, v, 1.0);
            whole(p, halo, v, (1.0 - seg(t, HOLD, HOLD + 200.0)).max(seg(t, BACK - 250.0, BACK + 100.0)));
        } else {
            whole(p, full, v, 1.0);
        }
        let drift = seg(t, BURST, DRIFT);
        let fly = if t < HOLD { 0.0 } else { ease_out(seg(t, HOLD, BURST)) * (1.0 + 0.09 * drift) };
        let reach = if self.clicks == 0 {
            0.0
        } else if t >= 0.0 {
            900.0
        } else {
            60.0 + self.clicks as f32 * 62.0
        };
        for s in SHARDS {
            let home = if t < DRIFT { 0.0 } else { ease(seg(t, DRIFT + s.late * 900.0, BACK - 200.0 + s.late * 600.0)) };
            let f = if t < BACK { fly * (1.0 - home) } else { 0.0 };
            let q = 1.0 + (s.grow - 1.0) * f;
            // Beim Drehen in die Tiefe wird der Splitter schmal.
            let narrow = if f > 0.0 { (s.turn * f * 1.3).cos().abs().max(0.35) } else { 1.0 };
            let (sin, cos) = (s.turn * f).sin_cos();
            let centre = [s.at[0] + s.fly[0] * f, s.at[1] + s.fly[1] * f + 26.0 * drift * f];
            let place = |c: &[f32; 2]| {
                let (x, y) = ((c[0] - s.at[0]) * q * narrow, (c[1] - s.at[1]) * q);
                v.at(centre[0] + x * cos - y * sin, centre[1] + x * sin + y * cos)
            };
            let sheet = |tex: &TextureHandle, tint: Color32| {
                let mut m = Mesh::with_texture(tex.id());
                m.vertices = s.cell.iter().map(|c| egui::epaint::Vertex { pos: place(c), uv: uv(c[0], c[1]), color: tint }).collect();
                m.indices = (1..s.cell.len().saturating_sub(1) as u32).flat_map(|i| [0, i, i + 1]).collect();
                p.add(Shape::mesh(m));
            };
            if apart {
                sheet(cube, Color32::WHITE);
            }
            let glow = if t < BACK { clamp((reach - s.far) / 90.0) } else { 1.0 - seg(t, BACK, BACK + 450.0) };
            if glow > 0.0 && self.clicks > 0 {
                sheet(cracks, alpha(glow));
            }
        }
        for (from, long, wide) in [(HOLD, 650.0, 620.0), (BACK, 700.0, 560.0)] {
            let w = seg(t, from, from + long);
            if w > 0.0 && w < 1.0 {
                let c = Color32::from_rgba_unmultiplied(130, 215, 255, ((1.0 - w) * 230.0) as u8);
                p.circle_stroke(v.at(330.0, 480.0), (40.0 + ease_out(w) * wide) * v.k, Stroke::new((16.0 * (1.0 - w) + 1.0) * v.k, c));
            }
        }
        let shut = if t < WINK { 0.0 } else { ease(seg(t, WINK, WINK + 130.0)).min(1.0 - ease(seg(t, OPEN, OPEN + 200.0))) };
        wink(p, v, shut);
        star(p, v, seg(t, WINK + 150.0, WINK + 800.0));
    }

    /// Passwortfenster und Bild, über dem Fenster „Über Solid JAK“.
    pub fn show(&mut self, ctx: &egui::Context) {
        let mut next = None;
        match &mut self.step {
            Step::Logo => {}
            Step::Ask { text, wrong, fresh } => {
                let now = ctx.input(|i| i.time);
                // Falsch: das Fenster schüttelt den Kopf.
                let nudge = wrong.map_or(0.0, |at| {
                    let k = ((now - at) / 0.4) as f32;
                    if k < 1.0 {
                        ctx.request_repaint();
                        (k * std::f32::consts::TAU * 2.0).sin() * 11.0 * (1.0 - k)
                    } else {
                        0.0
                    }
                });
                let (closed, action) = ui_kit::Window::new(egui::Id::unique("solidjak_egg_ask"), "help", "Psst, geheim")
                    .anchor(egui::Align2::CENTER_CENTER, vec2(nudge, 0.0))
                    .actions("Öffnen", "Abbrechen", None)
                    .show(ctx, true, |ui| {
                        ui.label("Wie lautet das Passwort?");
                        let r = ui.add(egui::TextEdit::singleline(text).password(true).desired_width(260.0));
                        crate::scenario::publish_target("egg:password", r.rect);
                        if std::mem::take(fresh) {
                            r.request_focus();
                        }
                        let say = if wrong.is_some() { "Falsch. Versuch es noch mal." } else { " " };
                        ui.label(egui::RichText::new(say).color(Color32::from_rgb(230, 170, 40)));
                    });
                if action == ui_kit::Action::Ok {
                    match self.picture.as_deref().and_then(|p| unlock(p, text)).and_then(|jpg| load(ctx, "bild", &jpg)) {
                        Some(t) => next = Some(Step::Picture(t)),
                        None => {
                            text.clear();
                            *wrong = Some(now);
                            *fresh = true;
                        }
                    }
                } else if closed || action == ui_kit::Action::Cancel {
                    next = Some(Step::Logo);
                }
            }
            Step::Picture(t) => {
                let screen = ctx.content_rect();
                let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                egui::Area::new(egui::Id::unique("solidjak_egg_picture")).order(egui::Order::Tooltip).fixed_pos(screen.min).show(ctx, |ui| {
                    let (rect, r) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                    let p = ui.painter();
                    p.rect_filled(rect, 0.0, Color32::from_black_alpha(235));
                    let size = t.resolution_vec2();
                    let k = ((rect.width() - 60.0) / size.x).min((rect.height() - 130.0) / size.y).max(0.05);
                    let at = Rect::from_center_size(rect.center() - vec2(0.0, 25.0), size * k);
                    p.image(t.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    let button = Rect::from_center_size(pos2(rect.center().x, at.bottom() + 32.0), vec2(130.0, 34.0));
                    close |= ui.put(button, egui::Button::new("Schließen")).clicked() || r.clicked();
                });
                if close {
                    next = Some(Step::Logo);
                }
            }
        }
        if let Some(step) = next {
            // Zurück auf Anfang: wieder sieben Klicks.
            if matches!(step, Step::Logo) {
                self.clicks = 0;
            }
            self.step = step;
        }
    }

    /// Es sind Bilder geladen (nach dem Schließen wieder freigeben).
    pub fn used(&self) -> bool {
        self.logo.is_some()
    }

    /// Etwas liegt über „Über Solid JAK“ (dann schließt Esc nicht das Fenster darunter).
    pub fn covers(&self) -> bool {
        !matches!(self.step, Step::Logo)
    }
}

/// Eine Kurve durch die Punkte, wie im Entwurf: Bögen zwischen den Mitten.
fn curve(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else { return Vec::new() };
    let mut out = vec![*first];
    let mut from = *first;
    for w in pts.windows(2).skip(1) {
        let (c, to) = (w[0], [(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0]);
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            out.push([0, 1].map(|a| (1.0 - t).powi(2) * from[a] + 2.0 * t * (1.0 - t) * c[a] + t * t * to[a]));
        }
        from = to;
    }
    out.push(*last);
    out
}

/// Das Auge, `k` = 0 offen … 1 zu.
fn wink(p: &egui::Painter, v: View, k: f32) {
    if k <= 0.0 {
        return;
    }
    let lid: Vec<[f32; 2]> = LID_OPEN.iter().zip(LID_SHUT).map(|(u, d)| [u[0], mix(u[1], d[1], k)]).collect();
    let (top, low) = (curve(&LID_OPEN), curve(&lid));
    let skin = |x: f32| {
        const STOPS: [(f32, [f32; 3]); 4] =
            [(0.0, [201.0, 130.0, 97.0]), (0.35, [240.0, 171.0, 136.0]), (0.75, [237.0, 162.0, 125.0]), (1.0, [184.0, 117.0, 86.0])];
        let t = clamp((x - 610.0) / 82.0);
        let i = STOPS.iter().rposition(|s| s.0 <= t).unwrap_or(0).min(STOPS.len() - 2);
        let (a, b) = (STOPS[i], STOPS[i + 1]);
        let f = (t - a.0) / (b.0 - a.0);
        let c = [0, 1, 2].map(|j| mix(a.1[j], b.1[j], f) as u8);
        Color32::from_rgb(c[0], c[1], c[2])
    };
    let mut m = Mesh::default();
    for (a, b) in top.iter().zip(&low) {
        m.colored_vertex(v.at(a[0], a[1]), skin(a[0]));
        m.colored_vertex(v.at(b[0], b[1]), skin(b[0]));
    }
    for i in 0..top.len().saturating_sub(1) as u32 {
        m.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
        m.add_triangle(2 * i + 1, 2 * i + 3, 2 * i + 2);
    }
    p.add(Shape::mesh(m));
    let line = |pts: &[[f32; 2]], w: f32, c: Color32| {
        p.add(Shape::line(pts.iter().map(|q| v.at(q[0], q[1])).collect(), Stroke::new(w * v.k, c)));
    };
    let ink = Color32::from_rgb(20, 11, 11);
    line(&low, 3.6, ink);
    line(&top, 1.8, ink);
    for [x, y, a, b] in
        [[640.0, 417.0, -1.0, 5.0], [652.0, 419.0, 0.0, 6.0], [664.0, 420.0, 2.0, 6.0], [675.0, 420.0, 4.0, 6.0], [686.0, 422.0, 6.0, 6.0]]
    {
        line(&[[x, y], [x + a, y + b]], 1.7, ink.gamma_multiply(k));
    }
    for [a, b, c, d] in [[697.0, 424.0, 712.0, 418.0], [697.0, 429.0, 714.0, 430.0], [694.0, 434.0, 708.0, 441.0]] {
        line(&[[a, b], [c, d]], 1.5, Color32::from_rgb(122, 69, 51).gamma_multiply(k));
    }
}

/// Das Blitzen neben dem Auge.
fn star(p: &egui::Painter, v: View, k: f32) {
    if k <= 0.0 || k >= 1.0 {
        return;
    }
    let size = (k * std::f32::consts::PI).sin() * 34.0;
    let c = v.at(577.0, 547.0);
    let tip = |i: u32| {
        let a = i as f32 * std::f32::consts::FRAC_PI_4 + k * 1.2;
        c + vec2(a.cos(), a.sin()) * (if i % 2 == 1 { size * 0.13 } else { size }) * v.k
    };
    for i in [0, 2, 4, 6] {
        p.add(Shape::convex_polygon(vec![c, tip((i + 7) % 8), tip(i), tip(i + 1)], Color32::WHITE, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;
    use serde_json::json;

    /// Ein kleines Bild, verschlüsselt wie das echte.
    fn locked(password: &str) -> Vec<u8> {
        use aes_gcm::aead::{Aead as _, KeyInit as _, Payload};
        let (salt, nonce) = ([7u8; 16], [9u8; 12]);
        let mut key = [0u8; 32];
        let params = argon2::Params::new(64 * 1024, 3, 1, Some(32)).unwrap();
        argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params).hash_password_into(password.as_bytes(), &salt, &mut key).unwrap();
        let data = aes_gcm::Aes256Gcm::new_from_slice(&key).unwrap().encrypt(&nonce.into(), Payload { msg: FACE, aad: b"SolidJAK" }).unwrap();
        [&salt[..], &nonce[..], &data[..]].concat()
    }

    #[test]
    fn only_the_right_password_gives_the_picture() {
        let picture = locked("richtig");
        assert_eq!(unlock(&picture, " richtig ").as_deref(), Some(FACE));
        for p in ["", "falsch", "Richtig"] {
            assert!(unlock(&picture, p).is_none(), "{p}");
        }
        assert!(unlock(&picture[..20], "richtig").is_none());
    }

    /// Ohne Bild auf dem Rechner endet der Film, und die Klicks fangen von vorne an.
    #[test]
    fn without_a_picture_the_film_just_ends() {
        let mut h = Harness::new();
        h.app.help.about = true;
        h.frames(4);
        for _ in 0..CLICKS {
            h.step(&json!({"click": {"handle": "about:logo"}})).expect("Klick");
        }
        h.app.help.egg.picture = None;
        h.app.help.egg.clicked -= f64::from(END) / 1000.0 + 1.0;
        h.frames(4);
        assert!(!h.app.help.egg.covers() && h.app.help.egg.clicks == 0 && h.app.help.about);
    }

    #[test]
    fn seven_clicks_ask_for_the_password_and_touch_nothing_else() {
        let mut h = Harness::new();
        h.app.help.about = true;
        h.frames(4);
        let before = (h.app.session.revision, h.app.session.doc.features.len());
        for i in 1..=CLICKS {
            h.step(&json!({"click": {"handle": "about:logo"}})).expect("Klick");
            assert_eq!(h.app.help.egg.clicks, i);
            assert!(!h.app.help.egg.covers());
        }
        h.app.help.egg.picture = Some(locked("richtig"));
        // Der Film läuft; weitere Klicks ändern nichts.
        h.app.help.egg.clicked -= f64::from(END) / 1000.0 + 1.0;
        h.frames(4);
        assert!(h.app.help.egg.covers(), "nach dem Film fragt das Fenster");
        h.step(&json!({"text": "falsch"})).expect("tippen");
        let at = h.widget("Öffnen").expect("Knopf");
        h.step(&json!({"click": at})).expect("Klick");
        h.frames(2);
        assert!(matches!(&h.app.help.egg.step, Step::Ask { text, wrong: Some(_), .. } if text.is_empty()));
        h.step(&json!({"key": "Escape"})).expect("Esc");
        h.frames(3);
        assert!(!h.app.help.egg.covers() && h.app.help.about && h.app.help.egg.clicks == 0);
        assert_eq!(before, (h.app.session.revision, h.app.session.doc.features.len()));
    }
}
