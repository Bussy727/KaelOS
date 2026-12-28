"""Genera el emblema de KaelOS (Concepto 3, «Hyper K / Continuous Line»): una K de cinta hecha con
una banda diagonal y una línea continua entrelazadas, en violeta con degradado sobre transparente.

La línea sale de la esquina superior izquierda, hace un chevrón, baja por el asta, dobla en la barra
central, baja en diagonal al brazo inferior y vuelve por abajo. Sus dos extremos pasan POR DEBAJO de
la banda y la barra central pasa POR ENCIMA (entrelazado).

Salidas:
- src-tauri/assets/icon.png (1024x1024): fuente de `npx tauri icon src-tauri/assets/icon.png`.
- src-tauri/icons/icon.ico: 16, 24, 32, 48, 64, 128 y 256 px con alfa. Se escribe a mano para que los
  tamaños pequeños (<= 32 px) lleven un trazo más grueso y sin huecos. Ejecutar este script
  DESPUÉS de `npx tauri icon`, que también escribe icon.ico.
- data/branding/kaelos_logo.svg: el mismo emblema en vectorial (máscaras para el entrelazado).

Las mismas coordenadas (caja de 0 a 100) las usan kael_shell (`canvas::KAEL_BAND`/`KAEL_LINE`) y la
barra de título de la app (`Titlebar.tsx`).
"""

import io
import math
import struct
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent


def _to(x, y):
    """Del boceto de referencia (píxeles) a la caja de 0 a 100, centrado."""
    s = 590 / 80
    return (round((x - 395) / s + 50, 1), round((y - 365) / s + 50, 1))


BAND = [_to(*p) for p in [(100, 485), (475, 100), (690, 100), (100, 620)]]  # cerrada
# Curva del asta a la barra central: cuarto de círculo de radio 8 (de abajo a la derecha).
_ARC = [(round(18 + 8 * math.cos(math.radians(a)), 1), round(46.1 + 8 * math.sin(math.radians(a)), 1)) for a in range(180, 89, -15)]
LINE = [_to(*p) for p in [(220, 366), (220, 225), (100, 100)]] + _ARC + [_to(*p) for p in [
    (400, 395), (440, 415), (640, 630), (470, 630), (292, 447)]]
OVER = LINE[3:len(LINE) - 3]  # del asta a la diagonal: pasa por encima de la banda
KNOCK = [LINE[len(_ARC) + 2], LINE[len(_ARC) + 3]]  # barra central; hueco que abre en la banda
STROKE = 4.8  # grosor, en la caja de 100
GAP = 2.0  # hueco del entrelazado a cada lado del trazo
STOPS = [(0.0, (0xA7, 0x8B, 0xFA)), (0.35, (0x8B, 0x5C, 0xF6)), (1.0, (0x6D, 0x28, 0xD9))]


def gradient(size):
    """Degradado diagonal (arriba a la izquierda -> abajo a la derecha)."""
    y, x = np.mgrid[0:size, 0:size] / max(size - 1, 1)
    t = (x + y) / 2
    rgb = np.zeros((size, size, 3))
    for (t0, c0), (t1, c1) in zip(STOPS, STOPS[1:]):
        m = (t >= t0) & (t <= t1)
        f = ((t - t0) / (t1 - t0))[m][:, None]
        rgb[m] = np.array(c0) * (1 - f) + np.array(c1) * f
    return rgb


def _stroke(draw, pts, width, fill, closed=False):
    pts = pts + pts[:1] if closed else pts
    draw.line(pts, fill=fill, width=round(width), joint="curve")
    r = width / 2
    for x, y in (pts if closed else (pts[0], pts[-1])):  # remates redondos
        draw.ellipse((x - r, y - r, x + r, y + r), fill=fill)


def render(size, small=False):
    """RGBA del emblema a `size` px (supermuestreo x4). `small`: trazo grueso y sin entrelazado."""
    ss = size * 4
    k = ss / 100
    pts = lambda poly: [(x * k, y * k) for x, y in poly]
    w = STROKE * (1.6 if small else 1) * k
    g = GAP * k
    mask = Image.new("L", (ss, ss), 0)
    d = ImageDraw.Draw(mask)
    _stroke(d, pts(LINE), w, 255)
    if not small:
        _stroke(d, pts(BAND), w + 2 * g, 0, closed=True)
    _stroke(d, pts(BAND), w, 255, closed=True)
    if not small:
        _stroke(d, pts(KNOCK), w + 2 * g, 0)
        _stroke(d, pts(OVER), w, 255)
    alpha = np.asarray(mask.resize((size, size), Image.LANCZOS), dtype=np.uint8)
    rgba = np.dstack([gradient(size).round().astype(np.uint8), alpha])
    return Image.fromarray(rgba, "RGBA")


def write_ico(path, sizes=(16, 24, 32, 48, 64, 128, 256)):
    pngs = []
    for s in sizes:
        buf = io.BytesIO()
        render(s, small=s <= 32).save(buf, "PNG")
        pngs.append((s, buf.getvalue()))
    head = struct.pack("<HHH", 0, 1, len(pngs))
    off = 6 + 16 * len(pngs)
    entries = b""
    for s, data in pngs:
        entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), off)
        off += len(data)
    path.write_bytes(head + entries + b"".join(d for _, d in pngs))


def _path(poly, closed=False):
    return " ".join(f"{'M' if i == 0 else 'L'}{x:g} {y:g}" for i, (x, y) in enumerate(poly)) + (" Z" if closed else "")


def write_svg(path):
    stops = "".join(f'<stop offset="{t:g}" stop-color="#{r:02X}{g:02X}{b:02X}"/>' for t, (r, g, b) in STOPS)
    cut = STROKE + 2 * GAP
    common = 'fill="none" stroke-linejoin="round" stroke-linecap="round"'
    path.write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="512" height="512">\n'
        "  <title>KaelOS</title>\n  <defs>\n"
        f'    <linearGradient id="k" x1="0" y1="0" x2="1" y2="1">{stops}</linearGradient>\n'
        f'    <mask id="under"><rect width="100" height="100" fill="#fff"/><path d="{_path(BAND, True)}" {common} stroke="#000" stroke-width="{cut:g}"/></mask>\n'
        f'    <mask id="over"><rect width="100" height="100" fill="#fff"/><path d="{_path(KNOCK)}" {common} stroke="#000" stroke-width="{cut:g}"/></mask>\n'
        "  </defs>\n"
        f'  <g {common} stroke="url(#k)" stroke-width="{STROKE:g}">\n'
        f'    <path d="{_path(LINE)}" mask="url(#under)"/>\n'
        f'    <path d="{_path(BAND, True)}" mask="url(#over)"/>\n'
        f'    <path d="{_path(OVER)}"/>\n'
        "  </g>\n</svg>\n",
        encoding="utf-8",
    )


def main():
    print("BAND", BAND)
    print("LINE", LINE)
    render(1024).save(ROOT / "src-tauri" / "assets" / "icon.png")
    write_ico(ROOT / "src-tauri" / "icons" / "icon.ico")
    write_svg(ROOT / "data" / "branding" / "kaelos_logo.svg")
    for p in ("src-tauri/assets/icon.png", "src-tauri/icons/icon.ico", "data/branding/kaelos_logo.svg"):
        print(p, (ROOT / p).stat().st_size, "bytes")


if __name__ == "__main__":
    main()
