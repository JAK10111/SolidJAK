//! 29: Lange Rechnungen neben der Oberfläche.
//!
//! Eine Bahn zu rechnen dauert Sekunden bis eine Minute. Die Oberfläche ruft ihre Befehle darum in
//! [`beside`] auf: Ist das Ergebnis noch nicht da, rechnet ein eigener Faden, und der Befehl kommt
//! gleich mit [`PENDING`] zurück, ohne etwas geändert zu haben. Ist die Rechnung fertig (siehe
//! [`busy`]), wird derselbe Befehl noch einmal ausgeführt und findet das Ergebnis vor.
//! Überall sonst (Befehlszeile, KI, Tests) wird wie immer auf das Ergebnis gewartet.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use solidjak_cam as cam;

/// Der Fehler eines Befehls, dessen Bahn noch gerechnet wird.
pub const PENDING: &str = "Die Bahn wird noch gerechnet …";
/// So lange wartet auch die Oberfläche: kurze Bahnen sind sofort da, ohne Anzeige.
const QUICK: Duration = Duration::from_millis(150);

thread_local! {
    static BESIDE: Cell<bool> = const { Cell::new(false) };
    static MET: Cell<bool> = const { Cell::new(false) };
}

struct Job {
    key: String,
    since: Instant,
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
/// Abgebrochene Rechnungen: sie laufen nicht von selbst wieder an, erst nach [`resume`].
static CANCELLED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Rechnungen, die mit einem Fehler endeten; abgeholt wird jeder einmal.
static FAILED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// 25: the last few results with the inputs they were made from, newest last.
pub(super) type Remembered<T> = Mutex<Vec<(String, Arc<T>)>>;

/// How many results a [`Remembered`] keeps.
const REMEMBER: usize = 8;

pub(super) fn recall<T>(cache: &Remembered<T>, key: &str) -> Option<Arc<T>> {
    let mut list = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let i = list.iter().position(|(k, _)| k == key)?;
    let hit = list.remove(i);
    let value = hit.1.clone();
    list.push(hit);
    Some(value)
}

pub(super) fn remember<T>(cache: &Remembered<T>, key: String, value: Arc<T>) {
    let mut list = cache.lock().unwrap_or_else(PoisonError::into_inner);
    list.retain(|(k, _)| *k != key);
    if list.len() >= REMEMBER {
        list.remove(0);
    }
    list.push((key, value));
}

/// Führt `f` aus, ohne auf lange Rechnungen zu warten. Das Zweite sagt, ob eine noch läuft.
pub fn beside<T>(f: impl FnOnce() -> T) -> (T, bool) {
    struct Back(bool, bool);
    impl Drop for Back {
        fn drop(&mut self) {
            BESIDE.with(|b| b.set(self.0));
            MET.with(|m| m.set(self.1));
        }
    }
    let _back = Back(BESIDE.with(|b| b.replace(true)), MET.with(|m| m.replace(false)));
    let out = f();
    (out, MET.with(Cell::get))
}

/// Ob gerade gerechnet wird, und seit wann.
pub fn busy() -> Option<Duration> {
    let mut jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
    jobs.retain(|j| !j.done.load(Ordering::Acquire));
    jobs.iter().map(|j| j.since.elapsed()).max()
}

/// Bricht alle laufenden Rechnungen ab (ihr Ergebnis will keiner mehr).
pub fn cancel() {
    let mut cancelled = CANCELLED.lock().unwrap_or_else(PoisonError::into_inner);
    for j in JOBS.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
        j.stop.store(true, Ordering::Release);
        cancelled.push(j.key);
    }
}

/// Ob etwas abgebrochen ist und noch fehlt.
pub fn cancelled() -> bool {
    !CANCELLED.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
}

/// Abgebrochenes darf wieder gerechnet werden.
pub fn resume() {
    CANCELLED.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

/// Ob der Aufrufer nicht warten will (siehe [`beside`]).
pub fn is_beside() -> bool {
    BESIDE.with(Cell::get)
}

/// Der Fehler „noch nicht fertig“; der Aufrufer von [`beside`] erfährt, dass es weitergeht.
pub(super) fn pending<T>() -> Result<T, String> {
    if !cancelled() {
        MET.with(|m| m.set(true));
    }
    Err(PENDING.to_string())
}

/// Das Ergebnis zu `key` aus `cache`, sonst gerechnet: hier, oder in [`beside`] in einem eigenen
/// Faden (dann erst einmal [`PENDING`]).
pub(super) fn result<T: Send + Sync + 'static>(cache: &'static Remembered<T>, key: String, work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<Arc<T>, String> {
    if let Some(hit) = recall(cache, &key) {
        return Ok(hit);
    }
    if cfg!(target_arch = "wasm32") || !is_beside() {
        let v = Arc::new(work()?);
        remember(cache, key, v.clone());
        return Ok(v);
    }
    let failed = |key: &str| {
        let mut list = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
        list.iter().position(|(k, _)| k == key).map(|i| list.remove(i).1)
    };
    if let Some(e) = failed(&key) {
        return Err(e);
    }
    if CANCELLED.lock().unwrap_or_else(PoisonError::into_inner).contains(&key) {
        return Err(PENDING.to_string());
    }
    let done = {
        let mut jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
        jobs.retain(|j| !j.done.load(Ordering::Acquire));
        if jobs.iter().any(|j| j.key == key) {
            return pending();
        }
        let (stop, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (k, s, d) = (key.clone(), stop.clone(), done.clone());
        let run = move || {
            let asked = s.clone();
            let _stop = cam::stop::stop_when(Some(Arc::new(move || asked.load(Ordering::Relaxed))));
            // Ein Fehler im Rechenkern darf das Programm nicht mitreißen.
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            let r = r.unwrap_or_else(|_| Err("Beim Rechnen der Bahn ist im Programm ein Fehler passiert. Es wurde nichts geändert. Bitte andere Werte versuchen.".into()));
            if !s.load(Ordering::Acquire) {
                match r {
                    Ok(v) => remember(cache, k, Arc::new(v)),
                    Err(e) => {
                        let mut list = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
                        list.retain(|(l, _)| *l != k);
                        if list.len() >= REMEMBER {
                            list.remove(0);
                        }
                        list.push((k, e));
                    }
                }
            }
            d.store(true, Ordering::Release);
        };
        std::thread::Builder::new().name("nc paths".into()).stack_size(64 << 20).spawn(run).map_err(|e| e.to_string())?;
        jobs.push(Job { key: key.clone(), since: Instant::now(), stop, done: done.clone() });
        done
    };
    let since = Instant::now();
    while !done.load(Ordering::Acquire) && since.elapsed() < QUICK {
        std::thread::sleep(Duration::from_millis(2));
    }
    if let Some(hit) = recall(cache, &key) {
        return Ok(hit);
    }
    if let Some(e) = failed(&key) {
        return Err(e);
    }
    pending()
}
