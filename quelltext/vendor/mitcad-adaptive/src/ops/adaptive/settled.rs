// SPDX-License-Identifier: MIT
//! The adaptive planner's settings that no operation has a field for: each
//! as 3D Adaptive has it settled ([`SETTLED`]), else its own default. For
//! trying others out, tests and builds with the feature `adaptive-knobs`
//! read each by its name in the environment first; any other build never
//! does, so that nothing outside a design changes its toolpaths. An operation planned by the settled
//! ones says so for the thread it is planned on ([`On`]); every thread
//! started for it takes that over ([`carried`]).

use std::cell::Cell;
use std::env::VarError;
use std::sync::OnceLock;

/// What the paths of 3D Adaptive are planned with, as tried out on real
/// parts; 2D Adaptive keeps its defaults.
const SETTLED: &[(&str, &str)] = &[
    ("MITCAD_ADAPTIVE_ALLOW", "1.10"),
    ("MITCAD_ADAPTIVE_ARCTILT", "0.7"),
    ("MITCAD_ADAPTIVE_BIGSIM", "1"),
    ("MITCAD_ADAPTIVE_BRIEF", "1.5"),
    ("MITCAD_ADAPTIVE_CRUMBF", "0.6"),
    ("MITCAD_ADAPTIVE_CRUMBLIFT", "1"),
    ("MITCAD_ADAPTIVE_CRUMBS", "1"),
    ("MITCAD_ADAPTIVE_EASE", "4"),
    ("MITCAD_ADAPTIVE_EASEKINKS", "0.0125"),
    ("MITCAD_ADAPTIVE_EVEN", "0.55"),
    ("MITCAD_ADAPTIVE_FASTDOWN", "1"),
    ("MITCAD_ADAPTIVE_FINE", "0.5"),
    ("MITCAD_ADAPTIVE_FRONTSTART", "5000"),
    ("MITCAD_ADAPTIVE_INAROW", "2.5"),
    ("MITCAD_ADAPTIVE_KEEPLEFT", "1"),
    ("MITCAD_ADAPTIVE_KEEPLEFTD", "1"),
    ("MITCAD_ADAPTIVE_LANDCUT", "0.5"),
    ("MITCAD_ADAPTIVE_LEFTR", "2"),
    ("MITCAD_ADAPTIVE_LINKR", "0.5"),
    ("MITCAD_ADAPTIVE_LIVE", "1"),
    ("MITCAD_ADAPTIVE_LIVEARC", "1"),
    ("MITCAD_ADAPTIVE_LIVECAPF", "0.95"),
    ("MITCAD_ADAPTIVE_LIVEE", "1.0"),
    ("MITCAD_ADAPTIVE_LIVEIDLE", "1"),
    ("MITCAD_ADAPTIVE_LIVERETURN", "1"),
    ("MITCAD_ADAPTIVE_LIVESLIDE", "1"),
    ("MITCAD_ADAPTIVE_LIVEWALL", "1"),
    ("MITCAD_ADAPTIVE_LUMPPATH", "1"),
    ("MITCAD_ADAPTIVE_NEARMISS", "10"),
    ("MITCAD_ADAPTIVE_NEARWAY", "1"),
    ("MITCAD_ADAPTIVE_ONLYWAVE", "1"),
    ("MITCAD_ADAPTIVE_RECHECK", "4"),
    ("MITCAD_ADAPTIVE_REFUSE", "1"),
    ("MITCAD_ADAPTIVE_RISE", "1"),
    ("MITCAD_ADAPTIVE_ROUNDLINKS", "1"),
    ("MITCAD_ADAPTIVE_ROUNDS", "1"),
    ("MITCAD_ADAPTIVE_SPECTRY", "2"),
    ("MITCAD_ADAPTIVE_SPIRAL", "2"),
    ("MITCAD_ADAPTIVE_SPLITLIFT", "4"),
    ("MITCAD_ADAPTIVE_SPLITLONG", "6"),
    ("MITCAD_ADAPTIVE_SPLITTHIN", "12"),
    ("MITCAD_ADAPTIVE_THINBEST", "1"),
    ("MITCAD_ADAPTIVE_WALLLINE", "0.25"),
    ("MITCAD_ADAPTIVE_WALLSTART", "0.5,1.5,0.8,3.0,0.8"),
    ("MITCAD_ADAPTIVE_WEB", "0"),
];

/// What a thread plans by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ops) enum By {
    /// Each setting's own default.
    Defaults,
    /// [`SETTLED`].
    Settled,
    /// (Tests: what a setting is worth, planned with and without it.) As
    /// settled but for the live walk's even line: the passes before it.
    #[cfg(test)]
    NoEvenLine,
    /// (Tests.) The walk by the load alone, not the live one.
    #[cfg(test)]
    NoLiveWalk,
}

impl By {
    /// How many there are.
    const COUNT: usize = if cfg!(test) { 4 } else { 2 };

    /// The settings that are not as settled, but for all of them.
    fn without(self) -> &'static [&'static str] {
        match self {
            By::Defaults | By::Settled => &[],
            #[cfg(test)]
            By::NoEvenLine => &["MITCAD_ADAPTIVE_EVEN"],
            #[cfg(test)]
            By::NoLiveWalk => &[
                "MITCAD_ADAPTIVE_EVEN",
                "MITCAD_ADAPTIVE_LIVE",
                "MITCAD_ADAPTIVE_ONLYWAVE",
            ],
        }
    }

    /// Whether `name` is as settled.
    fn settles(self, name: &str) -> bool {
        self != By::Defaults && !self.without().contains(&name)
    }
}

thread_local! {
    static ON: Cell<By> = const { Cell::new(By::Defaults) };
    /// What [`On::set`] settles on this thread.
    #[cfg(test)]
    static TRIED: Cell<By> = const { Cell::new(By::Settled) };
}

/// Plans what `work` settles by `by` in its place, on this thread and those
/// started for it.

/// The settled settings on this thread, or not, until it goes.
pub(in crate::ops) struct On(By);

impl On {
    pub fn set(on: bool) -> On {
        #[cfg(test)]
        let settled = TRIED.get();
        #[cfg(not(test))]
        let settled = By::Settled;
        On::by(if on { settled } else { By::Defaults })
    }

    fn by(by: By) -> On {
        On(ON.replace(by))
    }

    fn here() -> By {
        ON.get()
    }
}

/// `work` for another thread, by the settings of this one, and stopped as
/// this one is.
pub(in crate::ops) fn carried<R>(work: impl FnOnce() -> R) -> impl FnOnce() -> R {
    let by = On::here();
    let asking = crate::stop::asking();
    move || {
        let _settled = On::by(by);
        let _stop = crate::stop::stop_when(asking);
        work()
    }
}

impl Drop for On {
    fn drop(&mut self) {
        ON.set(self.0);
    }
}

/// What the environment has under `name`, where it is read at all.
fn knob(name: &str) -> Result<String, VarError> {
    if cfg!(any(test, feature = "adaptive-knobs")) {
        std::env::var(name)
    } else {
        Err(VarError::NotPresent)
    }
}

/// Whether the environment asks for `name` (what is traced or timed).
pub(in crate::ops) fn asked(name: &str) -> bool {
    knob(name).is_ok()
}

/// The setting `name` as text.
pub(in crate::ops) fn setting(name: &str) -> Result<String, VarError> {
    knob(name).or_else(|none| {
        SETTLED
            .iter()
            .find(|(n, _)| *n == name && On::here().settles(name))
            .map_or(Err(none), |(_, value)| Ok((*value).to_owned()))
    })
}

/// A setting read once by each of what a thread may plan by.
pub(super) struct Once<T>([OnceLock<T>; By::COUNT]);

impl<T> Once<T> {
    pub const fn new() -> Once<T> {
        Once([const { OnceLock::new() }; By::COUNT])
    }

    pub fn get_or_init(&self, read: impl FnOnce() -> T) -> &T {
        self.0[On::here() as usize].get_or_init(read)
    }
}

