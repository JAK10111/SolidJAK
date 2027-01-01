<p align="center">
  <img src="quelltext/assets/solidjak/seite/titel_en.webp" width="1000" alt="Solid JAK: Draw, mill, simulate. One program." />
</p>

<p align="center">
  <a href="README.md">Deutsch</a> · <strong>English</strong>
</p>

<p align="center">
  <a href="../../releases/latest"><img src="quelltext/assets/solidjak/seite/laden_mac.svg" width="28%" alt="Download for Mac" /></a>
  <a href="../../releases/latest"><img src="quelltext/assets/solidjak/seite/laden_windows.svg" width="28%" alt="Download for Windows" /></a>
  <a href="../../releases/latest"><img src="quelltext/assets/solidjak/seite/laden_linux.svg" width="28%" alt="Download for Linux" /></a>
</p>

<p align="center">
  Free, with source. Anyone may use it, change it and share it.
</p>

<p align="center">
  <img src="quelltext/assets/solidjak/seite/fraesen.webp" width="1000" alt="Animation: Solid JAK simulates milling a part on the machine, from stock to finished part" />
</p>

Solid JAK is [SolidCraft](https://github.com/tangency-labs/solidcraft) 0.78.0 plus a milling workspace called
“CAM JAK”: draw a part, plan toolpaths, simulate them on your own machine, and save checked G-code for Mach4.
Solid JAK is unofficial and does not come from the SolidCraft team. Please report questions and bugs here, not
there.

## How it works

### 1. Draw

<img src="quelltext/assets/solidjak/seite/zeichnen.webp" width="1000" alt="Animation: a part takes shape step by step" />

### 2. Plan toolpaths

<img src="quelltext/assets/solidjak/seite/bahnen.webp" width="1000" alt="Toolpaths on the part, with the list of operations and times" />

### 3. Simulate and compare

The simulation removes the stock. The comparison then shows it in colour: green fits, blue still has material left.

<img src="quelltext/assets/solidjak/seite/vergleich.webp" width="1000" alt="The milled part compared with the model in colour" />

### 4. Tick the checklist and save G-code

There is no file until the check finds nothing and the checklist is ticked.

<img src="quelltext/assets/solidjak/seite/checkliste.webp" width="1000" alt="Checklist before saving, with zero point, clamping and tools" />

## What the milling part can do

| | |
|---|---|
| **2D** | facing, pocket, contour, slot, chamfer, adaptive, circular, thread, engraving, drilling |
| **3D** | roughing (adaptive and offset), parallel, contour, spiral, radial, scallop, flat and more |
| **Rest material** | with a smaller cutter, only where something was left |
| **Clamping** | several setups with reclamping, several identical parts, your own vises |
| **Libraries** | your own tools, your own mill, templates |
| **Checks** | travel, rapids in material, spindle speed, holder and vise. If something is found, there is a message instead of a file |
| **Output** | Mach4, metric (G21), 3 axes, plus a setup sheet and a checklist |

The milling workspace itself is in German so far; help with a translation is welcome.

> [!WARNING]
> **Before milling:** use at your own risk. Check every G-code program yourself: simulate it, run it in the
> air, then try it in soft material. Solid JAK only knows the numbers you enter, not your real setup.

## Download and set up

1. Download the ZIP for your system under [Releases](../../releases/latest): **Mac** (Apple silicon, macOS 11 or
   newer), **Windows** (64-bit) or **Linux** (64-bit, glibc 2.35 or newer).
2. Unpack it and start the installer, “Solid JAK installieren”. An illustrated guide in English is included.
3. Switch to the “CAM JAK” workspace, open **Verwalten ▸ Maschinenbibliothek** (machine library) and enter
   your mill once: travel, table, spindle. There is no G-code before that.

Mac and Windows show a warning at the first start because the programs are not registered with Apple and
Microsoft. The guide explains what to do.

In the folder `quelltext` (source code), build it yourself with `cargo run --release -p solidcraft`.

## Licence

MIT, © 2026 JAK, see [LIZENZ.txt](LIZENZ.txt). SolidCraft: © 2026 SolidCraft contributors, [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE). All other parts: [THIRD-PARTY-LICENSES.txt](quelltext/THIRD-PARTY-LICENSES.txt) and
[ATTRIBUTION.md](quelltext/ATTRIBUTION.md).
