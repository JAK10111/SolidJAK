#!/usr/bin/env python3
"""Unterschreibt ein Solid-JAK-Paket, damit der Update-Knopf es annimmt.

  paket_signieren.py schluessel <datei>             neues Schlüsselpaar; druckt den öffentlichen Teil
  paket_signieren.py liste <ordner> <angaben.json>  schreibt <ordner>/update.json mit allen Prüfsummen
  paket_signieren.py unterschreiben <schluessel> <datei>   schreibt <datei>.minisig

Das Format ist das von minisign (https://jedisct1.github.io/minisign/). Der geheime Schlüssel
gehört nie ins Paket und nie in den Quellcode.
"""
import base64
import hashlib
import json
import os
import pathlib
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat


def load(path):
    raw = base64.b64decode(pathlib.Path(path).read_text().split()[-1])
    return raw[:8], Ed25519PrivateKey.from_private_bytes(raw[8:])


def public(number, key):
    raw = key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    return base64.b64encode(b"Ed" + number + raw).decode()


def new_key(path):
    number, seed = os.urandom(8), os.urandom(32)
    with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as f:
        f.write("Solid JAK: geheimer Schluessel fuer Updates, nie weitergeben\n" + base64.b64encode(number + seed).decode() + "\n")
    print(public(number, Ed25519PrivateKey.from_private_bytes(seed)))


def listing(folder, about):
    folder = pathlib.Path(folder)
    d = json.loads(pathlib.Path(about).read_text())
    d["files"] = {}
    for p in sorted(folder.rglob("*")):
        if p.is_symlink():
            sys.exit(f"Verknüpfungen gehören nicht ins Paket: {p}")
        if p.is_file() and p.name not in ("update.json", "update.json.minisig"):
            h = hashlib.sha256()
            with p.open("rb") as f:
                while chunk := f.read(1 << 20):
                    h.update(chunk)
            d["files"][p.relative_to(folder).as_posix()] = {"sha256": h.hexdigest(), "size": p.stat().st_size, "run": bool(p.stat().st_mode & 0o100)}
    (folder / "update.json").write_text(json.dumps(d, ensure_ascii=False, indent=1) + "\n")


def sign(key_file, path):
    number, key = load(key_file)
    path = pathlib.Path(path)
    sig = key.sign(hashlib.blake2b(path.read_bytes()).digest())
    comment = "Solid JAK Update"
    whole = key.sign(sig + comment.encode())
    text = ["untrusted comment: Solid JAK", base64.b64encode(b"ED" + number + sig).decode(), f"trusted comment: {comment}", base64.b64encode(whole).decode()]
    pathlib.Path(f"{path}.minisig").write_text("\n".join(text) + "\n")


if __name__ == "__main__":
    {"schluessel": new_key, "liste": listing, "unterschreiben": sign}[sys.argv[1]](*sys.argv[2:])
