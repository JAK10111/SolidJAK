# WKS antasten · Status der Prüffassung

Die Ausgabe von M1031 ist eine **gesperrte Vorlage**. Das Projekt enthält keinen eingerichteten Anschluss an die reale Maschine. Ein Software-Stoppbefehl allein liefert in dieser Vorlage keine Freigabe für eine Messfahrt.

## Verhalten

- Der erste Maschinenbefehl ist M5. Die Vorlage enthält keine Aufforderung zu einem manuellen Tasttest und keinen Selbststart im Makroeditor.
- Vor der ersten Bewegung und vor weiteren Steuerbefehlen muss das Profil seine Bereitschaft bestätigen. Ein fehlendes, unlesbares oder unerwartetes Tastsignal bricht die Messung ab. Die beiden Antastungen müssen übereinstimmen.
- Die Vorlage liest vor dem Schreiben alle betroffenen Achswerte. Sie vergleicht die geschriebenen Werte durch Rücklesen. Bei einem Fehler versucht sie, sämtliche alten Werte wiederherzustellen und einzeln zu prüfen. Das ist keine atomare Transaktion der Maschinensteuerung.
- Die Freigabe wird nur nach erfolgreicher Prüfung angefordert. Nach Abbruch müssen Nullpunkt und Betriebsarten fachlich geklärt werden. Ein Fehler während der Rücksicherung kann die Werkstückkoordinaten unbestimmt lassen.

## Schnittstelle für die Maschinenintegration

`solidjak_probe_guard` ist eine **eigene, bisher nicht implementierte Profilschnittstelle**. Diese Funktionen gehören nicht zum Lieferumfang von Mach4. Sie müssen für die konkrete Steuerung separat entwickelt, geprüft und abgenommen werden. Alle Funktionen müssen im selben Lua-Kontext verfügbar sein und ausdrücklich den booleschen Wert true als Bestätigung liefern.

| Aufruf | Erforderliche Bedeutung |
|---|---|
| ready(inst) | Unabhängig bestätigter aktueller Spindelstillstand, geprüfter Taster und für diese Messung zulässiger Betriebszustand. Die Prüfung muss auch bei aktiver Bearbeitungssperre funktionieren. |
| begin(inst, wcs) | Vor der Messung normale Bearbeitung dauerhaft sperren. Eine frühere ungeklärte Messung muss auch nach Neustart gesperrt bleiben. |
| finish(inst, wcs) | Nur bei eindeutig erfolgreichem Abschluss die Sperre aufheben. Im Fehlerfall muss sie bestehen bleiben. |

Die Freigabe muss durch das Maschinenprofil selbst durchgesetzt werden. Das Makro kann fremde Programme oder einen extern gestarteten Zyklus nicht selbst sperren. Fehlende Hardwaremeldungen dürfen nicht durch feste Zeitwerte oder pauschale Bestätigungen ersetzt werden. Modale Zustände, Maßeinheiten, ausgewähltes Koordinatensystem, Steuerungsvariablen und die Reaktion des Bewegungscontrollers sind am konkreten System ungeprüft.

Grundlagen für die fachliche Gegenprüfung sind das [Mach4-Fräshandbuch](https://www.machsupport.com/wp-content/uploads/2014/05/Mach4%20Mill%20GCode%20Manual.pdf) und die [Mach4-Skriptanleitung](https://www.machsupport.com/wp-content/uploads/2014/05/Mach4%20Scripting%20Manual.pdf).
