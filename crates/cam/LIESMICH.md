# Solid JAK – CAM-Kern (Stand 15.11.2026, dritte Sitzung)

Das ist der Rechenkern des späteren Arbeitsbereichs „Fertigen“. Er hat noch **keine Oberfläche**,
die kommt, sobald crates.io erreichbar ist und SolidCraft gebaut werden kann.

## Was drin ist
- **Werkzeugbibliothek** wie in Fusion
  - Typen: Schaftfräser, Kugelfräser, Eckradiusfräser, Bohrer, Senker, Fasenfräser, Planfräser
  - Werkzeugnummer, Längenkorrektur (H), Radiuskorrektur (D), Halter, Ausspannlänge, Hersteller
  - Schnittdaten-Vorlagen pro Material (Stahl, Aluminium)
  - Vorbefüllt: Schaftfräser Ø5–Ø12, Kugelfräser, Eckradiusfräser, Bohrer Ø3,3–Ø10,2, Senker 90°, Fasenfräser
  - Import einer Fusion-Werkzeugbibliothek (JSON), noch nicht mit einer echten Datei aus deinem Fusion geprüft
- **Maschinenbibliothek:** Max. Drehzahl (Standard 4150 U/min), Vorschub, Eilgang, Verfahrwege, Magazinplätze, 3 Werkzeugwechsel-Arten
- **Setup:** Rohteil, Nullpunkt G54–G59, Sicherheits- und Rückzugshöhe
- **Bearbeitungen:**
  - Planen
  - Bohren (G81, G73, G83, Bohrspitze durchbohren)
  - **2D-Kontur** (neu): außen, innen oder auf der Linie, Aufmaß, Zustellung, Gleich- oder Gegenlauf
  - **2D-Tasche** (neu): Kreis, Rechteck mit Eckradius und Langloch in Ringen von innen nach außen; Polygon in Zeilen plus Ring an der Wand
  - **Nut** (neu): so breit wie der Fräser, von Punkt A nach B, im Zickzack nach unten
  - **Bohrfräsen** (neu): Helix pro Bohrung, Vollkreis am Boden, warnt, wenn ein Kern stehen bleibt
  - **2D-Fase** (neu): mit Fasenfräser oder Senker, Fasenbreite und Spitzenabstand wie in Fusion
- **Formen** für die 2D-Bearbeitungen: Kreis, Rechteck (mit Eckradius), Langloch, Polygon (beliebige Ecken)
- **Eintauchen:** Nie senkrecht ins volle Material. Rampe entlang der Bahn (Standard 2° wie in Fusion), Zickzack-Rampe bei Nut und Zeilen, Helix beim Bohrfräsen.
- **Maschinenkinematik** deiner gezeichneten Fräse (`fraesmaschine_v22.step`): welche Baugruppe mit X, Y, Z fährt, Gegengewicht 1:1, Werkzeugspitze, Prüfung auf Softlimits und „Werkzeug im Tisch“
- **Mach4-Postprozessor** nach dem Vorbild deiner Konsolen-Datei aus Fusion. Bögen als G2/G3 mit I/J (G91.1), höchstens ein Halbkreis pro Satz.
- **Manueller Werkzeugwechsel:** M9, M5, Z nach oben, Hinweis mit dem einzugebenden Z-Wert (z. B. „Z AUF PLANFLAECHE ANTASTEN UND Z-0.5 EINGEBEN“), dann `T.. M6`. Mach4 hält bei M6 an und wartet auf Zyklusstart (so ist deine Mach4 eingestellt, getestet am 15.11.2026). Danach zuerst `G28 G91 Z0.`, dann erst X/Y. Falls Mach4 einmal auf „Werkzeugwechsel ignorieren“ steht: Option `stop_with_m0` einschalten.
- **Einrichteblatt** (HTML zum Drucken, mit Bildern der Spannung und Kästchen zum Abhaken), **Bearbeitungszeit**-Schätzung
- **Prüfungen und Warnungen** auf Deutsch: Werkzeug fehlt oder passt nicht, Drehzahl begrenzt, tiefer als die Schneidenlänge, Werkzeug unter dem Rohteil, Ecken behalten den Werkzeugradius, Kern beim Bohrfräsen, Fase zu breit für den Kegel

## Getestet
33 Tests, alle grün (ohne serde, Rust 1.97). Die 2D-Tests fräsen einen simulierten Block (Raster 0,25 mm) und prüfen:
- alles, was weg muss, ist auf Tiefe
- nichts außerhalb der Kontur wird verletzt
- kein senkrechtes Eintauchen ins volle Material
- Rampenwinkel wird eingehalten
- Gleichlauf-Richtung stimmt

Zur Gegenprobe wurden 6 Fehler absichtlich eingebaut, alle 6 wurden von den Tests erkannt.

**Auf der Maschine:** Demo 1003 ist am 15.11.2026 in der Luft komplett und ohne Fehler gelaufen (Mach4 Hobby, WXHC MK6-M4).

**Nicht getestet:** mit dem Feature `serde` (braucht crates.io) und im echten Material.

## Wichtig zur Längenkorrektur
Beim manuellen Wechsel tastest du Z bei jedem Werkzeug neu an. Die Werkzeuglängen in der Mach4-Werkzeugtabelle müssen dann **0** sein, sonst wird `G43 H…` doppelt verrechnet.

## Sicherheit
Jedes Programm zuerst in der Mach4-Vorschau prüfen, dann mit G54-Z ein gutes Stück über dem Teil in der Luft laufen lassen.

## Einbau in SolidCraft
Der Ordner gehört nach `solidcraft/crates/cam` (wird über `crates/*` automatisch Teil des Workspace).
- Test: `cargo test -p solidjak-cam`
- Beispiel: `cargo run -p solidjak-cam --example demo -- ~/Desktop`
