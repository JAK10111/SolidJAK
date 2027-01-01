# Solid JAK · Aufbau für Entwickler

Solid JAK ist SolidCraft 0.78.0 mit einem Fräsbereich. Alles von SolidCraft ist so weit wie möglich
unverändert, damit neue SolidCraft-Fassungen leicht zu übernehmen sind.

## Wo was liegt

| Ordner | Inhalt |
| --- | --- |
| `crates/cam` | Fräskern ohne Oberfläche: Bahnen, Werkzeuge, Simulation, Prüfung, Mach4-Ausgabe |
| `crates/engine/src/cmd/manufacture*.rs` | Befehle `cam.*`, auch für Kommandozeile und Skripte |
| `crates/engine/src/cmd/own_machine.rs` | die Fräse dieses Rechners; ohne sie kein G-Code |
| `crates/ui-egui/src/manufacture*.rs` | Fenster und Simulation |
| `crates/ui-egui/src/jak_*.rs` | Logo, Easter Egg, Updates |
| `vendor/mitcad-adaptive` | Bahnkern für „Adaptiv“ aus MitCad (MIT) |
| `crates/look/icons/design/tools/author/solidjak_icons.py` | zeichnet die neuen Symbole |
| `solidjak/installer`, `solidjak/entfernen` | Installer für drei Systeme |
| `solidjak/maschine`, `solidjak/spannmittel` | 3D-Modelle der JAK Fräse und des Schraubstocks |

## Eine Bahn vom Klick bis zur Datei

1. Der Dialog ruft einen Befehl `cam.*`, der die Bearbeitung ins Teil schreibt.
2. `NcProgram::compute` rechnet die Bahnen, jede Bearbeitung auf dem Rest der davor.
3. `preflight::check` prüft Verfahrwege, Eilgang im Material, Drehzahl, Halter, Spindel und Schraubstock.
4. `post::mach4` schreibt den G-Code. Er wird zurückgelesen (`ncread`) und mit der Planung verglichen.
5. Nur wenn alles passt, entsteht eine Datei.

Diese Prüfungen bitte nie umgehen. Wer eine Bahn ändert, braucht einen Test, der in der Simulation
Eilgang im Material, Schnitte ins Teil und Reste misst (Muster: `crates/cam/tests/update29.rs`).

## Bauen und testen

Rust steht in `rust-toolchain.toml` und wird von rustup selbst geladen. Unter Linux braucht es die
Pakete, die auch SolidCraft braucht (`docs/building.md`).

```sh
cargo run --release -p solidcraft
RUST_MIN_STACK=8388608 cargo test -p solidjak-cam
RUST_MIN_STACK=8388608 cargo test -p solidcraft-engine manufacture
RUST_MIN_STACK=8388608 cargo test -p solidcraft-ui-egui --features solidcraft-io/trust-unknown-source manufacture
```

`crates/engine/tests/cam_same_gcode.rs` vergleicht den G-Code von sechs Teilen mit gespeicherten Dateien
in `tests/gcode`. Sie gelten nur unter Linux: „Adaptiv“ rundet auf Mac und Windows in der letzten Stelle
anders. Ändert sich eine Bahn mit Absicht, werden sie neu geschrieben (wie, steht oben in der Testdatei).

## Pakete

- Mac: `solidjak/paket_bauen_mac.sh <Zielordner>` auf einem Mac mit Apple-Chip.
- Windows und Linux: Programm, Kommandozeile und Installer bauen, dann `solidjak/paket_schnueren.py`.

Der Update-Knopf nimmt nur Pakete mit der Unterschrift von JAK. Wer eine eigene Fassung herausgibt, setzt in
`crates/engine/src/plugin/jak_http.rs` die eigene Ablage und in `crates/ui-egui/src/jak_update.rs` den eigenen
öffentlichen Schlüssel ein (Format minisign, `solidjak/paket_signieren.py`) und gibt ihr bitte einen eigenen Namen.
