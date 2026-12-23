"""Reúne las licencias de las bibliotecas de Rust que terminan dentro de FlyWave.exe.

Uso: python scripts/rust-licenses.py   (después de cambiar dependencias)
Salida: licenses/rust-dependencies.txt
"""
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
NAMES = ("license", "licence", "copying", "notice", "unlicense")

meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET],
    cwd=ROOT, check=True, capture_output=True).stdout)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# Solo dependencias normales: las de compilación y de pruebas no van en el programa.
root = next(i for i, p in packages.items() if p["name"] == "flywave")
seen, queue = set(), [root]
while queue:
    current = queue.pop()
    if current in seen:
        continue
    seen.add(current)
    for dep in nodes[current]["deps"]:
        if any(k["kind"] is None for k in dep["dep_kinds"]):
            queue.append(dep["pkg"])
seen = {i for i in seen if packages[i]["source"] or "vendor" in Path(packages[i]["manifest_path"]).parts}

listing, texts, missing = [], {}, []
for pkg in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    label = f"{pkg['name']} {pkg['version']}"
    listing.append(f"{label} - {pkg['license'] or 'ver archivo de licencia'} - {pkg['repository'] or ''}".rstrip(" -"))
    folder = Path(pkg["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.lower().startswith(NAMES)]
    if not files:
        missing.append(label)
    for f in files:
        text = "\n".join(line.rstrip() for line in f.read_text("utf-8", "replace").splitlines()).strip()
        texts.setdefault(text, []).append(label)

out = ["Bibliotecas de Rust incluidas en Fly Wave", "=" * 40, "", *listing, ""]
for text, users in texts.items():
    out += ["", "=" * 78, "Usada por: " + ", ".join(dict.fromkeys(users)), "=" * 78, "", text]
(ROOT / "licenses" / "rust-dependencies.txt").write_text("\n".join(out) + "\n", "utf-8", newline="\n")
print(f"{len(listing)} bibliotecas, {len(texts)} textos. Sin archivo de licencia propio: {', '.join(missing) or 'ninguna'}")
