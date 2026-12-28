#!/usr/bin/env python3
"""Auditoría pre-compilación del catálogo de tweaks de KaelOS.

Comprueba `data/tweaks_catalog.json` contra las reglas del catálogo, las del
Game Booster y el código Rust: cada entrada debe tener su handler registrado, su
test de ida y vuelta y su etiqueta anti-cheat.

Uso:  python scripts/audit_tweaks.py        (código de salida 0 = sin fallos)
Solo biblioteca estándar; no escribe nada.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CATALOG = ROOT / "data" / "tweaks_catalog.json"
SRC = ROOT / "src-tauri" / "src"
TWEAKS = SRC / "core" / "tweaks"

ID_RE = re.compile(r"^[a-z0-9_]+\.[a-z0-9_]+\.[a-z0-9_]+$")
CATEGORIES = {"system", "power", "network", "gpu", "memory", "services", "privacy", "cpu_topology", "storage", "input", "ui"}
RISKS = {"safe", "moderate", "advanced"}
TARGET_KINDS = {"registry", "service", "power_setting", "power_scheme", "dns"}
REG_TYPES = {"REG_SZ", "REG_EXPAND_SZ", "REG_BINARY", "REG_DWORD", "REG_QWORD", "REG_MULTI_SZ"}
REQUIRES = {
    "gpu_vendor": lambda v: v in (None, "nvidia", "amd", "intel"),
    "hybrid_cpu": lambda v: v is None or isinstance(v, bool),
    "multi_l3": lambda v: v is None or isinstance(v, bool),
    "asymmetric_x3d": lambda v: v is None or isinstance(v, bool),
    "min_windows_build": lambda v: v is None or type(v) is int,
    "desktop": lambda v: v is None or isinstance(v, bool),
    "admin": lambda v: isinstance(v, bool),
}
FIELDS = {
    "id", "name", "category", "risk", "anticheat_safe", "anticheat_notes", "requires",
    "needs_reboot", "targets", "description", "expected_impact", "warnings", "booster",
    "rust_handler", "tests", "added_in",
}
# Valores de controlador que solo tienen sentido con una GPU concreta.
VENDOR_VALUES = {"powermizer": "nvidia", "perflevelsrc": "nvidia", "enableulps": "amd"}
# Servicios y drivers que ningún tweak puede nombrar como destino (lista roja).
ANTICHEAT = re.compile(r"\b(vgc|vgk|beservice|bedaisy)\b|easyanticheat|faceit|eaanticheat|\bace-", re.I)
# Nada de almacenamiento ni seguridad de arranque en el catálogo.
FORBIDDEN_PATHS = re.compile(
    r"deviceguard|hypervisorenforcedcodeintegrity|\\ci\\config|secureboot|image file execution options"
    r"|\\storahci|\\stornvme",
    re.I,
)
FPS_PROMISE = re.compile(r"\d+\s*(%\s*)?(de\s+)?(m[aá]s\s+)?fps|\+\s*\d+\s*fps", re.I)

# En el Registro, `New-Item -Force` recrea vacía una clave que ya existe (borra lo que otro ajuste escribió).
REG_NEW_ITEM = re.compile(r"\bNew-Item\b(?=.*-Force\b)(?!.*-ItemType\b)", re.I)

# Escrituras y borrados del Registro en un script: orden, ruta (literal o variable) y valor.
REG_LITERAL = re.compile(r"""(['"])(HK(?:LM|CU):?\\.*?)\1""", re.I)
REG_ASSIGN = re.compile(r"\$(\w+)(?:\s*,\s*\$\w+)?\s*(?:=|\bin\b)\s*(.*(?:\n\s*else\b.*)?)")
REG_WRITE = re.compile(r"\b(Set-ItemProperty|New-ItemProperty|Remove-ItemProperty|Remove-Item|reg(?:\.exe)?\s+(?:add|delete))\b(.*)", re.I)

errors: list[str] = []


def fail(who: str, message: str) -> None:
    errors.append(f"{who}: {message}")


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def rust_fn_exists(dotted: str) -> bool:
    """`core::tweaks::catalog::tests::nombre` → `fn nombre` o entrada de `roundtrips!`."""
    parts = dotted.split("::")
    if len(parts) < 3 or "tests" not in parts:
        return False
    module = SRC.joinpath(*parts[: parts.index("tests")])
    file = module.with_suffix(".rs")
    if not file.is_file():
        file = module / "mod.rs"
    if not file.is_file():
        return False
    code = read(file)
    name = re.escape(parts[-1])
    return bool(re.search(rf"\bfn {name}\s*\(", code) or re.search(rf"^\s*{name}\s*=>", code, re.M))


def check_handler(entry: dict, catalog_rs: str) -> None:
    who = entry["id"]
    match = re.fullmatch(r"core::tweaks::(\w+)::([A-Z0-9_]+)", entry["rust_handler"])
    if not match:
        fail(who, f"rust_handler con formato inesperado: {entry['rust_handler']}")
        return
    module, const = match.groups()
    file = TWEAKS / f"{module}.rs"
    if not file.is_file():
        fail(who, f"no existe {file.relative_to(ROOT)}")
        return
    code = read(file)
    start = re.search(rf"\bpub const {const}\b", code)
    if not start:
        fail(who, f"no existe `pub const {const}` en {module}.rs")
        return
    # La definición llega hasta la siguiente constante pública o los tests.
    following = re.search(r"\n(pub const |#\[cfg\(test\)\])", code[start.end():])
    body = code[start.start(): start.end() + following.start() if following else len(code)]
    if f'"{who}"' not in body:
        fail(who, f"`{const}` no declara este id")
    if not re.search(rf"&{module}::{const}\b", catalog_rs):
        fail(who, f"`{module}::{const}` no está registrado en HANDLERS")


def check_targets(entry: dict) -> None:
    who, requires, targets = entry["id"], entry["requires"], entry["targets"]
    if not targets:
        fail(who, "sin destinos declarados")
        return
    user_only = True
    for target in targets:
        kind = target.get("kind")
        if kind not in TARGET_KINDS:
            fail(who, f"tipo de destino desconocido: {kind}")
            continue
        if kind != "registry" or target.get("hive") != "HKCU":
            user_only = False
        if kind == "registry":
            if target.get("hive") not in ("HKLM", "HKCU"):
                fail(who, f"hive no válido: {target.get('hive')}")
            if target.get("type") not in REG_TYPES:
                fail(who, f"tipo REG no válido: {target.get('type')}")
            if not target.get("path") or "value" not in target or "data" not in target:
                fail(who, "destino de Registro incompleto (path/value/data)")
            if target.get("type") == "REG_DWORD" and not (type(target.get("data")) is int and 0 <= target["data"] <= 0xFFFFFFFF):
                fail(who, f"REG_DWORD fuera de rango: {target.get('data')!r}")
        text = json.dumps(target)
        if ANTICHEAT.search(text):
            fail(who, "el destino nombra un servicio o driver anti-cheat")
        if FORBIDDEN_PATHS.search(str(target.get("path", ""))):
            fail(who, f"ruta prohibida: {target.get('path')}")
        value = str(target.get("value", "")).lower()
        for prefix, vendor in VENDOR_VALUES.items():
            if value.startswith(prefix) and requires.get("gpu_vendor") != vendor:
                fail(who, f"`{target.get('value')}` exige requires.gpu_vendor = {vendor}")
        parking = str(target.get("setting", "")).startswith("CPMINCORES") or kind == "power_scheme"
        if parking and requires.get("asymmetric_x3d") is not False:
            fail(who, "el core parking exige requires.asymmetric_x3d = false")
    if user_only == requires.get("admin"):
        fail(who, f"requires.admin = {requires.get('admin')} no concuerda con los destinos")


def check_entry(entry: dict, catalog_rs: str) -> None:
    who = str(entry.get("id", "<sin id>"))
    missing = FIELDS - entry.keys()
    if missing:
        fail(who, f"faltan campos: {', '.join(sorted(missing))}")
        return
    if not ID_RE.match(who):
        fail(who, "el id no cumple <categoria>.<area>.<accion>")
    if entry["category"] not in CATEGORIES:
        fail(who, f"categoría desconocida: {entry['category']}")
    if entry["risk"] not in RISKS:
        fail(who, f"riesgo desconocido: {entry['risk']}")
    if not isinstance(entry["anticheat_safe"], bool):
        fail(who, "anticheat_safe debe ser true o false")
    if not str(entry["anticheat_notes"]).strip():
        fail(who, "anticheat_notes vacío")
    if not isinstance(entry["needs_reboot"], bool):
        fail(who, "needs_reboot debe ser true o false")

    requires = entry["requires"]
    for key, valid in REQUIRES.items():
        if key not in requires:
            fail(who, f"requires.{key} ausente")
        elif not valid(requires[key]):
            fail(who, f"requires.{key} no válido: {requires[key]!r}")
    for key in requires.keys() - REQUIRES.keys():
        fail(who, f"requires.{key} desconocido")

    # Game Booster: solo ajustes Safe y compatibles con anti-cheat durante la partida.
    if not isinstance(entry["booster"], bool):
        fail(who, "booster debe ser true o false")
    if entry["booster"] and (entry["risk"] != "safe" or not entry["anticheat_safe"]):
        fail(who, "booster solo admite riesgo safe y anticheat_safe = true")
    if entry["risk"] == "advanced" and not entry["warnings"]:
        fail(who, "un tweak advanced debe explicar su riesgo en warnings")

    for key in ("name", "description", "expected_impact"):
        if not str(entry[key]).strip():
            fail(who, f"{key} vacío")
    for text in (entry["name"], entry["description"], entry["expected_impact"], *entry["warnings"]):
        if FPS_PROMISE.search(text):
            fail(who, f"promete cifras de FPS: {text!r}")
    if entry["risk"] != "safe" and entry["needs_reboot"] is False and not entry["warnings"]:
        fail(who, "un tweak moderate/advanced debe explicar su riesgo en warnings")

    check_targets(entry)
    check_handler(entry, catalog_rs)
    if not entry["tests"]:
        fail(who, "sin test de ida y vuelta")
    for test in entry["tests"]:
        if not rust_fn_exists(test):
            fail(who, f"no existe el test {test}")


def unguarded_new_item(code: str) -> list[int]:
    """Líneas que crean una clave del Registro con -Force sin comprobar antes que no existe."""
    return [
        n for n, line in enumerate(code.splitlines(), 1)
        if (m := REG_NEW_ITEM.search(line.split("#")[0])) and "-not (Test-Path" not in line[: m.start()]
    ]


def registry_writes(code: str) -> list[tuple[int, str, str | None]]:
    """(línea, ruta, valor) de lo que un script escribe o borra; valor None = la clave entera, "$" = calculado.

    shortcut: solo rutas literales o variables asignadas con literales; ampliar si un script las
    construye de otra forma (hoy eso falla la auditoría, no pasa en silencio).
    """
    variables: dict[str, list[str]] = {}
    for m in REG_ASSIGN.finditer(code):
        variables.setdefault(m[1].lower(), []).extend(lit[1] for lit in REG_LITERAL.findall(m[2]))
    writes = []
    for number, line in enumerate(code.splitlines(), 1):
        m = REG_WRITE.search(line)
        if not m or line.lstrip().startswith("#"):
            continue
        command, rest = m[1].lower(), m[2]
        paths = [lit[1] for lit in REG_LITERAL.findall(rest)]
        if not paths and (var := re.match(r"\s+(?:-(?:Literal)?Path\s+)?\$(\w+)", rest)):
            paths = variables.get(var[1].lower(), [])
            if not paths and command != "remove-item":   # Remove-Item $x suele ser un archivo
                paths = ["$" + var[1]]
        name = re.search(r"(?:-Name|/v)\s+(?:'([^']*)'|\"([^\"]*)\"|([\w-]+)|\$)", rest, re.I)
        value = next((g for g in name.groups() if g), "$").lower() if name else None
        writes += [(number, path.replace(":", "", 1).rstrip("\\").lower(), value) for path in paths]
    return writes


def overlaps(path: str, value: str | None, target: tuple[str, str]) -> bool:
    """¿Escribir o borrar `path`/`value` toca el destino (ruta, valor) de un ajuste?"""
    pattern = r"[^\\]+".join(re.escape(part) for part in re.split(r"\$\w+", path))
    if value is None:
        return bool(re.match(pattern + r"(\\|$)", target[0]))   # la clave o una superior
    return bool(re.fullmatch(pattern, target[0])) and value in (target[1], "$")


def check_script_overlaps(catalog: list[dict]) -> None:
    """Un valor que gestiona un ajuste solo lo escribe la app: si lo pisa un script, `backups.db`
    ya no conoce el original y «Restaurar» dejaría otra cosa."""
    sample = "\n".join([
        r"$k = 'HKLM:\SOFTWARE\A'",
        "Set-ItemProperty -Path $k -Name V -Value 1",
        r"Remove-Item 'HKCU:\B' -Recurse",
        r"reg.exe add 'HKLM\C' /v W /d 0",
    ])
    assert registry_writes(sample) == [(2, r"hklm\software\a", "v"), (3, r"hkcu\b", None), (4, r"hklm\c", "w")]
    assert overlaps(r"hklm\a", "v", (r"hklm\a", "v")) and not overlaps(r"hklm\a", "v", (r"hklm\a", "w"))
    assert overlaps(r"hkcu\b", None, (r"hkcu\b\c", "x")) and not overlaps(r"hkcu\b", None, (r"hkcu\bc", "x"))
    assert overlaps(r"hklm\a\$x\b", "$", (r"hklm\a\1\b", "v"))

    targets = [
        (entry["id"], (f"{t['hive']}\\{t['path']}".lower(), str(t["value"]).lower()))
        for entry in catalog for t in entry.get("targets", []) if t.get("kind") == "registry"
    ]
    for file in (ROOT / "KaelOS-Playbook" / "Executables" / "Scripts").glob("*.ps1"):
        for line, path, value in registry_writes(file.read_text(encoding="utf-8-sig")):
            if path.startswith("$"):
                fail(f"{file.name}:{line}", f"ruta del Registro que la auditoría no sabe leer: {path}")
                continue
            for tweak_id in sorted({i for i, target in targets if overlaps(path, value, target)}):
                fail(f"{file.name}:{line}", f"toca un valor que gestiona {tweak_id}")


def check_versions() -> None:
    """Una sola versión en toda la publicación."""
    toml, js = r'^version = "([^"]+)"', r'"version": "([^"]+)"'
    files = {
        "package.json": js, "package-lock.json": js, "src-tauri/tauri.conf.json": js,
        "src-tauri/Cargo.toml": toml, "crates/kael_shell/Cargo.toml": toml,
        "KaelOS-Playbook/playbook.conf": r"<Version>([^<]+)<",
    }
    found = {name: m[1] if (m := re.search(pattern, read(ROOT / name), re.M)) else "?" for name, pattern in files.items()}
    if len(set(found.values())) != 1:
        fail("versión", ", ".join(f"{name} = {version}" for name, version in found.items()))


def check_playbook_scripts() -> None:
    assert unguarded_new_item("New-Item -Path $k -Force | Out-Null") == [1]
    assert not unguarded_new_item("if (-not (Test-Path $k)) { New-Item -Path $k -Force }\nNew-Item -ItemType Directory -Path $d -Force")
    for folder in ("Executables/Scripts", "Tools"):
        for file in (ROOT / "KaelOS-Playbook" / folder).rglob("*.ps1"):
            for line in unguarded_new_item(file.read_text(encoding="utf-8-sig")):
                fail(f"{file.name}:{line}", "New-Item -Force sin Test-Path vacía la clave si ya existe")


def main() -> int:
    try:
        catalog = json.loads(read(CATALOG))
        catalog_rs = read(TWEAKS / "catalog.rs")
        score_rs = read(SRC / "core" / "score.rs")
    except (OSError, ValueError) as error:
        print(f"AUDITORÍA: no se pudo leer la entrada: {error}")
        return 2
    if not isinstance(catalog, list) or not catalog:
        print("AUDITORÍA: el catálogo debe ser un array no vacío")
        return 2

    ids = [str(entry.get("id")) for entry in catalog]
    for duplicate in sorted({i for i in ids if ids.count(i) > 1}):
        fail(duplicate, "id duplicado")
    for entry in catalog:
        check_entry(entry, catalog_rs)

    table = re.search(r"static HANDLERS[^=]*=\s*\[(.*?)\];", catalog_rs, re.S)
    registered = re.findall(r"&(\w+)::([A-Z0-9_]+)", table.group(1)) if table else []
    declared = {str(entry.get("rust_handler")) for entry in catalog}
    for module, const in registered:
        if f"core::tweaks::{module}::{const}" not in declared:
            fail(f"{module}::{const}", "registrado en HANDLERS sin entrada en el catálogo")
    if not registered:
        fail("catalog.rs", "no se encontró la tabla HANDLERS")

    linked = re.search(r"fn tweak_for\b.*?\n}", score_rs, re.S)
    for tweak_id in re.findall(r'=>\s*"([a-z0-9_.]+)"', linked.group(0) if linked else ""):
        if tweak_id not in ids:
            fail("score.rs", f"enlaza con un tweak inexistente: {tweak_id}")

    check_playbook_scripts()
    check_script_overlaps(catalog)
    check_versions()

    if errors:
        print(f"AUDITORÍA: {len(errors)} fallo(s)")
        for message in errors:
            print(f"  - {message}")
        return 1
    print(f"AUDITORÍA OK: {len(catalog)} tweaks con handler, test de ida y vuelta y etiqueta anti-cheat.")
    return 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
