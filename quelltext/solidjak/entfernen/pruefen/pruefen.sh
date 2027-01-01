#!/bin/bash
# Prüft „Solid JAK entfernen“ auf dem Mac in einem nachgestellten Benutzerordner. Fasst sonst nichts an.
set -u
P="$HOME/SolidJAK/Update27-Pruefung/entfernen"; echt="$HOME"
cd "$P" || exit 1
rm -rf "$P/auspacken" "$P/heim"; mkdir auspacken
/usr/bin/ditto -x -k "$P/Solid JAK entfernen.zip" auspacken || exit 1
APP="$P/auspacken/Solid JAK entfernen.app"; B="$APP/Contents/MacOS/SolidJAK-Entfernen"
echo "== Signatur"; codesign --verify --deep --strict -vv "$APP" 2>&1; xattr -lr "$APP" | head -3
stand(){ for d in "$echt/SolidJAK" "$echt/SolidJAK-Sicherungen" "$echt/Applications" "$echt/Library/Application Support/SolidCraft" "$echt/Library/Application Support/Solid-JAK"; do [ -e "$d" ] && ls -la "$d" | grep -vE 'Update27-Pruefung|DS_Store'; done; shasum "$echt/Library/Application Support/Claude/claude_desktop_config.json" "$echt/.claude.json" 2>/dev/null | cut -c1-12; ls "$echt/.cargo" "$echt/.rustup" 2>/dev/null; }
stand > vorher.txt
echo "== Was es auf dem echten Mac fände (nur ansehen)"; time "$B" --ohne-fenster
echo "== Probe im Prüfordner"; bash "$P/heim.sh" "$P/heim" ; H="$P/heim"
mkdir -p "$H/SolidJAK"; cp -R "$APP" "$H/SolidJAK/"; cp "$P/Solid JAK entfernen.zip" "$H/SolidJAK/"
(cd "$H" && find . \( -type f -o -type l \) | grep -vE '/y[0-9]+$|deps/x' | sort) > heim_vorher.txt
time HOME="$H" SOLIDJAK_PROBE=1 "$H/SolidJAK/Solid JAK entfernen.app/Contents/MacOS/SolidJAK-Entfernen" --ohne-fenster --entfernen
sleep 4
echo "== Übrig im Prüfordner"; (cd "$H" && find . \( -type f -o -type l \) | sort; ls -a; cat "Library/Application Support/Claude/claude_desktop_config.json"; cat .codex/config.toml)
echo "== Echter Papierkorb-Weg, auf einem Disk-Image mit eigenem Papierkorb"
hdiutil create -quiet -ov -size 300m -fs APFS -volname SolidJAK-Pruefung "$P/bild.dmg" && mkdir -p "$P/bild" && hdiutil attach -quiet -nobrowse -mountpoint "$P/bild" "$P/bild.dmg" && {
  bash "$P/heim.sh" "$P/bild/heim"
  HOME="$P/bild/heim" SOLIDJAK_PROBE=papierkorb "$B" --ohne-fenster --entfernen | tail -25
  echo "-- im Papierkorb des Images:"; find "$P/bild/.Trashes/$(id -u)" -maxdepth 2 2>&1; ls -a "$P/bild/heim"
  hdiutil detach -quiet "$P/bild" && rm -f "$P/bild.dmg" && rmdir "$P/bild"; }
stand > nachher.txt; echo "== Echter Mac unverändert?"; cmp vorher.txt nachher.txt && echo JA; wc -l vorher.txt
echo "== Fenster kurz öffnen (nur Suche im Prüfordner)"; /usr/bin/ditto -x -k "$P/Solid JAK entfernen.zip" auspacken # die Läufe davor haben das Programm mit entfernt
bash "$P/heim.sh" "$P/heim"
HOME="$H" SOLIDJAK_PROBE=1 "$B" > fenster.txt 2>&1 & F=$!; sleep 5; ps -o pid,rss,etime,comm -p $F; kill $F; cat fenster.txt; ls "$H/SolidJAK" "$H/Applications"
rm -rf "$P/heim"
