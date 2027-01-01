#!/bin/bash
# Prüft den CAM-Kern und baut "Solid JAK.app" nach target/. Installiert nichts (das macht
# der Installer, siehe paket_bauen_mac.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export RUSTUP_TOOLCHAIN=1.100.1
export CARGO_TARGET_DIR="$PWD/target"
command -v cargo >/dev/null || { echo "FEHLER: Rust fehlt. Siehe ANLEITUNG_MAC.md, Schritt 1."; exit 1; }
cargo --version
# Was schon auf dem Mac liegt, wird ohne Internet benutzt.
cargo fetch --locked --offline >/dev/null 2>&1 || { echo "==> Fehlende Bausteine laden (Internet nötig)"; cargo fetch --locked; }
echo "==> CAM-Kern prüfen"
CARGO_PROFILE_TEST_OPT_LEVEL=2 CARGO_PROFILE_TEST_DEBUG=0 RUST_MIN_STACK=8388608 cargo test --locked -p solidjak-cam
echo "==> Solid JAK bauen"
cargo build --locked --release -p solidcraft -p solidcraft-cli
APP="$CARGO_TARGET_DIR/Solid JAK.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/solidcraft "$APP/Contents/MacOS/SolidJAK"
cp target/release/solidcraft-cli "$APP/Contents/MacOS/solidcraft-cli"
cp solidjak/SolidJAK.icns "$APP/Contents/Resources/SolidJAK.icns"
sed 's/@VERSION@/0.78.31/g' solidjak/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"
# Ohne Signatur startet auf Apple-Chips nichts: lokale Signatur, nur für diesen Mac.
codesign --force --sign - "$APP/Contents/MacOS/solidcraft-cli"
codesign --force --sign - "$APP"
codesign --verify --strict --deep "$APP"
echo "Gebaut: $APP"
