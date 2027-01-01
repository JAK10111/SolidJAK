#!/bin/bash
# Schnürt aus der gebauten App (app_bauen_mac.sh) den Installer und die Datei zum Weitergeben:
#   target/paket/Solid JAK 31/     Installer, „Lies mich zuerst“ und Lizenzen
#   <Zielordner>/Solid JAK 31.dmg  dasselbe als eine Datei
#   Aufruf:  bash paket_bauen_mac.sh [Zielordner]
set -euo pipefail
cd "$(dirname "$0")/.."
ZIEL="${1:-$PWD/target/paket}"
export PATH="$HOME/.cargo/bin:$PATH"
export RUSTUP_TOOLCHAIN=1.100.1
unset CARGO_TARGET_DIR
APP="$PWD/target/Solid JAK.app"
[ -x "$APP/Contents/MacOS/SolidJAK" ] || { echo "FEHLER: Erst app_bauen_mac.sh ausführen."; exit 1; }

echo "==> Installer bauen"
(cd solidjak/installer &&
  { cargo fetch --locked --offline >/dev/null 2>&1 || { echo "==> Fehlende Bausteine laden (Internet nötig)"; cargo fetch --locked; }; } &&
  cargo test --locked && cargo build --locked --release)

ORDNER="$PWD/target/paket/Solid JAK 31"
rm -rf "$ORDNER"
INST="$ORDNER/Solid JAK installieren.app"
INHALT="$INST/Contents/Resources/payload"
mkdir -p "$INST/Contents/MacOS" "$INHALT"
cp solidjak/installer/target/release/solidjak-installer "$INST/Contents/MacOS/SolidJAK-Installer"
cp solidjak/SolidJAK.icns "$INST/Contents/Resources/SolidJAK.icns"
cp solidjak/installer/Info.plist "$INST/Contents/Info.plist"
plutil -lint "$INST/Contents/Info.plist"
printf 'APPL????' > "$INST/Contents/PkgInfo"
ditto "$APP" "$INHALT/Solid JAK.app"
# Prüfliste: daran erkennt der Installer ein beschädigtes Paket.
(cd "$INHALT/Solid JAK.app" && find . -type f -print0 | xargs -0 shasum -a 256 | sed 's|  \./|  |' | sort -k 2 > ../SHA256SUMS)
[ -s "$INHALT/SHA256SUMS" ] || { echo "FEHLER: Die Prüfliste ist leer."; exit 1; }
codesign --force --sign - "$INST"
codesign --verify --strict --deep "$INST"

cp "solidjak/installer/target/Lies mich zuerst.html" "$ORDNER/1. Lies mich zuerst.html"
mkdir -p "$ORDNER/Lizenzen"
cp LIZENZ.txt LICENSE-MIT LICENSE-APACHE NOTICE ATTRIBUTION.md THIRD-PARTY-LICENSES.txt "$ORDNER/Lizenzen/"
cp solidjak/installer/ui/OFL-*.txt "$ORDNER/Lizenzen/"
cp solidjak/installer/BAUSTEINE.txt "$ORDNER/Lizenzen/Bausteine im Installer.txt"

echo "==> Datei zum Weitergeben schnüren"
mkdir -p "$ZIEL"
TEMP="$PWD/target/paket/neu.dmg"
rm -f "$TEMP"
hdiutil create -quiet -volname "Solid JAK 31" -srcfolder "$ORDNER" -format UDZO "$TEMP"
mv -f "$TEMP" "$ZIEL/Solid JAK 31.dmg"
echo "Fertig: $ORDNER"
echo "Zum Weitergeben: $ZIEL/Solid JAK 31.dmg"
