//! Solid JAK: the Manufacture workspace ("Fertigen"), on top of the CAM core `solidjak-cam`.
//!
//! The CAM state (NC program with setup and operations, tool library, post options) lives in the
//! session, next to the design, and is kept in its own file (`cam.save` / `cam.open`, `.jakcam`
//! JSON) until it gets a format file in the design. None of these commands change the design, so
//! none is an undo step.
//!
//! Every operation command adds one operation (or replaces the one at `replace`) and computes the
//! whole program at once: an operation that can't be computed (missing tool, shape narrower than
//! the tool, bad numbers) is refused and nothing changes. Messages are German, like the core's.

use serde_json::{Map, Value, json};
use solidjak_cam as cam;

use super::CommandSpec;
use super::manufacture_wait::{self as wait, Remembered, recall, remember};
use crate::params::{bad, str_};
use crate::{EngineError, Result, Session};

/// Largest CAM file read (`cam.open`).
const MAX_FILE_BYTES: usize = 32 << 20;
/// Most operations in one program, holes in one operation and corners in one polygon.
const MAX_OPERATIONS: usize = 500;
const MAX_POINTS: usize = 5000;
/// Most moves a computed program may have; more means a stepdown or stepover far too small.
const MAX_MOVES: usize = 2_000_000;
/// Coordinates and sizes beyond this (mm) are refused.
const MAX_MM: f64 = 10_000.0;

/// 21 (R7): das übernommene Rohteil (abgeleitet, zählt beim Vergleich nicht).
#[derive(Clone, Debug, Default)]
pub struct StartStock(pub Option<std::sync::Arc<cam::stocksim::ZMap>>);

impl PartialEq for StartStock {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The CAM state of a session.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CamState {
    pub program: cam::NcProgram,
    pub tools: cam::ToolLibrary,
    pub post: cam::post::mach4::Mach4Options,
    /// 7: the setup's model as triangles in work coordinates (for 3D strategies and the
    /// simulation), made again whenever the model, the body or the origin changes.
    #[serde(skip)]
    pub model: Option<std::sync::Arc<cam::surface::TriMesh>>,
    #[serde(skip)]
    model_key: Option<(String, u64, [u64; 3], cam::Orientation)>,
    /// 17: fingerprint of [`CamState::model`] (its shape, not the design's revision): an
    /// operation picked on another model is out of date.
    #[serde(skip)]
    pub model_print: Option<u64>,
    /// 17 Teil 2: the same fingerprint the way Teil 1 made it (absolute), so picks saved then
    /// do not count as out of date.
    #[serde(skip)]
    pub model_print_abs: Option<u64>,
    /// 21 (R7): Rohteil aus dem Setup davor (nur bei „Aus vorherigem Setup“), siehe
    /// [`refresh_model`].
    #[serde(skip)]
    pub start: StartStock,
    #[serde(skip)]
    start_key: Option<u64>,
    /// 29: das Rohteil aus dem Setup davor wird noch gerechnet.
    #[serde(skip)]
    start_pending: bool,
    /// 14: all setups in order, each with its own operations and NC program (Fusion: one
    /// program per setup). `program` is the active one; its slot here is only brought up to
    /// date by [`CamState::all`]. Empty: just `program` (files before 14).
    #[serde(default)]
    pub setups: Vec<cam::NcProgram>,
    /// 14: which of [`CamState::setups`] is `program`.
    #[serde(default)]
    pub active: usize,
}

impl Default for CamState {
    fn default() -> Self {
        let machine = cam::Machine::jak_mill();
        let tools = cam::ToolLibrary::standard(machine.max_rpm);
        CamState {
            program: cam::NcProgram {
                number: 1001,
                name: "Programm".into(),
                comment: String::new(),
                machine,
                setup: cam::Setup::new("Setup1", [100.0, 100.0, 20.0]),
                operations: Vec::new(),
            },
            tools,
            post: Default::default(),
            model: None,
            model_key: None,
            model_print: None,
            model_print_abs: None,
            start: StartStock::default(),
            start_key: None,
            start_pending: false,
            setups: Vec::new(),
            active: 0,
        }
    }
}

impl CamState {
    /// 27: the part's material. It is the same part in every setup.
    fn set_material(&mut self, m: Option<cam::Material>) {
        self.program.setup.material = m;
        for q in &mut self.setups {
            q.setup.material = m;
        }
    }

    /// 14: every setup in order, the active one as it is now.
    pub fn all(&self) -> Vec<cam::NcProgram> {
        if self.setups.is_empty() {
            return vec![self.program.clone()];
        }
        let mut v = self.setups.clone();
        if let Some(slot) = v.get_mut(self.active) {
            *slot = self.program.clone();
        }
        v
    }

    /// 14: the setup before the active one (for „Rohteil aus vorherigem Setup“).
    pub fn previous_setup(&self) -> Option<&cam::Setup> {
        self.active.checked_sub(1).and_then(|i| self.setups.get(i)).map(|p| &p.setup)
    }

    /// 14: make setup `i` the active one.
    pub fn activate(&mut self, i: usize) -> std::result::Result<(), String> {
        let all = self.all();
        let next = all.get(i).cloned().ok_or_else(|| format!("Setup {} gibt es nicht", i + 1))?;
        self.setups = all;
        self.program = next;
        self.active = i;
        self.model = None;
        self.model_key = None;
        self.model_print = None;
        self.model_print_abs = None;
        Ok(())
    }

    /// Computes every enabled operation and checks the size of the result.
    pub fn compute(&self) -> std::result::Result<cam::program::Computed, String> {
        self.compute_with(false)
    }

    /// 25: [`CamState::compute`]; `careful`: Eilgänge mit mehr Abstand zu schmalen Resten.
    fn compute_with(&self, careful: bool) -> std::result::Result<cam::program::Computed, String> {
        let mut computed = self.paths(careful)?;
        // 17: a section that never reaches into the stock cuts only air (e.g. a contour round a
        // stock no bigger than the part). Only for the setup's own stock box: a stock carried
        // over from a setup before is smaller, so this misses some, never warns wrongly.
        let stock = &self.program.setup.stock;
        for sec in &computed.sections {
            if sec.toolpath.moves.is_empty() || touches_stock(&sec.toolpath, stock, sec.tool.diameter / 2.0) {
                continue;
            }
            computed.warnings.push(format!("{}: trägt kein Material ab – die Bahn bleibt ganz außerhalb des Rohteils (Rohteilgröße oder Auswahl prüfen)", sec.name));
        }
        // 17: picked on a model that has changed since (Fusion: out of date).
        for o in self.program.operations.iter().filter(|o| o.enabled && outdated(self, o)) {
            computed.warnings.insert(
                0,
                format!("{}: Das Teil wurde geändert – Kanten/Löcher prüfen (Doppelklick, OK) oder Rechtsklick → Auswahl ist richtig", o.name),
            );
        }
        let moves: usize = computed.sections.iter().map(|s| s.toolpath.moves.len()).sum();
        if moves > MAX_MOVES {
            return Err(format!("Zu viele Bewegungen ({moves}): Zustellung oder seitliche Zustellung viel zu klein"));
        }
        Ok(computed)
    }

    /// 25: the paths of the program. The same inputs give the same paths, so the last few results
    /// are kept: opening the post dialog or saving doesn't compute a 3D finish once more.
    fn paths(&self, careful: bool) -> std::result::Result<cam::program::Computed, String> {
        if self.start_pending {
            return wait::pending();
        }
        paths_of(&self.program, &self.tools, self.model.as_ref(), self.start.0.as_ref(), careful).map(|c| (*c).clone())
    }

    /// 29: Laufzeit und Luftanteil je Bearbeitung der letzten Rechnung (siehe [`op_times`]).
    pub fn times(&self, computed: &cam::program::Computed) -> Vec<OpTime> {
        op_times(&self.program, computed, &self.post)
    }
}

/// 25/29: die Bahnen von `program`, gemerkt oder gerechnet (siehe [`wait::result`]).
pub fn paths_of(
    program: &cam::NcProgram,
    tools: &cam::ToolLibrary,
    model: Option<&std::sync::Arc<cam::surface::TriMesh>>,
    start: Option<&std::sync::Arc<cam::stocksim::ZMap>>,
    careful: bool,
) -> std::result::Result<std::sync::Arc<cam::program::Computed>, String> {
    static CACHE: Remembered<cam::program::Computed> = std::sync::Mutex::new(Vec::new());
    let key = inputs_key(program, tools, model.map(|m| &**m), start.map(|z| &**z), &careful);
    let (program, tools, model, start) = (program.clone(), tools.clone(), model.cloned(), start.cloned());
    wait::result(&CACHE, key, move || program.compute_guarded(&tools, model.as_deref(), start.as_deref(), careful))
}

/// 29: wie lange eine Bearbeitung dauert und wie viel davon das Werkzeug nichts schneidet.
#[derive(Clone, Debug, PartialEq)]
pub struct OpTime {
    /// Name der Bearbeitung (bei einem Muster „Name [k]“).
    pub name: String,
    pub seconds: f64,
    /// 0…1; `None`: nicht gemessen (Bohren, Manuelle NC).
    pub air: Option<f64>,
}

/// 29: Laufzeit aus dem G-Code mit Beschleunigung ([`cam::time::estimate`]), Luftanteil aus dem
/// mitgefrästen Rohteil.
fn op_times(program: &cam::NcProgram, computed: &cam::program::Computed, post: &cam::post::mach4::Mach4Options) -> Vec<OpTime> {
    let (_, per) = cam::time::estimate(program, computed, post);
    computed
        .sections
        .iter()
        .zip(per)
        .map(|(s, t)| OpTime { name: s.name.clone(), seconds: t.seconds, air: (s.share.feed_mm > 0.0).then(|| s.share.air()) })
        .collect()
}

/// 27: a short text that differs whenever `{:?}` of `v` does (toolpaths are too long to keep).
fn digest(v: &impl std::fmt::Debug) -> String {
    use std::hash::Hasher;
    #[derive(Default)]
    struct Two(std::hash::DefaultHasher, std::hash::DefaultHasher, u64);
    impl std::fmt::Write for Two {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            for b in s.bytes() {
                self.2 += 1;
                self.0.write_u8(b);
                self.1.write_u16(u16::from(b) ^ self.2 as u16);
            }
            Ok(())
        }
    }
    let mut two = Two::default();
    let _ = std::fmt::Write::write_fmt(&mut two, format_args!("{v:?}"));
    format!("{:x}-{:x}-{}", two.0.finish(), two.1.finish(), two.2)
}

/// 25: everything the paths of `program` depend on, as text. Its number, name and comment are
/// left out: they only appear as text in the G-code.
fn inputs_key(
    program: &cam::NcProgram,
    tools: &cam::ToolLibrary,
    model: Option<&cam::surface::TriMesh>,
    start: Option<&cam::stocksim::ZMap>,
    more: &impl std::fmt::Debug,
) -> String {
    let program = cam::NcProgram { number: 0, name: String::new(), comment: String::new(), ..program.clone() };
    format!("{program:?}|{tools:?}|{:?}|{:?}|{more:?}", model.map(mesh_key), start.map(cam::stocksim::ZMap::fingerprint))
}

/// 25: a number that changes with every coordinate of the mesh (unlike [`model_print`], which
/// rounds and adds up).
fn mesh_key(m: &cam::surface::TriMesh) -> (usize, u64) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    m.tris.iter().flatten().flatten().for_each(|v| v.to_bits().hash(&mut h));
    m.faces.hash(&mut h);
    (m.tris.len(), h.finish())
}

/// Solid JAK 17: one CAM undo step – the CAM as it was before a command, under that
/// command's name („Rückgängig: 2D-Kontur“).
#[derive(Clone, Debug)]
pub struct CamStep {
    pub label: String,
    pub cam: Option<Box<CamState>>,
}

/// Most CAM undo steps kept.
const MAX_CAM_UNDO: usize = 100;

/// Commands that never change the CAM (or manage its history themselves).
fn keeps_cam(id: &str) -> bool {
    matches!(
        id,
        "cam.undo"
            | "cam.redo"
            | "cam.operations"
            | "cam.simulate"
            | "cam.post"
            | "cam.setup_sheet"
            | "cam.post_library"
            | "cam.fixture_library"
            | "cam.vise"
            | "cam.save"
            | "cam.template_library"
    )
}

/// The parts of a CAM state the user changed (not the model mesh made from the design); no CAM
/// counts as the starting one.
pub(crate) fn same_cam(a: Option<&CamState>, b: Option<&CamState>) -> bool {
    // No CAM is the same as one where nothing was set up yet (no model, no operation, one setup),
    // whichever tools it started with (17: „Meine Werkzeuge“ or the standard ones).
    let blank = |c: &CamState| c.setups.len() <= 1 && c.program.setup.model_body.is_none() && c.program.operations.is_empty();
    let (a, b) = match (a, b) {
        (None, None) => return true,
        (Some(c), None) | (None, Some(c)) => return blank(c),
        (Some(a), Some(b)) => (a, b),
    };
    fn nth(c: &CamState, i: usize) -> &cam::NcProgram {
        if c.setups.is_empty() || i == c.active { &c.program } else { &c.setups[i] }
    }
    let count = |c: &CamState| c.setups.len().max(1);
    a.tools == b.tools && a.post == b.post && a.active == b.active && count(a) == count(b) && (0..count(a)).all(|i| nth(a, i) == nth(b, i))
}

/// Solid JAK 17: the CAM file kept beside a design file („Teil.jakcam“ next to the design).
pub fn beside_path(design: &str) -> String {
    std::path::Path::new(design).with_extension("jakcam").to_string_lossy().into_owned()
}

/// Solid JAK 17: after the design was written to `path`, its CAM goes beside it (when there is
/// one or a file for it is already there), and counts as saved. A CAM that couldn't be written
/// is said in the answer's warnings: the design itself is saved.
pub(crate) fn save_beside(s: &mut Session, path: &str, answer: &mut Value) {
    let file = beside_path(path);
    let has_cam = s.cam.as_deref().is_some_and(|c| !same_cam(Some(c), None));
    if !has_cam && !std::path::Path::new(&file).exists() {
        s.cam_saved = s.cam.clone();
        return;
    }
    let mut st = s.cam.as_deref().cloned().unwrap_or_default();
    if !st.setups.is_empty() {
        st.setups = st.all();
    }
    let written = (|| -> std::result::Result<(),String> {
        solidcraft_io::vfs::check(&file).map_err(|e| e.to_string())?;
        if solidcraft_io::vfs::exists(&file) {
            let text = solidcraft_io::vfs::read_to_string(&file, MAX_FILE_BYTES).map_err(|e| e.to_string())?;
            let old: CamState = serde_json::from_str(&text).map_err(|_| "Vorhandene CAM-Datei ist nicht lesbar und bleibt erhalten.")?;
            validate_file(&old)?;
            if !same_cam(Some(&old),s.cam_saved.as_deref()) && !same_cam(Some(&old),Some(&st)) {
                return Err("CAM-Datei wurde außerhalb geändert. Original bleibt erhalten. Unter neuem Namen speichern.".into());
            }
        }
        let bytes = serde_json::to_vec_pretty(&st).map_err(|e| e.to_string())?;
        solidcraft_io::safe_write::write_atomic_no_follow(std::path::Path::new(&file),&bytes).map_err(|e| e.to_string())
    })();
    match written {
        Ok(()) => s.cam_saved = s.cam.clone(),
        Err(e) => {
            let note = format!("Teil gespeichert, CAM aber nicht ({file}: {e})");
            if let Some(w) = answer.get_mut("warnings").and_then(Value::as_array_mut) {
                w.insert(0, Value::String(note));
            } else if let Some(o) = answer.as_object_mut() {
                o.insert("warnings".into(), json!([note]));
            }
        }
    }
}

/// Solid JAK 17: the CAM file beside the open design, read once per file: the design's CAM
/// comes with it. Returns the file read, or why a file that is there couldn't be read (25).
pub fn load_beside(s: &mut Session) -> Option<std::result::Result<String, String>> {
    let path = s.path.clone()?;
    if s.cam_checked.as_deref() == Some(path.as_str()) {
        return None;
    }
    s.cam_checked = Some(path.clone());
    if s.cam.is_some() {
        return None;
    }
    let file = beside_path(&path);
    if !solidcraft_io::vfs::exists(&file) {
        return None;
    }
    let read = solidcraft_io::vfs::read_to_string(&file, MAX_FILE_BYTES)
        .map_err(|e| e.to_string())
        .and_then(|text| serde_json::from_str::<CamState>(&text).map_err(|e| format!("Datei beschädigt ({e})")))
        .and_then(|st| validate_file(&st).map(|()| st));
    let st = match read {
        Ok(st) => st,
        Err(e) => return Some(Err(format!("CAM-Datei neben dem Teil ist nicht lesbar: {file}\n{e}\nDie Datei bleibt unverändert. Das Teil ist ohne CAM geöffnet."))),
    };
    s.cam = Some(Box::new(st));
    s.cam_saved = s.cam.clone();
    s.cam_undo.clear();
    s.cam_redo.clear();
    refresh_model(s);
    Some(Ok(file))
}

/// Solid JAK 17: the CAM has changes not in its file beside the design.
pub fn cam_unsaved(s: &Session) -> bool {
    !same_cam(s.cam.as_deref(), s.cam_saved.as_deref())
}

/// Before a `cam.*` command: the CAM as it is (none for other commands).
pub(crate) fn undo_mark(s: &Session, id: &str) -> Option<Option<Box<CamState>>> {
    (id.starts_with("cam.") && !keeps_cam(id)).then(|| s.cam.clone())
}

/// After a `cam.*` command that worked: one undo step when it changed the CAM.
pub(crate) fn undo_record(s: &mut Session, id: &str, label: &str, was: Option<Box<CamState>>) {
    if keeps_cam(id) || same_cam(was.as_deref(), s.cam.as_deref()) {
        return;
    }
    s.cam_undo.push(CamStep { label: cam_label(id, label), cam: was });
    if s.cam_undo.len() > MAX_CAM_UNDO {
        s.cam_undo.remove(0);
    }
    s.cam_redo.clear();
}

/// The German name of a CAM step, as the browser and the ribbon say it.
fn cam_label(id: &str, label: &str) -> String {
    let de = match id {
        "cam.setup" => "Setup",
        "cam.setup_new" => "Neues Setup",
        "cam.setup_delete" => "Setup löschen",
        "cam.setup_activate" => "Setup aktivieren",
        "cam.face" => "Planen",
        "cam.pocket" => "2D-Tasche",
        "cam.adaptive2d" => "Adaptives 2D-Schruppen",
        "cam.contour" => "2D-Kontur",
        "cam.slot" => "Nut",
        "cam.bore" => "Bohrfräsen",
        "cam.chamfer" => "2D-Fase",
        "cam.drill" => "Bohren",
        "cam.circular" => "Kreisförmig",
        "cam.thread" => "Gewinde",
        "cam.engrave" => "Gravieren",
        "cam.adaptive3d" => "Adaptives 3D-Schruppen",
        "cam.pocket3d" => "3D-Versatz-Schruppen",
        "cam.flat" => "Flach",
        "cam.parallel" => "Parallel",
        "cam.contour3d" => "3D-Kontur",
        "cam.spiral" => "Spirale",
        "cam.radial" => "Radial",
        "cam.scallop" => "HSC-Kontur",
        "cam.pencil" => "Hohlkehle",
        "cam.horizontal" => "Horizontal",
        "cam.project" => "Projizieren",
        "cam.trace" => "Projektion",
        "cam.ramp" => "Materialeinfahrt",
        "cam.morphed_spiral" => "Morph-Spirale",
        "cam.morph" => "Morph",
        "cam.flow" => "Leitkurven",
        "cam.blend" => "Blend",
        "cam.geodesic" => "Geodätische Linie",
        "cam.operation" => "Bearbeitung ändern",
        "cam.path_edit" => "Bahn bearbeiten",
        "cam.tool_library" => "Werkzeugbibliothek",
        "cam.machine_library" => "Maschinenbibliothek",
        "cam.open" => "CAM öffnen",
        "cam.nc_program" => "NC-Programm",
        "cam.my_tools" => "Werkzeug übernehmen",
        _ => label,
    };
    de.to_string()
}

/// Solid JAK 17: `cam.undo` – the CAM as it was before its last change.
fn cam_undo(s: &mut Session, _p: &Value) -> Result<Value> {
    let Some(step) = s.cam_undo.pop() else {
        return Err(EngineError::Other("Im CAM gibt es nichts rückgängig zu machen. Änderungen am Teil im Arbeitsbereich Design rückgängig machen.".into()));
    };
    let now = std::mem::replace(&mut s.cam, step.cam);
    s.cam_redo.push(CamStep { label: step.label.clone(), cam: now });
    refresh_model(s);
    Ok(json!({"undone": step.label}))
}

/// Solid JAK 17: `cam.redo` – the CAM change last taken back, again.
fn cam_redo(s: &mut Session, _p: &Value) -> Result<Value> {
    let Some(step) = s.cam_redo.pop() else {
        return Err(EngineError::Other("Im CAM gibt es nichts zu wiederholen.".into()));
    };
    let now = std::mem::replace(&mut s.cam, step.cam);
    s.cam_undo.push(CamStep { label: step.label.clone(), cam: now });
    refresh_model(s);
    Ok(json!({"redone": step.label}))
}

/// 17: whether a cutting move of `path` takes the tool (radius `r`) into the stock box: below its
/// top and nearer than `r` to it across (by the box grown by `r`, a little generous at corners).
fn touches_stock(path: &cam::toolpath::Toolpath, stock: &cam::program::Stock, r: f64) -> bool {
    use cam::toolpath::Move;
    let g = (r - 0.01).max(0.0);
    let top = stock.max[2] - 0.01;
    // The tool (a circle of radius `r`) reaches into the stock's outline: its centre nearer than
    // `r` to the rectangle (round at the corners, like the tool).
    let inside = |p: [f64; 2]| {
        let dx = (stock.min[0] - p[0]).max(0.0).max(p[0] - stock.max[0]);
        let dy = (stock.min[1] - p[1]).max(0.0).max(p[1] - stock.max[1]);
        dx * dx + dy * dy < g * g
    };
    // A straight piece: every half millimetre along it (at most 2000 points).
    let crosses = |a: [f64; 3], b: [f64; 3]| {
        if a[2].min(b[2]) >= top {
            return false;
        }
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let n = ((len / 0.5).ceil() as usize).clamp(1, 2000);
        (0..=n).any(|k| {
            let f = k as f64 / n as f64;
            let z = a[2] + (b[2] - a[2]) * f;
            z < top && inside([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f])
        })
    };
    let mut at: Option<[f64; 3]> = None;
    for m in &path.moves {
        match *m {
            Move::Rapid(p) => at = Some(p),
            Move::Linear { to, .. } => {
                if at.is_some_and(|a| crosses(a, to)) || (to[2] < top && inside([to[0], to[1]])) {
                    return true;
                }
                at = Some(to);
            }
            Move::Arc { to, center, clockwise, .. } => {
                // Points along the arc (a whole turn when it ends where it began).
                let a = at.unwrap_or(to);
                let rad = ((a[0] - center[0]).powi(2) + (a[1] - center[1]).powi(2)).sqrt();
                let a0 = (a[1] - center[1]).atan2(a[0] - center[0]);
                let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
                let tau = std::f64::consts::TAU;
                let mut sweep = if clockwise { (a0 - a1).rem_euclid(tau) } else { (a1 - a0).rem_euclid(tau) };
                if sweep < 1e-9 {
                    sweep = tau;
                }
                let n = 32;
                let hit = (0..=n).any(|k| {
                    let f = k as f64 / n as f64;
                    let ang = if clockwise { a0 - f * sweep } else { a0 + f * sweep };
                    let z = a[2] + (to[2] - a[2]) * f;
                    z < top && inside([center[0] + rad * ang.cos(), center[1] + rad * ang.sin()])
                });
                if hit {
                    return true;
                }
                at = Some(to);
            }
            Move::Drill { x, y, bottom, .. } => {
                if bottom < top && inside([x, y]) {
                    return true;
                }
                at = Some([x, y, bottom]);
            }
        }
    }
    false
}

/// The session's CAM state, made the first time with JAK's own tools („Meine Werkzeuge“, 17)
/// or else the standard ones (7: with the model mesh brought up to date).
fn state(s: &mut Session) -> &mut CamState {
    refresh_model(s);
    s.cam.get_or_insert_with(fresh_cam)
}

/// 17: a new CAM: with „Meine Werkzeuge“ when there are any, else the standard tools.
pub fn fresh_cam() -> Box<CamState> {
    let mut st = CamState::default();
    if let Some(mine) = my_tools().filter(|m| !m.tools.is_empty()) {
        st.tools = mine;
    }
    // 31: und mit der Maschine dieses Rechners.
    if let Some(m) = super::own_machine::get() {
        st.program.machine = m;
    }
    Box::new(st)
}

// ---------- 17: „Meine Werkzeuge“ ----------

/// 17: where „Meine Werkzeuge“ is kept: one file for every design on this computer
/// (`SOLIDJAK_MY_TOOLS` overrides it, for tests).
pub fn my_tools_path() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("SOLIDJAK_MY_TOOLS").filter(|p| !p.is_empty()) {
        return Some(p.into());
    }
    crate::recovery::data_dir().map(|d| d.join("solidjak").join("meine_werkzeuge.json"))
}

/// 17: „Meine Werkzeuge“ (`None`: not made yet or unreadable).
pub fn my_tools() -> Option<cam::ToolLibrary> {
    let text = std::fs::read_to_string(my_tools_path()?).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_my_tools(lib: &cam::ToolLibrary) -> std::result::Result<(), String> {
    let path = my_tools_path().ok_or("Kein Ordner für „Meine Werkzeuge“ gefunden")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(lib).map_err(|e| e.to_string())?;
    solidcraft_io::safe_write::write_atomic_no_follow(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// 17: copy `tool` (and its holder, when `from` has it) into `to`, under its own number when that
/// is free or holds the same tool, else the next free number. Returns the number used.
fn copy_tool(tool: &cam::Tool, from: &cam::ToolLibrary, to: &mut cam::ToolLibrary) -> u32 {
    let mut t = tool.clone();
    if to.get(t.number).is_some_and(|o| o.description != t.description || o.kind != t.kind || (o.diameter - t.diameter).abs() > 1e-9) {
        t.number = (1..100_000).find(|n| to.get(*n).is_none()).unwrap_or(99_999);
        t.length_offset = t.number;
        t.diameter_offset = t.number;
    }
    if !t.holder.trim().is_empty()
        && to.holder(&t.holder).is_none()
        && let Some(h) = from.holder(&t.holder).cloned()
    {
        let _ = to.put_holder(h);
    }
    let n = t.number;
    to.put(t);
    n
}

// ---------- 17 Teil 4: Vorlagen ----------

/// 17 Teil 4: where templates are kept – one file each, for every design on this computer
/// (`SOLIDJAK_TEMPLATES` overrides the folder, for tests).
pub fn templates_dir() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("SOLIDJAK_TEMPLATES").filter(|p| !p.is_empty()) {
        return Some(p.into());
    }
    crate::recovery::data_dir().map(|d| d.join("solidjak").join("vorlagen"))
}

/// 17 Teil 4: a template: operations with the tools they use (Fusion „Als Vorlage speichern“).
#[derive(serde::Serialize, serde::Deserialize)]
struct Template {
    name: String,
    #[serde(default)]
    comment: String,
    operations: Vec<cam::Operation>,
    tools: Vec<cam::Tool>,
    #[serde(default)]
    holders: Vec<cam::holder::Holder>,
}

/// Most operations in one template; most bytes read from one template file.
const MAX_TEMPLATE_OPS: usize = 200;
const MAX_TEMPLATE_BYTES: u64 = 20 * 1024 * 1024;

/// A file name for template `name` (letters, digits, space, - and _ kept; nothing that leaves the folder).
fn template_file(name: &str) -> Option<std::path::PathBuf> {
    let clean: String = name.trim().chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' }).take(60).collect();
    let clean = clean.trim().trim_start_matches('.').to_string();
    if clean.is_empty() {
        return None;
    }
    Some(templates_dir()?.join(format!("{clean}.json")))
}

fn read_template(path: &std::path::Path) -> std::result::Result<Template, String> {
    let len = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if len > MAX_TEMPLATE_BYTES {
        return Err(format!("{}: zu groß", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let t: Template = serde_json::from_str(&text).map_err(|e| format!("{}: keine Solid-JAK-Vorlage ({e})", path.display()))?;
    if t.operations.is_empty() || t.operations.len() > MAX_TEMPLATE_OPS {
        return Err(format!("{}: 1 bis {MAX_TEMPLATE_OPS} Bearbeitungen", path.display()));
    }
    Ok(t)
}

/// 17 Teil 4: `cam.template_library` (VERWALTEN → Vorlagenbibliothek): `{}` listet,
/// `{action: save, name, ops: [Nummern], comment?, overwrite?}` speichert Bearbeitungen des
/// aktiven Setups mit ihren Werkzeugen, `{action: delete, name}` löscht eine Vorlage.
fn template_library(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.template_library";
    let dir = templates_dir().ok_or_else(|| other("Kein Ordner für Vorlagen gefunden"))?;
    match str_(p, "action").unwrap_or("list") {
        "list" => {
            let mut list = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&dir) {
                let mut paths: Vec<_> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
                paths.sort();
                for path in paths.into_iter().take(1000) {
                    match read_template(&path) {
                        Ok(t) => list.push(json!({
                            "name": t.name,
                            "comment": t.comment,
                            "operations": t.operations.iter().map(|o| json!({"name": o.name, "kind": o.kind.label(), "tool": o.tool})).collect::<Vec<_>>(),
                        })),
                        Err(e) => list.push(json!({"name": path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "error": e})),
                    }
                }
            }
            Ok(json!({ "folder": dir.display().to_string(), "templates": list }))
        }
        "save" => {
            let mut name = str_(p, "name").map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad(cmd, "`name`: Name der Vorlage"))?.chars().take(55).collect::<String>();
            let mut path = template_file(&name).ok_or_else(|| bad(cmd, "Name der Vorlage: Buchstaben oder Ziffern"))?;
            // `unique`: „Name (2)“ … statt Fehler, wenn es den Namen schon gibt.
            if path.exists() && p.get("unique").and_then(Value::as_bool).unwrap_or(false) {
                let base = name.clone();
                for k in 2..1000 {
                    let n = format!("{base} ({k})");
                    if let Some(q) = template_file(&n).filter(|q| !q.exists()) {
                        (name, path) = (n, q);
                        break;
                    }
                }
            }
            if path.exists() && !p.get("overwrite").and_then(Value::as_bool).unwrap_or(false) {
                return Err(bad(cmd, format!("Vorlage „{name}“ gibt es schon (überschreiben?)")));
            }
            let st = state(s);
            let idx: Vec<usize> = p.get("ops").and_then(Value::as_array).ok_or_else(|| bad(cmd, "`ops`: Nummern der Bearbeitungen (ab 0)"))?.iter().map(|v| v.as_u64().map(|i| i as usize)).collect::<Option<_>>().ok_or_else(|| bad(cmd, "`ops`: Nummern"))?;
            if idx.is_empty() || idx.len() > MAX_TEMPLATE_OPS || idx.iter().any(|i| *i >= st.program.operations.len()) {
                return Err(bad(cmd, "`ops`: gültige Nummern der Bearbeitungen"));
            }
            let mut idx = idx;
            idx.sort_unstable();
            idx.dedup();
            let operations: Vec<cam::Operation> = idx.iter().map(|i| st.program.operations[*i].clone()).collect();
            let mut tools: Vec<cam::Tool> = Vec::new();
            let mut holders: Vec<cam::holder::Holder> = Vec::new();
            // 17 Teil 4: auch das Referenzwerkzeug von „Ecken“.
            let numbers = operations.iter().filter(|o| !o.kind.without_tool()).flat_map(|o| {
                let r = match &o.kind {
                    cam::OperationKind::Surface3D(sp) => sp.ref_tool,
                    _ => None,
                };
                std::iter::once(o.tool).chain(r)
            });
            for n in numbers.collect::<Vec<_>>() {
                if let Some(t) = st.tools.get(n)
                    && !tools.iter().any(|x| x.number == t.number)
                {
                    if let Some(h) = st.tools.holder(&t.holder)
                        && !holders.iter().any(|x| x.name == h.name)
                    {
                        holders.push(h.clone());
                    }
                    tools.push(t.clone());
                }
            }
            let t = Template { name: name.clone(), comment: str_(p, "comment").unwrap_or("").chars().take(500).collect(), operations, tools, holders };
            std::fs::create_dir_all(&dir).map_err(|e| other(format!("{}: {e}", dir.display())))?;
            let text = serde_json::to_string_pretty(&t).map_err(|e| other(e.to_string()))?;
            std::fs::write(&path, text).map_err(|e| other(format!("{}: {e}", path.display())))?;
            Ok(json!({ "name": name, "file": path.display().to_string(), "operations": t.operations.len() }))
        }
        "delete" => {
            let name = str_(p, "name").ok_or_else(|| bad(cmd, "`name` fehlt"))?;
            let path = template_file(name).filter(|p| p.exists()).ok_or_else(|| bad(cmd, format!("Vorlage „{name}“ gibt es nicht")))?;
            std::fs::remove_file(&path).map_err(|e| other(format!("{}: {e}", path.display())))?;
            Ok(json!({ "deleted": name }))
        }
        a => Err(bad(cmd, format!("`action` `{a}`: list, save oder delete"))),
    }
}

/// 17 Teil 4: `cam.template_insert {name}` – die Bearbeitungen einer Vorlage ans Ende des aktiven
/// Setups. Werkzeuge kommen mit (gleiche Nummer, wenn frei oder dasselbe Werkzeug, sonst die
/// nächste freie); Namen werden frei gemacht (Muster gehen mit); Auswahlen am Modell (Ketten,
/// Löcher) sind von einem anderen Teil – sie stehen auf „Auswahl prüfen“.
fn template_insert(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.template_insert";
    let name = str_(p, "name").ok_or_else(|| bad(cmd, "`name`: Name der Vorlage"))?;
    let path = template_file(name).filter(|p| p.exists()).ok_or_else(|| bad(cmd, format!("Vorlage „{name}“ gibt es nicht")))?;
    let t = read_template(&path).map_err(other)?;
    let st = state(s);
    if st.program.operations.len() + t.operations.len() > MAX_OPERATIONS {
        return Err(bad(cmd, format!("Höchstens {MAX_OPERATIONS} Bearbeitungen")));
    }
    let mut next = st.clone();
    let mut from = cam::ToolLibrary { tools: t.tools.clone(), ..Default::default() };
    for h in &t.holders {
        let _ = from.put_holder(h.clone());
    }
    let mut renamed: Vec<(String, String)> = Vec::new();
    let mut names = Vec::new();
    let first = next.program.operations.len();
    // Ein Ordner der Vorlage, den es hier schon gibt, kommt als eigener Ordner („Name (2)“).
    let had: Vec<String> = next.program.operations.iter().filter_map(|o| o.folder.clone()).collect();
    let mut folder_names: Vec<(String, String)> = Vec::new();
    for f in t.operations.iter().filter_map(|o| o.folder.clone()) {
        if had.contains(&f) && !folder_names.iter().any(|(a, _)| *a == f) {
            let free = (2..1000).map(|k| format!("{f} ({k})")).find(|n| !had.contains(n)).unwrap_or_else(|| format!("{f} (Vorlage)"));
            folder_names.push((f, free));
        }
    }
    for mut op in t.operations {
        if let Some((_, new)) = op.folder.as_ref().and_then(|f| folder_names.iter().find(|(a, _)| a == f)) {
            op.folder = Some(new.clone());
        }
        if !op.kind.without_tool() {
            let tool = from.get(op.tool).cloned().ok_or_else(|| other(format!("Vorlage: Werkzeug T{} fehlt in der Vorlage", op.tool)))?;
            op.tool = copy_tool(&tool, &from, &mut next.tools);
        }
        // 17 Teil 4: Referenzwerkzeug von „Ecken“ mitnehmen.
        if let cam::OperationKind::Surface3D(sp) = &mut op.kind
            && let Some(n) = sp.ref_tool
            && let Some(rt) = from.get(n).cloned()
        {
            sp.ref_tool = Some(copy_tool(&rt, &from, &mut next.tools));
        }
        let free = free_op_name(&next.program, &op.name);
        if free != op.name {
            renamed.push((op.name.clone(), free.clone()));
            op.name = free;
        }
        if op.keeps_picks() {
            op.model_print = Some(u64::MAX);
        }
        // 17 Teil 4: Bahn bearbeiten hängt an Stellen des Teils der Vorlage – nicht mitnehmen.
        op.edits.clear();
        names.push(op.name.clone());
        next.program.operations.push(op);
    }
    for o in next.program.operations[first..].iter_mut() {
        if let cam::OperationKind::Pattern(pp) = &mut o.kind {
            for n in &mut pp.ops {
                if let Some((_, new)) = renamed.iter().find(|(old, _)| old == n) {
                    *n = new.clone();
                }
            }
        }
    }
    let warnings = match next.compute() {
        Ok(c) => c.warnings,
        Err(e) if e == wait::PENDING => return Err(other(e)),
        Err(e) => vec![e],
    };
    *st = next;
    Ok(json!({ "operations": names, "warnings": warnings }))
}

/// 17: tools of the design whose tool of the same number in „Meine Werkzeuge“ is different now
/// (measured again, sharpened …): (number, what changed).
pub fn changed_in_mine(st: &CamState, mine: &cam::ToolLibrary) -> Vec<u32> {
    st.tools.tools.iter().filter(|t| mine.get(t.number).is_some_and(|m| m.description == t.description && m != *t)).map(|t| t.number).collect()
}

/// `cam.my_tools`: „Meine Werkzeuge“, JAK's own tools for every design (17).
fn my_tools_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.my_tools";
    let mut mine = my_tools().unwrap_or_else(|| cam::ToolLibrary { name: "Meine Werkzeuge".into(), tools: Vec::new(), holders: Vec::new() });
    let mut changed = false;
    let mut note = String::new();
    let nums = |k: &str, all: &[u32]| -> Result<Option<Vec<u32>>> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(a)) if a == "all" => Ok(Some(all.to_vec())),
            Some(Value::Array(a)) => a.iter().map(|v| v.as_u64().map(|n| n as u32).ok_or_else(|| bad(cmd, format!("`{k}`: Werkzeugnummern")))).collect::<Result<Vec<_>>>().map(Some),
            Some(v) => v.as_u64().map(|n| Some(vec![n as u32])).ok_or_else(|| bad(cmd, format!("`{k}`: Werkzeugnummer, Liste oder \"all\""))),
        }
    };
    // Aus dem Teil in „Meine Werkzeuge“ (auch: geänderte Maße dort ersetzen).
    let doc_numbers: Vec<u32> = s.cam.as_ref().map(|c| c.tools.tools.iter().map(|t| t.number).collect()).unwrap_or_default();
    if let Some(list) = nums("from_document", &doc_numbers)? {
        let st = state(s);
        for n in &list {
            let t = st.tools.get(*n).cloned().ok_or_else(|| bad(cmd, format!("T{n} gibt es im Teil nicht")))?;
            // Gleiche Nummer = dasselbe Werkzeug: in „Meine Werkzeuge“ ersetzen.
            mine.tools.retain(|m| m.number != t.number);
            copy_tool(&t, &st.tools, &mut mine);
        }
        changed = true;
        note = format!("{} Werkzeug(e) in „Meine Werkzeuge“ gespeichert", list.len());
    }
    let standard = cam::ToolLibrary::standard(cam::Machine::jak_mill().max_rpm);
    let std_numbers: Vec<u32> = standard.tools.iter().map(|t| t.number).collect();
    if let Some(list) = nums("standard_to_mine", &std_numbers)? {
        for n in &list {
            let t = standard.get(*n).cloned().ok_or_else(|| bad(cmd, format!("T{n} gibt es im Standard nicht")))?;
            let used = copy_tool(&t, &standard, &mut mine);
            note = format!("Standard-T{n} in „Meine Werkzeuge“ als T{used}");
        }
        changed = true;
    }
    if let Some(n) = p.get("remove").and_then(Value::as_u64) {
        let before = mine.tools.len();
        mine.tools.retain(|t| u64::from(t.number) != n);
        if mine.tools.len() == before {
            return Err(bad(cmd, format!("T{n} ist nicht in „Meine Werkzeuge“")));
        }
        changed = true;
        note = format!("T{n} aus „Meine Werkzeuge“ entfernt");
    }
    // Ins Teil: aus „Meine Werkzeuge“ oder aus dem Standard.
    let mine_numbers: Vec<u32> = mine.tools.iter().map(|t| t.number).collect();
    if let Some(list) = nums("to_document", &mine_numbers)? {
        let st = state(s);
        let mut used = Vec::new();
        for n in &list {
            let t = mine.get(*n).cloned().ok_or_else(|| bad(cmd, format!("T{n} ist nicht in „Meine Werkzeuge“")))?;
            // Gleiche Nummer im Teil = dasselbe Werkzeug: übernehmen (neue Maße).
            if st.tools.get(t.number).is_some_and(|o| o.description == t.description) {
                st.tools.tools.retain(|o| o.number != t.number);
            }
            used.push(copy_tool(&t, &mine, &mut st.tools));
        }
        note = format!("Ins Teil übernommen: {}", used.iter().map(|n| format!("T{n}")).collect::<Vec<_>>().join(", "));
    }
    if let Some(list) = nums("standard_to_document", &std_numbers)? {
        let st = state(s);
        let mut used = Vec::new();
        for n in &list {
            let t = standard.get(*n).cloned().ok_or_else(|| bad(cmd, format!("T{n} gibt es im Standard nicht")))?;
            used.push(copy_tool(&t, &standard, &mut st.tools));
        }
        note = format!("Ins Teil übernommen: {}", used.iter().map(|n| format!("T{n}")).collect::<Vec<_>>().join(", "));
    }
    if changed {
        save_my_tools(&mine).map_err(other)?;
    }
    let differ = s.cam.as_ref().map(|c| changed_in_mine(c, &mine)).unwrap_or_default();
    Ok(json!({
        "tools": mine.tools,
        "holders": mine.holders,
        "standard": standard.tools,
        "path": my_tools_path().map(|p| p.display().to_string()),
        "changed_in_mine": differ,
        "note": note,
    }))
}

/// 14: the model body of setup `su` as triangles in its work coordinates (turned over for a
/// second clamping), finer than the display mesh. `None` without a body.
pub fn setup_mesh(s: &Session, su: &cam::Setup) -> Option<std::sync::Arc<cam::surface::TriMesh>> {
    let body = su.model_body.clone()?;
    body_mesh(s, su, &body)
}

/// 17 Teil 4: the body „Aus Körper“ of setup `su` (its stock) as triangles in work coordinates;
/// `None` with another stock mode or without the body.
pub fn stock_solid_mesh(s: &Session, su: &cam::Setup) -> Option<std::sync::Arc<cam::surface::TriMesh>> {
    if su.stock_spec.mode != cam::StockMode::FromSolid {
        return None;
    }
    let body = su.stock_spec.solid.clone()?;
    body_mesh(s, su, &body)
}

/// Body `body` as triangles in the work coordinates of `su`, finer than the display mesh.
fn body_mesh(s: &Session, su: &cam::Setup, body: &str) -> Option<std::sync::Arc<cam::surface::TriMesh>> {
    s.world_state().ok().and_then(|w| {
        let b = w.body(body)?;
        let shown = b.mesh();
        // The display mesh has a chord tolerance of 1/1000 of the body (0,15 mm on a 150 mm
        // plate): its round holes are too small by that much, and the simulation would call the
        // true circle of a 2D pocket „Teil verletzt“. CAM gets a finer mesh of the same body.
        let chord = (b.body.size() * 1e-4).clamp(0.005, 0.02);
        let fine = (b.display_tol() > chord)
            .then(|| b.body.mesh(&solidcraft_kernel::MeshTolerance { chord, angle: Some(solidcraft_kernel::DISPLAY_ANGLE) }).ok())
            .flatten()
            .filter(|f| !f.triangles.is_empty() && f.triangles.len() <= 3_000_000 && same_box(f, &shown));
        let m = fine.as_ref().unwrap_or(&shown);
        // 14: in the setup's work coordinates (turned over for a second clamping).
        let p = |i: u32| m.positions.get(i as usize).map(|q| su.to_work([q.x, q.y, q.z]));
        // 17: with the face of every triangle (Flächen meiden).
        let with_face = m.tri_face.len() == m.triangles.len();
        let (tris, faces): (Vec<[[f64; 3]; 3]>, Vec<u32>) = m
            .triangles
            .iter()
            .enumerate()
            .filter_map(|(k, t)| Some(([p(t[0])?, p(t[1])?, p(t[2])?], if with_face { m.tri_face[k] } else { 0 })))
            .unzip();
        Some(std::sync::Arc::new(cam::surface::TriMesh::with_faces(tris, if with_face { faces } else { Vec::new() })))
    })
}

/// 7: the setup's model body as triangles in work coordinates, made again when the body, the
/// model (session revision) or the origin changed.
pub fn refresh_model(s: &mut Session) {
    refresh_mesh(s);
    refresh_start(s);
}

/// 21 (Analyse R7): das Rohteil des aktiven Setups, wenn es „Aus vorherigem Setup“ kommt – die
/// Setups davor durchgerechnet und gewendet übernommen (wie die Simulation), damit Schruppen
/// nur dort fährt, wo noch Material ist. Nur neu, wenn sich davor etwas geändert hat.
fn refresh_start(s: &mut Session) {
    use std::hash::{Hash, Hasher};
    let Some(st) = s.cam.as_ref() else { return };
    // 29: läuft schon (oder ist abgebrochen): nicht in jedem Bild neu nachsehen.
    if st.start_pending && wait::is_beside() && (wait::busy().is_some() || wait::cancelled()) {
        return;
    }
    let all = st.all();
    let active = st.active.min(all.len().saturating_sub(1));
    if active == 0 || all.get(active).is_none_or(|p| p.setup.stock_spec.mode != cam::StockMode::FromPrevious) {
        if let Some(st) = s.cam.as_mut() {
            st.start = StartStock::default();
            st.start_key = None;
            st.start_pending = false;
        }
        return;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.revision.hash(&mut h);
    active.hash(&mut h);
    for p in &all[..=active] {
        serde_json::to_string(p).unwrap_or_default().hash(&mut h);
    }
    serde_json::to_string(&st.tools).unwrap_or_default().hash(&mut h);
    serde_json::to_string(&st.post).unwrap_or_default().hash(&mut h);
    let key = h.finish();
    if st.start_key == Some(key) {
        return;
    }
    // 29: die Setups davor rechnen und fräsen kann lange dauern: neben der Oberfläche, und nur
    // neu, wenn sich an ihnen wirklich etwas geändert hat (nicht nur irgendwo am Entwurf).
    static STARTS: Remembered<Option<std::sync::Arc<cam::stocksim::ZMap>>> = std::sync::Mutex::new(Vec::new());
    let (tools, post) = (st.tools.clone(), st.post.clone());
    let bodies: Vec<Bodies> = all[..active].iter().map(|p| (setup_mesh(s, &p.setup), stock_solid_mesh(s, &p.setup))).collect();
    let exact = digest(&(&all[..active], &all[active].setup, &tools, &post, bodies.iter().map(|b| (b.0.as_deref().map(mesh_key), b.1.as_deref().map(mesh_key))).collect::<Vec<_>>()));
    let work = move || {
        let find = |su: &cam::Setup| all.iter().position(|p| std::ptr::eq(&p.setup, su)).and_then(|i| bodies.get(i).cloned()).unwrap_or_default();
        carried_from(&all, active, &tools, &post, &find).map(|z| z.map(std::sync::Arc::new))
    };
    let (start, pending) = match wait::result(&STARTS, exact, work) {
        Ok(z) => ((*z).clone(), false),
        Err(e) if e == wait::PENDING => (None, true),
        Err(e) => {
            log::warn!("Rohteil aus dem Setup davor nicht berechenbar: {e}");
            (None, false)
        }
    };
    if let Some(st) = s.cam.as_mut() {
        st.start = StartStock(start);
        st.start_key = (!pending).then_some(key);
        st.start_pending = pending;
    }
}

/// A setup's model and its „Aus Körper“ stock as triangles.
type Bodies = (Option<std::sync::Arc<cam::surface::TriMesh>>, Option<std::sync::Arc<cam::surface::TriMesh>>);

/// 27: the uncut stock of one part: its own shape, or `start`, what the setups before left.
fn one_stock(su: &cam::Setup, solid: Option<&cam::surface::TriMesh>, start: Option<&cam::stocksim::ZMap>, cell: f64, max_cells: usize) -> std::result::Result<cam::stocksim::ZMap, String> {
    use cam::stocksim::ZMap;
    match su.stock_spec.mode {
        cam::StockMode::FromPrevious => start.cloned().ok_or_else(|| "Rohteil aus vorherigem Setup fehlt.".into()),
        cam::StockMode::FromSolid => Ok(ZMap::of_solid(&su.stock, solid.filter(|m| !m.is_empty()).ok_or("Rohteilkörper fehlt")?, cell, max_cells, None)),
        _ => Ok(ZMap::of_shape(&su.stock, su.stock_shape.as_ref(), cell, max_cells, None)),
    }
}

/// 27: the active setup for all its equal parts ([`cam::multi::lay_out`]) from the computed
/// first one. With only one part: the same again.
pub fn lay_out(s: &Session, c: &cam::program::Computed) -> std::result::Result<(cam::NcProgram, cam::program::Computed), String> {
    let st = s.cam.as_ref().ok_or("Erst ein Setup anlegen (SETUP → Setup).")?;
    let su = &st.program.setup;
    let one = || one_stock(su, stock_solid_mesh(s, su).as_deref(), st.start.0.as_deref(), 0.4, 1_500_000);
    let (p, c) = cam::multi::lay_out(&st.program, c, one, false)?;
    few_moves(&c)?;
    Ok((p, c))
}

fn few_moves(c: &cam::program::Computed) -> std::result::Result<(), String> {
    let moves: usize = c.sections.iter().map(|s| s.toolpath.moves.len()).sum();
    if moves > MAX_MOVES {
        return Err(format!("Zu viele Bewegungen für alle Teile zusammen ({moves}): weniger Teile in einem Programm oder gröbere Zustellung"));
    }
    Ok(())
}

/// 21 (R7): die Setups vor `active` (ab dem letzten mit eigenem Rohteil) rechnen und simulieren;
/// das Ergebnis in den Koordinaten von `active`. `None`: eigenes Rohteil.
fn carried_from(all: &[cam::NcProgram], active: usize, tools: &cam::ToolLibrary, post: &cam::post::mach4::Mach4Options, bodies: &dyn Fn(&cam::Setup) -> Bodies) -> std::result::Result<Option<cam::stocksim::ZMap>, String> {
    use cam::stocksim::{SimCutter, Timeline, ZMap};
    const CELL: f64 = 0.4;
    const MAX: usize = 1_500_000;
    if active == 0 || all.get(active).is_none_or(|p| p.setup.stock_spec.mode != cam::StockMode::FromPrevious) {
        return Ok(None);
    }
    let mut first = active;
    while first > 0 && all[first].setup.stock_spec.mode == cam::StockMode::FromPrevious {
        first -= 1;
    }
    let mut map: Option<ZMap> = None;
    for k in first..active {
        let prog = &all[k];
        let su = &prog.setup;
        let (mesh, solid) = bodies(su);
        let mut z = match &map {
            None => match solid {
                Some(solid) => ZMap::of_solid(&su.stock, &solid, CELL, MAX, None),
                None => ZMap::of_shape(&su.stock, su.stock_shape.as_ref(), CELL, MAX, None),
            },
            Some(prev) => {
                let ps = &all[k - 1].setup;
                ZMap::carried(prev, |p| ps.to_work(su.to_world(p)), &su.stock, CELL, MAX, None)
            }
        };
        let carried_in = (k > first).then(|| std::sync::Arc::new(z.clone()));
        let computed = paths_of(prog, tools, mesh.as_ref(), carried_in.as_ref(), false).map_err(|e| format!("{}: {e}", su.name))?;
        if !computed.sections.is_empty() {
            let tl = match cam::ncread::of_program(prog, &computed, post).and_then(|(run, marks)| Timeline::from_nc(&prog.machine, &computed.sections, &run, &marks, 0.5, 1_500_000)) {
                Ok(tl) => tl,
                Err(_) => Timeline::build(&prog.machine, &computed.sections, su.clearance, 0.5, 1_500_000)?,
            };
            let cutters: Vec<SimCutter> = tl.sections.iter().map(SimCutter::of_part).collect();
            let mut problems = Vec::new();
            z.run(&tl, &cutters, 0, tl.steps.len(), &mut problems);
        }
        map = Some(z);
    }
    let Some(prev) = map else { return Ok(None) };
    let (ps, su) = (&all[active - 1].setup, &all[active].setup);
    Ok(Some(ZMap::carried(&prev, |p| ps.to_work(su.to_world(p)), &su.stock, CELL, MAX, None)))
}

fn refresh_mesh(s: &mut Session) {
    let Some(st) = s.cam.as_ref() else { return };
    let su = &st.program.setup;
    let Some(body) = su.model_body.clone() else {
        if let Some(st) = s.cam.as_mut() {
            st.model = None;
            st.model_key = None;
            st.model_print = None;
            st.model_print_abs = None;
        }
        return;
    };
    let o = su.origin_world;
    let key = (body.clone(), s.revision, [o[0].to_bits(), o[1].to_bits(), o[2].to_bits()], su.orientation);
    let su = su.clone();
    if st.model_key.as_ref() == Some(&key) {
        return;
    }
    let mesh = setup_mesh(s, &su);
    if let Some(st) = s.cam.as_mut() {
        st.model_print = mesh.as_deref().map(model_print_moved);
        st.model_print_abs = mesh.as_deref().map(model_print);
        st.model = mesh;
        st.model_key = Some(key);
    }
}

/// 17: a fingerprint of a model's shape: its triangle count, box and the sum of its corners,
/// each to 1 µm. The same body meshed again gives the same; a hole more or less does not.
pub fn model_print(m: &cam::surface::TriMesh) -> u64 {
    print_of(m, [0.0; 3])
}

/// 17 Teil 2: the fingerprint measured from the model's lowest corner – the same when only the
/// setup's origin moved (the picks move with it), different when the shape changed.
pub fn model_print_moved(m: &cam::surface::TriMesh) -> u64 {
    print_of(m, m.min)
}

fn print_of(m: &cam::surface::TriMesh, o: [f64; 3]) -> u64 {
    use std::hash::{Hash, Hasher};
    let q = |v: f64| (v * 1000.0).round() as i64;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    m.tris.len().hash(&mut h);
    for v in [m.min, m.max] {
        (q(v[0] - o[0]), q(v[1] - o[1]), q(v[2] - o[2])).hash(&mut h);
    }
    let mut sum = [0.0f64; 3];
    for t in &m.tris {
        for p in t {
            for k in 0..3 {
                sum[k] += p[k] - o[k];
            }
        }
    }
    (q(sum[0]), q(sum[1]), q(sum[2])).hash(&mut h);
    h.finish()
}

/// 17: operation `op` was picked on another model than the setup's now (Fusion: out of date).
/// Teil 2: a print from before (Teil 1, absolute) still counts as the same model.
pub fn outdated(st: &CamState, op: &cam::Operation) -> bool {
    op.keeps_picks() && op.model_print.is_some() && st.model_print.is_some() && op.model_print != st.model_print && op.model_print != st.model_print_abs
}

/// Whether two meshes of one body stand in the same place (the fine CAM mesh is made from the
/// body's own geometry; a placed copy may keep that elsewhere – then the display mesh is used).
fn same_box(a: &solidcraft_geom::Mesh, b: &solidcraft_geom::Mesh) -> bool {
    let bx = |m: &solidcraft_geom::Mesh| {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for q in &m.positions {
            for (k, v) in [q.x, q.y, q.z].into_iter().enumerate() {
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
        (lo, hi)
    };
    let ((la, ha), (lb, hb)) = (bx(a), bx(b));
    (0..3).all(|k| (la[k] - lb[k]).abs() < 0.5 && (ha[k] - hb[k]).abs() < 0.5)
}

fn other(msg: impl Into<String>) -> EngineError {
    EngineError::Other(msg.into())
}

fn num(cmd: &str, p: &Value, k: &str) -> Result<Option<f64>> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_f64() {
            Some(x) if x.is_finite() && x.abs() <= MAX_MM * 100.0 => Ok(Some(x)),
            _ => Err(bad(cmd, format!("`{k}` muss eine Zahl sein"))),
        },
    }
}

fn req_num(cmd: &str, p: &Value, k: &str) -> Result<f64> {
    num(cmd, p, k)?.ok_or_else(|| bad(cmd, format!("`{k}` fehlt")))
}

fn point(cmd: &str, v: &Value, what: &str) -> Result<[f64; 2]> {
    let xy = match v {
        Value::Array(a) if a.len() == 2 => a.first().and_then(Value::as_f64).zip(a.get(1).and_then(Value::as_f64)),
        Value::Object(o) => o.get("x").and_then(Value::as_f64).zip(o.get("y").and_then(Value::as_f64)),
        _ => None,
    };
    match xy {
        Some((x, y)) if x.is_finite() && y.is_finite() && x.abs() <= MAX_MM && y.abs() <= MAX_MM => Ok([x, y]),
        _ => Err(bad(cmd, format!("{what} muss ein Punkt [x, y] sein"))),
    }
}

fn points(cmd: &str, p: &Value, k: &str) -> Result<Vec<[f64; 2]>> {
    let list = p.get(k).and_then(Value::as_array).ok_or_else(|| bad(cmd, format!("`{k}` muss eine Liste von Punkten sein")))?;
    if list.is_empty() || list.len() > MAX_POINTS {
        return Err(bad(cmd, format!("`{k}`: 1 bis {MAX_POINTS} Punkte")));
    }
    list.iter().map(|v| point(cmd, v, k)).collect()
}

/// A shape, as the core writes it (`{"Circle": {...}}`) or plainly:
/// `{"type": "circle", "center": [x, y], "diameter": d}`, `{"type": "rect", "min", "max",
/// "corner_radius"?}`, `{"type": "slot", "a", "b", "width"}`, `{"type": "polygon", "points"}`.
pub fn shape(cmd: &str, v: &Value) -> Result<cam::Shape> {
    let kind = str_(v, "type").map(str::to_ascii_lowercase);
    let shape = match kind.as_deref() {
        Some("circle" | "kreis") => cam::Shape::Circle { center: point(cmd, v.get("center").unwrap_or(&Value::Null), "center")?, diameter: req_num(cmd, v, "diameter")? },
        Some("rect" | "rectangle" | "rechteck") => cam::Shape::Rect {
            min: point(cmd, v.get("min").unwrap_or(&Value::Null), "min")?,
            max: point(cmd, v.get("max").unwrap_or(&Value::Null), "max")?,
            corner_radius: num(cmd, v, "corner_radius")?.unwrap_or(0.0),
        },
        Some("slot" | "langloch") => cam::Shape::Slot {
            a: point(cmd, v.get("a").unwrap_or(&Value::Null), "a")?,
            b: point(cmd, v.get("b").unwrap_or(&Value::Null), "b")?,
            width: req_num(cmd, v, "width")?,
        },
        Some("polygon") => cam::Shape::Polygon { points: points(cmd, v, "points")? },
        Some(other) => return Err(bad(cmd, format!("Form `{other}` gibt es nicht (circle, rect, slot, polygon)"))),
        None => {
            if let Some(Value::Array(pts)) = v.get("Polygon").and_then(|o| o.get("points"))
                && pts.len() > MAX_POINTS
            {
                return Err(bad(cmd, format!("Polygon: höchstens {MAX_POINTS} Ecken")));
            }
            serde_json::from_value(v.clone()).map_err(|e| bad(cmd, format!("`shape`: {e}")))?
        }
    };
    shape.validate().map_err(|e| bad(cmd, e))?;
    Ok(shape)
}

fn req_shape(cmd: &str, p: &Value) -> Result<cam::Shape> {
    // 6c: `shapes` (mehrere Ketten): die erste ist die Form der Bearbeitung.
    if let Some(first) = p.get("shapes").and_then(Value::as_array).and_then(|a| a.first()) {
        return shape(cmd, first);
    }
    shape(cmd, p.get("shape").ok_or_else(|| bad(cmd, "`shape` fehlt"))?)
}

/// 6c: the chains after the first (`shapes[1..]`).
fn more_shapes(cmd: &str, p: &Value) -> Result<Vec<cam::Shape>> {
    match p.get("shapes") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => {
            if a.is_empty() {
                return Err(bad(cmd, "`shapes`: mindestens eine Kette"));
            }
            if a.len() > 200 {
                return Err(bad(cmd, "`shapes`: höchstens 200 Ketten"));
            }
            a.iter().skip(1).map(|v| shape(cmd, v)).collect()
        }
        Some(_) => Err(bad(cmd, "`shapes` ist eine Liste von Formen")),
    }
}

/// 6c: Fusion's tab „Höhen“: `heights: {clearance, retract, top, bottom: {from, offset}, contour_z?}`.
fn heights(cmd: &str, p: &Value) -> Result<Option<cam::Heights>> {
    let v = match p.get("heights") {
        None | Some(Value::Null) => return Ok(None),
        Some(v @ Value::Object(_)) => v,
        Some(_) => return Err(bad(cmd, "`heights` ist {clearance, retract, top, bottom}")),
    };
    let mut h = cam::Heights::default();
    for w in cam::heights::Which::ALL {
        let Some(e) = v.get(w.key()) else { continue };
        let spec = h.get_mut(w);
        if let Some(f) = e.get("from") {
            let key = f.as_str().unwrap_or("");
            let from = cam::HeightFrom::from_key(key).ok_or_else(|| {
                let keys: Vec<&str> = cam::HeightFrom::ALL.iter().map(|f| f.key()).collect();
                bad(cmd, format!("{}: `from` „{key}“ gibt es nicht ({})", w.label(), keys.join(", ")))
            })?;
            if !cam::HeightFrom::choices(w).contains(&from) {
                return Err(bad(cmd, format!("{}: „{}“ geht hier nicht", w.label(), from.label())));
            }
            spec.from = from;
        }
        if let Some(o) = e.get("offset") {
            spec.offset = o.as_f64().filter(|x| x.is_finite() && x.abs() <= MAX_MM).ok_or_else(|| bad(cmd, format!("{}: `offset` ist eine Zahl (mm)", w.label())))?;
        }
    }
    // 23: nur die Rückzugshöhe gesetzt und niedriger als die übliche Vorschubhöhe: dann beginnt
    // der Vorschub auf der Rückzugshöhe (vorher ein Fehler zu einer Höhe, die niemand gesetzt hat).
    if v.get("feed").is_none() && v.get("retract").is_some() && h.retract.offset < h.feed.offset {
        h.feed = cam::HeightSpec::new(cam::HeightFrom::Retract, 0.0);
    }
    h.contour_z = num(cmd, v, "contour_z")?;
    Ok(Some(h))
}

/// 6c+: Fusion's „Haltestege“: `tabs: {width, height, spacing, shape: rectangular|triangular}`.
fn tabs(cmd: &str, p: &Value) -> Result<Option<cam::program::Tabs>> {
    let v = match p.get("tabs") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => return Ok(None),
        Some(v @ Value::Object(_)) => v,
        Some(_) => return Err(bad(cmd, "`tabs` ist {width, height, spacing, shape, points?}")),
    };
    let width = num(cmd, v, "width")?.unwrap_or(5.0);
    let height = num(cmd, v, "height")?.unwrap_or(1.0);
    let spacing = num(cmd, v, "spacing")?.unwrap_or(100.0);
    if !(width > 0.0 && width <= 200.0) || !(height > 0.0 && height <= 100.0) || !(spacing >= 1.0 && spacing <= 10_000.0) {
        return Err(bad(cmd, "Haltestege: Breite 0 bis 200 mm, Höhe 0 bis 100 mm, Abstand 1 bis 10000 mm"));
    }
    let triangular = match str_(v, "shape").map(str::to_ascii_lowercase).as_deref() {
        None | Some("rectangular" | "rechteckig") => false,
        Some("triangular" | "dreieckig") => true,
        Some(o) => return Err(bad(cmd, format!("Haltestegform `{o}`: rectangular oder triangular"))),
    };
    // Stufe B: „An Punkten“ – points: [[x, y], …] (Werkstückkoordinaten).
    let points: Vec<[f64; 2]> = match v.get("points") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|q| match q.as_array().map(|c| c.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).as_deref() {
                Some([x, y]) if x.is_finite() && y.is_finite() && x.abs() <= MAX_MM && y.abs() <= MAX_MM => Ok([*x, *y]),
                _ => Err(bad(cmd, "Haltestege `points`: [[x, y], …] in mm")),
            })
            .collect::<Result<_>>()?,
        Some(_) => return Err(bad(cmd, "Haltestege `points`: [[x, y], …] in mm")),
    };
    if points.len() > 100 {
        return Err(bad(cmd, "Haltestege: höchstens 100 Punkte"));
    }
    Ok(Some(cam::program::Tabs { width, height, spacing, triangular, points }))
}

fn side(cmd: &str, p: &Value, default: cam::Side) -> Result<cam::Side> {
    Ok(match str_(p, "side").map(str::to_ascii_lowercase).as_deref() {
        None => default,
        Some("outside" | "außen" | "aussen") => cam::Side::Outside,
        Some("inside" | "innen") => cam::Side::Inside,
        Some("on" | "auf der linie") => cam::Side::On,
        Some(o) => return Err(bad(cmd, format!("side `{o}`: outside, inside oder on"))),
    })
}

fn cycle(cmd: &str, p: &Value) -> Result<cam::toolpath::DrillCycle> {
    use cam::toolpath::DrillCycle;
    Ok(match str_(p, "cycle").map(str::to_ascii_lowercase).as_deref() {
        None | Some("chip_break" | "g73" | "chipbreak") => DrillCycle::ChipBreak,
        Some("simple" | "g81") => DrillCycle::Simple,
        Some("deep" | "g83") => DrillCycle::Deep,
        Some(o) => return Err(bad(cmd, format!("cycle `{o}`: simple (G81), chip_break (G73) oder deep (G83)"))),
    })
}

fn bool_or(cmd: &str, p: &Value, k: &str, default: bool) -> Result<bool> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(bad(cmd, format!("`{k}` muss true oder false sein"))),
    }
}

/// Depth: more than 0, at most 1000 mm.
fn depth(cmd: &str, p: &Value, k: &str) -> Result<f64> {
    // 6c: mit `heights` kommt die Tiefe aus Oberer Höhe und Endhöhe.
    if p.get(k).is_none() && p.get("heights").is_some_and(Value::is_object) {
        return Ok(1.0);
    }
    let d = req_num(cmd, p, k)?;
    if !(d > 0.0 && d <= 1000.0) {
        return Err(bad(cmd, format!("`{k}` muss zwischen 0 und 1000 mm liegen")));
    }
    Ok(d)
}

/// A stepdown, pitch or peck: at least 0.05 mm.
fn step(cmd: &str, p: &Value, k: &str) -> Result<Option<f64>> {
    match num(cmd, p, k)? {
        Some(x) if x < 0.05 => Err(bad(cmd, format!("`{k}` muss mindestens 0,05 mm sein"))),
        other => Ok(other),
    }
}

/// A stepover fraction of the diameter: 0.01 … 1.
fn stepover(cmd: &str, p: &Value) -> Result<Option<f64>> {
    match num(cmd, p, "stepover")? {
        Some(x) if !(0.01..=1.0).contains(&x) => Err(bad(cmd, "`stepover` ist ein Anteil vom Durchmesser: 0,01 bis 1")),
        other => Ok(other),
    }
}

fn ramp(cmd: &str, p: &Value) -> Result<f64> {
    let a = num(cmd, p, "ramp_angle")?.unwrap_or(2.0);
    if !(0.1..=90.0).contains(&a) {
        return Err(bad(cmd, "`ramp_angle` muss zwischen 0,1° und 90° liegen"));
    }
    Ok(a)
}

fn stock_to_leave(cmd: &str, p: &Value) -> Result<f64> {
    let a = num(cmd, p, "stock_to_leave")?.unwrap_or(0.0);
    if !(-50.0..=50.0).contains(&a) {
        return Err(bad(cmd, "`stock_to_leave` muss zwischen −50 und 50 mm liegen"));
    }
    Ok(a)
}

/// 17 Teil 2: Fusion's tab „Verbindung“: `linking: {retract: full|minimum|shortest,
/// rapid_retract?, safe_distance?, keep_down?, stay_down?, lead_in?: {on, radius, sweep, linear,
/// perpendicular, vertical}, same_out?, lead_out?: {…}, ramp?: auto|profile|plunge,
/// ramp_clearance?}`. Missing keys: Solid JAK's standard for the tool (`tool_d`).
fn linking(cmd: &str, p: &Value, tool_d: f64) -> Result<Option<cam::linking::Linking>> {
    let v = match p.get("linking") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) => return Ok(Some(cam::linking::Linking::standard(tool_d))),
        Some(v @ Value::Object(_)) => v,
        Some(_) => return Err(bad(cmd, "`linking` ist {retract, safe_distance, keep_down, stay_down, lead_in, lead_out, ramp, …}")),
    };
    let mut l = cam::linking::Linking::standard(tool_d);
    if let Some(k) = str_(v, "retract") {
        l.retract = cam::linking::Retract::from_key(&k.to_ascii_lowercase()).ok_or_else(|| bad(cmd, format!("Rückzugsart `{k}`: full, minimum oder shortest")))?;
    }
    l.rapid_retract = bool_or(cmd, v, "rapid_retract", l.rapid_retract)?;
    l.safe_distance = num(cmd, v, "safe_distance")?.unwrap_or(l.safe_distance);
    l.keep_down = bool_or(cmd, v, "keep_down", l.keep_down)?;
    l.stay_down = num(cmd, v, "stay_down")?.unwrap_or(l.stay_down);
    let lead = |k: &str, base: &cam::linking::Lead| -> Result<cam::linking::Lead> {
        let mut out = base.clone();
        match v.get(k) {
            None | Some(Value::Null) => {}
            Some(Value::Bool(b)) => out.on = *b,
            Some(e @ Value::Object(_)) => {
                out.on = bool_or(cmd, e, "on", true)?;
                out.radius = num(cmd, e, "radius")?.unwrap_or(out.radius);
                out.sweep = num(cmd, e, "sweep")?.unwrap_or(out.sweep);
                out.linear = num(cmd, e, "linear")?.unwrap_or(out.linear);
                out.perpendicular = bool_or(cmd, e, "perpendicular", out.perpendicular)?;
                out.vertical = num(cmd, e, "vertical")?.unwrap_or(out.vertical);
            }
            Some(_) => return Err(bad(cmd, format!("`{k}` ist {{on, radius, sweep, linear, perpendicular, vertical}}"))),
        }
        Ok(out)
    };
    l.lead_in = lead("lead_in", &l.lead_in)?;
    l.same_out = bool_or(cmd, v, "same_out", v.get("lead_out").is_none())?;
    l.lead_out = lead("lead_out", &l.lead_out)?;
    l.ramp = match str_(v, "ramp").map(str::to_ascii_lowercase).as_deref() {
        None | Some("auto") => None,
        Some(k) => Some(cam::linking::RampKind::from_key(k).ok_or_else(|| bad(cmd, format!("Rampentyp `{k}`: auto, profile oder plunge")))?),
    };
    l.ramp_clearance = num(cmd, v, "ramp_clearance")?.unwrap_or(l.ramp_clearance);
    // 17 Teil 4: Vorbohrpositionen [[x, y], …] (Werkstück).
    if let Some(e) = v.get("predrill").filter(|e| !e.is_null()) {
        let list = e.as_array().ok_or_else(|| bad(cmd, "`predrill`: Liste von [x, y] in mm"))?;
        let mut pts = Vec::new();
        for q in list.iter().take(500) {
            let a = q.as_array().filter(|a| a.len() == 2).ok_or_else(|| bad(cmd, "`predrill`: je Punkt [x, y]"))?;
            let x = a[0].as_f64().filter(|x| x.is_finite() && x.abs() <= MAX_MM).ok_or_else(|| bad(cmd, "`predrill`: Zahlen in mm"))?;
            let y = a[1].as_f64().filter(|y| y.is_finite() && y.abs() <= MAX_MM).ok_or_else(|| bad(cmd, "`predrill`: Zahlen in mm"))?;
            pts.push([x, y]);
        }
        l.predrill = pts;
    }
    l.check().map_err(|e| bad(cmd, format!("Verbindung: {e}")))?;
    Ok(Some(l))
}

/// 17 Teil 2: the 3D limits: `limits: {mode: none|box|silhouette|selection, containment:
/// inside|center|outside, offset?, shapes?: [shape, …], slope?: [from, to] (deg), avoid?: [face,
/// …], avoid_gap?}`.
fn limits(cmd: &str, p: &Value) -> Result<Option<cam::limits::Limits>> {
    let v = match p.get("limits") {
        None | Some(Value::Null) => return Ok(None),
        Some(v @ Value::Object(_)) => v,
        Some(_) => return Err(bad(cmd, "`limits` ist {mode, containment, offset, shapes, slope, avoid, avoid_gap}")),
    };
    let mut l = cam::limits::Limits::default();
    if let Some(k) = str_(v, "mode") {
        l.mode = cam::limits::BoundaryMode::from_key(&k.to_ascii_lowercase()).ok_or_else(|| bad(cmd, format!("Begrenzungsmodus `{k}`: none, box, silhouette oder selection")))?;
    }
    if let Some(k) = str_(v, "containment") {
        l.containment = cam::limits::Containment::from_key(&k.to_ascii_lowercase()).ok_or_else(|| bad(cmd, format!("Werkzeugeingrenzung `{k}`: inside, center oder outside")))?;
    }
    l.offset = num(cmd, v, "offset")?.unwrap_or(0.0);
    l.shapes = match v.get("shapes") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) if a.len() <= 200 => a.iter().map(|s| shape(cmd, s)).collect::<Result<_>>()?,
        Some(_) => return Err(bad(cmd, "Bearbeitungsgrenze `shapes`: Liste von höchstens 200 Formen")),
    };
    l.slope = match v.get("slope") {
        None | Some(Value::Null) => None,
        Some(Value::Array(a)) if a.len() == 2 => match (a[0].as_f64(), a[1].as_f64()) {
            (Some(x), Some(y)) => Some([x, y]),
            _ => return Err(bad(cmd, "Neigung `slope`: [von, bis] in Grad")),
        },
        Some(_) => return Err(bad(cmd, "Neigung `slope`: [von, bis] in Grad")),
    };
    l.avoid = match v.get("avoid") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) if a.len() <= 1000 => a
            .iter()
            .map(|f| f.as_u64().filter(|f| *f < u32::MAX as u64).map(|f| f as u32).ok_or_else(|| bad(cmd, "Flächen meiden `avoid`: Flächennummern")))
            .collect::<Result<_>>()?,
        Some(_) => return Err(bad(cmd, "Flächen meiden `avoid`: Liste von Flächennummern")),
    };
    l.avoid_gap = num(cmd, v, "avoid_gap")?.unwrap_or(0.0);
    l.check().map_err(|e| bad(cmd, e))?;
    Ok((!l.is_empty()).then_some(l))
}

/// Adds the operation (or replaces the one at `replace`) if the whole program computes.
fn add(s: &mut Session, cmd: &str, p: &Value, default_name: &str, kind: cam::OperationKind) -> Result<Value> {
    let tool = match p.get("tool") {
        Some(v) => v.as_u64().filter(|t| *t < 100_000).ok_or_else(|| bad(cmd, "`tool` ist die Werkzeugnummer (T)"))? as u32,
        None => return Err(bad(cmd, "`tool` fehlt (Werkzeugnummer T aus der Werkzeugbibliothek)")),
    };
    let replace = match p.get("replace") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| bad(cmd, "`replace` ist die Nummer der Bearbeitung (ab 0)"))? as usize),
    };
    let st = state(s);
    // 17: aus dem Standard gewählt – erst ins Teil kopieren (Nummer bleibt, wenn frei).
    let tool = if bool_or(cmd, p, "standard_tool", false)? {
        let standard = cam::ToolLibrary::standard(st.program.machine.max_rpm);
        let t = standard.get(tool).cloned().ok_or_else(|| bad(cmd, format!("Standard-T{tool} gibt es nicht")))?;
        copy_tool(&t, &standard, &mut st.tools)
    } else {
        tool
    };
    if replace.is_none() && st.program.operations.len() >= MAX_OPERATIONS {
        return Err(bad(cmd, format!("Höchstens {MAX_OPERATIONS} Bearbeitungen")));
    }
    if let Some(i) = replace
        && i >= st.program.operations.len()
    {
        return Err(bad(cmd, format!("Bearbeitung {i} gibt es nicht")));
    }
    let count = st.program.operations.iter().filter(|o| o.kind.label() == kind.label()).count() + 1;
    let name = match str_(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.chars().take(80).collect(),
        None => match replace.and_then(|i| st.program.operations.get(i)) {
            Some(old) => old.name.clone(),
            None => format!("{default_name}{count}"),
        },
    };
    let mut op = cam::Operation::new(&name, tool, kind);
    op.preset = str_(p, "preset").map(str::to_string);
    op.spindle_rpm = num(cmd, p, "spindle_rpm")?;
    op.feed = num(cmd, p, "feed")?;
    op.plunge_feed = num(cmd, p, "plunge_feed")?;
    op.ramp_feed = num(cmd, p, "ramp_feed")?;
    for (k, v) in [("spindle_rpm", op.spindle_rpm), ("feed", op.feed), ("plunge_feed", op.plunge_feed), ("ramp_feed", op.ramp_feed)] {
        if v.is_some_and(|x| x <= 0.0) {
            return Err(bad(cmd, format!("`{k}` muss größer als 0 sein")));
        }
    }
    op.coolant = match str_(p, "coolant").map(str::to_ascii_lowercase).as_deref() {
        None => None,
        Some("off" | "aus") => Some(cam::Coolant::Off),
        Some("flood" | "m8") => Some(cam::Coolant::Flood),
        Some("mist" | "m7") => Some(cam::Coolant::Mist),
        Some(o) => return Err(bad(cmd, format!("coolant `{o}`: off, flood oder mist"))),
    };
    op.heights = heights(cmd, p)?;
    // 17 Teil 2: Verbindung (alle außer Bohren) und 3D-Einschränkungen.
    let tool_d = st.tools.get(tool).map_or(6.0, |t| t.diameter);
    op.linking = if matches!(op.kind, cam::OperationKind::Drilling(_)) { None } else { linking(cmd, p, tool_d)? };
    // 29: ohne Angabe wie bisher, bei neuen Bearbeitungen an.
    let before = replace.and_then(|i| st.program.operations.get(i)).is_none_or(|o| o.adapt_feed);
    op.adapt_feed = bool_or(cmd, p, "adapt_feed", before)?;
    // 30: ebenso „Nur Restmaterial“, neu: aus.
    let before = op.kind.clears() && replace.and_then(|i| st.program.operations.get(i)).is_some_and(|o| o.only_rest);
    op.only_rest = bool_or(cmd, p, "only_rest", before)?;
    if op.only_rest && !op.kind.clears() {
        return Err(bad(cmd, "Nur Restmaterial gibt es bei 2D-Tasche, Adaptiv 2D, Adaptiv 3D und 3D-Tasche"));
    }
    op.limits = limits(cmd, p)?;
    if op.limits.is_some() && !op.kind.is_3d() {
        return Err(bad(cmd, "Bearbeitungsgrenze, Neigung und Flächen meiden gibt es nur bei 3D-Strategien"));
    }
    op.more_shapes = more_shapes(cmd, p)?;
    if !op.more_shapes.is_empty() && op.shapes().len() == op.more_shapes.len() {
        return Err(bad(cmd, "Mehrere Ketten (`shapes`) gehen nur bei 2D-Tasche, Adaptives 2D, 2D-Kontur, 2D-Fase, Gravieren und Projizieren"));
    }
    // 17: picked on this model (OK in the dialog after a model change counts as checked).
    op.model_print = st.model_print.filter(|_| op.keeps_picks());
    let mut next = st.clone();
    if let Some(m) = material(cmd, p)? {
        next.set_material(m);
    }
    let index = match replace {
        Some(i) => {
            if let Some(slot) = next.program.operations.get_mut(i) {
                // 17 Teil 4: Ordner und Bahn bearbeiten bleiben beim Ändern im Dialog.
                op.folder = slot.folder.take();
                op.edits = std::mem::take(&mut slot.edits);
                *slot = op;
            }
            i
        }
        None => {
            next.program.operations.push(op);
            next.program.operations.len() - 1
        }
    };
    let computed = next.compute().map_err(other)?;
    *st = next;
    Ok(json!({ "index": index, "name": name, "operations": st.program.operations.len(), "warnings": computed.warnings }))
}

fn setup(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.setup";
    let mut next = if bool_or(cmd, p, "reset", false)? { *fresh_cam() } else { state(s).clone() };
    if let Some(size) = p.get("size") {
        let a = size.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(cmd, "`size` ist [x, y, z] in mm"))?;
        let mut v = [0.0; 3];
        for (slot, x) in v.iter_mut().zip(a) {
            *slot = x.as_f64().filter(|x| x.is_finite() && *x > 0.0 && *x <= MAX_MM).ok_or_else(|| bad(cmd, "Rohteilmaße müssen größer als 0 sein"))?;
        }
        let keep = next.program.setup.clone();
        next.program.setup = cam::Setup { stock: cam::Setup::new(&keep.name, v).stock, ..keep };
    }
    if p.get("size").is_some() {
        // Typed-in box without a model: origin links vorne oben, as before 6a.
        let su = &mut next.program.setup;
        su.model_body = None;
        su.stock_shape = None;
        su.origin_world = [0.0; 3];
        su.stock_spec = cam::StockSpec { mode: cam::StockMode::FixedBox, size: su.stock.size(), ..su.stock_spec.clone() };
    }
    if let Some(n) = str_(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
        next.program.setup.name = n.chars().take(80).collect();
    }
    if let Some(m) = material(cmd, p)? {
        next.set_material(m);
    }
    if let Some(w) = p.get("wcs") {
        next.program.setup.wcs = w.as_u64().filter(|w| (54..=59).contains(w)).ok_or_else(|| bad(cmd, "`wcs`: 54 bis 59"))? as u32;
        next.program.setup.wcs_call = next.program.setup.wcs - 53;
    }
    if let Some(c) = p.get("wcs_call") {
        let call = c.as_u64().filter(|c| *c <= 6).ok_or_else(|| bad(cmd, "`wcs_call` (WKS-Aufruf): 0 bis 6"))? as u32;
        next.program.setup.wcs_call = call;
        next.program.setup.wcs = cam::Setup::wcs_from_call(call).unwrap_or(54);
    }
    next.program.setup.multiple_wcs = bool_or(cmd, p, "multiple_wcs", next.program.setup.multiple_wcs)?;
    // 14: Ausrichtung (zweite Aufspannung: gewendet).
    let mut replace = false;
    if let Some(o) = str_(p, "orientation") {
        let o = cam::Orientation::from_key(o).ok_or_else(|| bad(cmd, "`orientation`: normal, flip_x, flip_y oder <Seite>_<Grad>, Seite top|bottom|front|back|left|right, Grad 0|90|180|270 (z. B. front_90)"))?;
        if o != next.program.setup.orientation {
            next.program.setup.orientation = o;
            replace = true;
        }
    }
    // 9: Spannmittel. `fixture: null` nimmt ihn weg; sonst {vise, x?, y?, blocks?, overhang?, shift_x?}.
    if let Some(f) = p.get("fixture") {
        next.program.setup.fixture = match f {
            Value::Null => None,
            Value::Object(_) => {
                let old = next.program.setup.fixture.clone();
                let key = str_(f, "vise").map(str::to_string).or_else(|| old.as_ref().map(|o| o.vise.clone())).unwrap_or_else(|| "wabeco_40592".into());
                // 27: ein eigener kommt mit allen Maßen ins Setup; ein schon eingetragener bleibt,
                // auch wenn ihn die Bibliothek dieses Rechners nicht kennt.
                let own = if cam::fixture::by_key(&key).is_some() {
                    None
                } else {
                    let mine = super::vises::find(&key).or_else(|| old.as_ref().filter(|o| o.vise == key).and_then(|o| o.own.as_deref().cloned()));
                    Some(Box::new(mine.ok_or_else(|| bad(cmd, format!("Spannmittel „{key}“ gibt es nicht")))?))
                };
                let mut fs = old.filter(|o| o.vise == key).unwrap_or_else(|| cam::fixture::FixtureSetup::new(&key));
                fs.own = own;
                let num = |k: &str| -> Result<Option<Option<f64>>> {
                    match f.get(k) {
                        None => Ok(None),
                        Some(Value::Null) => Ok(Some(None)),
                        Some(v) => v.as_f64().filter(|x| x.is_finite() && x.abs() <= MAX_MM).map(|x| Some(Some(x))).ok_or_else(|| bad(cmd, &format!("`fixture.{k}`: Zahl in mm"))),
                    }
                };
                if let Some(x) = num("x")? {
                    fs.x = x;
                }
                if let Some(y) = num("y")? {
                    fs.y = y;
                }
                if let Some(o) = num("overhang")? {
                    fs.overhang = o.unwrap_or(0.0);
                    // An overhang (Update 9 way) replaces block heights given before.
                    if f.get("blocks").is_none() {
                        fs.blocks = None;
                    }
                }
                // 9.1: Distanzblöcke ab Spannboden (null = oben bündig mit den Backen).
                if let Some(b) = num("blocks")? {
                    if b.is_some_and(|b| b < 0.0) {
                        return Err(bad(cmd, "`fixture.blocks`: Höhe der Distanzblöcke ab Spannboden, 0 oder mehr mm"));
                    }
                    fs.blocks = b;
                }
                if let Some(o) = num("shift_x")? {
                    fs.shift_x = o.unwrap_or(0.0);
                }
                // 17: mehrere Schraubstöcke in einer Linie (Anzahl, Abstand, Versatz je Stock).
                if let Some(c) = f.get("count") {
                    let n = c.as_u64().filter(|n| (1..=u64::from(cam::fixture::MAX_VISES)).contains(n)).ok_or_else(|| bad(cmd, "`fixture.count`: 1 bis 4 Schraubstöcke"))?;
                    fs.count = n as u32;
                }
                if let Some(g) = num("gap")? {
                    let g = g.unwrap_or(cam::fixture::DEFAULT_GAP);
                    if g < 0.0 {
                        return Err(bad(cmd, "`fixture.gap`: Abstand zwischen den Schraubstöcken, 0 oder mehr mm"));
                    }
                    fs.gap = g;
                }
                if let Some(m) = f.get("moved") {
                    let list = m.as_array().ok_or_else(|| bad(cmd, "`fixture.moved`: [[x, y], …] je weiterem Schraubstock"))?;
                    let mut moved = Vec::new();
                    for e in list.iter().take(cam::fixture::MAX_VISES as usize - 1) {
                        let a = e.as_array().filter(|a| a.len() == 2).ok_or_else(|| bad(cmd, "`fixture.moved`: je Stock [x, y] in mm"))?;
                        let x = a[0].as_f64().filter(|x| x.is_finite() && x.abs() <= MAX_MM).ok_or_else(|| bad(cmd, "`fixture.moved`: Zahl in mm"))?;
                        let y = a[1].as_f64().filter(|y| y.is_finite() && y.abs() <= MAX_MM).ok_or_else(|| bad(cmd, "`fixture.moved`: Zahl in mm"))?;
                        moved.push([x, y]);
                    }
                    fs.moved = moved;
                }
                Some(fs)
            }
            _ => return Err(bad(cmd, "`fixture`: {vise, x?, y?, blocks?, overhang?, shift_x?, count?, gap?, moved?} oder null")),
        };
    }
    // 6a: Modell, Rohteil und Nullpunkt wie Fusions Setup-Dialog.
    let was_placed = next.program.setup.model_body.is_some() && !replace;
    if let Some(b) = p.get("body") {
        let name = match b {
            Value::Null => None,
            Value::String(n) if n.trim().is_empty() => None,
            Value::String(n) => Some(n.trim().to_string()),
            _ => return Err(bad(cmd, "`body`: Name des Körpers")),
        };
        if name.is_none() {
            next.program.setup.stock_shape = None;
        }
        next.program.setup.model_body = name;
        replace = true;
    }
    if let Some(v) = p.get("stock") {
        next.program.setup.stock_spec = stock_spec(cmd, v, &next.program.setup.stock_spec)?;
        replace = true;
    }
    if let Some(v) = p.get("origin") {
        next.program.setup.origin_spec = origin_spec(cmd, v, next.program.setup.origin_spec)?;
        replace = true;
    }
    if replace && let Some(body) = next.program.setup.model_body.clone() {
        let model = model_extent(s, &body)?;
        let prev = next.previous_setup().cloned();
        let su = &mut next.program.setup;
        let d = place_setup(s, cmd, su, &model, prev.as_ref())?;
        if was_placed {
            next.program.shift_work(d);
        }
    } else if replace && next.program.setup.model_body.is_none() && p.get("size").is_none() && p.get("stock").is_some() {
        return Err(bad(cmd, "Erst den Körper wählen (Modell), dann das Rohteil."));
    }
    // 27: mehrere gleiche Teile. `parts: null` oder ein Teil: nur eins.
    if let Some(v) = p.get("parts") {
        let parts = match v {
            Value::Null => None,
            v => Some(serde_json::from_value::<cam::Parts>(v.clone()).map_err(|e| bad(cmd, format!("`parts`: {{nx, ny, dx, dy, order?: by_tool|by_part, own_vise?}} oder null – {e}")))?),
        };
        if let Some(q) = &parts {
            q.check(next.program.setup.stock.size()).map_err(|e| bad(cmd, e))?;
        }
        next.program.setup.parts = parts.filter(|q| q.count() > 1);
    }
    if let Some(c) = num(cmd, p, "clearance")? {
        next.program.setup.clearance = c;
    }
    if let Some(r) = num(cmd, p, "retract")? {
        next.program.setup.retract = r;
    }
    if next.program.setup.retract > next.program.setup.clearance {
        return Err(bad(cmd, "Rückzugshöhe liegt über der Sicherheitshöhe"));
    }
    if let Some(n) = p.get("number") {
        next.program.number = n.as_u64().filter(|n| (1..=99_999).contains(n)).ok_or_else(|| bad(cmd, "`number`: 1 bis 99999"))? as u32;
    }
    if let Some(n) = str_(p, "program_name") {
        next.program.name = n.chars().take(80).collect();
    }
    if let Some(c) = str_(p, "comment") {
        next.program.comment = c.chars().take(200).collect();
    }
    let st = state(s);
    *st = next;
    Ok(json!({ "setup": st.program.setup, "number": st.program.number, "program_name": st.program.name, "comment": st.program.comment }))
}

/// 17 Teil 4: place setup `su` like [`cam::Setup::place_after`], with the box of the body „Aus
/// Körper“ when that is its stock.
fn place_setup(s: &Session, cmd: &str, su: &mut cam::Setup, model: &cam::ModelExtent, prev: Option<&cam::Setup>) -> Result<[f64; 3]> {
    let solid = match (su.stock_spec.mode, su.stock_spec.solid.as_deref()) {
        (cam::StockMode::FromSolid, Some(body)) => {
            let world = s.world_state()?;
            let b = world.body(body).ok_or_else(|| bad(cmd, format!("Rohteil-Körper „{body}“ gibt es im Modell nicht (mehr). Im Setup unter Rohteil den Körper neu wählen.")))?;
            let mesh = b.mesh();
            Some(cam::ModelExtent::from_points(mesh.positions.iter().map(|q| [q.x, q.y, q.z])).ok_or_else(|| bad(cmd, format!("Rohteil-Körper „{body}“ hat keine Größe")))?)
        }
        _ => None,
    };
    su.place_with(model, prev, solid.as_ref()).map_err(|e| bad(cmd, e))
}

/// 6a: box and reach of a body in the model, for the stock around it.
pub fn model_extent(s: &Session, body: &str) -> Result<cam::ModelExtent> {
    let cmd = "cam.setup";
    let world = s.world_state()?;
    let b = world.body(body).ok_or_else(|| bad(cmd, format!("Körper „{body}“ gibt es im Modell nicht (mehr). Im Setup das Modell neu wählen.")))?;
    let mesh = b.mesh();
    cam::ModelExtent::from_points(mesh.positions.iter().map(|q| [q.x, q.y, q.z])).ok_or_else(|| bad(cmd, format!("Körper „{body}“ hat keine Größe")))
}

fn stock_spec(cmd: &str, v: &Value, old: &cam::StockSpec) -> Result<cam::StockSpec> {
    let mut out = old.clone();
    if let Some(m) = str_(v, "mode") {
        out.mode = cam::StockMode::from_key(m).ok_or_else(|| {
            bad(cmd, format!("Rohteil-Modus `{m}`: fixed_box, relative_box, fixed_cylinder, relative_cylinder, fixed_tube, relative_tube, from_previous, from_solid"))
        })?;
    }
    // 17 Teil 4: „Aus Körper“ – Name des Körpers, der das Rohteil ist (null nimmt ihn weg).
    match v.get("solid") {
        None => {}
        Some(Value::Null) => out.solid = None,
        Some(Value::String(n)) if n.trim().is_empty() => out.solid = None,
        Some(Value::String(n)) => out.solid = Some(n.trim().chars().take(200).collect()),
        Some(_) => return Err(bad(cmd, "Rohteil `solid`: Name des Körpers")),
    }
    if let Some(m) = str_(v, "offset_mode") {
        out.offset_mode = cam::OffsetMode::from_key(m).ok_or_else(|| bad(cmd, format!("Modus Rohteilversatz `{m}`: none, sides_top_bottom, all")))?;
    }
    let mm = |k: &str, slot: &mut f64, min: f64| -> Result<()> {
        if let Some(x) = num(cmd, v, k)? {
            if !(min..=MAX_MM).contains(&x) {
                return Err(bad(cmd, format!("Rohteil `{k}`: {min} bis {MAX_MM} mm")));
            }
            *slot = x;
        }
        Ok(())
    };
    mm("side", &mut out.side, 0.0)?;
    mm("top", &mut out.top, 0.0)?;
    mm("bottom", &mut out.bottom, 0.0)?;
    mm("round_up", &mut out.round_up, 0.0)?;
    // 9.1: Rohteil auf allen Seiten: [−X, +X, −Y, +Y, −Z, +Z].
    if let Some(e) = v.get("sides") {
        let a = e.as_array().filter(|a| a.len() == 6).ok_or_else(|| bad(cmd, "Rohteil `sides` ist [−X, +X, −Y, +Y, −Z, +Z] in mm"))?;
        for (slot, x) in out.sides.iter_mut().zip(a) {
            *slot = x.as_f64().filter(|x| (0.0..=MAX_MM).contains(x)).ok_or_else(|| bad(cmd, format!("Rohteil `sides`: 0 bis {MAX_MM} mm")))?;
        }
    }
    mm("diameter", &mut out.diameter, 0.0)?;
    mm("length", &mut out.length, 0.0)?;
    mm("inner_diameter", &mut out.inner_diameter, 0.0)?;
    mm("above_model", &mut out.above_model, -MAX_MM)?;
    if let Some(size) = v.get("size") {
        let a = size.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(cmd, "Rohteil `size` ist [x, y, z] in mm"))?;
        for (slot, x) in out.size.iter_mut().zip(a) {
            *slot = x.as_f64().filter(|x| x.is_finite() && *x > 0.0 && *x <= MAX_MM).ok_or_else(|| bad(cmd, "Rohteilmaße müssen größer als 0 sein"))?;
        }
    }
    Ok(out)
}

fn origin_spec(cmd: &str, v: &Value, old: cam::OriginSpec) -> Result<cam::OriginSpec> {
    let mut out = old;
    if let Some(m) = str_(v, "mode") {
        out.mode = cam::OriginMode::from_key(m).ok_or_else(|| bad(cmd, format!("Ursprung `{m}`: model_origin, stock_box_point, model_box_point, selected_point")))?;
    }
    // 17 Teil 4: „Ausgewählter Punkt“ – [x, y, z] in Modellkoordinaten (mm), null nimmt ihn weg.
    match v.get("at") {
        None => {}
        Some(Value::Null) => out.at = None,
        Some(a) => {
            let a = a.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(cmd, "`at` ist [x, y, z] in mm (Modell)"))?;
            let mut p = [0.0; 3];
            for (slot, x) in p.iter_mut().zip(a) {
                *slot = x.as_f64().filter(|x| x.is_finite() && x.abs() <= MAX_MM).ok_or_else(|| bad(cmd, "`at`: Zahlen in mm"))?;
            }
            out.at = Some(p);
        }
    }
    if out.mode == cam::OriginMode::SelectedPoint && out.at.is_none() {
        return Err(bad(cmd, "Ursprung „Ausgewählter Punkt“: erst einen Punkt am Modell anklicken (`at`)"));
    }
    if let Some(pt) = v.get("point") {
        let a = pt.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(cmd, "`point` ist [x, y, z], je 0 (links/vorne/unten), 1 (Mitte), 2 (rechts/hinten/oben)"))?;
        for (slot, x) in out.point.iter_mut().zip(a) {
            *slot = x.as_u64().filter(|x| *x <= 2).ok_or_else(|| bad(cmd, "`point`: je 0, 1 oder 2"))? as u8;
        }
    }
    Ok(out)
}

fn face(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.face";
    let overrun = num(cmd, p, "overrun")?.unwrap_or(2.0);
    if !(0.0..=100.0).contains(&overrun) {
        return Err(bad(cmd, "`overrun`: 0 bis 100 mm"));
    }
    let kind = cam::OperationKind::Facing(cam::program::FacingParams {
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        stepdown: step(cmd, p, "stepdown")?,
        stepover: stepover(cmd, p)?,
        overrun,
    });
    add(s, cmd, p, "Planen", kind)
}

/// 7: `Adaptives 3D-Schruppen` (adaptive: true) and `3D-Versatz-Schruppen`.
fn rough3d(s: &mut Session, p: &Value, adaptive: bool) -> Result<Value> {
    let cmd = if adaptive { "cam.adaptive3d" } else { "cam.pocket3d" };
    let leave = |k: &str| -> Result<f64> {
        let v = num(cmd, p, k)?.unwrap_or(0.0);
        if !(0.0..=50.0).contains(&v) {
            return Err(bad(cmd, format!("`{k}`: 0 bis 50 mm")));
        }
        Ok(v)
    };
    let kind = cam::OperationKind::Rough3D(cam::program::Rough3DParams {
        adaptive,
        top: num(cmd, p, "top")?,
        bottom: num(cmd, p, "bottom")?,
        stepdown: step(cmd, p, "stepdown")?,
        stepover: mm_positive(cmd, p, "stepover")?,
        stock_radial: leave("stock_radial")?,
        stock_axial: leave("stock_axial")?,
        tolerance: num(cmd, p, "tolerance")?.unwrap_or(0.02),
        ramp_angle: num(cmd, p, "ramp_angle")?.unwrap_or(2.0),
        climb: bool_or(cmd, p, "climb", true)?,
        fine_stepdown: mm_positive(cmd, p, "fine_stepdown")?,
    });
    add(s, cmd, p, if adaptive { "Adaptiv" } else { "3D-Tasche" }, kind)
}

fn mm_positive(cmd: &str, p: &Value, k: &str) -> Result<Option<f64>> {
    match num(cmd, p, k)? {
        Some(v) if !(v > 0.0 && v <= 100.0) => Err(bad(cmd, format!("`{k}`: größer als 0 bis 100 mm"))),
        v => Ok(v),
    }
}

/// 7: `Parallel`.
fn parallel3d(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.parallel";
    let leave = num(cmd, p, "stock_to_leave")?.unwrap_or(0.0);
    if !(0.0..=50.0).contains(&leave) {
        return Err(bad(cmd, "`stock_to_leave`: 0 bis 50 mm"));
    }
    let kind = cam::OperationKind::Parallel3D(cam::program::Parallel3DParams {
        top: num(cmd, p, "top")?,
        bottom: num(cmd, p, "bottom")?,
        stepover: mm_positive(cmd, p, "stepover")?,
        angle: num(cmd, p, "angle")?.unwrap_or(0.0),
        tolerance: num(cmd, p, "tolerance")?.unwrap_or(0.01),
        both_ways: bool_or(cmd, p, "both_ways", true)?,
        silhouette: bool_or(cmd, p, "silhouette", false)?,
        stock_to_leave: leave,
        skip_flat: bool_or(cmd, p, "skip_flat", true)?,
    });
    add(s, cmd, p, "Parallel", kind)
}

/// 8: `3D-Kontur`, `Spirale`, `Radial`.
fn surface3d(s: &mut Session, p: &Value, pattern: cam::program::SurfacePattern) -> Result<Value> {
    use cam::program::SurfacePattern as P;
    let cmd = match pattern {
        P::Contour => "cam.contour3d",
        P::Spiral => "cam.spiral",
        P::Radial => "cam.radial",
        P::Scallop => "cam.scallop",
        P::Pencil => "cam.pencil",
        P::SteepShallow => "cam.steep_shallow",
        P::Corner => "cam.corner",
    };
    let crease = num(cmd, p, "crease")?.unwrap_or(20.0);
    if !(1.0..=120.0).contains(&crease) {
        return Err(bad(cmd, "`crease`: 1 bis 120 Grad"));
    }
    let leave = num(cmd, p, "stock_to_leave")?.unwrap_or(0.0);
    if !(0.0..=50.0).contains(&leave) {
        return Err(bad(cmd, "`stock_to_leave`: 0 bis 50 mm"));
    }
    // 17 Teil 4: Steil & Flach – Grenzwinkel, Vorgabe 45°.
    let min_slope = num(cmd, p, "min_slope")?.unwrap_or(if matches!(pattern, P::SteepShallow | P::Corner) { 45.0 } else { 0.0 });
    // 17 Teil 4: Ecken – Referenzwerkzeug (aus dem Standard: erst ins Teil kopieren), Rest ab.
    let ref_tool = match p.get("ref_tool") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().filter(|t| *t < 100_000).ok_or_else(|| bad(cmd, "`ref_tool` ist die Nummer des Referenzwerkzeugs (T)"))? as u32),
    };
    if pattern == P::Corner && ref_tool.is_none() {
        return Err(bad(cmd, "`ref_tool` fehlt: das größere Werkzeug, das vorher geschlichtet hat"));
    }
    let ref_tool = match ref_tool {
        Some(t) if bool_or(cmd, p, "ref_standard_tool", false)? => {
            let st = state(s);
            let standard = cam::ToolLibrary::standard(st.program.machine.max_rpm);
            let rt = standard.get(t).cloned().ok_or_else(|| bad(cmd, format!("Standard-T{t} gibt es nicht")))?;
            Some(copy_tool(&rt, &standard, &mut st.tools))
        }
        other => other,
    };
    let rest_min = num(cmd, p, "rest_min")?.unwrap_or(0.0);
    if !(0.0..=5.0).contains(&rest_min) {
        return Err(bad(cmd, "`rest_min`: 0 bis 5 mm"));
    }
    if !(0.0..=89.0).contains(&min_slope) {
        return Err(bad(cmd, "`min_slope`: 0 bis 89 Grad"));
    }
    let center = match p.get("center") {
        Some(v) if !v.is_null() => {
            let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(|| bad(cmd, "`center` ist [x, y]"))?;
            Some([a[0].as_f64().ok_or_else(|| bad(cmd, "`center`: Zahlen"))?, a[1].as_f64().ok_or_else(|| bad(cmd, "`center`: Zahlen"))?])
        }
        _ => None,
    };
    let radius = match num(cmd, p, "radius")? {
        Some(r) if !(r > 0.0 && r <= 5000.0) => return Err(bad(cmd, "`radius`: größer als 0")),
        r => r,
    };
    let kind = cam::OperationKind::Surface3D(cam::program::Surface3DParams {
        pattern,
        top: num(cmd, p, "top")?,
        bottom: num(cmd, p, "bottom")?,
        stepover: mm_positive(cmd, p, "stepover")?,
        min_slope,
        center,
        radius,
        tolerance: num(cmd, p, "tolerance")?.unwrap_or(0.01),
        stock_to_leave: leave,
        climb: bool_or(cmd, p, "climb", true)?,
        crease,
        // 17 Teil 4: Steil & Flach – getrennte Zustellung steil, flach parallel oder Ringe.
        steep_stepdown: mm_positive(cmd, p, "steep_stepdown")?,
        shallow_parallel: match str_(p, "shallow") {
            None | Some("scallop") => false,
            Some("parallel") => true,
            Some(o) => return Err(bad(cmd, format!("`shallow` `{o}`: scallop oder parallel"))),
        },
        avoid_flat: bool_or(cmd, p, "avoid_flat", false)?,
        ref_tool,
        rest_min,
        pencil_passes: match num(cmd, p, "pencil_passes")? {
            None => 1,
            Some(n) if n.fract() == 0.0 && (1.0..=20.0).contains(&n) => n as u32,
            Some(_) => return Err(bad(cmd, "`pencil_passes`: ganze Zahl 1 bis 20")),
        },
    });
    add(s, cmd, p, pattern.label(), kind)
}

/// 7: `Flach`; 15: `Horizontal` (Ringe wie eine Tasche, mehrere Tiefen).
fn flat_like(s: &mut Session, p: &Value, horizontal: bool) -> Result<Value> {
    let cmd = if horizontal { "cam.horizontal" } else { "cam.flat" };
    let leave = |k: &str| -> Result<f64> {
        let v = num(cmd, p, k)?.unwrap_or(0.0);
        if !(0.0..=50.0).contains(&v) {
            return Err(bad(cmd, format!("`{k}`: 0 bis 50 mm")));
        }
        Ok(v)
    };
    let passes = p.get("passes").and_then(Value::as_u64).unwrap_or(1);
    if !(1..=50).contains(&passes) {
        return Err(bad(cmd, "`passes` 1 bis 50"));
    }
    let pass_step = num(cmd, p, "pass_step")?.unwrap_or(0.5);
    if !(0.01..=50.0).contains(&pass_step) {
        return Err(bad(cmd, "`pass_step` 0,01 bis 50 mm"));
    }
    let kind = cam::OperationKind::Flat3D(cam::program::Flat3DParams {
        top: num(cmd, p, "top")?,
        bottom: num(cmd, p, "bottom")?,
        stepover: mm_positive(cmd, p, "stepover")?,
        tolerance: num(cmd, p, "tolerance")?.unwrap_or(0.01),
        stock_radial: leave("stock_radial")?,
        stock_axial: leave("stock_axial")?,
        horizontal,
        passes: passes as u32,
        pass_step,
    });
    add(s, cmd, p, if horizontal { "Horizontal" } else { "Flach" }, kind)
}

/// 15: `Projizieren`.
fn project(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.project";
    let axial_offset = num(cmd, p, "axial_offset")?.unwrap_or(0.0);
    if !(-20.0..=20.0).contains(&axial_offset) {
        return Err(bad(cmd, "`axial_offset`: −20 bis 20 mm"));
    }
    let kind = cam::OperationKind::Project(cam::program::ProjectParams {
        shape: req_shape(cmd, p)?,
        top: num(cmd, p, "top")?,
        bottom: num(cmd, p, "bottom")?,
        axial_offset,
        tolerance: num(cmd, p, "tolerance")?.unwrap_or(0.01),
        climb: bool_or(cmd, p, "climb", true)?,
    });
    add(s, cmd, p, "Projizieren", kind)
}

fn drill(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.drill";
    let chip_back = num(cmd, p, "chip_back")?.unwrap_or(0.1);
    if !(0.0..=10.0).contains(&chip_back) {
        return Err(bad(cmd, "`chip_back`: 0 bis 10 mm"));
    }
    // 6c2: Fusions „Durchbruchtiefe“ (nur mit `tip_through`).
    let breakthrough = num(cmd, p, "breakthrough")?.unwrap_or(0.0);
    if !(0.0..=50.0).contains(&breakthrough) {
        return Err(bad(cmd, "`breakthrough`: 0 bis 50 mm"));
    }
    let kind = cam::OperationKind::Drilling(cam::program::DrillParams {
        holes: points(cmd, p, "holes")?,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        tip_through: bool_or(cmd, p, "tip_through", false)?,
        cycle: cycle(cmd, p)?,
        peck: step(cmd, p, "peck")?,
        chip_back,
        optimize_order: bool_or(cmd, p, "optimize_order", true)?,
        breakthrough,
    });
    add(s, cmd, p, "Bohren", kind)
}

fn contour(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.contour";
    let kind = cam::OperationKind::Contour2D(cam::program::ContourParams {
        shape: req_shape(cmd, p)?,
        side: side(cmd, p, cam::Side::Outside)?,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        stepdown: step(cmd, p, "stepdown")?,
        stock_to_leave: stock_to_leave(cmd, p)?,
        ramp_angle: ramp(cmd, p)?,
        climb: bool_or(cmd, p, "climb", true)?,
        tabs: tabs(cmd, p)?,
        // Stufe B: „Zu enge Stellen auslassen“.
        skip_narrow: p.get("skip_narrow").and_then(Value::as_bool).unwrap_or(false),
    });
    add(s, cmd, p, "Kontur", kind)
}

fn pocket(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.pocket";
    let kind = cam::OperationKind::Pocket2D(cam::program::PocketParams {
        open_sides: bool_or(cmd, p, "open_sides", false)?,
        shape: req_shape(cmd, p)?,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        stepdown: step(cmd, p, "stepdown")?,
        stepover: stepover(cmd, p)?,
        stock_to_leave: stock_to_leave(cmd, p)?,
        ramp_angle: ramp(cmd, p)?,
    });
    add(s, cmd, p, "Tasche", kind)
}

/// 9.2: Adaptives 2D-Schruppen – alle Ketten zusammen (Inseln), oder mit `stock_contours`
/// das Rohteil außerhalb der Ketten.
fn adaptive2d(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.adaptive2d";
    let kind = cam::OperationKind::Adaptive2D(cam::program::Adaptive2DParams {
        open_sides: bool_or(cmd, p, "open_sides", false)?,
        shape: req_shape(cmd, p)?,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        stepdown: step(cmd, p, "stepdown")?,
        stepover: mm_positive(cmd, p, "stepover")?,
        stock_to_leave: stock_to_leave(cmd, p)?,
        ramp_angle: ramp(cmd, p)?,
        climb: bool_or(cmd, p, "climb", true)?,
        stock_contours: bool_or(cmd, p, "stock_contours", false)?,
        tolerance: num(cmd, p, "tolerance")?.unwrap_or(0.02),
        order_by_depth: bool_or(cmd, p, "order_by_depth", false)?,
    });
    add(s, cmd, p, "Adaptives 2D-Schruppen", kind)
}

fn slot(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.slot";
    let kind = cam::OperationKind::Slot(cam::program::SlotParams {
        a: point(cmd, p.get("a").unwrap_or(&Value::Null), "a")?,
        b: point(cmd, p.get("b").unwrap_or(&Value::Null), "b")?,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        stepdown: step(cmd, p, "stepdown")?,
        ramp_angle: ramp(cmd, p)?,
    });
    add(s, cmd, p, "Nut", kind)
}

fn bore(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.bore";
    let diameter = req_num(cmd, p, "diameter")?;
    if !(diameter > 0.0 && diameter <= MAX_MM) {
        return Err(bad(cmd, "`diameter` muss größer als 0 sein"));
    }
    let kind = cam::OperationKind::Bore(cam::program::BoreParams {
        holes: points(cmd, p, "holes")?,
        diameter,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        pitch: step(cmd, p, "pitch")?,
        stock_to_leave: stock_to_leave(cmd, p)?,
    });
    add(s, cmd, p, "Bohrfraesen", kind)
}

/// 10: `Kreisförmig`.
fn circular(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.circular";
    let diameter = req_num(cmd, p, "diameter")?;
    if !(diameter > 0.0 && diameter <= MAX_MM) {
        return Err(bad(cmd, "`diameter` muss größer als 0 sein"));
    }
    let outer = num(cmd, p, "outer")?;
    if outer.is_some_and(|o| !(o > diameter && o <= MAX_MM)) {
        return Err(bad(cmd, "`outer` (Rohteil-Ø) muss größer als `diameter` sein"));
    }
    let kind = cam::OperationKind::Circular(cam::program::CircularParams {
        holes: points(cmd, p, "holes")?,
        diameter,
        boss: bool_or(cmd, p, "boss", false)?,
        outer,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        stepdown: step(cmd, p, "stepdown")?,
        stepover: mm_positive(cmd, p, "stepover")?,
        stock_to_leave: stock_to_leave(cmd, p)?,
        ramp_angle: ramp(cmd, p)?,
        climb: bool_or(cmd, p, "climb", true)?,
    });
    add(s, cmd, p, "Kreisfoermig", kind)
}

/// 10: `Gewinde` (Gewindefräsen).
fn thread(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.thread";
    let diameter = req_num(cmd, p, "diameter")?;
    let pitch = req_num(cmd, p, "pitch")?;
    if !(diameter > 0.0 && diameter <= MAX_MM) || !(0.2..=6.0).contains(&pitch) {
        return Err(bad(cmd, "`diameter` größer als 0, `pitch` 0,2 bis 6 mm"));
    }
    let passes = p.get("passes").and_then(Value::as_u64).unwrap_or(1);
    if !(1..=10).contains(&passes) {
        return Err(bad(cmd, "`passes` 1 bis 10"));
    }
    let kind = cam::OperationKind::Thread(cam::program::ThreadParams {
        holes: points(cmd, p, "holes")?,
        diameter,
        pitch,
        internal: bool_or(cmd, p, "internal", true)?,
        right_hand: bool_or(cmd, p, "right_hand", true)?,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        passes: passes as u32,
    });
    add(s, cmd, p, "Gewinde", kind)
}

/// 10: `Gravieren`.
fn engrave(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.engrave";
    let kind = cam::OperationKind::Engrave(cam::program::EngraveParams {
        shape: req_shape(cmd, p)?,
        top: num(cmd, p, "top")?,
        depth: depth(cmd, p, "depth")?,
        stepdown: step(cmd, p, "stepdown")?,
        ramp_angle: ramp(cmd, p)?,
        climb: bool_or(cmd, p, "climb", true)?,
    });
    add(s, cmd, p, "Gravieren", kind)
}

fn chamfer(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.chamfer";
    let width = req_num(cmd, p, "width")?;
    let tip_offset = num(cmd, p, "tip_offset")?.unwrap_or(0.5);
    if !(width > 0.0 && width <= 50.0) || !(0.0..=50.0).contains(&tip_offset) {
        return Err(bad(cmd, "`width` 0 bis 50 mm, `tip_offset` 0 bis 50 mm"));
    }
    let kind = cam::OperationKind::Chamfer2D(cam::program::ChamferParams {
        shape: req_shape(cmd, p)?,
        side: side(cmd, p, cam::Side::Outside)?,
        top: num(cmd, p, "top")?,
        width,
        tip_offset,
        ramp_angle: ramp(cmd, p)?,
        climb: bool_or(cmd, p, "climb", true)?,
    });
    add(s, cmd, p, "Fase", kind)
}

/// Kanten im Raum: `edges: [[[x, y, z], …], …]` (Werkstück-Koordinaten).
fn edges3d(cmd: &str, p: &Value) -> Result<Vec<Vec<[f64; 3]>>> {
    let mut edges = Vec::new();
    if let Some(v) = p.get("edges").filter(|v| !v.is_null()) {
        let list = v.as_array().ok_or_else(|| bad(cmd, "`edges`: Liste von Kanten, je [[x, y, z], …] in Werkstück-Koordinaten"))?;
        for e in list.iter().take(500) {
            let pts = e.as_array().ok_or_else(|| bad(cmd, "`edges`: je Kante eine Liste von Punkten"))?;
            let mut line = Vec::new();
            for q in pts.iter().take(20_000) {
                let a = q.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(cmd, "`edges`: Punkt ist [x, y, z]"))?;
                let mut pt = [0.0; 3];
                for (slot, x) in pt.iter_mut().zip(a) {
                    *slot = x.as_f64().filter(|x| x.is_finite() && x.abs() <= MAX_MM).ok_or_else(|| bad(cmd, "`edges`: Zahlen in mm"))?;
                }
                line.push(pt);
            }
            if line.len() >= 2 {
                edges.push(line);
            }
        }
    }
    Ok(edges)
}

/// 23: Projektion, Materialeinfahrt, Morph-Spirale, Morph, Leitkurven, Blend, Geodätische Linie.
fn guided(s: &mut Session, p: &Value, pattern: cam::program::GuidedPattern) -> Result<Value> {
    use cam::program::GuidedPattern as P;
    let cmd = pattern.command();
    let within = |k: &str, d: f64, lo: f64, hi: f64| -> Result<f64> {
        let v = num(cmd, p, k)?.unwrap_or(d);
        if (lo..=hi).contains(&v) { Ok(v) } else { Err(bad(cmd, format!("`{k}`: {lo} bis {hi}"))) }
    };
    let curves = edges3d(cmd, p)?;
    let face = match p.get("face") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(cmd, "`face` ist die Nummer der Fläche"))?),
    };
    match pattern {
        P::Flow if face.is_none() => return Err(bad(cmd, "`face` fehlt: eine Fläche am Modell anklicken")),
        P::Trace | P::Morph | P::Blend | P::MorphedSpiral | P::Geodesic if curves.is_empty() => return Err(bad(cmd, "`edges` fehlt: Kanten am Modell anklicken")),
        _ => {}
    }
    let kind = cam::OperationKind::Guided(cam::program::GuidedParams {
        curves,
        face,
        top: num(cmd, p, "top")?,
        bottom: num(cmd, p, "bottom")?,
        stepover: mm_positive(cmd, p, "stepover")?,
        tolerance: within("tolerance", 0.01, 0.001, 1.0)?,
        stock_to_leave: within("stock_to_leave", 0.0, 0.0, 50.0)?,
        climb: bool_or(cmd, p, "climb", true)?,
        both_ways: bool_or(cmd, p, "both_ways", true)?,
        across: bool_or(cmd, p, "across", false)?,
        overlap: within("overlap", 0.0, 0.0, 100.0)?,
        axial_offset: within("axial_offset", 0.0, -100.0, 100.0)?,
        stepdown: mm_positive(cmd, p, "stepdown")?,
        min_slope: within("min_slope", 30.0, 0.0, 89.0)?,
        distance: mm_positive(cmd, p, "distance")?,
        ..cam::program::GuidedParams::new(pattern)
    });
    add(s, cmd, p, pattern.label(), kind)
}

/// 23: `WKS antasten` – das Mach4-Makro zum Messen des Nullpunkts (ändert nichts am Programm).
fn probe_wcs(s: &mut Session, p: &Value) -> Result<Value> {
    use cam::probe::{MACRO, ProbeParams, ProbeWhat, before, mach4_macro};
    let cmd = "cam.probe_wcs";
    let what = match str_(p, "what") {
        None => ProbeWhat::Corner,
        Some(k) => ProbeWhat::from_key(k).ok_or_else(|| bad(cmd, format!("`what` `{k}`: plate, corner oder hole")))?,
    };
    // 31: auch das Makro bewegt die Maschine, also nur mit eingetragener Fräse.
    if let Some(why) = super::own_machine::missing(&state(s).program.machine) {
        return Err(other(why));
    }
    let su = state(s).program.setup.clone();
    let mut q = ProbeParams::new(what, &su);
    if let Some(c) = str_(p, "corner") {
        q.plus = match c {
            "front_left" => [true, true],
            "front_right" => [false, true],
            "back_left" => [true, false],
            "back_right" => [false, false],
            o => return Err(bad(cmd, format!("`corner` `{o}`: front_left, front_right, back_left oder back_right"))),
        };
        q.at = [if q.plus[0] { su.stock.min[0] } else { su.stock.max[0] }, if q.plus[1] { su.stock.min[1] } else { su.stock.max[1] }, q.at[2]];
    }
    for (k, slot) in ["x", "y", "z"].into_iter().zip(q.at.iter_mut()) {
        if let Some(v) = num(cmd, p, k)? {
            *slot = v;
        }
    }
    for (k, slot) in [("ball", &mut q.ball), ("plate", &mut q.plate), ("search", &mut q.search), ("feed", &mut q.feed), ("slow", &mut q.slow)] {
        if let Some(v) = num(cmd, p, k)? {
            *slot = v;
        }
    }
    let content = mach4_macro(&q, su.wcs).map_err(|e| bad(cmd, e))?;
    let path = str_(p, "path").map(str::trim).filter(|p| !p.is_empty());
    write(path, &content)?;
    Ok(json!({"name": format!("m{MACRO}.mcs"), "content": content, "wcs": su.wcs, "at": q.at, "before": before(&q), "written": path}))
}

/// 17 Teil 4: `Entgraten` (Fusion: Deburr) – kleine Fase an Kanten des Modells im Raum, 3 Achsen.
fn deburr(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.deburr";
    let width = num(cmd, p, "width")?.unwrap_or(0.3);
    let tip_offset = num(cmd, p, "tip_offset")?.unwrap_or(0.5);
    if !(width > 0.0 && width <= 20.0) || !(0.0..=20.0).contains(&tip_offset) {
        return Err(bad(cmd, "`width` 0 bis 20 mm, `tip_offset` 0 bis 20 mm"));
    }
    let min_angle = num(cmd, p, "min_angle")?.unwrap_or(30.0);
    if !(5.0..=175.0).contains(&min_angle) {
        return Err(bad(cmd, "`min_angle`: 5 bis 175 Grad"));
    }
    let all = bool_or(cmd, p, "all", false)?;
    let edges = edges3d(cmd, p)?;
    if !all && edges.is_empty() {
        return Err(bad(cmd, "Kanten anklicken (`edges`) oder `all`: true (alle scharfen Kanten)"));
    }
    let kind = cam::OperationKind::Deburr(cam::ops::deburr::DeburrParams {
        edges,
        all,
        width,
        tip_offset,
        min_angle,
        climb: bool_or(cmd, p, "climb", true)?,
        tolerance: num(cmd, p, "tolerance")?.unwrap_or(0.01).clamp(0.001, 0.1),
    });
    add(s, cmd, p, "Entgraten", kind)
}

/// 17 Teil 4: `Manuelle NC` (Fusion: Manual NC) – Halt, Optionaler Halt, Kommentar,
/// Verweilzeit, Durchreichen. Kein Werkzeug. `after`: hinter dieser Bearbeitung einfügen (wie
/// Fusion hinter der ausgewählten), sonst am Ende; `replace`: diese ersetzen.
fn manual_nc(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.manual_nc";
    let kind = str_(p, "kind").ok_or_else(|| bad(cmd, "`kind` fehlt: stop, optional_stop, comment, dwell oder pass_through"))?;
    let kind = cam::ManualKind::from_key(kind).ok_or_else(|| bad(cmd, format!("`kind` `{kind}`: stop, optional_stop, comment, dwell oder pass_through")))?;
    let text = str_(p, "text").unwrap_or("").to_string();
    let seconds = num(cmd, p, "seconds")?.unwrap_or(0.0);
    let params = cam::ManualNcParams { kind, text, seconds };
    params.check().map_err(|e| bad(cmd, e))?;
    let at = |k: &str| -> Result<Option<usize>> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => Ok(Some(v.as_u64().ok_or_else(|| bad(cmd, format!("`{k}` ist die Nummer der Bearbeitung (ab 0)")))? as usize)),
        }
    };
    let (after, replace) = (at("after")?, at("replace")?);
    let st = state(s);
    let n = st.program.operations.len();
    if let Some(i) = after.or(replace)
        && i >= n
    {
        return Err(bad(cmd, format!("Bearbeitung {i} gibt es nicht")));
    }
    if replace.is_none() && n >= MAX_OPERATIONS {
        return Err(bad(cmd, format!("Höchstens {MAX_OPERATIONS} Bearbeitungen")));
    }
    let name = match str_(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.chars().take(80).collect::<String>(),
        None => match replace.and_then(|i| st.program.operations.get(i)) {
            // Selbst umbenannt oder gleiche Art: Name bleibt; sonst heißt sie nach der neuen Art.
            Some(old) => match &old.kind {
                cam::OperationKind::ManualNc(m) if m.kind == kind || !old.name.starts_with(m.kind.label()) => old.name.clone(),
                _ => free_op_name(&st.program, kind.label()),
            },
            None => free_op_name(&st.program, kind.label()),
        },
    };
    let op = cam::Operation::new(&name, 0, cam::OperationKind::ManualNc(params));
    let mut next = st.clone();
    let index = match (replace, after) {
        (Some(i), _) => {
            next.program.operations[i] = op;
            i
        }
        (None, Some(i)) => {
            next.program.operations.insert(i + 1, op);
            i + 1
        }
        (None, None) => {
            next.program.operations.push(op);
            n
        }
    };
    // Nur Manuelle NC ist noch kein Programm – das ist hier kein Fehler.
    let warnings = match next.compute() {
        Ok(c) => c.warnings,
        Err(e) if e == wait::PENDING => return Err(other(e)),
        Err(e) if next.program.operations.iter().all(|o| o.kind.is_manual() || !o.enabled) => vec![e],
        Err(e) => return Err(other(e)),
    };
    *st = next;
    Ok(json!({ "index": index, "name": name, "operations": st.program.operations.len(), "warnings": warnings }))
}

/// 17 Teil 4: `Muster` (Fusion: Pattern) – Kopien von Bearbeitungen desselben Setups: linear
/// (Raster X/Y), kreisförmig (um eine Mitte) oder gespiegelt. Das Muster steht hinter der
/// letzten Bearbeitung, die es wiederholt (oder ersetzt `replace`).
fn pattern(s: &mut Session, p: &Value) -> Result<Value> {
    use cam::pattern::{PatternKind, PatternOrder, PatternParams};
    let cmd = "cam.pattern";
    let names: Vec<String> = p
        .get("ops")
        .and_then(Value::as_array)
        .ok_or_else(|| bad(cmd, "`ops`: Liste der Bearbeitungen (Namen oder Nummern ab 0)"))?
        .iter()
        .map(|v| -> Result<String> {
            let st = state(s);
            match v {
                Value::String(n) => st.program.operations.iter().find(|o| &o.name == n).map(|o| o.name.clone()).ok_or_else(|| bad(cmd, format!("Bearbeitung „{n}“ gibt es nicht"))),
                Value::Number(i) => i.as_u64().and_then(|i| st.program.operations.get(i as usize)).map(|o| o.name.clone()).ok_or_else(|| bad(cmd, format!("Bearbeitung {i} gibt es nicht"))),
                _ => Err(bad(cmd, "`ops`: Namen oder Nummern")),
            }
        })
        .collect::<Result<_>>()?;
    let count = |k: &str, def: u32| -> Result<u32> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(def),
            Some(v) => v.as_u64().filter(|n| (1..=1000).contains(n)).map(|n| n as u32).ok_or_else(|| bad(cmd, format!("`{k}`: ganze Zahl ab 1"))),
        }
    };
    let kind = match str_(p, "kind").unwrap_or("linear") {
        "linear" => PatternKind::Linear { dx: num(cmd, p, "dx")?.unwrap_or(0.0), dy: num(cmd, p, "dy")?.unwrap_or(0.0), count_x: count("count_x", 1)?, count_y: count("count_y", 1)? },
        "circular" => PatternKind::Circular {
            center: point(cmd, p.get("center").ok_or_else(|| bad(cmd, "`center` [x, y] fehlt"))?, "center")?,
            count: count("count", 2)?,
            angle: num(cmd, p, "angle")?.unwrap_or(360.0),
        },
        "mirror" => PatternKind::Mirror {
            across_x: match str_(p, "across").unwrap_or("x") {
                "x" => true,
                "y" => false,
                a => return Err(bad(cmd, format!("`across` `{a}`: x (Linie X = at) oder y (Linie Y = at)"))),
            },
            at: req_num(cmd, p, "at")?,
        },
        k => return Err(bad(cmd, format!("`kind` `{k}`: linear, circular oder mirror"))),
    };
    let order = match str_(p, "order") {
        None => PatternOrder::default(),
        Some(o) => PatternOrder::from_key(o).ok_or_else(|| bad(cmd, format!("`order` `{o}`: instance, operation oder tool")))?,
    };
    let params = PatternParams { ops: names, kind, order };
    params.check().map_err(|e| bad(cmd, e))?;
    let replace = match p.get("replace") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| bad(cmd, "`replace` ist die Nummer der Bearbeitung (ab 0)"))? as usize),
    };
    let st = state(s);
    let n = st.program.operations.len();
    if let Some(i) = replace
        && !st.program.operations.get(i).is_some_and(|o| matches!(o.kind, cam::OperationKind::Pattern(_)))
    {
        return Err(bad(cmd, format!("Bearbeitung {i} ist kein Muster")));
    }
    if params.ops.iter().any(|o| replace.is_some_and(|i| st.program.operations[i].name == *o)) {
        return Err(bad(cmd, "Ein Muster kann sich nicht selbst wiederholen"));
    }
    if replace.is_none() && n >= MAX_OPERATIONS {
        return Err(bad(cmd, format!("Höchstens {MAX_OPERATIONS} Bearbeitungen")));
    }
    let name = match str_(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.chars().take(80).collect::<String>(),
        None => match replace {
            Some(i) => st.program.operations[i].name.clone(),
            None => (1..1000).map(|k| format!("Muster{k}")).find(|n| !st.program.operations.iter().any(|o| o.name.eq_ignore_ascii_case(n))).unwrap_or_else(|| "Muster".into()),
        },
    };
    let op = cam::Operation::new(&name, 0, cam::OperationKind::Pattern(params.clone()));
    let mut next = st.clone();
    let index = match replace {
        Some(i) => {
            next.program.operations[i] = op;
            i
        }
        None => {
            // Hinter die letzte Bearbeitung, die es wiederholt.
            let last = next.program.operations.iter().rposition(|o| params.ops.contains(&o.name)).map_or(n, |i| i + 1);
            next.program.operations.insert(last, op);
            last
        }
    };
    let c = next.compute().map_err(other)?;
    let copies = c.sections.iter().filter(|x| x.name.ends_with(']') && params.ops.iter().any(|o| x.name.starts_with(&format!("{o} ["))))
        .count();
    *st = next;
    Ok(json!({ "index": index, "name": name, "copies": copies, "warnings": c.warnings }))
}

/// 17 Teil 4: `op` in den Ordner `folder` (ans Ende seiner Bearbeitungen; neuer Ordner: bleibt
/// stehen) oder heraus (`None`: hinter das Ende seines alten Ordners). So stehen die
/// Bearbeitungen eines Ordners immer hintereinander.
fn move_to_folder(ops: &mut Vec<cam::Operation>, i: usize, folder: Option<String>) {
    if ops[i].folder == folder {
        return;
    }
    let old = ops[i].folder.clone();
    let mut op = ops.remove(i);
    let at = match (&folder, &old) {
        (Some(f), _) => ops.iter().rposition(|o| o.folder.as_ref() == Some(f)).map_or(i, |k| k + 1),
        (None, Some(f)) => ops.iter().rposition(|o| o.folder.as_ref() == Some(f)).map_or(i, |k| (k + 1).max(i)),
        (None, None) => i,
    };
    op.folder = folder;
    ops.insert(at.min(ops.len()), op);
}

/// 17 Teil 4: `cam.folder` (Fusion: Neuer Ordner): `{index}` legt einen neuen Ordner mit dieser
/// Bearbeitung an (`name?`); `{action: rename|enable|disable|dissolve, folder, name?}` für den
/// ganzen Ordner (auflösen: die Bearbeitungen bleiben, nur der Ordner geht).
fn folder(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.folder";
    let st = state(s);
    let ops = &mut st.program.operations;
    let taken = |ops: &[cam::Operation], n: &str| ops.iter().any(|o| o.folder.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(n)));
    match str_(p, "action").unwrap_or("new") {
        "new" => {
            let i = p.get("index").and_then(Value::as_u64).map(|i| i as usize).filter(|i| *i < ops.len()).ok_or_else(|| bad(cmd, "Neuer Ordner: erst eine Bearbeitung im Browser auswählen – der Ordner nimmt sie auf (`index`)"))?;
            let name = match str_(p, "name").map(str::trim).filter(|n| !n.is_empty()) {
                Some(n) if taken(ops, n) => return Err(bad(cmd, format!("Ordner „{n}“ gibt es schon"))),
                Some(n) => n.chars().take(60).collect::<String>(),
                None => (1..1000).map(|k| format!("Ordner{k}")).find(|n| !taken(ops, n)).unwrap_or_else(|| "Ordner".into()),
            };
            move_to_folder(ops, i, Some(name.clone()));
            Ok(json!({ "folder": name }))
        }
        a @ ("rename" | "enable" | "disable" | "dissolve") => {
            let f = str_(p, "folder").ok_or_else(|| bad(cmd, "`folder`: Name des Ordners"))?.to_string();
            if !taken(ops, &f) {
                return Err(bad(cmd, format!("Ordner „{f}“ gibt es nicht")));
            }
            let mine = |o: &cam::Operation| o.folder.as_deref() == Some(f.as_str());
            match a {
                "rename" => {
                    let n = str_(p, "name").map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad(cmd, "`name`: neuer Name"))?.chars().take(60).collect::<String>();
                    if !n.eq_ignore_ascii_case(&f) && taken(ops, &n) {
                        return Err(bad(cmd, format!("Ordner „{n}“ gibt es schon")));
                    }
                    for o in ops.iter_mut().filter(|o| mine(o)) {
                        o.folder = Some(n.clone());
                    }
                }
                "dissolve" => {
                    for o in ops.iter_mut().filter(|o| mine(o)) {
                        o.folder = None;
                    }
                }
                _ => {
                    for o in ops.iter_mut().filter(|o| mine(o)) {
                        o.enabled = a == "enable";
                    }
                }
            }
            Ok(json!({ "folder": f }))
        }
        a => Err(bad(cmd, format!("`action` `{a}`: new, rename, enable, disable oder dissolve"))),
    }
}

/// 17 Teil 4: Bahn bearbeiten (Fusion Manufacturing Extension „Werkzeugweg bearbeiten“): die
/// Änderungen einer Bearbeitung setzen (die ganze Liste; [] nimmt alle weg). Sie wirken nach
/// jedem Rechnen der Bearbeitung, der Reihe nach.
fn path_edit(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.path_edit";
    let st = state(s);
    let n = st.program.operations.len();
    let i = p.get("index").and_then(Value::as_u64).map(|i| i as usize).filter(|i| *i < n).ok_or_else(|| bad(cmd, "`index`: Nummer der Bearbeitung im aktiven Setup (ab 0)"))?;
    if st.program.operations[i].kind.without_tool() {
        return Err(bad(cmd, format!("„{}“ hat keine eigene Bahn", st.program.operations[i].name)));
    }
    let list = p.get("edits").and_then(Value::as_array).ok_or_else(|| bad(cmd, "`edits`: Liste der Änderungen ([] nimmt alle weg)"))?;
    if list.len() > 200 {
        return Err(bad(cmd, "`edits`: höchstens 200 Änderungen"));
    }
    let mut edits = Vec::with_capacity(list.len());
    for (k, e) in list.iter().enumerate() {
        let point = |key: &str| -> Result<[f64; 3]> {
            let a = e.get(key).and_then(Value::as_array).filter(|a| a.len() == 3).ok_or_else(|| bad(cmd, format!("edits[{k}].{key}: Punkt [x, y, z] auf der Bahn")))?;
            let mut v = [0.0; 3];
            for (slot, x) in v.iter_mut().zip(a) {
                *slot = x.as_f64().filter(|x| x.is_finite() && x.abs() <= MAX_MM).ok_or_else(|| bad(cmd, format!("edits[{k}].{key}: Zahlen in mm")))?;
            }
            Ok(v)
        };
        let at = || point("at");
        use cam::edit::PathEdit;
        edits.push(match str_(e, "kind") {
            Some("delete") => PathEdit::DeletePass { at: at()? },
            Some("entry") => PathEdit::MoveEntry { at: at()? },
            Some("reverse") => PathEdit::Reverse { at: at()? },
            Some("trim") => PathEdit::Trim {
                shape: shape(cmd, e.get("shape").ok_or_else(|| bad(cmd, format!("edits[{k}].shape: geschlossene Kette")))?)?,
                keep_inside: match str_(e, "keep").unwrap_or("inside") {
                    "inside" => true,
                    "outside" => false,
                    o => return Err(bad(cmd, format!("edits[{k}].keep `{o}`: inside oder outside"))),
                },
            },
            // 22: Stück eines Durchgangs zwischen zwei Punkten löschen.
            Some("piece") => PathEdit::DeletePiece { from: point("from")?, to: point("to")? },
            _ => return Err(bad(cmd, format!("edits[{k}].kind: delete, entry, reverse, trim oder piece"))),
        });
    }
    let mut next = st.clone();
    next.program.operations[i].edits = edits;
    let computed = next.compute().map_err(other)?;
    *st = next;
    let name = st.program.operations[i].name.clone();
    let mine = |w: &&String| w.starts_with(&format!("{name}:"));
    let warnings: Vec<String> = computed.warnings.iter().filter(mine).cloned().collect();
    Ok(json!({ "index": i, "name": name, "edits": st.program.operations[i].edits.len(), "warnings": warnings }))
}

/// 17 Teil 4: Bohrungserkennung läuft im Fenster (dort sind Kanten und Dialogvorgaben).
fn hole_recognition(_s: &mut Session, _p: &Value) -> Result<Value> {
    Err(bad("cam.hole_recognition", "Bohrungserkennung im Fenster starten: BOHREN ▾ → Bohrungserkennung"))
}

/// 17: a name not used yet in `prog`: `name`, else „name (2)“, „name (3)“ …
fn free_op_name(prog: &cam::NcProgram, name: &str) -> String {
    // „Planen1 (2)“ → „Planen1“: nur eine Endung „ (n)“ weg.
    let base = match name.trim().strip_suffix(')').and_then(|r| r.rsplit_once(" (")) {
        Some((b, n)) if !b.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => b,
        _ => name.trim(),
    };
    let taken = |n: &str| prog.operations.iter().any(|o| o.name.eq_ignore_ascii_case(n));
    if !taken(name) {
        return name.to_string();
    }
    (2..1000).map(|k| format!("{base} ({k})")).find(|n| !taken(n)).unwrap_or_else(|| format!("{base} (Kopie)"))
}

fn index(cmd: &str, st: &CamState, p: &Value) -> Result<usize> {
    let i = p.get("index").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "`index` fehlt (Nummer der Bearbeitung, ab 0)"))? as usize;
    if i >= st.program.operations.len() {
        return Err(bad(cmd, format!("Bearbeitung {i} gibt es nicht")));
    }
    Ok(i)
}

fn operations(s: &mut Session, _p: &Value) -> Result<Value> {
    let st = state(s);
    let list: Vec<Value> = st
        .program
        .operations
        .iter()
        .enumerate()
        .map(|(i, o)| json!({"index": i, "name": o.name, "kind": o.kind.label(), "tool": o.tool, "enabled": o.enabled, "outdated": outdated(st, o), "operation": o}))
        .collect();
    Ok(json!({ "operations": list }))
}

/// `cam.operation`: remove, enable/disable or move one operation.
fn operation(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.operation";
    let st = state(s);
    // 17: Einfügen (aus der Zwischenablage des Browsers) braucht keinen Index.
    if str_(p, "action") == Some("paste") {
        let o = p.get("operation").ok_or_else(|| bad(cmd, "`operation` fehlt (die kopierte Bearbeitung)"))?;
        let mut op: cam::Operation = serde_json::from_value(o.clone()).map_err(|e| bad(cmd, format!("`operation`: {e}")))?;
        op.name = free_op_name(&st.program, &op.name);
        // 17 Teil 4: in den Ordner der Bearbeitung, hinter der sie eingefügt wird.
        op.folder = p.get("index").and_then(Value::as_u64).and_then(|i| st.program.operations.get(i as usize)).and_then(|o| o.folder.clone());
        // Der Fingerabdruck bleibt: in einem anderen Teil zeigt er „Auswahl prüfen“.
        let at = p.get("index").and_then(Value::as_u64).map(|i| (i as usize + 1).min(st.program.operations.len())).unwrap_or(st.program.operations.len());
        let mut next = st.clone();
        next.program.operations.insert(at, op);
        let computed = next.compute().map_err(other)?;
        *st = next;
        return Ok(json!({ "operations": st.program.operations.len(), "index": at, "name": st.program.operations[at].name, "warnings": computed.warnings }));
    }
    // 17 Teil 4 (Mehrfachauswahl): `indices` für remove/enable/disable/folder – ein Schritt
    // zum Rückgängigmachen für alle.
    if let Some(list) = p.get("indices").and_then(Value::as_array) {
        let n = st.program.operations.len();
        let mut idx: Vec<usize> = list.iter().map(|v| v.as_u64().map(|i| i as usize).filter(|i| *i < n)).collect::<Option<_>>().ok_or_else(|| bad(cmd, "`indices`: gültige Nummern der Bearbeitungen"))?;
        idx.sort_unstable();
        idx.dedup();
        match str_(p, "action").unwrap_or("") {
            "remove" => {
                for i in idx.into_iter().rev() {
                    st.program.operations.remove(i);
                }
            }
            a @ ("enable" | "disable") => {
                for i in idx {
                    st.program.operations[i].enabled = a == "enable";
                }
            }
            "folder" => {
                let folder = match p.get("folder") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(f)) if !f.trim().is_empty() => Some(f.trim().chars().take(60).collect::<String>()),
                    _ => return Err(bad(cmd, "`folder`: Name des Ordners oder null")),
                };
                // By name: indices shift while moving.
                let names: Vec<String> = idx.iter().map(|i| st.program.operations[*i].name.clone()).collect();
                for name in names {
                    if let Some(i) = st.program.operations.iter().position(|o| o.name == name) {
                        move_to_folder(&mut st.program.operations, i, folder.clone());
                    }
                }
            }
            a => return Err(bad(cmd, format!("`action` `{a}` geht nicht mit mehreren (remove, enable, disable, folder)"))),
        }
        return Ok(json!({ "operations": st.program.operations.len() }));
    }
    let i = index(cmd, st, p)?;
    match str_(p, "action").unwrap_or("") {
        // 17 Teil 4: Ziehen im Browser – auf den Platz von `to`, in dessen Ordner.
        "move" => {
            let n = st.program.operations.len();
            let to = p.get("to").and_then(Value::as_u64).map(|t| t as usize).filter(|t| *t < n).ok_or_else(|| bad(cmd, "`to`: Nummer des Platzes (ab 0)"))?;
            if to != i {
                let folder = st.program.operations[to].folder.clone();
                let mut op = st.program.operations.remove(i);
                op.folder = folder;
                st.program.operations.insert(to, op);
            }
        }
        "remove" => {
            st.program.operations.remove(i);
        }
        "enable" | "disable" => {
            if let Some(o) = st.program.operations.get_mut(i) {
                o.enabled = str_(p, "action") == Some("enable");
            }
        }
        // 17 Teil 4: an der Grenze eines Ordners geht sie erst hinein bzw. heraus (wie Ziehen).
        "up" if i > 0 => {
            let ops = &mut st.program.operations;
            if ops[i - 1].folder != ops[i].folder {
                ops[i].folder = ops[i - 1].folder.clone();
            } else {
                ops.swap(i, i - 1);
            }
        }
        "down" if i + 1 < st.program.operations.len() => {
            let ops = &mut st.program.operations;
            if ops[i + 1].folder != ops[i].folder {
                ops[i].folder = ops[i + 1].folder.clone();
            } else {
                ops.swap(i, i + 1);
            }
        }
        "up" | "down" => {}
        // 17 Teil 4: in einen Ordner (ans Ende seiner Bearbeitungen) oder heraus (`folder`: null).
        "folder" => {
            let folder = match p.get("folder") {
                None | Some(Value::Null) => None,
                Some(Value::String(f)) if !f.trim().is_empty() => Some(f.trim().chars().take(60).collect::<String>()),
                _ => return Err(bad(cmd, "`folder`: Name des Ordners oder null")),
            };
            move_to_folder(&mut st.program.operations, i, folder);
        }
        // 17: Duplizieren (Kopie gleich dahinter), Umbenennen, in ein anderes Setup schieben.
        "duplicate" => {
            let mut op = st.program.operations[i].clone();
            // (bleibt im selben Ordner, gleich dahinter)
            op.name = free_op_name(&st.program, &op.name);
            st.program.operations.insert(i + 1, op);
        }
        // 22 (JAK 24.12.): Werkzeug ersetzen – nur die Nummer, alle Werte und Bahn-Änderungen bleiben.
        "tool" => {
            let n = p.get("tool").and_then(Value::as_u64).filter(|t| *t < 100_000).ok_or_else(|| bad(cmd, "`tool`: Nummer (T) des neuen Werkzeugs"))? as u32;
            let new = st.tools.get(n).ok_or_else(|| bad(cmd, format!("T{n} gibt es in der Werkzeugliste des Teils nicht")))?;
            let old = st.tools.get(st.program.operations[i].tool);
            if let Some(o) = old
                && o.kind != new.kind
                && !(o.kind.mills() && new.kind.mills())
            {
                return Err(bad(cmd, format!("T{n} ({}) passt nicht zu dieser Bearbeitung ({})", new.kind.label(), o.kind.label())));
            }
            let mut next = st.clone();
            next.program.operations[i].tool = n;
            next.compute().map_err(other)?;
            *st = next;
        }
        "rename" => {
            let name = str_(p, "name").map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| bad(cmd, "`name`: neuer Name"))?.to_string();
            if st.program.operations.iter().enumerate().any(|(k, o)| k != i && o.name.eq_ignore_ascii_case(&name)) {
                return Err(bad(cmd, format!("„{name}“ gibt es in diesem Setup schon")));
            }
            // 17 Teil 4: Muster, die sie wiederholen, behalten sie.
            let old = std::mem::replace(&mut st.program.operations[i].name, name.clone());
            for o in &mut st.program.operations {
                if let cam::OperationKind::Pattern(pp) = &mut o.kind {
                    for n in pp.ops.iter_mut().filter(|n| **n == old) {
                        *n = name.clone();
                    }
                }
            }
        }
        "to_setup" => {
            let target = p.get("setup").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "`setup`: Nummer des Ziel-Setups (ab 0)"))? as usize;
            let mut all = st.all();
            if target >= all.len() || target == st.active {
                return Err(bad(cmd, "Ziel-Setup gibt es nicht (oder es ist dasselbe)"));
            }
            let mut op = all[st.active].operations.remove(i);
            op.name = free_op_name(&all[target], &op.name);
            op.folder = None;
            // Anderes Setup = anders gespannt: die Auswahl erst prüfen.
            op.model_print = None;
            all[target].operations.push(op);
            st.program = all[st.active].clone();
            st.setups = all;
        }
        // 17: „Auswahl ist richtig“ – picked on the model as it is now.
        "checked" => {
            let now = st.model_print;
            if let Some(o) = st.program.operations.get_mut(i) {
                o.model_print = now.filter(|_| o.keeps_picks());
            }
        }
        other => return Err(bad(cmd, format!("action `{other}`: remove, enable, disable, up, down, checked, duplicate, rename, to_setup oder paste"))),
    }
    Ok(json!({ "operations": st.program.operations.len() }))
}

fn simulate(s: &mut Session, _p: &Value) -> Result<Value> {
    let computed = state(s).compute().map_err(other)?;
    let (program, computed) = lay_out(s, &computed).map_err(other)?;
    let st = state(s);
    // A4: aus dem G-Code mit Beschleunigung, Wegen nach oben und Werkzeugwechseln.
    let (total, per) = cam::time::estimate(&program, &computed, &st.post);
    let sections: Vec<Value> = computed
        .sections
        .iter()
        .enumerate()
        .map(|(i, sec)| {
            let t = per.get(i).copied().unwrap_or_default();
            json!({
                "name": sec.name, "kind": sec.kind, "tool": sec.tool.number, "tool_description": sec.tool.description,
                "spindle_rpm": sec.spindle_rpm, "moves": sec.toolpath.moves.len(), "min_z": sec.min_z,
                "cut_mm": t.cut_mm, "rapid_mm": t.rapid_mm, "seconds": t.seconds,
                // 29: Anteil der Zeit, in der nichts geschnitten wird.
                "air_percent": (sec.share.feed_mm > 0.0).then(|| (100.0 * sec.share.air()).round()),
            })
        })
        .collect();
    Ok(json!({ "sections": sections, "warnings": computed.warnings, "seconds": total.seconds, "time": cam::time::format(total.seconds) }))
}

/// Writes text to `path` when given.
fn write(path: Option<&str>, text: &str) -> Result<()> {
    if let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) {
        solidcraft_io::vfs::check(path)
            .and_then(|()| solidcraft_io::safe_write::write_atomic_no_follow(std::path::Path::new(path), text.as_bytes()))
            .map_err(|e| other(format!("{path}: {e}")))?;
    }
    Ok(())
}

/// 28: writes a text the window made itself, like the commands here do.
pub fn save_text(path: &str, text: &str) -> Result<()> {
    write(Some(path), text)
}

/// 25: an NC output ready to be computed and checked without the session, so a window can do it
/// on another thread. The verdict is remembered: `cam.post` right after it is quick.
pub struct PostJob {
    programs: Vec<cam::NcProgram>,
    /// The setups to post, in order.
    picked: Vec<usize>,
    tools: cam::ToolLibrary,
    opts: cam::post::mach4::Mach4Options,
    /// Per setup up to the last picked one: its model and its stock body.
    bodies: Vec<Bodies>,
    /// 27: only the rest from a line on (after a broken cutter).
    resume: Option<cam::resume::Resume>,
}

/// 27: one setup, computed and checked, ready to post.
pub struct Checked {
    pub program: cam::NcProgram,
    pub computed: cam::program::Computed,
    /// Where it goes on, with what to do at the machine first.
    pub resumed: Option<(cam::resume::Place, cam::checklist::Point)>,
}

/// 25: takes what `cam.post` needs from the session. `all`: every setup with operations.
/// `resume` (27): only the rest from a line on.
pub fn post_job(s: &mut Session, all: bool, resume: Option<cam::resume::Resume>) -> std::result::Result<PostJob, String> {
    let st = state(s);
    let (programs, active, tools, opts) = (st.all(), st.active, st.tools.clone(), st.post.clone());
    if active >= programs.len() || !tools.duplicate_numbers().is_empty() {
        return Err("NC-Ausgabe gesperrt: Setup-Index oder doppelte Werkzeugnummern prüfen.".into());
    }
    let picked: Vec<usize> = (0..programs.len()).filter(|&i| (all || i == active) && programs[i].operations.iter().any(|o| o.enabled)).collect();
    let Some(&last) = picked.last() else { return Err("Keine Bearbeitung zum Ausgeben".into()) };
    let bodies = programs[..=last].iter().map(|p| (setup_mesh(s, &p.setup), stock_solid_mesh(s, &p.setup))).collect();
    Ok(PostJob { programs, picked, tools, opts, bodies, resume })
}

impl PostJob {
    /// Computes and checks every picked setup.
    pub fn run(&self) -> std::result::Result<Vec<Checked>, String> {
        let refused = |i: usize, e: String| format!("NC-Ausgabe gesperrt – {}: {e}", self.programs[i].setup.name);
        let done: Vec<(usize, cam::program::Computed)> =
            self.picked.iter().map(|&i| self.checked(i).map(|c| (i, c)).map_err(|e| refused(i, e))).collect::<std::result::Result<_, _>>()?;
        let mut out: Vec<Checked> =
            done.into_iter().map(|(i, computed)| Ok(Checked { program: self.laid_out(i)?, computed, resumed: None })).collect::<std::result::Result<_, String>>()?;
        if let Some(r) = &self.resume {
            let parts: Vec<_> = out.iter().map(|c| (&c.program, &c.computed)).collect();
            let at = cam::resume::locate(&parts, &self.opts, r)?;
            out.drain(..at.part);
            let first = out.first_mut().ok_or("Setup fehlt.")?;
            let rest = self.checked_rest(self.picked[at.part], &first.computed, &at).map_err(|e| refused(self.picked[at.part], e))?;
            let advice = cam::resume::advice(&first.program, &rest, &at);
            *first = Checked { program: cam::resume::program(&first.program, &first.computed, &at), computed: rest, resumed: Some((at, advice)) };
        }
        Ok(out)
    }

    /// 27: the program of setup `index` for all its equal parts.
    fn laid_out(&self, index: usize) -> std::result::Result<cam::NcProgram, String> {
        let p = &self.programs[index];
        Ok(cam::NcProgram { setup: cam::multi::layout(&p.setup)?, ..p.clone() })
    }

    /// 27: the rest of setup `index` from `at` on, checked on the stock that is left there.
    fn checked_rest(&self, index: usize, whole: &cam::program::Computed, at: &cam::resume::Place) -> std::result::Result<cam::program::Computed, String> {
        static PASSED: Remembered<()> = std::sync::Mutex::new(Vec::new());
        let prog = &self.laid_out(index)?;
        let rest = cam::resume::rest(prog, whole, at)?;
        // Alles, wovon das Ergebnis abhängt, auch die Setups davor (sie hinterlassen das Rohteil).
        let bodies: Vec<_> = self.bodies[..=index].iter().map(|b| (b.0.as_deref().map(mesh_key), b.1.as_deref().map(mesh_key))).collect();
        let key = digest(&(&self.programs[..=index], &self.tools, &self.opts, bodies, whole, at));
        if recall(&PASSED, &key).is_some() {
            return Ok(rest);
        }
        let mut z = self.stock_for_check(index)?;
        let done = cam::resume::done(whole, at);
        if done.sections.iter().any(|s| s.cuts()) {
            let (run, marks) = cam::ncread::of_program(prog, &done, &self.opts)?;
            let tl = cam::stocksim::Timeline::from_nc(&prog.machine, &done.sections, &run, &marks, 0.25, 1_500_000)?;
            let cutters: Vec<_> = tl.sections.iter().map(cam::stocksim::SimCutter::of_part).collect();
            z.run(&tl, &cutters, 0, tl.steps.len(), &mut Vec::new());
        }
        cam::preflight::check(&cam::resume::program(prog, whole, at), &rest, &self.opts, z)?;
        remember(&PASSED, key, std::sync::Arc::new(()));
        Ok(rest)
    }

    /// The stock of setup `index` as the check starts with it, in the finest grid.
    fn stock_for_check(&self, index: usize) -> std::result::Result<cam::stocksim::ZMap, String> {
        let su = &self.programs[index].setup;
        let start = match su.stock_spec.mode {
            cam::StockMode::FromPrevious => self.carried(index)?,
            _ => None,
        };
        self.check_stock(index, start.as_ref())
    }

    /// The stock left by the setups before, for a stock „Aus vorherigem Setup“.
    fn carried(&self, index: usize) -> std::result::Result<Option<cam::stocksim::ZMap>, String> {
        let bodies = |su: &cam::Setup| self.programs.iter().position(|p| std::ptr::eq(&p.setup, su)).and_then(|i| self.bodies.get(i).cloned()).unwrap_or_default();
        carried_from(&self.programs, index, &self.tools, &self.opts, &bodies)
    }

    fn check_stock(&self, index: usize, start: Option<&cam::stocksim::ZMap>) -> std::result::Result<cam::stocksim::ZMap, String> {
        const CELL: f64 = 0.1;
        const MAX: usize = 4_000_000;
        let su = &self.programs[index].setup;
        let (mesh, solid) = self.bodies[index].clone();
        let one = one_stock(su, solid.as_deref(), start, CELL, MAX)?;
        let mut z = cam::multi::stock_map(one, su, CELL, MAX, mesh)?;
        z.spindle = spindle_of(&self.programs[index].machine)?;
        Ok(z)
    }

    /// [`PostJob::check_fresh`], or what it found for the same inputs before.
    fn checked(&self, index: usize) -> std::result::Result<cam::program::Computed, String> {
        static PASSED: Remembered<cam::program::Computed> = std::sync::Mutex::new(Vec::new());
        static REFUSED: Remembered<String> = std::sync::Mutex::new(Vec::new());
        let prog = &self.programs[index];
        if let Some(why) = super::own_machine::missing(&prog.machine) {
            return Err(why);
        }
        // The setups before count too: they may leave the stock.
        let before: Vec<String> = (0..index)
            .map(|i| inputs_key(&self.programs[i], &self.tools, self.bodies[i].0.as_deref(), None, &self.bodies[i].1.as_deref().map(mesh_key)))
            .collect();
        let key = |opts: &cam::post::mach4::Mach4Options| {
            inputs_key(prog, &self.tools, self.bodies[index].0.as_deref(), None, &(self.bodies[index].1.as_deref().map(mesh_key), opts, &before))
        };
        // Line numbers move nothing. A refusal may name a line, which the texts can shift.
        let paths = key(&cam::post::mach4::Mach4Options { line_numbers: false, ..self.opts.clone() });
        let exact = format!("{}|{:?}|{:?}|{:?}", key(&self.opts), prog.number, prog.name, prog.comment);
        if let Some(c) = recall(&PASSED, &paths) {
            cam::preflight::check_text(&self.laid_out(index)?, &c, &self.opts)?;
            return Ok((*c).clone());
        }
        if let Some(e) = recall(&REFUSED, &exact) {
            return Err((*e).clone());
        }
        let result = self.check_fresh(index);
        match &result {
            Ok(c) => remember(&PASSED, paths, std::sync::Arc::new(c.clone())),
            Err(e) => remember(&REFUSED, exact, std::sync::Arc::new(e.clone())),
        }
        result
    }

    /// 28: das Einrichteblatt für alle Setups mit Bearbeitungen. Ein Setup, das die Prüfung für den
    /// G-Code nicht besteht, steht mit dem Grund darauf.
    pub fn sheet(&self) -> std::result::Result<String, String> {
        let mut done = Vec::new();
        for &i in &self.picked {
            done.push(match self.checked(i) {
                Ok(c) => (self.laid_out(i)?, c, None),
                Err(e) => {
                    let (all, c) = self.state_of(i).and_then(|st| self.whole(i, &st, false)).map_err(|e| format!("{}: {e}", self.programs[i].setup.name))?;
                    (all, c, Some(e))
                }
            });
        }
        let sheets: Vec<_> = done
            .iter()
            .zip(&self.picked)
            .map(|((program, computed, locked), &i)| cam::setup_sheet::Sheet { program, computed, model: self.bodies[i].0.as_deref(), locked: locked.clone() })
            .collect();
        Ok(cam::setup_sheet::html(&sheets))
    }

    /// Setup `index` with the geometry taken from the design and the stock it starts with.
    fn state_of(&self, index: usize) -> std::result::Result<CamState, String> {
        let prog = &self.programs[index];
        let su = &prog.setup;
        let mesh = self.bodies[index].0.clone();
        if su.model_body.is_some() && mesh.as_ref().is_none_or(|m| m.is_empty()) {
            return Err("Modell fehlt. Im Setup neu auswählen.".into());
        }
        let start = self.carried(index)?;
        if su.stock_spec.mode == cam::StockMode::FromPrevious && start.is_none() {
            return Err("Rohteil aus vorherigem Setup fehlt.".into());
        }
        Ok(CamState {
            program: prog.clone(), tools: self.tools.clone(), post: self.opts.clone(),
            model_print: mesh.as_deref().map(model_print_moved),
            model_print_abs: mesh.as_deref().map(model_print),
            model: mesh, start: StartStock(start.map(std::sync::Arc::new)),
            ..Default::default()
        })
    }

    /// 27: the paths of `st` (setup `index`) for all its parts.
    fn whole(&self, index: usize, st: &CamState, careful: bool) -> std::result::Result<(cam::NcProgram, cam::program::Computed), String> {
        let start = st.start.0.as_deref();
        let one = || one_stock(&st.program.setup, self.bodies[index].1.as_deref(), start, 0.4, 1_500_000);
        let (all, mut c) = cam::multi::lay_out(&st.program, &st.compute_with(careful)?, one, careful)?;
        few_moves(&c)?;
        c.sunk = start.map_or(0.0, cam::stocksim::ZMap::sunk);
        Ok((all, c))
    }

    /// Computes and checks setup `index` using the geometry taken from the design.
    /// Do not publish any file or preview until every check has succeeded.
    fn check_fresh(&self, index: usize) -> std::result::Result<cam::program::Computed, String> {
        let prog = &self.programs[index];
        let st = self.state_of(index)?;
        for op in prog.operations.iter().filter(|o| o.enabled) {
            if outdated(&st, op) || (op.keeps_picks() && op.model_print.is_some() && st.model_print.is_none()) {
                return Err(format!("{}: Modell geändert oder fehlt. Auswahl prüfen und bestätigen.",op.name));
            }
        }
        let whole = |careful: bool| self.whole(index, &st, careful);
        let check = |(all, c): &(cam::NcProgram, cam::program::Computed)| cam::preflight::check(all, c, &self.opts, self.check_stock(index, st.start.0.as_deref())?);
        let first = whole(false)?;
        match check(&first) {
            Ok(()) => Ok(first.1),
            // 25: ein Eilgang streift einen schmalen Rest: einmal mit mehr Abstand rechnen.
            Err(e) if cam::preflight::rapid_hit(&e) => {
                let again = whole(true).map_err(|_| e.clone())?;
                check(&again).map_err(|_| e)?;
                let mut c = again.1;
                c.warnings.push("Eilgänge zwischen schmalen Materialresten fahren höher als in der Bahnansicht (mehr Abstand). Der G-Code hier ist geprüft.".into());
                Ok(c)
            }
            Err(e) => Err(e),
        }
    }
}

fn post(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.post";
    // 17 Teil 3: `setups: "all"` – alle Setups mit Bearbeitungen in einer Datei (Fusion:
    // mehrere Setups zusammen ausgeben), dazwischen Halt zum Umspannen.
    let all = match str_(p, "setups") {
        None | Some("active") => false,
        Some("all") => true,
        Some(o) => return Err(bad(cmd, format!("`setups`: active oder all, nicht `{o}`"))),
    };
    // 27: nur der Rest ab einer Zeile.
    let resume = match p.get("resume") {
        None | Some(Value::Null) => None,
        Some(r) => Some(serde_json::from_value::<cam::resume::Resume>(r.clone()).map_err(|e| bad(cmd, format!("`resume`: {{line, file?, simulated?, back?}} – {e}")))?),
    };
    let job = post_job(s, all, resume).map_err(other)?;
    let done = job.run().map_err(other)?;
    let opts = &job.opts;
    if done.len() > 1 && (!opts.home_xy_at_end || done.iter().any(|c| c.program.machine != done[0].program.machine)) {
        return Err(other(
            "NC-Ausgabe gesperrt: Für mehrere Setups dieselbe Maschine und X/Y-Rückkehr aktivieren (Maschinenbibliothek öffnen und mit OK bestätigen gilt für alle Setups) oder einzeln ausgeben.",
        ));
    }
    let mut warnings = Vec::new();
    for c in &done {
        warnings.extend(c.computed.warnings.iter().map(|w| format!("{}: {w}", c.program.setup.name)));
    }
    let parts: Vec<_> = done.iter().map(|c| (&c.program, &c.computed)).collect();
    let files = cam::post::mach4::post_setups(&parts, opts);
    let path = str_(p, "path").map(str::trim).filter(|p| !p.is_empty());
    let mut written = Vec::new();
    match (path, files.as_slice()) {
        (Some(path), [one]) => {
            write(Some(path), &one.content)?;
            written.push(path.to_string());
        }
        (Some(path), many) => {
            // Publish a complete new set together. Never replace a general-purpose folder.
            let dir = std::path::Path::new(path).with_extension("NC");
            if solidcraft_io::vfs::exists(&dir.to_string_lossy()) {
                return Err(other(format!("{} existiert bereits. Neuen Dateinamen wählen.",dir.display())));
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let batch: Vec<_> = many.iter().map(|f| solidcraft_io::safe_zip::File {
                    path: f.name.clone(), bytes: f.content.as_bytes().to_vec()
                }).collect();
                solidcraft_io::safe_write::write_files_atomic(&dir,&batch,false).map_err(|e| other(format!("{}: {e}",dir.display())))?;
            }
            for f in many {
                let target = dir.join(&f.name).to_string_lossy().to_string();
                #[cfg(target_arch = "wasm32")]
                write(Some(&target), &f.content)?;
                written.push(target);
            }
        }
        (None, _) => {}
    }
    let list: Vec<Value> = files.iter().map(|f| json!({"name": f.name, "content": f.content, "lines": f.content.lines().count()})).collect();
    // 26: was an der Fräse stimmen muss, je Setup.
    let checklist: Vec<Value> = done
        .iter()
        .map(|Checked { program: prog, computed: c, resumed }| {
            let first = resumed.iter().map(|(_, advice)| advice.clone());
            let points: Vec<Value> = first.chain(cam::checklist::points(prog, c)).map(|p| json!({"title": p.title, "lines": p.lines, "attention": p.attention})).collect();
            json!({"setup": prog.setup.name, "points": points})
        })
        .collect();
    let mut out = json!({ "files": list, "written": written, "warnings": warnings, "checklist": checklist });
    if let Some((c, (at, _))) = done.iter().find_map(|c| c.resumed.as_ref().map(|r| (c, r)))
        && let Some(sec) = c.computed.sections.first()
    {
        out["resume"] = json!({"setup": c.program.setup.name, "name": sec.name, "tool": sec.tool.number, "tool_description": sec.tool.description, "line": at.line, "at": at.at});
    }
    Ok(out)
}

fn setup_sheet(s: &mut Session, p: &Value) -> Result<Value> {
    let html = post_job(s, true, None).and_then(|j| j.sheet()).map_err(other)?;
    write(str_(p, "path"), &html)?;
    Ok(json!({ "html": html, "path": str_(p, "path") }))
}

/// `cam.nc_program` (6b, Fusion SETUP → „NC-Programm“): Programmnummer, -name und -kommentar des
/// NC-Programms und welcher Post es schreibt. Ohne Schlüssel nur lesen.
fn nc_program(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.nc_program";
    let st = state(s);
    if let Some(n) = p.get("number") {
        st.program.number = n.as_u64().filter(|n| (1..=99_999).contains(n)).ok_or_else(|| bad(cmd, "`number`: 1 bis 99999"))? as u32;
    }
    if let Some(n) = str_(p, "program_name") {
        st.program.name = n.chars().take(80).collect();
    }
    if let Some(c) = str_(p, "comment") {
        st.program.comment = c.chars().take(200).collect();
    }
    Ok(json!({
        "number": st.program.number,
        "program_name": st.program.name,
        "comment": st.program.comment,
        "post": "Mach4",
        "extension": st.post.extension,
        "operations": st.program.operations.iter().filter(|o| o.enabled).count(),
    }))
}

/// `cam.post_library` (6b, Fusion VERWALTEN → Postbibliothek): die Posts, die Solid JAK kennt.
/// Heute nur Mach4.
fn post_library(s: &mut Session, _p: &Value) -> Result<Value> {
    let st = state(s);
    Ok(json!({ "posts": [{ "name": "Mach4", "extension": st.post.extension, "canned_cycles": st.post.canned_cycles }] }))
}

/// `cam.fixture_library` (9, VERWALTEN → Spannmittelbibliothek): die Spannmittel, die Solid JAK
/// kennt, mit ihren Maßen.
fn fixture_library(_s: &mut Session, _p: &Value) -> Result<Value> {
    let brought = cam::fixture::library().len();
    let list: Vec<Value> = super::vises::library()
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!({
                "key": v.key, "name": v.name, "own": i >= brought,
                "length": v.max[0] - v.min[0], "width": v.max[1] - v.min[1], "height": v.max[2] - v.min[2],
                "jaw_width": v.jaw_width, "jaw_height": v.jaw_height, "max_open": v.max_open,
            })
        })
        .collect();
    Ok(json!({ "fixtures": list }))
}

/// 27: `material`: a key of [`cam::Material`], null or "" for none; `None`: not given.
fn material(cmd: &str, p: &Value) -> Result<Option<Option<cam::Material>>> {
    match p.get("material") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(k)) if k.trim().is_empty() => Ok(Some(None)),
        Some(v) => v
            .as_str()
            .and_then(cam::Material::from_key)
            .map(|m| Some(Some(m)))
            .ok_or_else(|| bad(cmd, format!("`material`: {}", cam::Material::ALL.map(cam::Material::key).join(", ")))),
    }
}

/// 25: whether the sizes of a tool entered in the library make sense.
fn check_tool(t: &cam::Tool) -> std::result::Result<(), String> {
    use cam::ToolKind;
    let at_most = |v: f64, max: f64| v.is_finite() && (0.0..=max).contains(&v);
    for (what, v) in [("Schneidenlänge", t.flute_length), ("Länge unter Halter", t.stickout), ("Schaftdurchmesser", t.shank_diameter)] {
        if !(at_most(v, 1000.0) && v > 0.0) {
            return Err(format!("T{}: {what} muss größer als 0 sein (höchstens 1000 mm)", t.number));
        }
    }
    for (what, v) in [("Gesamtlänge", t.overall_length), ("Schulterlänge", t.shoulder_length)] {
        if !at_most(v, 1000.0) {
            return Err(format!("T{}: {what} darf nicht negativ sein (0 = unbekannt, höchstens 1000 mm)", t.number));
        }
    }
    if !at_most(t.corner_radius, t.diameter / 2.0 + 1e-6) {
        return Err(format!("T{}: Eckenradius muss zwischen 0 und dem halben Durchmesser liegen", t.number));
    }
    let pointed = t.kind.pointed() || t.kind == ToolKind::ThreadMill;
    if !at_most(t.tip_angle, 180.0) || (pointed && t.tip_angle <= 0.0) {
        return Err(format!("T{}: Spitzenwinkel muss zwischen 0 und 180 Grad liegen", t.number));
    }
    // 27: Gravierstichel: wie im Werkzeugfenster.
    if t.kind == ToolKind::Engraver && !(2.0..=170.0).contains(&t.tip_angle) {
        return Err(format!("T{}: Gesamtwinkel des Gravierstichels: 2 bis 170 Grad", t.number));
    }
    if !at_most(t.tip_width, t.diameter) {
        return Err(format!("T{}: Spitzenbreite muss zwischen 0 und dem Durchmesser liegen", t.number));
    }
    if t.flutes == 0 {
        return Err(format!("T{}: Anzahl der Schneiden muss mindestens 1 sein", t.number));
    }
    if t.length_offset == 0 {
        return Err(format!("T{}: Längenkorrektur H muss mindestens 1 sein (üblich: die Werkzeugnummer)", t.number));
    }
    Ok(())
}

/// `cam.tool_library`: lists the tools; `put` adds or replaces one, `remove` takes one out,
/// `import_fusion` reads a Fusion tool library (JSON) and adds its tools, `standard` restores
/// the starting library.
fn tool_library(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.tool_library";
    let st = state(s);
    let mut notes: Vec<String> = Vec::new();
    if bool_or(cmd, p, "standard", false)? {
        st.tools = cam::ToolLibrary::standard(st.program.machine.max_rpm);
    }
    if let Some(t) = p.get("put") {
        let tool: cam::Tool = serde_json::from_value(t.clone()).map_err(|e| bad(cmd, format!("`put`: {e}")))?;
        if !(tool.diameter.is_finite() && tool.diameter > 0.0 && tool.diameter <= 500.0) || tool.number == 0 || tool.number > 99_999 {
            return Err(bad(cmd, "Werkzeug: Nummer 1 bis 99999, Durchmesser größer als 0"));
        }
        if let Some(h) = &tool.holder_shape {
            h.check().map_err(|e| bad(cmd, e))?;
        }
        check_tool(&tool).map_err(|e| bad(cmd, e))?;
        st.tools.put(tool);
    }
    if let Some(n) = p.get("remove") {
        let n = n.as_u64().ok_or_else(|| bad(cmd, "`remove` ist die Werkzeugnummer"))?;
        st.tools.tools.retain(|t| u64::from(t.number) != n);
    }
    // Stufe B: Halterbibliothek.
    if let Some(h) = p.get("put_holder") {
        let h: cam::holder::Holder = serde_json::from_value(h.clone()).map_err(|e| bad(cmd, format!("`put_holder`: {e}")))?;
        let old = str_(p, "rename_holder").map(str::to_string);
        if let Some(old) = old.filter(|o| !o.trim().eq_ignore_ascii_case(h.name.trim())) {
            if st.tools.holder(&h.name).is_some() {
                return Err(bad(cmd, format!("Halter „{}“ gibt es schon", h.name.trim())));
            }
            st.tools.holders.retain(|o| !o.name.eq_ignore_ascii_case(old.trim()));
            for t in st.tools.tools.iter_mut().filter(|t| t.holder.trim().eq_ignore_ascii_case(old.trim())) {
                t.holder = h.name.trim().to_string();
            }
        }
        let n = st.tools.put_holder(h).map_err(|e| bad(cmd, e))?;
        if n > 0 {
            notes.push(format!("{n} Werkzeuge mit diesem Halter angepasst"));
        }
    }
    if let Some(name) = str_(p, "remove_holder") {
        let before = st.tools.holders.len();
        st.tools.holders.retain(|h| !h.name.eq_ignore_ascii_case(name.trim()));
        if st.tools.holders.len() == before {
            return Err(bad(cmd, format!("Halter „{name}“ gibt es nicht")));
        }
    }
    if let Some(name) = str_(p, "assign_holder") {
        if st.tools.holder(name).is_none() {
            return Err(bad(cmd, format!("Halter „{name}“ gibt es nicht")));
        }
        let n = st.tools.assign_holder(name);
        notes.push(format!("Halter „{}“ an {n} Werkzeuge vergeben (alle, deren Schaft er spannen kann)", name.trim()));
    }
    if let Some(path) = str_(p, "import_fusion") {
        let text = solidcraft_io::vfs::read_to_string(path, MAX_FILE_BYTES).map_err(|e| other(format!("{path}: {e}")))?;
        let imported = cam::fusion_import::import(&text, "Fusion").map_err(other)?;
        for t in imported.library.tools {
            st.tools.put(t);
        }
        notes = imported.notes;
    }
    let tools: Vec<Value> = st
        .tools
        .tools
        .iter()
        .map(|t| json!({"number": t.number, "kind": t.kind.label(), "description": t.description, "diameter": t.diameter, "tool": t}))
        .collect();
    let holders: Vec<Value> = st
        .tools
        .holders
        .iter()
        .map(|h| json!({"name": h.name, "gauge_length": h.gauge_length(), "max_diameter": h.max_diameter(), "holder": h, "tools": st.tools.tools.iter().filter(|t| t.holder.trim().eq_ignore_ascii_case(h.name.trim())).count()}))
        .collect();
    Ok(json!({ "name": st.tools.name, "tools": tools, "holders": holders, "notes": notes }))
}

/// `cam.machine_library`: shows the machine; given keys change it.
fn machine_library(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.machine_library";
    let st = state(s);
    // 25: erst alles prüfen, dann übernehmen: ein Fehler lässt die Maschine, wie sie war.
    let mut machine = st.program.machine.clone();
    // 31: die Maschine dieses Rechners, die JAK Fräse oder eine eigene.
    if p.get("take_own").and_then(Value::as_bool) == Some(true) {
        machine = super::own_machine::get().ok_or_else(|| bad(cmd, "Auf diesem Rechner ist noch keine Maschine eingetragen"))?;
    }
    match str_(p, "kind") {
        None => {}
        // Wer schon die JAK Fräse hat, behält seine Zahlen.
        Some("jak") if machine.frame.is_none() => {}
        Some("jak") => machine = cam::Machine::jak_mill(),
        // Von der JAK Fräse gewechselt: ihre Geschwindigkeiten gehören nicht zur eigenen.
        Some("own") if machine.frame.is_none() => {
            machine = cam::Machine { description: String::new(), rapid_axes: None, max_plunge: None, accel: None, ..machine };
            machine.frame.get_or_insert(cam::machine::Frame { table: [0.0; 2], spindle: [0.0; 3], head: 0.0 });
        }
        Some("own") => {}
        Some(o) => return Err(bad(cmd, format!("kind `{o}`: jak oder own"))),
    }
    let m = &mut machine;
    if let Some(name) = p.get("name") {
        let name: String = name.as_str().unwrap_or_default().trim().chars().take(80).collect();
        if name.is_empty() {
            return Err(bad(cmd, "Wie heißt die Maschine? Bitte einen Namen eintragen"));
        }
        m.name = name;
    }
    let numbers = |k: &str, n: usize| -> Result<Option<Vec<f64>>> {
        let Some(v) = p.get(k) else { return Ok(None) };
        let a: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        if a.len() == n && v.as_array().is_some_and(|a| a.len() == n) { Ok(Some(a)) } else { Err(bad(cmd, format!("`{k}`: {n} Zahlen"))) }
    };
    let (table, spindle, head) = (numbers("table", 2)?, numbers("spindle", 3)?, num(cmd, p, "head")?);
    if let Some(f) = &mut m.frame {
        if let Some(t) = table {
            f.table = [t[0], t[1]];
        }
        if let Some(t) = spindle {
            f.spindle = [t[0], t[1], t[2]];
        }
        if let Some(h) = head {
            f.head = h;
        }
        f.check().map_err(|e| bad(cmd, e))?;
    } else if table.is_some() || spindle.is_some() || head.is_some() {
        return Err(bad(cmd, "Tisch und Spindel der JAK Fräse sind gezeichnet und fest. Für andere Maße `kind`: own"));
    }
    for (k, slot) in [("max_rpm", &mut m.max_rpm), ("min_rpm", &mut m.min_rpm), ("max_feed", &mut m.max_feed), ("rapid", &mut m.rapid)] {
        if let Some(v) = num(cmd, p, k)? {
            if v <= 0.0 {
                return Err(bad(cmd, format!("`{k}` muss größer als 0 sein")));
            }
            *slot = v;
        }
    }
    for (k, t) in [("x", &mut m.x), ("y", &mut m.y), ("z", &mut m.z)] {
        if let Some(v) = p.get(k) {
            let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(|| bad(cmd, format!("`{k}` ist [min, max]")))?;
            let (lo, hi) = (a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_f64));
            match (lo, hi) {
                (Some(lo), Some(hi)) if lo.is_finite() && hi.is_finite() && lo < hi => *t = cam::machine::Travel { min: lo, max: hi },
                _ => return Err(bad(cmd, format!("`{k}`: min muss kleiner als max sein"))),
            }
        }
    }
    // 9.4: Eilgang je Achse [x, y, z] (null = alle mit `rapid`), max. Eintauchvorschub (null = keine Grenze).
    match p.get("rapid_axes") {
        None => {}
        Some(Value::Null) => m.rapid_axes = None,
        Some(v) => {
            let a: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            match a.as_slice() {
                [x, y, z] if [x, y, z].iter().all(|v| v.is_finite() && **v > 0.0) => m.rapid_axes = Some([*x, *y, *z]),
                _ => return Err(bad(cmd, "`rapid_axes` ist [x, y, z] in mm/min, alle größer als 0")),
            }
        }
    }
    // A4: Beschleunigung je Achse [x, y, z] mm/s² (null = Zeit ohne Beschleunigung).
    match p.get("accel") {
        None => {}
        Some(Value::Null) => m.accel = None,
        Some(v) => {
            let a: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            match a.as_slice() {
                [x, y, z] if [x, y, z].iter().all(|v| v.is_finite() && **v > 0.0) => m.accel = Some([*x, *y, *z]),
                _ => return Err(bad(cmd, "`accel` ist [x, y, z] in mm/s², alle größer als 0")),
            }
        }
    }
    match p.get("max_plunge") {
        None => {}
        Some(Value::Null) => m.max_plunge = None,
        Some(v) => match v.as_f64() {
            Some(f) if f.is_finite() && f > 0.0 => m.max_plunge = Some(f),
            _ => return Err(bad(cmd, "`max_plunge` muss größer als 0 sein (null = keine Grenze)")),
        },
    }
    if let Some(mode) = str_(p, "tool_change") {
        m.tool_change = match mode {
            "manual" => cam::ToolChangeMode::ManualStop,
            "automatic" => cam::ToolChangeMode::Automatic,
            "separate_files" => cam::ToolChangeMode::SeparateFiles,
            o => return Err(bad(cmd, format!("tool_change `{o}`: manual, automatic oder separate_files"))),
        };
    }
    if m.min_rpm > m.max_rpm {
        return Err(bad(cmd, "min_rpm liegt über max_rpm"));
    }
    let mut post = None;
    if let Some(Value::Object(o)) = p.get("post") {
        let mut merged: Map<String, Value> = match serde_json::to_value(&st.post) {
            Ok(Value::Object(m)) => m,
            _ => Map::new(),
        };
        merged.extend(o.clone());
        post = Some(serde_json::from_value(Value::Object(merged)).map_err(|e| bad(cmd, format!("`post`: {e}")))?);
    }
    if let Some(post) = post {
        st.post = post;
    }
    // 31: für jedes neue Teil merken. Erst danach übernehmen: geht es nicht, bleibt alles, wie es war.
    if p.get("keep").and_then(Value::as_bool) == Some(true) {
        super::own_machine::put(&machine).map_err(other)?;
    }
    // Es gibt eine Maschine: die Änderung gilt für alle Setups (sonst sperrt „Alle Setups“).
    if p.as_object().is_some_and(|o| o.keys().any(|k| k != "post")) {
        for prog in &mut st.setups {
            prog.machine = machine.clone();
        }
        st.program.machine = machine;
    }
    Ok(json!({ "machine": st.program.machine, "post": st.post, "notes": st.program.machine.doubts() }))
}

/// 14: all setups (Fusion's browser: Setup1, Setup2 …), each with its NC program.
fn setups(s: &mut Session, _p: &Value) -> Result<Value> {
    let st = state(s);
    let list: Vec<Value> = st
        .all()
        .iter()
        .enumerate()
        .map(|(i, p)| {
            json!({
                "index": i, "name": p.setup.name, "number": p.number, "operations": p.operations.len(),
                "active": i == st.active, "orientation": p.setup.orientation.key(), "orientation_label": p.setup.orientation.label(), "stock_mode": p.setup.stock_spec.mode.key(),
            })
        })
        .collect();
    Ok(json!({ "setups": list, "active": st.active }))
}

/// 14: a new setup after the last one – for the second clamping: same model, Nullpunkt and
/// Spannmittel as the one before, turned over round X, the stock from the setup before.
fn setup_new(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.setup_new";
    let mut next = state(s).clone();
    let all = next.all();
    if all.len() >= 20 {
        return Err(bad(cmd, "Höchstens 20 Setups"));
    }
    let last = all.last().cloned().unwrap_or_else(|| CamState::default().program);
    let n = all.len() + 1;
    let mut prog = last.clone();
    prog.operations.clear();
    prog.number = all.iter().map(|q| q.number).max().unwrap_or(1000) + 1;
    prog.setup.name = str_(p, "name").map(str::trim).filter(|n| !n.is_empty()).map(|n| n.chars().take(80).collect()).unwrap_or_else(|| format!("Setup{n}"));
    prog.setup.orientation = match str_(p, "orientation") {
        Some(o) => cam::Orientation::from_key(o).ok_or_else(|| bad(cmd, "`orientation`: normal, flip_x, flip_y oder <Seite>_<Grad>, Seite top|bottom|front|back|left|right, Grad 0|90|180|270 (z. B. front_90)"))?,
        None => cam::Orientation::FLIP_X,
    };
    prog.setup.stock_spec = cam::StockSpec { mode: cam::StockMode::FromPrevious, ..last.setup.stock_spec.clone() };
    let mut setups = all;
    setups.push(prog);
    next.setups = setups;
    let i = next.setups.len() - 1;
    next.activate(i).map_err(|e| bad(cmd, e))?;
    if let Some(body) = next.program.setup.model_body.clone() {
        let model = model_extent(s, &body)?;
        let prev = next.previous_setup().cloned();
        place_setup(s, cmd, &mut next.program.setup, &model, prev.as_ref())?;
    } else {
        // Ohne Modell: Rohteil wie davor (Quader), Nullpunkt links vorne oben.
        next.program.setup.stock_spec.mode = cam::StockMode::FixedBox;
    }
    let st = state(s);
    *st = next;
    Ok(json!({ "index": st.active, "name": st.program.setup.name, "number": st.program.number, "setup": st.program.setup }))
}

/// 14: work on another setup (its operations, NC program and simulation). A stock „Aus
/// vorherigem Setup“ is placed again, in case the setup before changed.
fn setup_activate(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.setup_activate";
    let i = p.get("index").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "`index`: Nummer des Setups ab 0"))? as usize;
    let mut next = state(s).clone();
    next.activate(i).map_err(|e| bad(cmd, e))?;
    if next.program.setup.stock_spec.mode == cam::StockMode::FromPrevious
        && let Some(body) = next.program.setup.model_body.clone()
    {
        let model = model_extent(s, &body)?;
        let prev = next.previous_setup().cloned();
        let d = place_setup(s, cmd, &mut next.program.setup, &model, prev.as_ref())?;
        next.program.shift_work(d);
    }
    let st = state(s);
    *st = next;
    Ok(json!({ "index": st.active, "name": st.program.setup.name, "number": st.program.number }))
}

/// 14: remove a setup with its operations (at least one stays).
fn setup_delete(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.setup_delete";
    let i = p.get("index").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "`index`: Nummer des Setups ab 0"))? as usize;
    let mut next = state(s).clone();
    let mut all = next.all();
    if i >= all.len() {
        return Err(bad(cmd, format!("Setup {} gibt es nicht", i + 1)));
    }
    if all.len() == 1 {
        return Err(bad(cmd, "Das letzte Setup bleibt stehen (mit „reset“ neu anfangen)."));
    }
    all.remove(i);
    if let Some(first) = all.first_mut()
        && first.setup.stock_spec.mode == cam::StockMode::FromPrevious
    {
        first.setup.stock_spec.mode = cam::StockMode::RelativeBox;
    }
    let keep = if next.active > i { next.active - 1 } else { next.active.min(all.len() - 1) };
    next.setups = all;
    next.active = usize::MAX;
    next.activate(keep).map_err(|e| bad(cmd, e))?;
    let st = state(s);
    *st = next;
    Ok(json!({ "setups": st.setups.len(), "active": st.active }))
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.save";
    let path = str_(p, "path").map(str::trim).filter(|p| !p.is_empty()).ok_or_else(|| bad(cmd, "`path` fehlt"))?;
    let st = state(s);
    if !st.setups.is_empty() {
        st.setups = st.all();
    }
    let text = serde_json::to_string_pretty(&*st).map_err(|e| other(e.to_string()))?;
    write(Some(path), &text)?;
    Ok(json!({ "path": path }))
}

fn validate_file(st: &CamState) -> std::result::Result<(), String> {
    if st.active >= st.setups.len().max(1) {
        return Err("Ungültige Nummer des aktiven Setups.".into());
    }
    for prog in std::iter::once(&st.program).chain(&st.setups) {
        if prog.operations.len() > MAX_OPERATIONS {
            return Err(format!("Höchstens {MAX_OPERATIONS} Bearbeitungen"));
        }
        let size = prog.setup.stock.size();
        if !size.iter().all(|d| d.is_finite() && *d > 0. && *d <= MAX_MM) {
            return Err(format!("{}: Ungültige Rohteilabmessungen.", prog.setup.name));
        }
    }
    Ok(())
}

fn open(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "cam.open";
    let text = match (str_(p, "text"), str_(p, "path")) {
        (Some(t), _) => t.to_string(),
        (None, Some(path)) => solidcraft_io::vfs::read_to_string(path, MAX_FILE_BYTES).map_err(|e| other(format!("{path}: {e}")))?,
        _ => return Err(bad(cmd, "`path` oder `text` fehlt")),
    };
    let st: CamState = serde_json::from_str(&text).map_err(|e| bad(cmd, format!("Keine Solid-JAK-CAM-Datei: {e}")))?;
    validate_file(&st).map_err(|e| bad(cmd, e))?;
    let n = st.program.operations.len();
    s.cam = Some(Box::new(st));
    // 14: erst das Modell (3D-Bearbeitungen brauchen es), dann rechnen.
    refresh_model(s);
    let warnings = s.cam.as_ref().map(|c| c.compute().map(|c| c.warnings).unwrap_or_else(|e| if e == wait::PENDING { Vec::new() } else { vec![e] })).unwrap_or_default();
    Ok(json!({ "operations": n, "warnings": warnings }))
}

const OP_PARAMS: &str = "tool: T number; name?; preset? (Stahl|Aluminium); spindle_rpm?, feed?, plunge_feed?, ramp_feed?; adapt_feed?: bool (default true: faster in proven air; adaptive roughing also by measured load); only_rest?: bool (2D pocket, adaptive 2D/3D, 3D pocket: mill only where the operations before it left material – for a smaller tool after a big one); coolant?: off|flood|mist; \
material?: steel|stainless|aluminium|brass|copper|plastic|wood (what the part is made of, for all setups); \
replace?: index of the operation to replace; top?: Z of the material top (default stock top); \
heights?: {clearance, retract, top, bottom: {from: retract|top|stock_top|stock_bottom|model_top|model_bottom|contour|origin, offset}, contour_z?} \
(Fusion tab Höhen, replaces top/depth); shapes?: [shape, …] several chains (pocket, contour, chamfer); \
linking?: true (Solid JAK standard) or {retract: full|minimum|shortest, rapid_retract?, safe_distance?, keep_down?, stay_down?, \
lead_in?: {on, radius, sweep, linear, perpendicular, vertical}, same_out?, lead_out?, ramp?: auto|profile|plunge, ramp_clearance?} \
(Fusion tab Verbindung; leads: 2D contour, 2D pocket, 2D chamfer and – as arcs at every wave – adaptive 2D/3D; ramp type: 2D contour and 2D pocket); limits?: {mode: none|box|silhouette|selection, \
containment: inside|center|outside, offset?, shapes?, slope?: [from, to] deg, avoid?: [face numbers], avoid_gap?} (3D only)";

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("cam.setup", "CAM Setup", setup)
        .at("MANUFACTURE", "SETUP")
        .icon("cam_setup")
        .noundo()
        .params("material?: steel|stainless|aluminium|brass|copper|plastic|wood|null (all setups); body?: model body (Fusion „Modell“); stock?: {mode: fixed_box|relative_box|fixed_cylinder|relative_cylinder|fixed_tube|relative_tube|from_previous|from_solid, solid?: body name for from_solid (17 Teil 4, the body is the stock: its box for the operations, its shape in the simulation), offset_mode?: none|sides_top_bottom|all, side?, top?, bottom?, sides?: [-x, +x, -y, +y, -z, +z] (offset_mode all), round_up?, size?: [x,y,z], diameter?, length?, inner_diameter?, above_model?}; origin?: {mode: model_origin|stock_box_point|model_box_point, point?: [0..2, 0..2, 0..2]}; size?: [x, y, z] stock mm without model (origin top-left-front, Z0 = stock top); name?; wcs?: 54…59 or wcs_call?: 0…6 (Fusion WKS-Aufruf); multiple_wcs?; fixture?: {vise: wabeco_40592, x?: mm table left edge → vise left edge (null = middle), y?: mm table front edge → vise front edge, blocks?: distance blocks under the stock, floor between the jaws → stock bottom (null = top flush with the jaws), overhang?: stock top above the jaws (older way), shift_x?, count?: 1–4 vises in a line along X, gap?: mm between them (100), moved?: [[x, y], …] each further vise moved by hand} or null; clearance?, retract?: Z; parts?: {nx, ny: how many equal parts along X and Y, dx, dy: mm from part to part (at least the stock's size, exactly that: all from one plate), order?: by_tool|by_part, own_vise?: every part in its own vise} or null; number?, program_name?, comment?; reset?: start over"),
    CommandSpec::new("cam.setups", "CAM Setups", setups).icon("cam_setup").read_only().noundo().params("→ setups: [{index, name, number, operations, active, orientation, stock_mode}], active"),
    CommandSpec::new("cam.setup_new", "New CAM Setup", setup_new).icon("cam_setup").noundo().params("name?; orientation?: normal|flip_x|flip_y|<side>_<deg> (side top|bottom|front|back|left|right, deg 0|90|180|270; default flip_x) – new setup after the last: same model, origin and vise, stock from the setup before; becomes active"),
    CommandSpec::new("cam.setup_activate", "Activate CAM Setup", setup_activate).icon("cam_setup").noundo().params("index (from 0)"),
    CommandSpec::new("cam.setup_delete", "Delete CAM Setup", setup_delete).icon("cam_setup").noundo().params("index (from 0); the last setup stays"),
    CommandSpec::new("cam.nc_program", "NC Program", nc_program)
        .at("MANUFACTURE", "SETUP")
        .icon("cam_nc_program")
        .noundo()
        .params("number?: 1…99999; program_name?; comment? → number, program_name, comment, post, extension, operations"),
    CommandSpec::new("cam.adaptive3d", "Adaptive 3D Clearing", |s, p| rough3d(s, p, true))
        .at("MANUFACTURE", "3D")
        .icon("cam_adaptive3d")
        .noundo()
        .params("29: deep levels first (stepdown), then small steps back up the slopes (fine_stepdown?, mm). 3D roughing round the setup's model: stepdown?, stepover? (mm), stock_radial?, stock_axial?, tolerance?, ramp_angle?, climb?, top?, bottom? (Z); plus the common keys (heights)"),
    CommandSpec::new("cam.pocket3d", "3D Pocket Clearing", |s, p| rough3d(s, p, false))
        .at("MANUFACTURE", "3D")
        .icon("cam_pocket3d")
        .noundo()
        .params("as cam.adaptive3d, offset passes with a larger stepover"),
    CommandSpec::new("cam.flat", "Flat", |s, p| flat_like(s, p, false))
        .at("MANUFACTURE", "3D")
        .icon("cam_flat")
        .noundo()
        .params("the model's flat floors: stepover? (mm), stock_radial?, stock_axial?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.parallel", "Parallel", parallel3d)
        .at("MANUFACTURE", "3D")
        .icon("cam_parallel")
        .noundo()
        .params("lines over the model: stepover? (mm), angle? (deg), both_ways? (true), silhouette? (false: stock box), skip_flat? (true: leave level faces to Flach), stock_to_leave?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.contour3d", "3D Contour", |s, p| surface3d(s, p, cam::program::SurfacePattern::Contour))
        .at("MANUFACTURE", "3D")
        .icon("cam_contour3d")
        .noundo()
        .params("Z levels along the model's steep walls: stepover? (mm between levels), min_slope? (deg, 0: all walls), stock_to_leave?, tolerance?, climb?; plus the common keys"),
    CommandSpec::new("cam.spiral", "Spiral", |s, p| surface3d(s, p, cam::program::SurfacePattern::Spiral))
        .at("MANUFACTURE", "3D")
        .icon("cam_spiral")
        .noundo()
        .params("a spiral over the model: stepover? (mm per turn), center? [x, y] (model middle), radius?, stock_to_leave?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.radial", "Radial", |s, p| surface3d(s, p, cam::program::SurfacePattern::Radial))
        .at("MANUFACTURE", "3D")
        .icon("cam_radial")
        .noundo()
        .params("spokes over the model: stepover? (mm between spokes at the outer end), center? [x, y], radius?, stock_to_leave?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.face", "Face Milling", face).at("MANUFACTURE", "2D").icon("cam_face").noundo().params(
        "depth: material to take off, mm; stepdown?, stepover? (fraction of D), overrun? mm; plus the common keys (tool, name, preset, feeds, replace, top)",
    ),
    CommandSpec::new("cam.pocket", "2D Pocket", pocket)
        .at("MANUFACTURE", "2D")
        .icon("cam_pocket")
        .noundo()
        .params("shape: {type: circle|rect|slot|polygon, …}; depth; stepdown?, stepover?, stock_to_leave?, ramp_angle? (2°), open_sides? (19: sides without a wall next to them are cleared beyond the edge; needs the setup model); plus the common keys"),
    CommandSpec::new("cam.adaptive2d", "Adaptive 2D Clearing", adaptive2d)
        .at("MANUFACTURE", "2D")
        .icon("cam_adaptive2d")
        .noundo()
        .params("shapes (all together: a chain inside another is an island); depth; stepdown?, stepover? (mm, optimal load), stock_to_leave?, ramp_angle?, climb?, stock_contours? (clear the stock outside the chains), tolerance?, open_sides? (19: sides without a wall next to them are cleared beyond the edge; needs the setup model); plus the common keys"),
    CommandSpec::new("cam.contour", "2D Contour", contour)
        .at("MANUFACTURE", "2D")
        .icon("cam_contour")
        .noundo()
        .params("shape; side?: outside|inside|on; tabs?: {width, height, spacing, shape: rectangular|triangular}; depth; stepdown?, stock_to_leave?, ramp_angle?, climb? (true); plus the common keys"),
    CommandSpec::new("cam.slot", "Slot Milling", slot)
        .at("MANUFACTURE", "2D")
        .icon("cam_slot")
        .noundo()
        .params("a, b: [x, y] tool centre; depth; stepdown?, ramp_angle?; plus the common keys"),
    CommandSpec::new("cam.bore", "Bore Milling", bore)
        .at("MANUFACTURE", "2D")
        .icon("cam_bore")
        .noundo()
        .params("holes: [[x, y], …]; diameter; depth; pitch?, stock_to_leave?; plus the common keys"),
    CommandSpec::new("cam.circular", "Circular", circular)
        .at("MANUFACTURE", "2D")
        .icon("cam_bore")
        .noundo()
        .params("holes: [[x, y], …] centres; diameter; boss? (false: hole inside, true: boss outside); outer?: stock Ø around a boss; depth; stepdown?, stepover?, stock_to_leave?, ramp_angle?, climb? (true); plus the common keys"),
    CommandSpec::new("cam.thread", "Thread", thread)
        .at("MANUFACTURE", "2D")
        .icon("cam_bore")
        .noundo()
        .params("holes: [[x, y], …]; diameter: nominal (M10 → 10); pitch; internal? (true); right_hand? (true); depth: thread length; passes? (1); needs a thread mill; plus the common keys"),
    CommandSpec::new("cam.engrave", "Engrave", engrave)
        .at("MANUFACTURE", "2D")
        .icon("cam_chamfer")
        .noundo()
        .params("shape; depth: engraving depth; stepdown?, ramp_angle?, climb?; chamfer mill/countersink or small end mill; plus the common keys"),
    CommandSpec::new("cam.chamfer", "2D Chamfer", chamfer)
        .at("MANUFACTURE", "2D")
        .icon("cam_chamfer")
        .noundo()
        .params("shape; side?: outside|inside; width: chamfer width mm; tip_offset? (0.5); ramp_angle?, climb?; plus the common keys"),
    CommandSpec::new("cam.deburr", "Deburr", deburr)
        .at("MANUFACTURE", "3D")
        .icon("cam_chamfer")
        .noundo()
        .params("17 Teil 4, Entgraten (Fusion Deburr, 3 axes): a small chamfer along sharp outside edges of the model in space with a chamfer mill: edges?: [[[x,y,z], …], …] picked edges in work coordinates, or all?: true (every sharp edge the tool reaches from above); width? (0.3 mm, flat), tip_offset? (0.5), min_angle? (30°, smallest kink between the faces), climb?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.hole_recognition", "Hole Recognition", hole_recognition)
        .at("MANUFACTURE", "DRILLING")
        .icon("cam_drill")
        .noundo()
        .params("17 Teil 4: finds the model's vertical holes and makes drilling operations per diameter and depth – runs in the window (BOHREN ▾ → Bohrungserkennung), it needs the model's edges and the drilling dialog's defaults"),
    CommandSpec::new("cam.drill", "Drilling", drill)
        .at("MANUFACTURE", "DRILLING")
        .icon("cam_drill")
        .noundo()
        .params("holes: [[x, y], …]; depth; cycle?: simple|chip_break|deep; peck?, chip_back?, tip_through?, breakthrough? (mm, with tip_through), optimize_order?; plus the common keys"),
    CommandSpec::new("cam.operations", "CAM Operations", operations).icon("cam_setup").read_only().noundo().params("→ operations: [{index, name, kind, tool, enabled, operation}]"),
    CommandSpec::new("cam.operation", "Change CAM Operation", operation).icon("cam_setup").noundo().params("index; action: remove|enable|disable|up|down|checked (17: the picks are right for the model as it is now)|duplicate|rename (name)|to_setup (setup: index)|paste (operation: a copied operation, after index?)|move (to: index, 17 Teil 4: takes that place and its folder)|folder (folder: name or null)|tool (tool: T number, 22: replace the tool, all values and path edits stay); indices: [..] instead of index for remove|enable|disable|folder"),
    CommandSpec::new("cam.simulate", "Simulate Toolpaths", simulate)
        .at("MANUFACTURE", "ACTIONS")
        .icon("cam_simulate")
        .noundo()
        .params("→ sections [{name, kind, tool, spindle_rpm, moves, min_z, cut_mm, rapid_mm, seconds}], warnings, time"),
    CommandSpec::new("cam.post", "Post Process", post)
        .at("MANUFACTURE", "ACTIONS")
        .icon("cam_post")
        .noundo()
        .params("path?: the .tap file to write (one file per tool: next to it); setups?: active|all (all setups in one file, M0 to re-clamp between); resume?: {line: N number in the file, file?: index, simulated?: true for the simulation's lines, back?: mm} (27, after a broken cutter: only the rest from there) → files [{name, content, lines}], written, warnings"),
    CommandSpec::new("cam.path_edit", "Edit Toolpath", path_edit)
        .at("MANUFACTURE", "ACTIONS")
        .icon("cam_contour")
        .noundo()
        .params("{index, edits: [{kind: delete|entry|reverse, at: [x, y, z] (a point on the toolpath, work coordinates)} | {kind: trim, shape, keep: inside|outside} | {kind: piece, from: [x, y, z], to: [x, y, z]} (22: cut the piece between two points out of one pass)]} – 17 Teil 4: Fusions Manufacturing Extension „Werkzeugweg bearbeiten“: the whole list for that operation ([] takes all away), applied after every computation in order; a pass is the path between two rapids (2D and 3D roughing: every level too)"),
    CommandSpec::new("cam.setup_sheet", "Setup Sheet", setup_sheet)
        .at("MANUFACTURE", "ACTIONS")
        .icon("cam_setup_sheet")
        .noundo()
        .params("path?: the .html file to write → html"),
    CommandSpec::new("cam.tool_library", "Tool Library", tool_library)
        .at("MANUFACTURE", "MANAGE")
        .icon("cam_tool_library")
        .noundo()
        .params("put?: a tool (as listed); remove?: T number; put_holder?: a holder {name, segments:[{height, lower_diameter, upper_diameter}] from the tool side up, …} (tools using it are updated); rename_holder?: its old name; remove_holder?: name; assign_holder?: name (to every tool it can clamp); import_fusion?: path of a Fusion tool library (JSON); standard?: true restores the starting library → tools, holders"),
    CommandSpec::new("cam.machine_library", "Machine Library", machine_library)
        .at("MANUFACTURE", "MANAGE")
        .icon("cam_machine_library")
        .noundo()
        .params("kind?: jak (the drawn JAK mill) | own; name?; for own: table?: [x, y] mm, spindle?: [mm from the table's left edge, from its front edge, nose above the table] with every axis at machine zero, head?: width of the spindle head (0: unknown); keep?: true remembers the machine for every new design on this computer; take_own?: true uses the remembered one; max_rpm?, min_rpm?, max_feed?, rapid?; rapid_axes?: [x, y, z] mm/min or null; accel?: [x, y, z] mm/s² or null; max_plunge? or null; x?, y?, z?: travel [min, max] in machine coordinates; tool_change?: manual|automatic|separate_files; post?: {…} → machine, post, notes"),
    CommandSpec::new("cam.post_library", "Post Library", post_library)
        .at("MANUFACTURE", "MANAGE")
        .icon("cam_post_library")
        .noundo()
        .read_only()
        .params("→ posts [{name, extension, canned_cycles}]"),
    CommandSpec::new("cam.fixture_library", "Fixture Library", fixture_library)
        .at("MANUFACTURE", "MANAGE")
        .icon("cam_fixture_library")
        .noundo()
        .read_only()
        .params("→ fixtures [{key, name, length, width, height, jaw_width, jaw_height, max_open}]"),
    CommandSpec::new("cam.template_library", "Template Library", template_library)
        .at("MANUFACTURE", "MANAGE")
        .icon("cam_template_library")
        .noundo()
        .params("{} list | {action: save, name, ops: [indices], comment?, overwrite?, unique?} | {action: delete, name} – 17 Teil 4: templates (one JSON file each) in the Solid JAK data folder"),
    CommandSpec::new("cam.template_insert", "Insert Template", template_insert)
        .icon("cam_template_library")
        .noundo()
        .params("{name} – 17 Teil 4: the template's operations at the end of the active setup, with their tools; picks on the model marked to check"),
    // 9.3: Fusions Menüeinträge, die noch fehlen – ausgegraut „kommt noch“.
    CommandSpec::new("cam.folder", "New Folder", folder)
        .at("MANUFACTURE", "SETUP")
        .icon("cam_setup")
        .noundo()
        .params("{index, name?} new folder holding that operation | {action: rename|enable|disable|dissolve, folder, name?} – 17 Teil 4: Fusions Ordner (browser only; cam.operation {action: folder, folder} moves one in or out)"),
    CommandSpec::new("cam.pattern", "New Pattern", pattern)
        .at("MANUFACTURE", "SETUP")
        .icon("cam_setup")
        .noundo()
        .params("{ops: [names or indices], kind: linear|circular|mirror, dx?, dy?, count_x?, count_y? (linear, counts with the original), center? [x, y], count?, angle? (circular, default 360), across? x|y, at (mirror line X = at or Y = at), order?: instance|operation|tool, name?, replace? (index of a pattern)} – 17 Teil 4: Fusions Muster; copies follow the patterned operations"),
    CommandSpec::new("cam.manual_nc", "Manual NC", manual_nc)
        .at("MANUFACTURE", "SETUP")
        .icon("cam_nc_program")
        .noundo()
        .params("{kind: stop|optional_stop|comment|dwell|pass_through, text?, seconds? (dwell, > 0 … 3600), name?, after? (insert behind operation index), replace? (index)} – 17 Teil 4: Fusions Manuelle NC, no tool; G-code at its place between the operations"),
    CommandSpec::new("cam.probe_wcs", "Probe WCS", probe_wcs)
        .at("MANUFACTURE", "SETUP")
        .icon("cam_probe")
        .noundo()
        .params("a Mach4 macro (m1031.mcs) that measures the work zero of the active setup; changes nothing in the program: what?: plate|corner|hole, corner?: front_left|front_right|back_left|back_right, x?, y?, z? (where the measured spot is in work coordinates; default stock corner/top), ball? (mm), plate? (mm), search? (2–50 mm), feed?, slow?, path? → name, content, before"),
    CommandSpec::new("cam.trace", "Trace", |s, p| guided(s, p, cam::program::GuidedPattern::Trace))
        .at("MANUFACTURE", "2D")
        .icon("cam_trace")
        .noundo()
        .params("Projektion (Fusion Trace): the tool tip follows edges in space: edges: [[[x,y,z], …], …] picked edges in work coordinates (touching ones are joined); axial_offset? (mm, negative: into the part), stepdown?, both_ways?, climb? (closed), tolerance?; plus the common keys"),
    CommandSpec::new("cam.scallop", "Scallop", |s, p| surface3d(s, p, cam::program::SurfacePattern::Scallop))
        .at("MANUFACTURE", "3D")
        .icon("cam_contour3d")
        .noundo()
        .params("HSC-Kontur: rings the same distance apart measured over the surface, from the edge of the stock box inwards: stepover? (mm), stock_to_leave?, tolerance?, climb?; plus the common keys"),
    CommandSpec::new("cam.steep_shallow", "Steep and Shallow", |s, p| surface3d(s, p, cam::program::SurfacePattern::SteepShallow))
        .at("MANUFACTURE", "3D")
        .icon("cam_contour3d")
        .noundo()
        .params("17 Teil 4, Steil & Flach: steep areas (from min_slope?, default 45°) by Z levels like 3D-Kontur, shallow ones by HSC-Kontur rings or parallel lines, 3° overlap: stepover? (mm, shallow), steep_stepdown? (mm, Z; default = stepover), shallow?: scallop|parallel, avoid_flat?, min_slope?, stock_to_leave?, tolerance?, climb?; plus the common keys"),
    CommandSpec::new("cam.corner", "Corner", |s, p| surface3d(s, p, cam::program::SurfacePattern::Corner))
        .at("MANUFACTURE", "3D")
        .icon("cam_contour3d")
        .noundo()
        .params("17 Teil 4, Ecken (Fusion Corner): finishes only where the reference tool left material (inside corners, fillets, narrow spots), steep there by Z levels, shallow by scallop rings or parallel lines: ref_tool (T number of the larger tool that finished before), ref_standard_tool? (copy it from the standard library), rest_min? (mm, default 0.05), stepover?, steep_stepdown?, shallow?: scallop|parallel, avoid_flat?, min_slope? (45°), stock_to_leave?, tolerance?, climb?; plus the common keys"),
    CommandSpec::new("cam.ramp", "Ramp", |s, p| guided(s, p, cam::program::GuidedPattern::Ramp))
        .at("MANUFACTURE", "3D")
        .icon("cam_ramp")
        .noundo()
        .params("Materialeinfahrt (Fusion Ramp): steep walls in one continuous descent instead of separate Z levels: stepover? (mm Z per round), min_slope? (30°), climb?, stock_to_leave?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.horizontal", "Horizontal", |s, p| flat_like(s, p, true))
        .at("MANUFACTURE", "3D")
        .icon("cam_flat")
        .noundo()
        .params("the model's flat floors in rings like a pocket: stepover? (mm), stock_radial?, stock_axial?, passes? (1: Mehrere Tiefen), pass_step? (mm), tolerance?; plus the common keys"),
    CommandSpec::new("cam.pencil", "Pencil", |s, p| surface3d(s, p, cam::program::SurfacePattern::Pencil))
        .at("MANUFACTURE", "3D")
        .icon("cam_contour3d")
        .noundo()
        .params("Hohlkehle: one pass in every inner corner the tool touches on two faces: crease? (deg, 20: smallest kink), pencil_passes? (1: per side, spaced by stepover), stock_to_leave?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.morphed_spiral", "Morphed Spiral", |s, p| guided(s, p, cam::program::GuidedPattern::MorphedSpiral))
        .at("MANUFACTURE", "3D")
        .icon("cam_morphed_spiral")
        .noundo()
        .params("Morph-Spirale: one spiral that grows from the middle into the outline: edges: [[[x,y,z], …], …] picked edges in work coordinates (touching ones are joined), one closed outline; stepover? (mm), stock_to_leave?, tolerance?, overlap? (mm past the outline), climb?; plus the common keys"),
    CommandSpec::new("cam.project", "Project", project)
        .at("MANUFACTURE", "3D")
        .icon("cam_parallel")
        .noundo()
        .params("Projizieren: shapes laid onto the model from above: shape/shapes; axial_offset? (mm, negative: into the surface), tolerance?, climb?; plus the common keys"),
    CommandSpec::new("cam.morph", "Morph", |s, p| guided(s, p, cam::program::GuidedPattern::Morph))
        .at("MANUFACTURE", "3D")
        .icon("cam_morph")
        .noundo()
        .params("Morph: lines along two curves, turning from one into the other: edges: [[[x,y,z], …], …] picked edges in work coordinates (touching ones are joined), exactly two separate curves; stepover? (mm), stock_to_leave?, tolerance?, overlap?, both_ways?, climb?; plus the common keys"),
    CommandSpec::new("cam.flow", "Flow", |s, p| guided(s, p, cam::program::GuidedPattern::Flow))
        .at("MANUFACTURE", "3D")
        .icon("cam_flow")
        .noundo()
        .params("Leitkurven (Fusion Flow): lines in the direction of a four-sided face: face (number as picked); across? (the other direction), stepover? (mm), stock_to_leave?, tolerance?, overlap?, both_ways?; plus the common keys"),
    CommandSpec::new("cam.blend", "Blend", |s, p| guided(s, p, cam::program::GuidedPattern::Blend))
        .at("MANUFACTURE", "3D")
        .icon("cam_blend")
        .noundo()
        .params("Blend: lines across from one curve to the other: edges: [[[x,y,z], …], …] picked edges in work coordinates (touching ones are joined), exactly two separate curves; stepover? (mm), stock_to_leave?, tolerance?, overlap?, both_ways?; plus the common keys"),
    CommandSpec::new("cam.geodesic", "Geodesic", |s, p| guided(s, p, cam::program::GuidedPattern::Geodesic))
        .at("MANUFACTURE", "3D")
        .icon("cam_geodesic")
        .noundo()
        .params("Geodätische Linie: lines the same distance from the picked curves, measured over the surface: edges: [[[x,y,z], …], …] picked edges in work coordinates (touching ones are joined); distance? (mm, how far from the curves), overlap?, stepover? (mm), stock_to_leave?, tolerance?; plus the common keys"),
    CommandSpec::new("cam.my_tools", "My Tools", my_tools_cmd).icon("cam_tool_library").noundo().params("17: „Meine Werkzeuge“ for every design: → tools, holders, standard, path, changed_in_mine; from_document?: T, [T…] or \"all\" (save the design's tools there), standard_to_mine?: T…, remove?: T, to_document?: T… (copy into the design), standard_to_document?: T…"),
    CommandSpec::new("cam.vise", "Own Vise", super::vises::command).icon("cam_fixture_library").noundo().params("27: own vises for every design → key, name, measures; name and one of measures: {jaw_width, jaw_height, max_open, floor (table to floor between the jaws), fixed_jaw, loose_jaw (thickness), length, width}, step: a STEP file, bodies: [names] of this design (empty: all); with step or bodies also fixed, floor, loose: [[x, y, z], [direction]] a ray onto the clamping face of the fixed jaw, the floor, the clamping face of the loose jaw; moving?: [body names] that move along; max_open; or remove: key"),
    CommandSpec::new("cam.undo", "Undo CAM", cam_undo).icon("undo").noundo().params("takes back the last CAM change (not a design step) → undone: its name"),
    CommandSpec::new("cam.redo", "Redo CAM", cam_redo).icon("redo").noundo().params("does the CAM change last taken back again → redone: its name"),
    CommandSpec::new("cam.save", "Save CAM", save).at("MANUFACTURE", "SETUP").icon("save").noundo().params("path: the .jakcam file"),
    CommandSpec::new("cam.open", "Open CAM", open).at("MANUFACTURE", "SETUP").icon("open").noundo().params("path or text: a .jakcam file"),
];

/// The common keys every operation command takes (shown with `engine.describe`).
pub const COMMON_KEYS: &str = OP_PARAMS;

#[cfg(test)]
#[path = "manufacture_tests.rs"]
mod tests;

/// Solid JAK 8: JAK's drawn mill (`solidjak/maschine/fraesmaschine_v22.step`, built into the
/// program) as triangles, one mesh per moving group ([`cam::kinematics::Role`]), in the model's
/// coordinates at home. Read once (several seconds) and kept.
pub struct MachineMesh {
    pub role: cam::kinematics::Role,
    pub mesh: std::sync::Arc<solidcraft_geom::Mesh>,
}

static MACHINE_STEP: &str = include_str!("../../../../solidjak/maschine/fraesmaschine_v22.step");

pub fn machine_meshes() -> std::result::Result<std::sync::Arc<Vec<MachineMesh>>, String> {
    static CACHE: std::sync::OnceLock<std::result::Result<std::sync::Arc<Vec<MachineMesh>>, String>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| read_machine(MACHINE_STEP).map(std::sync::Arc::new)).clone()
}

/// Stufe B: JAK's spindle and Z slide as boxes for the simulation (read once from the
/// machine STEP: 5 mm slices from 120 below to 250 above the gauge plane, +1 mm all round).
pub fn spindle_shape() -> std::result::Result<std::sync::Arc<cam::stocksim::SpindleShape>, String> {
    static CACHE: std::sync::OnceLock<std::result::Result<std::sync::Arc<cam::stocksim::SpindleShape>, String>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let tris = spindle_triangles()?;
            let model = cam::kinematics::MachineModel::jak_v22();
            Ok(std::sync::Arc::new(cam::stocksim::SpindleShape::from_triangles(&tris, &model, 120.0, 250.0, 5.0, 1.0)))
        })
        .clone()
}

/// 31: what moves with Z on `machine`: JAK's spindle and slide as drawn, for an own machine a
/// block as wide as its spindle head from the spindle nose up, nothing when the width is unknown.
pub fn spindle_of(machine: &cam::Machine) -> std::result::Result<Option<std::sync::Arc<cam::stocksim::SpindleShape>>, String> {
    let Some(f) = &machine.frame else { return spindle_shape().map(Some) };
    let r = f.head / 2.0;
    Ok((r > 0.0).then(|| std::sync::Arc::new(cam::stocksim::SpindleShape { boxes: vec![[-r, r, -r, r, 0.0, 250.0]] })))
}

/// Stufe B: the triangles of component „7 Z-Achse“ (spindle housing, nose ring, Z slide …) of
/// the machine STEP in model coordinates, for [`cam::stocksim::SpindleShape::from_triangles`].
/// The tool (component 8) is left out: the holder library has its own shape.
pub fn spindle_triangles() -> std::result::Result<Vec<[[f64; 3]; 3]>, String> {
    use cam::kinematics::role_for_name;
    let imp = solidcraft_kernel::step_import(MACHINE_STEP).map_err(|e| format!("Maschine nicht lesbar: {e}"))?;
    let tol = solidcraft_kernel::MeshTolerance::chord(0.5);
    let mut out = Vec::new();
    fn walk(node: &solidcraft_kernel::StepNode, number: Option<u32>, imp: &solidcraft_kernel::StepImport, tol: &solidcraft_kernel::MeshTolerance, out: &mut Vec<[[f64; 3]; 3]>) {
        let number = role_for_name(&node.name).map(|(n, _)| n).or(number);
        if number == Some(7) {
            for &bi in &node.bodies {
                let Some(b) = imp.bodies.get(bi) else { continue };
                let Ok(m) = b.body.mesh(tol) else { continue };
                for t in &m.triangles {
                    let p = |i: u32| {
                        let v = m.positions[i as usize];
                        [v.x, v.y, v.z]
                    };
                    out.push([p(t[0]), p(t[1]), p(t[2])]);
                }
            }
        }
        for ch in &node.children {
            walk(ch, number, imp, tol, out);
        }
    }
    for root in &imp.tree {
        walk(root, None, &imp, &tol, &mut out);
    }
    if out.is_empty() {
        return Err("Maschine: keine Teile der Z-Achse (7) gefunden".into());
    }
    Ok(out)
}

fn read_machine(text: &str) -> std::result::Result<Vec<MachineMesh>, String> {
    use cam::kinematics::{Role, role_for_name};
    let imp = solidcraft_kernel::step_import(text).map_err(|e| format!("Maschine nicht lesbar: {e}"))?;
    let tol = solidcraft_kernel::MeshTolerance::chord(0.8);
    let mut meshed: Vec<Option<solidcraft_geom::Mesh>> = vec![None; imp.bodies.len()];
    let mut groups: Vec<(Role, solidcraft_geom::Mesh)> = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn walk(
        node: &solidcraft_kernel::StepNode,
        parent: &[[f64; 4]; 4],
        role: Option<Role>,
        imp: &solidcraft_kernel::StepImport,
        tol: &solidcraft_kernel::MeshTolerance,
        meshed: &mut Vec<Option<solidcraft_geom::Mesh>>,
        groups: &mut Vec<(Role, solidcraft_geom::Mesh)>,
    ) {
        // 8.1: Die Maschinen-Datei hat SolidCraft geschrieben; ihre Körper liegen schon in
        // Maschinen-Koordinaten. Die Lagen der Unterbaugruppen noch einmal anzuwenden hat Teile
        // weggeschoben (Leisten am Bett auf dem Boden, Platte zwischen Säule und Z-Schlitten
        // unter dem Boden, Energiekette daneben). Deshalb nur die Lage der Wurzel.
        let m = *parent;
        // 8.1: Energiekette (9) weglassen – JAKs Wunsch, sie stört nur.
        if role_for_name(&node.name).is_some_and(|(n, _)| n == 9) {
            return;
        }
        // 8.2: Die eigene Nummer einer Unterbaugruppe gilt vor der des Elternteils. In JAKs
        // STEP steckt „6 Y-Achse“ in „5 X-Achse“ (Y fährt auf X); sonst erbte der Y-Tisch
        // die Rolle X, blieb in Y stehen und nur das Werkstück fuhr in Y.
        let role = role_for_name(&node.name).map(|(_, r)| r).or(role);
        for &bi in &node.bodies {
            let Some(b) = imp.bodies.get(bi) else { continue };
            let role = role.or_else(|| b.path.iter().find_map(|n| role_for_name(n).map(|(_, r)| r))).unwrap_or(Role::Fixed);
            if meshed[bi].is_none() {
                meshed[bi] = b.body.mesh(tol).ok();
            }
            let Some(src) = &meshed[bi] else { continue };
            let gi = match groups.iter().position(|(r, _)| *r == role) {
                Some(i) => i,
                None => {
                    groups.push((role, solidcraft_geom::Mesh::default()));
                    groups.len() - 1
                }
            };
            let out = &mut groups[gi].1;
            let base = out.positions.len() as u32;
            for (p, n) in src.positions.iter().zip(&src.normals) {
                let (x, y, z) = (p.x, p.y, p.z);
                out.positions.push(cad_values::Vec3::new(
                    m[0][0] * x + m[1][0] * y + m[2][0] * z + m[3][0],
                    m[0][1] * x + m[1][1] * y + m[2][1] * z + m[3][1],
                    m[0][2] * x + m[1][2] * y + m[2][2] * z + m[3][2],
                ));
                out.normals.push(cad_values::Vec3::new(
                    m[0][0] * n.x + m[1][0] * n.y + m[2][0] * n.z,
                    m[0][1] * n.x + m[1][1] * n.y + m[2][1] * n.z,
                    m[0][2] * n.x + m[1][2] * n.y + m[2][2] * n.z,
                ));
            }
            for t in &src.triangles {
                out.triangles.push([t[0] + base, t[1] + base, t[2] + base]);
                out.tri_face.push(0);
            }
        }
        for ch in &node.children {
            walk(ch, &m, role, imp, tol, meshed, groups);
        }
    }
    let id = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    for root in &imp.tree {
        walk(root, &id, None, &imp, &tol, &mut meshed, &mut groups);
    }
    if groups.iter().all(|(_, m)| m.triangles.is_empty()) {
        return Err("Maschine: keine Körper in der STEP-Datei".into());
    }
    Ok(groups.into_iter().filter(|(_, m)| !m.triangles.is_empty()).map(|(role, mesh)| MachineMesh { role, mesh: std::sync::Arc::new(mesh) }).collect())
}

/// Solid JAK 9: the vise (`solidjak/spannmittel/`), as triangles in its own frame (fixed jaw
/// face at X 0, floor Z 0): the fixed part and the loose jaw with its screw and bolt.
pub struct ViseMeshes {
    pub fixed: std::sync::Arc<solidcraft_geom::Mesh>,
    pub loose: std::sync::Arc<solidcraft_geom::Mesh>,
}

static VISE_STEP: &str = include_str!("../../../../solidjak/spannmittel/WABECO_40592_Niederzug_88.step");

pub fn vise_meshes(vise: &cam::fixture::Vise) -> std::result::Result<std::sync::Arc<ViseMeshes>, String> {
    static CACHE: std::sync::OnceLock<std::result::Result<std::sync::Arc<ViseMeshes>, String>> = std::sync::OnceLock::new();
    if vise.key != "wabeco_40592" {
        return Ok(std::sync::Arc::new(super::vises::meshes(vise)));
    }
    CACHE.get_or_init(|| read_vise(VISE_STEP).map(std::sync::Arc::new)).clone()
}

fn read_vise(text: &str) -> std::result::Result<ViseMeshes, String> {
    let imp = solidcraft_kernel::step_import(text).map_err(|e| format!("Schraubstock nicht lesbar: {e}"))?;
    let tol = solidcraft_kernel::MeshTolerance::chord(0.2);
    let (mut fixed, mut loose) = (solidcraft_geom::Mesh::default(), solidcraft_geom::Mesh::default());
    // Die Körper der Datei liegen schon im Schraubstock-Bezug (alle Lagen sind 1:1).
    for b in &imp.bodies {
        let Ok(m) = b.body.mesh(&tol) else { continue };
        let name = b.path.last().unwrap_or(&b.name);
        let out = if name.starts_with("01") { &mut fixed } else { &mut loose };
        let base = out.positions.len() as u32;
        out.positions.extend(m.positions.iter().copied());
        out.normals.extend(m.normals.iter().copied());
        for t in &m.triangles {
            out.triangles.push([t[0] + base, t[1] + base, t[2] + base]);
            out.tri_face.push(0);
        }
    }
    if fixed.triangles.is_empty() {
        return Err("Schraubstock: Grundkörper fehlt in der STEP-Datei".into());
    }
    Ok(ViseMeshes { fixed: std::sync::Arc::new(fixed), loose: std::sync::Arc::new(loose) })
}

#[cfg(test)]
mod machine_tests {
    #[test]
    #[ignore = "liest die ganze Maschine (dauert)"]
    fn machine_step_comes_in_by_groups() {
        let m = super::machine_meshes().unwrap();
        for g in m.iter() {
            println!("{:?}: {} Dreiecke", g.role, g.mesh.triangles.len());
        }
        assert!(m.iter().any(|g| g.role == solidjak_cam::kinematics::Role::Spindle));
        assert!(m.iter().any(|g| g.role == solidjak_cam::kinematics::Role::TableY));
    }
}
