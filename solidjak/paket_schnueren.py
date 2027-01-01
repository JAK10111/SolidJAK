#!/usr/bin/env python3
"""Schnürt das Paket für Windows oder Linux.

  paket_schnueren.py <windows|linux> <solidcraft> <solidcraft-cli> <solidjak-installer> <Anleitung.html> <Zielordner>

Der Installer ist eine einzige Datei: hinten hängt das Programm als ZIP daran, mit Prüfliste
(installer/src/setup.rs, `own_zip`). Unterschrieben wird danach mit paket_signieren.py, und zwar
nur dort, wo der geheime Schlüssel liegt.
"""
import hashlib
import pathlib
import shutil
import sys
import zipfile

try:
    # Packt das gleiche Format rund 3 % kleiner (pip install deflate). Ohne das Modul geht es auch.
    import deflate

    class Dicht:
        """Sammelt die Datei und packt sie am Ende in einem Stück."""

        def __init__(self, *_):
            self.data = []

        def compress(self, data):
            self.data.append(data)
            return b""

        def flush(self):
            return bytes(deflate.deflate_compress(b"".join(self.data), 12))

    zipfile._get_compressor = Dicht
except ImportError:
    print("Hinweis: ohne das Modul deflate wird das Paket etwas größer")

ROOT = pathlib.Path(__file__).resolve().parent.parent
NAMES = {
    # Ordner des Programms (os.rs, APP), Programm, Befehlszeile, Entfernen, Installer
    "windows": ("Solid JAK", "SolidJAK.exe", "solidcraft-cli.exe", "Solid JAK entfernen.exe", "Solid JAK installieren.exe"),
    "linux": ("solid-jak", "SolidJAK", "solidcraft-cli", "Solid JAK entfernen", "Solid JAK installieren"),
}
LICENSES = ["LIZENZ.txt", "LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "ATTRIBUTION.md", "THIRD-PARTY-LICENSES.txt", "solidjak/installer/BAUSTEINE.txt", "solidjak/installer/ui/OFL-Inter.txt", "solidjak/installer/ui/OFL-Saira.txt"]


def main(system, app, cli, installer, guide, out):
    folder, exe, cli_name, remove, name = NAMES[system]
    out = pathlib.Path(out)
    if out.exists() and any(out.iterdir()):
        sys.exit(f"{out} ist nicht leer")
    out.mkdir(parents=True, exist_ok=True)
    # Name im Paket, Quelle, ausführbar
    files = [(exe, app, True), (cli_name, cli, True), (remove, installer, True), ("Anleitung.html", guide, False)]
    files += [(f"Lizenzen/{pathlib.Path(l).name}", ROOT / l, False) for l in LICENSES]
    single = out / name
    shutil.copyfile(installer, single)
    sums = []
    with zipfile.ZipFile(single, "a", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for inner, source, run in files:
            data = pathlib.Path(source).read_bytes()
            sums.append(f"{hashlib.sha256(data).hexdigest()}  {inner}")
            info = zipfile.ZipInfo(f"{folder}/{inner}", (2026, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = (0o100755 if run else 0o100644) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, data)
        z.writestr("SHA256SUMS", "\n".join(sums) + "\n")
    single.chmod(0o755)
    print(f"{single}: {single.stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    main(*sys.argv[1:])
