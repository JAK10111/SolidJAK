<p align="center">
  <img src="quelltext/assets/solidjak/seite/titel.webp" width="1000" alt="Solid JAK: Zeichnen, fräsen, simulieren. Ein Programm." />
</p>

<p align="center">
  <strong>Deutsch</strong> · <a href="README.en.md">English</a>
</p>

<p align="center">
  <a href="../../releases/latest"><img src="quelltext/assets/solidjak/seite/laden_mac.svg" width="28%" alt="Für Mac laden" /></a>
  <a href="../../releases/latest"><img src="quelltext/assets/solidjak/seite/laden_windows.svg" width="28%" alt="Für Windows laden" /></a>
  <a href="../../releases/latest"><img src="quelltext/assets/solidjak/seite/laden_linux.svg" width="28%" alt="Für Linux laden" /></a>
</p>

<p align="center">
  Kostenlos, mit Quelltext. Jeder darf es benutzen, umbauen und weitergeben.
</p>

<p align="center">
  <img src="quelltext/assets/solidjak/seite/fraesen.webp" width="1000" alt="Animation: Solid JAK simuliert das Fräsen eines Teils auf der Maschine, vom Rohteil bis zum fertigen Teil" />
</p>

Solid JAK ist [SolidCraft](https://github.com/tangency-labs/solidcraft) 0.78.0, ergänzt um den Arbeitsbereich
„CAM JAK“: Teil zeichnen, Fräsbahnen rechnen, auf der eigenen Maschine simulieren, geprüften G-Code für Mach4
ausgeben. Solid JAK ist inoffiziell und stammt nicht vom SolidCraft-Team. Fragen und Fehler bitte hier melden,
nicht dort.

## So geht es

### 1. Zeichnen

<img src="quelltext/assets/solidjak/seite/zeichnen.webp" width="1000" alt="Animation: Ein Teil entsteht Schritt für Schritt, erst die Platte, dann Tasche, Kuppel, Bohrungen und Rundung" />

### 2. Fräsbahnen rechnen

<img src="quelltext/assets/solidjak/seite/bahnen.webp" width="1000" alt="Fräsbahnen für das Teil, links die Liste der Bearbeitungen mit Zeiten" />

### 3. Simulieren und vergleichen

Die Simulation trägt das Rohteil ab. Danach zeigt der Vergleich in Farbe: Grün passt, bei Blau steht noch Material.

<img src="quelltext/assets/solidjak/seite/vergleich.webp" width="1000" alt="Vergleich des gefrästen Teils mit dem Modell in Farbe" />

### 4. Abhaken und G-Code speichern

Erst wenn die Prüfung nichts findet und die Checkliste abgehakt ist, gibt es eine Datei.

<img src="quelltext/assets/solidjak/seite/checkliste.webp" width="1000" alt="Checkliste vor dem Speichern mit Nullpunkt, Spannung und Werkzeugen" />

## Was das Fräsen kann

| | |
|---|---|
| **2D** | Planen, Tasche, Kontur, Nut, Fase, Adaptiv, Kreisförmig, Gewinde, Gravieren, Bohren |
| **3D** | Schruppen (Adaptiv und Versatz), Parallel, Kontur, Spirale, Radial, HSC-Kontur, Flach und mehr |
| **Restmaterial** | mit kleinerem Fräser nur dort, wo etwas stehen blieb |
| **Spannen** | mehrere Setups mit Umspannen, mehrere gleiche Teile, eigene Schraubstöcke |
| **Bibliotheken** | eigene Werkzeuge, eigene Fräse, Vorlagen |
| **Prüfung** | Verfahrwege, Eilgang im Material, Drehzahl, Halter und Schraubstock. Findet sie etwas, gibt es keine Datei, sondern eine Meldung |
| **Ausgabe** | Mach4, metrisch (G21), 3 Achsen, dazu Einrichteblatt und Checkliste |

Der Bereich „CAM JAK“ ist auf Deutsch.

> [!WARNING]
> **Vor dem Fräsen:** Benutzung auf eigene Gefahr. Jeden G-Code selbst prüfen, erst in der Simulation
> ansehen, dann in der Luft abfahren, dann in weichem Material probieren. Solid JAK kennt nur die Maße,
> die du einträgst, nicht deine echte Aufspannung.

## Herunterladen und einrichten

1. Unter [Releases](../../releases/latest) die ZIP-Datei für dein System laden: **Mac** (Apple-Chip,
   macOS 11 oder neuer), **Windows** (64 Bit) oder **Linux** (64 Bit, ab glibc 2.35).
2. Entpacken, „Solid JAK installieren“ starten. Die Anleitung liegt dabei, zum Lesen, Ansehen und Anhören.
3. Im Programm zum Arbeitsbereich „CAM JAK“ wechseln, **Verwalten ▸ Maschinenbibliothek** öffnen und
   deine Fräse einmal eintragen: Verfahrwege, Tisch, Spindel. Erst danach gibt es G-Code.

Mac und Windows warnen beim ersten Start, weil die Programme nicht bei Apple und Microsoft angemeldet
sind. Was zu tun ist, steht in der Anleitung.

<details>
<summary><strong>Selbst bauen</strong></summary>

Der Quelltext liegt im Ordner [quelltext](quelltext). Gebraucht wird [Rust](https://rustup.rs) (die Version steht in `rust-toolchain.toml`).

```sh
cd quelltext
cargo run --release -p solidcraft          # das Programm
cargo test -p solidjak-cam                 # Tests des Fräskerns
```

Der Fräskern liegt in `crates/cam`, die Befehle in `crates/engine/src/cmd/manufacture.rs`, die Fenster in
`crates/ui-egui/src/manufacture*.rs`, Installer und Paketbau in `solidjak`. Mehr dazu in
[solidjak/AUFBAU.md](quelltext/solidjak/AUFBAU.md). Der Rest ist SolidCraft; dessen Anleitungen liegen in `docs`.

</details>

## Lizenz

© 2026 JAK. Jeder darf Solid JAK kostenlos benutzen, verändern und weitergeben (MIT-Lizenz, siehe
[LIZENZ.txt](LIZENZ.txt)). SolidCraft: © 2026 SolidCraft contributors, [MIT](LICENSE-MIT) oder
[Apache-2.0](LICENSE-APACHE). Alle übrigen Bausteine: [THIRD-PARTY-LICENSES.txt](quelltext/THIRD-PARTY-LICENSES.txt) und
[ATTRIBUTION.md](quelltext/ATTRIBUTION.md).
