"""Genera los fondos de KaelOS en data/branding/ (3840x2160, sin texto).

Diseño topográfico minimalista: curvas de nivel finas sobre la
base obsidiana (#0A0B0E), casi todas en gris pizarra; una de cada siete en violeta (#8B5CF6) y,
muy de vez en cuando, una en verde azulado (mezcla de #0EA5E9 y #22C55E).

- kaelos_desktop_4k.png: escritorio, PNG sin pérdida (va dentro de la app; Windows lo recomprime
  a JPEG con la calidad de `JPEGImportQuality`, que el ajuste `ui.wallpaper.kaelos_4k` pone a 100).
- kaelos_lockscreen_4k.png: pantalla de bloqueo. Más tenue y con las curvas casi apagadas en la
  franja central, para que el reloj y el campo de contraseña nativos de Windows se lean bien.
- KaelOS_Wallpaper.jpg / KaelOS_Lock.jpg: los mismos en JPEG, solo para sustituir img0.jpg e
  img100.jpg de Windows (las imágenes de serie, que tienen que ser .jpg).

Las curvas salen de un relieve suave a varias escalas (campanas con semilla fija) y su grosor
se divide por la pendiente, así una línea mide lo mismo en una ladera empinada que en un llano.
Se calcula en coma flotante y se trama con ruido de ±1 nivel: sin eso un fondo oscuro de 8 bits
se ve en bandas. Salen siempre iguales.
Uso: python scripts/generate_wallpapers.py   (necesita Pillow y numpy)
"""

from pathlib import Path

import numpy as np
from PIL import Image

W, H = 3840, 2160
F = np.float32
BASE = np.array([0x0A, 0x0B, 0x0E], dtype=F)
SLATE = np.array([0x3A, 0x40, 0x4E], dtype=F)
VIOLET = np.array([0x8B, 0x5C, 0xF6], dtype=F)
TEAL = (np.array([0x0E, 0xA5, 0xE9], dtype=F) + np.array([0x22, 0xC5, 0x5E], dtype=F)) / 2
OUT = Path(__file__).resolve().parent.parent / "data" / "branding"


def relief(seed: int) -> np.ndarray:
    """Relieve en [0, 1]: campanas grandes y medianas, para que salgan lazos cerrados."""
    rng = np.random.default_rng(seed)
    y, x = np.ogrid[0:H, 0:W]
    x, y = (x / H).astype(F), (y / H).astype(F)
    z = np.zeros((H, W), dtype=F)
    for peaks, rmin, rmax, amp in ((5, 0.45, 0.8, 0.5), (34, 0.12, 0.26, 1.0), (30, 0.05, 0.10, 0.45)):
        for _ in range(peaks):
            cx, cy = rng.uniform(-0.1, W / H + 0.1), rng.uniform(-0.1, 1.1)
            r = rng.uniform(rmin, rmax)
            z += F(rng.uniform(-1.0, 1.0) * amp) * np.exp(-((x - cx) ** 2 + (y - cy) ** 2) / F(2 * r * r))
    return (z - z.min()) / (z.max() - z.min())


def render(seed: int, levels: int, strength: float, fade, dither_seed: int) -> Image.Image:
    v = relief(seed) * levels
    gy, gx = np.gradient(v)
    dist = np.abs(v - np.round(v)) / np.maximum(np.hypot(gx, gy), F(1e-6))  # px hasta la curva
    line = np.clip(1.0 - dist / F(2.4), 0.0, 1.0)  # ~2 px a 4K (1 px en 1080p): fina, como la referencia
    level = np.round(v).astype(np.int32)
    color = np.broadcast_to(SLATE, (H, W, 3)).copy()
    color[level % 7 == 3] = VIOLET
    color[level % 17 == 9] = TEAL
    alpha = np.where(level % 7 == 3, F(0.85), np.where(level % 17 == 9, F(0.70), F(0.85)))
    y, x = np.mgrid[0:H, 0:W].astype(F)
    weight = (line * alpha * strength * fade(x / W, y / H))[..., None]
    rgb = BASE + (color - BASE) * weight
    rng = np.random.default_rng(dither_seed)
    rgb += (rng.random((H, W, 1), dtype=F) - rng.random((H, W, 1), dtype=F))
    return Image.fromarray(np.clip(np.round(rgb), 0, 255).astype(np.uint8), "RGB")


def main() -> None:
    desktop = render(seed=11, levels=30, strength=1.0, fade=lambda u, v: 0.8 + 0.2 * v, dither_seed=1)
    desktop.save(OUT / "kaelos_desktop_4k.png", optimize=True)
    desktop.save(OUT / "KaelOS_Wallpaper.jpg", quality=95, subsampling=0, optimize=True)
    lock = render(
        seed=23, levels=26, strength=0.7,
        fade=lambda u, v: 0.3 + 0.7 * np.clip(np.abs(u - 0.5) * 2.4, 0, 1),
        dither_seed=2,
    )
    lock.save(OUT / "kaelos_lockscreen_4k.png", optimize=True)
    lock.save(OUT / "KaelOS_Lock.jpg", quality=95, subsampling=0, optimize=True)
    for name in ("kaelos_desktop_4k.png", "kaelos_lockscreen_4k.png", "KaelOS_Wallpaper.jpg", "KaelOS_Lock.jpg"):
        print(name, (OUT / name).stat().st_size, "bytes")


if __name__ == "__main__":
    main()
