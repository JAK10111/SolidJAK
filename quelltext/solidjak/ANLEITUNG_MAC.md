# Solid JAK 31 · Installieren auf dem Mac (Apple Silicon)

SolidCraft darin ist 0.78.0.

## Installieren (ohne Terminal, auch auf einem fremden Mac)

1. `Solid JAK 31.zip` entpacken (Doppelklick).
2. Im Ordner „Solid JAK 31“ `Solid JAK installieren` doppelklicken.
3. Beim ersten Mal meldet macOS, dass es den Entwickler nicht prüfen kann. Auf „Fertig“ klicken, Systemeinstellungen > Datenschutz & Sicherheit öffnen, unten auf „Dennoch öffnen“ klicken. „Lies mich zuerst“ zeigt das als kleinen Film.
4. Im Fenster weiterklicken. Kreise, Balken und Protokoll zeigen gemessene Bytes und fertige Dateien.

Voraussetzung: Mac mit Apple-Chip. Es wird nichts gebaut und nichts aus dem Internet geladen. Die Freigabe in Schritt 3 fällt erst weg, wenn der Installer bei Apple angemeldet ist (Apple Developer Program).

## Spätere Updates

Hilfe > „Nach Updates suchen“ sieht in der öffentlichen Ablage bei GitHub nach, danach jeden Tag von selbst. Ein Zugangscode ist nicht nötig, und gesendet wird nichts über dich oder deine Teile. Der alte Weg über ein ZIP in „Downloads“ geht weiter. Solid JAK zeigt, was sich beim Zeichnen und was sich beim Fräsen ändert, beendet sich nach der Rückfrage zu Ungespeichertem, sichert die alte Version, tauscht und öffnet sich wieder. Angenommen wird nur ein Paket mit unserer Unterschrift.

## Was der Installer macht

- Er prüft den Mac, den freien Platz, das Paket und ob Solid JAK geschlossen ist.
- Er kopiert die alte App nach `~/SolidJAK-Sicherungen/<Datum>-vor-Update-31/`, legt die neue daneben, prüft sie und tauscht erst dann. Geht etwas schief, bleibt oder kommt die alte zurück.
- Er installiert dorthin, wo Solid JAK schon liegt, sonst nach „Programme“.
- „Deinstallieren“ entfernt das Programm. Konstruktionen, G-Code und Wiederherstellungsdateien bleiben immer.

## Zurück zur alten Version

Die App aus dem Ordner unter `~/SolidJAK-Sicherungen` nach „Programme“ in deinem Benutzerordner ziehen und das Ersetzen bestätigen.

Zeichnungen, die mit 31 gespeichert wurden, öffnet eine ältere Version mit dem Hinweis, dass sie aus einer neueren stammen. Eine eigene Fräse kennt sie nicht: Bis Version 30 prüft Solid JAK immer mit der JAK Fräse.

## Eigene Fräse eintragen

Einmal je Rechner, vorher gibt es keinen G-Code: Arbeitsbereich CAM JAK > Verwalten > Maschinenbibliothek > „Eigene Fräse“.

1. Verfahrwege X, Y, Z wie die Softlimits in der Steuerung.
2. Tischgröße.
3. Maschine auf Maschinen-Null fahren (alle drei Achsen) und messen, wie hoch die Spindelnase ohne Halter über dem Tisch steht. Dazu, wenn der Verfahrweg nicht mittig über dem Tisch liegt, den Abstand der Spindelmitte zur linken und zur vorderen Tischkante.
4. Drehzahl, Vorschub und Eilgang, dann „Übernehmen“.

Säule, Portal, Schläuche und Kabel kennt Solid JAK nicht. Neue Programme immer erst in der Luft abfahren.

## Vor dem Fräsen

1. Die Checkliste vor dem Speichern an der Maschine durchgehen: Nullpunkt, Spannung, Werkzeuge, tiefster Punkt.
2. Die Simulation ansehen, bei mehreren Setups alle nacheinander. Bei einer Sperre nennt der Postprozess die Bearbeitung oder die Zeile.
3. Ein neues Programm zuerst mit Abstand über dem Werkstück laufen lassen.

Mit mehreren Setups in einer Datei ist der Nullpunkt der nächsten Aufspannung (z. B. G55) schon in der Pause aktiv. Vor dem Nullen in Mach4 trotzdem nachsehen, welcher Nullpunkt angezeigt wird.

Die Kontrolle liest den erzeugten Mach4-Code zurück und vergleicht ihn mit der Planung und dem Maschinenmodell. Sie kennt nicht die echte Aufspannung und keine Daten aus Mach4. Ohne eingetragenes Spannmittel darf ein Durchgangsloch bis 5 mm unter das Rohteil gehen: darunter muss Luft oder eine Opferplatte sein. Eine eigene Fräse und „Nur Restmaterial“ sind mit Simulationen geprüft, nicht an einer echten Maschine: erst Simulation, dann Luftschnitt, dann weiches Material.

Freier manueller G-Code („Durchreichen“) und feste Bohrzyklen (G73, G81, G83) bleiben für die Ausgabe gesperrt, weil ihre Bewegungen nicht sicher simuliert werden können. Die Einzelbewegungen zum Bohren gehen.

## Selbst bauen

Siehe [AUFBAU.md](AUFBAU.md).
