"""Genera THIRD-PARTY-NOTICES.txt: licencias de lo que va compilado dentro de los ejecutables.

Uso: python scripts/third_party.py   (tras cambiar dependencias; necesita `npm install` y cargo)
Con --check no escribe: falla si el archivo no está al día.
"""
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-NOTICES.txt"
CRATES = ["src-tauri/Cargo.toml", "crates/kael_shell/Cargo.toml"]
NPM = ["react", "react-dom", "scheduler", "lucide-react", "@tauri-apps/api", "tailwindcss"]
LICENSE_FILE = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense)", re.I)


def linked_crates(manifest: str) -> list[dict]:
    """Paquetes que acaban en el binario: dependencias normales en Windows x64."""
    out = subprocess.run(
        ["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform=x86_64-pc-windows-msvc", f"--manifest-path={ROOT / manifest}"],
        capture_output=True, check=True, encoding="utf-8",
    ).stdout
    meta = json.loads(out)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, stack = {root}, [root]
    while stack:
        for dep in nodes[stack.pop()]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]) and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                stack.append(dep["pkg"])
    return [packages[i] for i in seen if i != root]


def texts(folder: Path) -> list[str]:
    files = sorted(f for f in folder.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))
    return [f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip() for f in files]


def main() -> int:
    rows: dict[str, tuple[str, str, str, list[str]]] = {}
    for manifest in CRATES:
        for p in linked_crates(manifest):
            licence = p["license"] or f"ver {p['license_file']}"
            rows[f"{p['name']} {p['version']}"] = (licence, p["repository"] or "", ", ".join(re.sub(r"\s*<.*?>", "", a) for a in p["authors"]), texts(Path(p["manifest_path"]).parent))
    for name in NPM:
        folder = ROOT / "node_modules" / name
        p = json.loads((folder / "package.json").read_text(encoding="utf-8"))
        repo = p.get("repository", "")
        rows[f"{name} {p['version']} (npm)"] = (p["license"], repo if isinstance(repo, str) else repo.get("url", ""), "", texts(folder))

    bodies: dict[str, tuple[str, list[str]]] = {}
    lines = [
        "AVISOS DE TERCEROS DE KAELOS",
        "",
        "KaelOS se distribuye con la licencia MIT (archivo LICENSE). Sus ejecutables incluyen los",
        "componentes de esta lista, cada uno con su propia licencia. Los textos completos van después,",
        "sin repetir los que son iguales. SQLite, incluido en rusqlite, es de dominio público.",
        "Las aplicaciones que instala el Playbook no van incluidas: se descargan de su origen oficial y",
        "tienen sus propias licencias. Sus nombres e iconos son de sus dueños.",
        "",
        "Generado con scripts/third_party.py; no editar a mano.",
        "",
    ]
    for name, (licence, url, authors, found) in sorted(rows.items(), key=lambda r: r[0].lower()):
        lines.append(f"- {name} | {licence} | {url}" + (f" | {authors}" if authors else ""))
        for body in found:
            key = hashlib.sha256(re.sub(r"\s+", " ", body).encode()).hexdigest()
            bodies.setdefault(key, (body, []))[1].append(name)
    for body, names in sorted(bodies.values(), key=lambda b: b[1][0].lower()):
        lines += ["", "=" * 80, ", ".join(names), "=" * 80, "", body]
    text = "\n".join(lines) + "\n"

    missing = [n for n, r in rows.items() if not r[3]]
    print(f"{len(rows)} componentes, {len(bodies)} textos, {len(missing)} sin archivo de licencia propio, {len(text) // 1024} KB")
    if "--check" in sys.argv:
        ok = OUT.exists() and OUT.read_text(encoding="utf-8") == text
        print("al día" if ok else "DESFASADO: ejecuta python scripts/third_party.py")
        return 0 if ok else 1
    OUT.write_text(text, encoding="utf-8", newline="\n")
    return 0


sys.exit(main())
