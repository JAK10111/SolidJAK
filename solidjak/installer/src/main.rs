//! Das Installationsfenster von Solid JAK. Auf dem Mac eine Seite in einem eigenen Fenster
//! ([`seite`]), unter Windows und Linux ein gezeichnetes Fenster ([`fenster`]), das keine weiteren
//! Bausteine vom System braucht; dahinter überall [`setup`].

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(target_os = "macos"))]
mod fenster;
mod os;
#[cfg(target_os = "macos")]
mod seite;
mod setup;

use std::cell::Cell;
use std::time::Instant;

use setup::{Places, Step};

/// Datum und Uhrzeit für den Ordner der Sicherung.
fn stamp() -> String {
    let now = if cfg!(windows) { os::output("powershell", &["-NoProfile", "-Command", "Get-Date -Format yyyy-MM-dd_HH-mm-ss"]) } else { os::output("date", &["+%Y-%m-%d_%H-%M-%S"]) };
    now.filter(|s| !s.is_empty()).unwrap_or_else(|| std::process::id().to_string())
}

/// `--update <pid>`: gestartet vom Update-Knopf in Solid JAK, das unter dieser Nummer läuft. Dann
/// klickt sich die Seite selbst weiter und öffnet Solid JAK am Ende.
fn update_of() -> Option<u32> {
    let mut args = std::env::args().skip_while(|a| a != "--update").skip(1);
    args.next()?.parse().ok()
}

/// `--ohne-fenster`: dieselbe Prüfung und Installation, nur als Text. Zum Prüfen eines Pakets.
fn in_text() -> Result<(), Box<dyn std::error::Error>> {
    let places = Places::of_this_app()?;
    let (reports, last) = (Cell::new(0u32), Cell::new((0u64, 0u64)));
    let begun = Instant::now();
    let report = |s: Step| match s {
        Step::Phase(k) => println!("{:>6} ms  Abschnitt {}", begun.elapsed().as_millis(), k + 1),
        Step::Line(l) => println!("{:>6} ms  {l}", begun.elapsed().as_millis()),
        Step::Item(_, c) => println!("{}  {}: {}", if c.ok { "gut   " } else { "NICHT " }, c.title, c.text),
        Step::Bytes { done, total } => {
            reports.set(reports.get() + 1);
            last.set((done, total));
        }
    };
    if !places.check(&report).iter().all(|c| c.ok) {
        return Err("Die Prüfung ist nicht bestanden, es wurde nichts installiert".into());
    }
    let i = places.install(&stamp(), &report)?;
    println!("Fortschritt: {} Meldungen, zuletzt {} von {} Bytes", reports.get(), last.get().0, last.get().1);
    println!("Fertig: {} ({} Dateien)", i.app.display(), i.files);
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let given = |name: &str| std::env::args().any(|a| a == name);
    #[cfg(not(target_os = "macos"))]
    {
        let remove = given("--entfernen") || std::env::current_exe().is_ok_and(|e| e.file_stem().is_some_and(|s| s.to_string_lossy().contains("entfernen")));
        let done = if remove && !given("--ohne-fenster") && fenster::from_elsewhere()? {
            Ok(())
        } else if given("--ohne-fenster") {
            if remove { remove_in_text() } else { in_text() }
        } else {
            fenster::run(remove)
        };
        setup::clean_own();
        done
    }
    #[cfg(target_os = "macos")]
    if given("--ohne-fenster") { in_text() } else { seite::run() }
}

/// `--entfernen --ohne-fenster`: entfernt nur das Programm, alles andere bleibt.
#[cfg(not(target_os = "macos"))]
fn remove_in_text() -> Result<(), Box<dyn std::error::Error>> {
    Places::of_this_app()?.uninstall(true, true, &|s| {
        if let Step::Line(l) = s {
            println!("{l}");
        }
    })?;
    Ok(())
}
