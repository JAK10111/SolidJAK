//! 27 (JAK): own vises. The library of this computer (one file each, for every design) and
//! reading a vise's model, from a STEP file or from the bodies of the open design.
//!
//! What a vise is comes from four clicked faces, see [`cam::vise_setup`]. A setup keeps its own
//! vise with all measures, so a design still works where the library doesn't have it; only the
//! exact picture is missing there, boxes are shown instead.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use solidcraft_geom::Mesh;
use cad_values::Vec3;
use solidjak_cam as cam;
use solidjak_cam::fixture::Vise;
use solidjak_cam::vise_setup::{Measures, Picks, Shape};

use super::manufacture::ViseMeshes;
use crate::{EngineError, Result, Session};

/// Most bytes read from a STEP file of a vise, from a library file and from its picture.
const MAX_STEP_BYTES: usize = 200 * 1024 * 1024;
const MAX_VISE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PICTURE_BYTES: u64 = 200 * 1024 * 1024;
/// Most triangles of a vise's model.
const MAX_TRIANGLES: usize = 1_500_000;

type Answer<T> = std::result::Result<T, String>;

/// Another folder than the user's, see [`use_dir`].
static OTHER_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Keep the own vises in `dir` from now on: tests don't touch the user's library.
pub fn use_dir(dir: PathBuf) {
    *OTHER_DIR.lock().unwrap_or_else(PoisonError::into_inner) = Some(dir);
}

/// Where own vises are kept.
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = OTHER_DIR.lock().unwrap_or_else(PoisonError::into_inner).clone() {
        return Some(d);
    }
    crate::recovery::data_dir().map(|d| d.join("solidjak").join("schraubstoecke"))
}

/// The own vises as last read, with the folder they came from.
static READ: Mutex<Option<(PathBuf, Vec<Vise>)>> = Mutex::new(None);

fn forget() {
    *READ.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The own vises, by name. A file that can't be read is left out (and logged).
pub fn own() -> Vec<Vise> {
    let Some(dir) = dir() else { return Vec::new() };
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, list)) = read.as_ref().filter(|(d, _)| *d == dir) {
        return list.clone();
    }
    let mut list: Vec<Vise> = Vec::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "json") || e.metadata().map_or(u64::MAX, |m| m.len()) > MAX_VISE_BYTES {
            continue;
        }
        let vise = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Vise>(&t).map_err(|e| e.to_string()));
        match vise {
            Ok(v) if path.file_stem().is_some_and(|s| *s == *v.key) && usable(&v) => list.push(v),
            Ok(_) => log::warn!("{}: kein brauchbarer Schraubstock", path.display()),
            Err(e) => log::warn!("{}: {e}", path.display()),
        }
    }
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.key.cmp(&b.key)));
    *read = Some((dir, list.clone()));
    list
}

/// Measures that make sense, whoever wrote the file.
fn usable(v: &Vise) -> bool {
    let numbers = v.min.iter().chain(&v.max).chain([&v.jaw_height, &v.jaw_width, &v.fixed_jaw, &v.loose_jaw, &v.max_open, &v.drawn_open]);
    let boxes = v.still.iter().chain(&v.moving);
    numbers.chain(boxes.flat_map(|b| b.min.iter().chain(&b.max))).all(|x| x.is_finite() && x.abs() <= 10_000.0)
        && (0..3).all(|k| v.max[k] > v.min[k])
        && v.jaw_height > 0.0
        && v.jaw_width > 0.0
        && v.max_open > 0.0
        && v.min[2] <= 0.0
}

/// Every vise there is to choose from: the ones Solid JAK brings along, then the own ones.
pub fn library() -> Vec<Vise> {
    let mut v = cam::fixture::library();
    v.extend(own());
    v
}

/// An own vise by its key.
pub fn find(key: &str) -> Option<Vise> {
    own().into_iter().find(|v| v.key == key)
}

/// A key for a new vise, not used yet.
fn free_key(name: &str) -> String {
    let word: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let word = word.split('_').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("_");
    let base = format!("eigen_{}", word.chars().take(40).collect::<String>());
    let used: Vec<String> = library().into_iter().map(|v| v.key).collect();
    let base = base.trim_end_matches('_').to_string();
    (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}_{n}") }).find(|k| !used.contains(k)).unwrap_or(base)
}

/// The name as typed: not empty, not used yet.
fn new_name(name: &str) -> Answer<String> {
    let name: String = name.trim().chars().take(80).collect();
    if name.is_empty() {
        return Err("Wie soll der Schraubstock heißen? Bitte einen Namen eintragen.".into());
    }
    if library().iter().any(|v| v.name.to_lowercase() == name.to_lowercase()) {
        return Err(format!("„{name}“ gibt es schon. Bitte einen anderen Namen nehmen."));
    }
    Ok(name)
}

/// Keeps `vise` (and its picture) in the library.
fn save(vise: &Vise, picture: Option<&ViseMeshes>) -> Answer<()> {
    let dir = dir().ok_or("Kein Ordner für eigene Schraubstöcke gefunden")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = |ext: &str| dir.join(format!("{}.{ext}", vise.key));
    let write = |path: PathBuf, bytes: &[u8]| solidcraft_io::safe_write::write_atomic_no_follow(&path, bytes).map_err(|e| format!("{}: {e}", path.display()));
    if let Some(m) = picture {
        write(file("bild"), &pack(m))?;
    }
    let text = serde_json::to_string_pretty(vise).map_err(|e| e.to_string())?;
    write(file("json"), text.as_bytes())?;
    forget();
    Ok(())
}

/// Takes the own vise `key` out of the library. Setups that use it keep it.
pub fn remove(key: &str) -> Answer<String> {
    let v = find(key).ok_or("Diesen Schraubstock gibt es in der Bibliothek nicht")?;
    let dir = dir().ok_or("Kein Ordner für eigene Schraubstöcke gefunden")?;
    let file = |ext: &str| dir.join(format!("{}.{ext}", v.key));
    std::fs::remove_file(file("json")).map_err(|e| format!("{}: {e}", file("json").display()))?;
    if let Err(e) = std::fs::remove_file(file("bild")) {
        log::debug!("{}: {e}", file("bild").display());
    }
    forget();
    Ok(v.name)
}

/// A vise from typed measures, kept in the library.
pub fn add_measured(name: &str, m: &Measures) -> Answer<Vise> {
    let name = new_name(name)?;
    let v = m.vise(&free_key(&name), &name)?;
    save(&v, None)?;
    Ok(v)
}

/// A vise from the clicked faces of `model`, kept in the library.
pub fn add_picked(name: &str, model: &Model, picks: &Picks, max_open: f64) -> Answer<Vise> {
    let name = new_name(name)?;
    let v = picks.vise(&model.shape, &free_key(&name), &name, max_open)?;
    save(&v, Some(&picture(model, picks)?))?;
    Ok(v)
}

/// A vise's model to click on.
#[derive(Clone)]
pub struct Model {
    pub shape: Shape,
    /// The same triangles as a mesh, `tri_face` as in the shape.
    pub mesh: Arc<Mesh>,
}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Schraubstock-Modell ({} Dreiecke, {} Körper)", self.shape.tris.len(), self.shape.names.len())
    }
}

impl Model {
    fn add(&mut self, name: &str, m: &Mesh) {
        let body = self.shape.names.len() as u32;
        self.shape.names.push(name.to_string());
        let faces = self.shape.body.len() as u32;
        let count = m.tri_face.iter().copied().max().map_or(1, |f| f + 1);
        self.shape.body.extend(std::iter::repeat_n(body, count as usize));
        let mesh = Arc::make_mut(&mut self.mesh);
        let base = mesh.positions.len() as u32;
        mesh.positions.extend(m.positions.iter().copied());
        mesh.normals.extend(m.normals.iter().copied());
        for (k, t) in m.triangles.iter().enumerate() {
            let face = faces + m.tri_face.get(k).copied().unwrap_or(0);
            mesh.triangles.push(t.map(|i| i + base));
            mesh.tri_face.push(face);
            self.shape.tris.push(t.map(|i| {
                let p = m.positions[i as usize];
                [p.x, p.y, p.z]
            }));
            self.shape.face.push(face);
        }
    }

    fn checked(self) -> Answer<Model> {
        if self.shape.tris.is_empty() {
            return Err("Kein Körper gefunden, an dem man Flächen anklicken kann.".into());
        }
        if self.shape.tris.len() > MAX_TRIANGLES {
            return Err("Dieses Modell ist zu fein (zu viele Flächen). Beim Hersteller gibt es oft eine vereinfachte Datei.".into());
        }
        Ok(self)
    }

    fn empty() -> Model {
        Model { shape: Shape::default(), mesh: Arc::new(Mesh::default()) }
    }

    /// The vise in the STEP file `path`.
    pub fn from_file(path: &str) -> Answer<Model> {
        let text = solidcraft_io::vfs::read_to_string(path, MAX_STEP_BYTES).map_err(|e| format!("{path}: {e}"))?;
        Model::from_step(&text)
    }

    pub fn from_step(text: &str) -> Answer<Model> {
        let imp = solidcraft_kernel::step_import(text).map_err(|e| format!("Diese Datei ist nicht als STEP lesbar: {e}"))?;
        let tol = solidcraft_kernel::MeshTolerance::chord(0.1);
        let mut out = Model::empty();
        for b in imp.bodies.iter().filter(|b| !b.hidden) {
            if let Ok(m) = b.body.mesh(&tol) {
                out.add(b.path.last().filter(|n| !n.is_empty()).unwrap_or(&b.name), &m);
            }
        }
        out.checked()
    }

    /// The bodies `names` of the open design (all: empty).
    pub fn from_design(s: &Session, names: &[String]) -> Answer<Model> {
        let world = s.world_state().map_err(|e| e.to_string())?;
        let mut out = Model::empty();
        for b in world.bodies.iter().filter(|b| names.is_empty() || names.contains(&b.name)) {
            out.add(&b.name, &b.mesh());
        }
        out.checked()
    }
}

/// The model turned into the vise's own frame, in its two halves.
pub fn picture(model: &Model, picks: &Picks) -> Answer<ViseMeshes> {
    let frame = picks.frame(&model.shape).ok_or("Noch nicht alle Flächen angeklickt.")?;
    let moves = picks.moves(&model.shape);
    let turn = |v: Vec3| {
        let q = [v.x, v.y, v.z];
        let along = |a: [f64; 3]| a[0] * q[0] + a[1] * q[1] + a[2] * q[2];
        Vec3::new(along(frame.x), along(frame.y), along(frame.z))
    };
    let half = |want: bool| {
        let (from, mut to) = (&model.mesh, Mesh::default());
        for (t, _) in from.triangles.iter().zip(&moves).filter(|(_, m)| **m == want) {
            let base = to.positions.len() as u32;
            for i in t {
                let p = from.positions[*i as usize];
                let q = frame.local([p.x, p.y, p.z]);
                to.positions.push(Vec3::new(q[0], q[1], q[2]));
                to.normals.push(turn(from.normals.get(*i as usize).copied().unwrap_or(Vec3::new(0.0, 0.0, 1.0))));
            }
            to.triangles.push([base, base + 1, base + 2]);
            to.tri_face.push(0);
        }
        Arc::new(to)
    };
    Ok(ViseMeshes { fixed: half(false), loose: half(true) })
}

const MAGIC: &[u8; 8] = b"SJVISE1\n";

/// The picture as bytes: how many triangles of each half, then per corner place and normal.
fn pack(m: &ViseMeshes) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for half in [&m.fixed, &m.loose] {
        out.extend((half.triangles.len() as u32).to_le_bytes());
    }
    for half in [&m.fixed, &m.loose] {
        for i in half.triangles.iter().flatten() {
            let (p, n) = (half.positions[*i as usize], half.normals[*i as usize]);
            for v in [p.x, p.y, p.z, n.x, n.y, n.z] {
                out.extend((v as f32).to_le_bytes());
            }
        }
    }
    out
}

fn unpack(bytes: &[u8]) -> Option<ViseMeshes> {
    let word = |at: usize| bytes.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    let (a, b) = (word(8)? as usize, word(12)? as usize);
    if &bytes[..8] != MAGIC || a > MAX_TRIANGLES || b > MAX_TRIANGLES || bytes.len() != 16 + (a + b) * 72 {
        return None;
    }
    let half = |first: usize, n: usize| {
        let mut m = Mesh::default();
        for k in 0..n * 3 {
            let at = 16 + (first * 3 + k) * 24;
            let v = |i: usize| word(at + i * 4).map_or(0.0, |w| f64::from(f32::from_bits(w)));
            m.positions.push(Vec3::new(v(0), v(1), v(2)));
            m.normals.push(Vec3::new(v(3), v(4), v(5)));
        }
        m.triangles = (0..n as u32).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect();
        m.tri_face = vec![0; n];
        Arc::new(m)
    };
    Some(ViseMeshes { fixed: half(0, a), loose: half(a, b) })
}

/// The picture of an own vise: as clicked, or its boxes when there is none on this computer.
pub(super) fn meshes(v: &Vise) -> ViseMeshes {
    let saved = dir().map(|d| d.join(format!("{}.bild", v.key))).filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= MAX_PICTURE_BYTES));
    // Only when it is the same vise: another computer may have one of that name.
    let same = find(&v.key).is_some_and(|o| o == *v);
    if let Some(m) = saved.filter(|_| same).and_then(|p| std::fs::read(p).ok()).and_then(|b| unpack(&b)) {
        return m;
    }
    let half = |list: &[cam::fixture::Aabb]| {
        let mut m = Mesh::default();
        list.iter().for_each(|b| cube(&mut m, b.min, b.max));
        Arc::new(m)
    };
    if v.still.is_empty() && v.moving.is_empty() {
        let w = v.jaw_width / 2.0;
        let at = |min, max| cam::fixture::Aabb { min, max };
        let bed = at(v.min, [v.max[0], v.max[1], 0.0]);
        let fixed = at([-v.fixed_jaw, -w, 0.0], [0.0, w, v.jaw_height]);
        let loose = at([v.drawn_open, -w, 0.0], [v.drawn_open + v.loose_jaw, w, v.jaw_height]);
        return ViseMeshes { fixed: half(&[bed, fixed]), loose: half(&[loose]) };
    }
    ViseMeshes { fixed: half(&v.still), loose: half(&v.moving) }
}

fn cube(m: &mut Mesh, a: [f64; 3], b: [f64; 3]) {
    for axis in 0..3 {
        for (side, n) in [(a, -1.0), (b, 1.0)] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let base = m.positions.len() as u32;
            for (p, q) in [(a[u], a[v]), (b[u], a[v]), (b[u], b[v]), (a[u], b[v])] {
                let mut c = [0.0; 3];
                (c[axis], c[u], c[v]) = (side[axis], p, q);
                let mut d = [0.0; 3];
                d[axis] = n;
                m.positions.push(Vec3::new(c[0], c[1], c[2]));
                m.normals.push(Vec3::new(d[0], d[1], d[2]));
            }
            let order = if n > 0.0 { [[0, 1, 2], [0, 2, 3]] } else { [[0, 2, 1], [0, 3, 2]] };
            for t in order {
                m.triangles.push(t.map(|i| base + i));
                m.tri_face.push(0);
            }
        }
    }
}

/// `cam.vise`: own vises from a script, as the window does it.
pub(super) fn command(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "cam.vise";
    let bad = |m: String| EngineError::BadParams { cmd: CMD.into(), msg: m };
    let text = |k: &str| p.get(k).and_then(Value::as_str);
    if let Some(key) = text("remove") {
        return Ok(json!({ "removed": remove(key).map_err(bad)? }));
    }
    let name = text("name").ok_or_else(|| bad("`name`: wie der Schraubstock heißt".into()))?;
    let vise = if let Some(m) = p.get("measures") {
        let m: Measures = serde_json::from_value(m.clone()).map_err(|e| bad(format!("`measures`: {e}")))?;
        add_measured(name, &m).map_err(bad)?
    } else {
        let model = match (text("step"), p.get("bodies")) {
            (Some(path), _) => Model::from_file(path),
            (None, Some(Value::Array(list))) => Model::from_design(s, &list.iter().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>()),
            _ => Err("`measures`, `step` oder `bodies` fehlt".into()),
        }
        .map_err(bad)?;
        let mut picks = Picks::default();
        // Each face by a point on it and the way to look at it.
        for k in ["fixed", "floor", "loose"] {
            let ray = p.get(k).and_then(|v| serde_json::from_value::<[[f64; 3]; 2]>(v.clone()).ok()).ok_or_else(|| bad(format!("`{k}`: [[x, y, z], [Richtung]] – Strahl auf die Fläche")))?;
            let (face, _) = model.shape.hit(ray[0], ray[1]).ok_or_else(|| bad(format!("`{k}`: der Strahl trifft nichts")))?;
            picks.click(&model.shape, face).map_err(|e| bad(format!("`{k}`: {e}")))?;
        }
        for name in p.get("moving").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let b = model.shape.names.iter().position(|n| n == name).ok_or_else(|| bad(format!("`moving`: „{name}“ gibt es nicht")))? as u32;
            if !picks.moving.contains(&b) {
                picks.moving.push(b);
            }
        }
        let open = p.get("max_open").and_then(Value::as_f64).ok_or_else(|| bad("`max_open`: größte Öffnung in mm".into()))?;
        add_picked(name, &model, &picks, open).map_err(bad)?
    };
    Ok(json!({ "key": vise.key, "name": vise.name, "jaw_width": vise.jaw_width, "jaw_height": vise.jaw_height, "max_open": vise.max_open, "drawn_open": vise.drawn_open, "boxes": vise.still.len() + vise.moving.len() }))
}
