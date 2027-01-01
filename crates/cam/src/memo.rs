//! 29: Schon gerechnete Bearbeitungen merken.
//!
//! Eine Bearbeitung hängt nur vom Setup, der Maschine, den Werkzeugen, dem Modell und den
//! Bearbeitungen vor ihr ab. Ändert JAK die fünfte, müssen die ersten vier nicht noch einmal
//! gerechnet werden – ein Adaptiv-Schruppen davor kostete sonst jedes Mal bis zu einer Minute.

use crate::linking::Rest;
use crate::program::{Computed, ManualNcParams, NcProgram, Operation};
use crate::stocksim::ZMap;
use crate::surface::TriMesh;
use crate::tool::ToolLibrary;
use crate::toolpath::Toolpath;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Der Stand nach einer Bearbeitung.
#[derive(Clone, Debug)]
pub(crate) struct State {
    pub out: Computed,
    pub rest: Option<Rest>,
    pub manual: Vec<ManualNcParams>,
}

/// So viele Stände bleiben (jeder hält eine Höhenkarte, einige MB).
const KEEP: usize = 8;
/// Was schneller gerechnet ist, lohnt das Merken nicht.
const WORTH: Duration = Duration::from_millis(100);

/// Eine Bahn, wie sie aus der Strategie kommt: noch ohne „Bahn bearbeiten“, Verbindungen und
/// angepassten Vorschub, mit ihren Hinweisen und Sperren.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    pub toolpath: Toolpath,
    pub warnings: Vec<String>,
    pub blockers: Vec<String>,
}

static PLANS: Mutex<Vec<(Key, Arc<Plan>)>> = Mutex::new(Vec::new());
static STATES: Mutex<Vec<(Key, Arc<State>)>> = Mutex::new(Vec::new());

/// Zwei verschieden gemischte Prüfzahlen und die Länge dessen, wovon ein Stand abhängt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Key(u64, u64, u64);

#[derive(Clone, Default)]
struct Digest(std::hash::DefaultHasher, std::hash::DefaultHasher, u64);

impl Digest {
    fn key(&self) -> Key {
        Key(self.0.finish(), self.1.finish(), self.2)
    }
}

impl std::fmt::Write for Digest {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        for b in s.bytes() {
            self.2 += 1;
            self.0.write_u8(b);
            self.1.write_u16(u16::from(b) ^ (self.2 as u16));
        }
        Ok(())
    }
}

fn recall<T>(cache: &Mutex<Vec<(Key, Arc<T>)>>, key: Key) -> Option<Arc<T>> {
    let mut list = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let hit = list.iter().position(|(k, _)| *k == key).map(|i| list.remove(i))?;
    let value = hit.1.clone();
    list.push(hit);
    Some(value)
}

fn remember<T>(cache: &Mutex<Vec<(Key, Arc<T>)>>, key: Key, value: T) {
    let mut list = cache.lock().unwrap_or_else(PoisonError::into_inner);
    list.retain(|(k, _)| *k != key);
    if list.len() >= KEEP {
        list.remove(0);
    }
    list.push((key, Arc::new(value)));
}

/// Das Merkzeug für eine Rechnung: je eingeschalteter Bearbeitung ein Schlüssel.
pub(crate) struct Memo {
    /// Je Bearbeitung: ihre Bahn aus der Strategie, der Stand nach ihr.
    keys: Vec<(Key, Key)>,
    since: Instant,
}

impl Memo {
    pub fn new(program: &NcProgram, ops: &[&Operation], lib: &ToolLibrary, model: Option<&TriMesh>, start: Option<&ZMap>, careful: bool) -> Memo {
        use std::fmt::Write;
        let mut d = Digest::default();
        // Nummer, Name und Kommentar stehen nur im Text des G-Codes.
        let frame = NcProgram { number: 0, name: String::new(), comment: String::new(), operations: Vec::new(), machine: program.machine.clone(), setup: program.setup.clone() };
        let mesh = model.map(|m| {
            let mut h = std::hash::DefaultHasher::new();
            m.tris.iter().flatten().flatten().for_each(|v| v.to_bits().hash(&mut h));
            m.faces.hash(&mut h);
            (m.tris.len(), h.finish())
        });
        let _ = write!(d, "{frame:?}|{lib:?}|{mesh:?}|{:?}|{careful}", start.map(ZMap::fingerprint));
        let keys = ops
            .iter()
            .map(|op| {
                let mut plan = d.clone();
                let _ = write!(plan, "|{:?}", Operation { edits: Vec::new(), adapt_feed: true, coolant: None, ..Operation::clone(op) });
                let _ = write!(d, "|{op:?}");
                (plan.key(), d.key())
            })
            .collect();
        Memo { keys, since: Instant::now() }
    }

    /// Der weiteste gemerkte Stand: so viele Bearbeitungen sind schon fertig.
    pub fn furthest(&self) -> Option<(usize, State)> {
        self.keys.iter().enumerate().rev().find_map(|(n, k)| recall(&STATES, k.1).map(|s| (n + 1, State::clone(&s))))
    }

    /// Die Bahn von Bearbeitung `n`, wenn nur „Bahn bearbeiten“ oder der Vorschub anders ist.
    pub fn plan(&self, n: usize) -> Option<Plan> {
        self.keys.get(n).and_then(|k| recall(&PLANS, k.0)).map(|p| Plan::clone(&p))
    }

    pub fn planned(&self, n: usize, plan: impl FnOnce() -> Plan) {
        if let Some(k) = self.worth(n) {
            remember(&PLANS, k.0, plan());
        }
    }

    fn worth(&self, n: usize) -> Option<(Key, Key)> {
        self.keys.get(n).copied().filter(|_| self.since.elapsed() > WORTH && !crate::stop::asked())
    }

    /// Vor einer Bearbeitung: die Uhr läuft.
    pub fn begin(&mut self) {
        self.since = Instant::now();
    }

    /// Nach Bearbeitung `n`: den Stand merken, wenn er etwas gekostet hat.
    pub fn done(&self, n: usize, state: impl FnOnce() -> State) {
        if let Some(k) = self.worth(n) {
            remember(&STATES, k.1, state());
        }
    }
}
