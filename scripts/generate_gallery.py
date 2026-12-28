"""Genera la galería de fondos de KaelOS (pantalla «Fondos» del Manager).

- data/branding/gallery/kael_<id>.png: 3840x2160, sin texto. El Playbook los copia a
  Program Files\\KaelOS\\wallpapers; no van dentro del .exe.
- src/assets/wallpapers/<id>.webp: miniaturas (960x540) que sí lleva la interfaz, también la del
  topográfico de serie (generate_wallpapers.py).
- src/assets/backdrops/<id>.webp: el mismo fondo desenfocado y oscurecido, para teñir la ventana.

Todo es procedural, con semilla fija: salen siempre iguales y son originales de KaelOS. Se calcula
en coma flotante y se trama con ±1 nivel de ruido, porque un degradado oscuro de 8 bits se ve en bandas.
Uso: python scripts/generate_gallery.py [id ...]   (necesita Pillow y numpy)
"""

import sys

import numpy as np
from PIL import Image, ImageDraw, ImageEnhance, ImageFilter

from generate_wallpapers import F, H, OUT, W

GALLERY = OUT / "gallery"
THUMBS = OUT.parent.parent / "src" / "assets" / "wallpapers"
BACKDROPS = THUMBS.parent / "backdrops"
MAX_LIGHT = 0.055  # luminancia relativa máxima del fondo de la ventana (ver tokens.css)
Y, X = np.ogrid[0:H, 0:W]
X, Y = (X / H).astype(F), (Y / H).astype(F)  # unidades de altura: x llega a 1,78
ASPECT = W / H


def rgb(code: str) -> np.ndarray:
    return np.array([int(code[i : i + 2], 16) for i in (0, 2, 4)], dtype=F) / 255


def ramp(t: np.ndarray, *stops: tuple[float, str]) -> np.ndarray:
    """Degradado por tramos: t (H, W) -> color (H, W, 3)."""
    at = [s[0] for s in stops]
    colors = np.stack([rgb(s[1]) for s in stops])
    return np.stack([np.interp(t, at, colors[:, c]).astype(F) for c in range(3)], axis=-1)


def noise(rng, cells: float, octaves: int = 5, gain: float = 0.5) -> np.ndarray:
    """Ruido fractal en [0, 1]: rejillas aleatorias ampliadas con interpolación bicúbica."""
    z, amp = np.zeros((H, W), dtype=F), 1.0
    for o in range(octaves):
        n = cells * 2**o
        grid = rng.random((int(n) + 3, int(n * ASPECT) + 3), dtype=F)
        z += F(amp) * np.asarray(Image.fromarray(grid).resize((W, H), Image.BICUBIC))
        amp *= gain
    return (z - z.min()) / (z.max() - z.min())


def line(rng, cells: float, octaves: int, gain: float = 0.5) -> np.ndarray:
    """Ruido de una dimensión a lo ancho, en [-1, 1]."""
    x, out, amp = np.linspace(0, 1, W), np.zeros(W), 1.0
    for o in range(octaves):
        n = int(cells * 2**o) + 2
        t = x * (n - 1)
        i = np.minimum(t.astype(int), n - 2)
        s = t - i
        s = s * s * (3 - 2 * s)
        g = rng.random(n)
        out += amp * (g[i] * (1 - s) + g[i + 1] * s)
        amp *= gain
    return (2 * (out - out.min()) / (out.max() - out.min()) - 1).astype(F)


def smooth(a, b, v):
    t = np.clip((v - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def stars(rng, count: int, big: int) -> np.ndarray:
    """Capa (H, W, 1) de estrellas: puntos con un halo mínimo."""
    def layer(n, brightness, blur, gain):
        dots = np.zeros((H, W), dtype=np.uint8)
        dots[rng.integers(0, H, n), rng.integers(0, W, n)] = brightness
        return np.asarray(Image.fromarray(dots).filter(ImageFilter.GaussianBlur(blur)), dtype=F) / 255 * F(gain)

    img = layer(count, 255 * rng.random(count) ** 3, 0.8, 5)
    glow = layer(big, rng.uniform(120, 255, big), 1.8, 18)
    return np.clip(img + glow, 0, 1)[..., None]


def light(normal_of: np.ndarray, scale: float, direction, shine: float):
    """Luz difusa y brillo especular sobre un relieve."""
    gy, gx = np.gradient(normal_of)
    n = np.stack([-gx * scale, -gy * scale, np.ones_like(gx)], axis=-1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    d = np.array(direction, dtype=F)
    d /= np.linalg.norm(d)
    half = d + np.array([0, 0, 1], dtype=F)
    half /= np.linalg.norm(half)
    return np.clip(n @ d, 0, 1), np.clip(n @ half, 0, 1) ** shine


def aurora(rng):
    img = ramp(np.broadcast_to(Y, (H, W)), (0, "04050c"), (0.6, "0a0f24"), (1, "142040"))
    img = img + stars(rng, 5200, 60) * 0.8
    for base, amp, reach, power in ((0.60, 0.13, 0.42, 0.95), (0.50, 0.10, 0.34, 0.55), (0.70, 0.07, 0.26, 0.5)):
        edge = base + amp * line(rng, 3, 2, 0.35)
        rays = 0.55 + 0.45 * line(rng, 46, 3, 0.6)
        fade = np.clip(0.55 + 0.6 * line(rng, 4, 2), 0, 1)
        up = edge[None, :] - Y
        glow = np.where(up > 0, np.exp(-up / (reach * (0.35 + 0.4 * rays))), np.exp(up / 0.018)) * (0.35 + 0.65 * rays) * fade
        color = ramp(np.clip(up / reach, 0, 1), (0, "4df0b8"), (0.3, "2fb7c9"), (0.65, "7c4df0"), (1, "b04de0"))
        img = img + color * (glow * power)[..., None].astype(F)
    for height, amp, color in ((0.86, 0.075, "0b1330"), (0.93, 0.06, "04060f")):
        ridge = height - amp * line(rng, 7, 7, 0.5)
        mask = smooth(-0.0006, 0.0006, Y - ridge[None, :])[..., None]
        img = img * (1 - mask) + rgb(color) * mask
    return img


def cumbres(rng):
    img = ramp(np.broadcast_to(Y, (H, W)), (0, "0d0a24"), (0.35, "3a2470"), (0.58, "a2589f"), (0.72, "f0a48c"))
    sun = np.hypot(X - 1.18, Y - 0.43)
    img = img + rgb("ffd9b0") * (0.55 * np.exp(-((sun / 0.24) ** 2)))[..., None]
    img = img + (rgb("fff0dc") - img) * smooth(0.0762, 0.0750, sun)[..., None]
    layers = 7
    for i in range(layers):
        t = i / (layers - 1)
        ridge = 0.54 + 0.42 * t**1.1 - (0.10 + 0.035 * t) * line(rng, 4 + 2 * i, 7, 0.48)
        depth = Y - ridge[None, :]
        mask = smooth(-0.0006, 0.0006, depth)[..., None]
        body = ramp(np.full((1, 1), t, dtype=F), (0, "8d5a98"), (0.35, "4b3277"), (0.7, "1d1640"), (1, "07060f"))
        mist = ramp(np.full((1, 1), t, dtype=F), (0, "d98f9c"), (0.4, "7d519a"), (0.8, "33265f"), (1, "0c0a1a"))
        shade = body + (mist - body) * smooth(0.0, 0.22, depth)[..., None] * 0.75
        img = img * (1 - mask) + shade * mask
    return img


def nebulosa(rng):
    warp_x, warp_y = noise(rng, 2.2), noise(rng, 2.2)
    big = noise(rng, 2.6, 7, 0.55)
    # Deformar el muestreo del propio ruido da los filamentos.
    iy = np.clip((Y + (warp_y - 0.5) * 0.55) * H, 0, H - 1).astype(np.int32)
    ix = np.clip((X + (warp_x - 0.5) * 0.55) * H, 0, W - 1).astype(np.int32)
    cloud = big[iy, ix]
    band = np.exp(-(((Y - 0.5) - (X - 0.89) * -0.38 + (warp_y - 0.5) * 0.35) / 0.30) ** 2)
    density = np.clip(cloud * 1.35 - 0.28, 0, 1) * band
    hue = noise(rng, 1.8, 4)[iy, ix]
    warm = ramp(density, (0, "05050d"), (0.25, "1d1246"), (0.5, "6a2fae"), (0.75, "e06ab8"), (1, "ffe2d6"))
    cold = ramp(density, (0, "05050d"), (0.25, "0c1c48"), (0.5, "2560b8"), (0.75, "58c8e6"), (1, "eafcff"))
    mix = smooth(0.4, 0.66, hue)[..., None]
    dust = 1 - 0.55 * smooth(0.52, 0.72, noise(rng, 4, 6, 0.55))[iy, ix][..., None]
    img = (warm * (1 - mix) + cold * mix) * dust
    return img + stars(rng, 11000, 130)


def seda(rng):
    bend = noise(rng, 1.1, 2, 0.35)
    fold = noise(rng, 1.6, 2, 0.3)
    v = (Y * 1.15 + X * 0.55 + (bend - 0.5) * 1.5) * 6.4 + (fold - 0.5) * 3
    height = np.sin(v) + 0.32 * np.sin(v * 2.1 + fold * 6)
    diffuse, shine = light(height * 70, 1.0, (-0.45, -0.75, 0.55), 36)
    tone = np.clip(0.22 + 0.45 * X / ASPECT + 0.35 * (bend - 0.3), 0, 1)
    color = ramp(tone, (0, "1a1458"), (0.35, "5b2fd0"), (0.65, "a24be0"), (1, "f07ab0"))
    img = color * (0.10 + 0.95 * diffuse**1.4)[..., None] + rgb("e9dcff") * (0.34 * shine)[..., None]
    edge = 1 - 0.55 * smooth(0.55, 1.15, np.hypot((X - ASPECT / 2) / 1.05, Y - 0.5))
    return img * edge[..., None]


def orbita(rng):
    img = ramp(np.broadcast_to(Y, (H, W)), (0, "05060e"), (1, "0a0a1a")) + stars(rng, 6500, 70) * 0.85
    cx, cy, r = 1.10, 0.52, 0.27
    dx, dy = (X - cx) / r, (Y - cy) / r
    d = np.hypot(dx, dy)
    sun = np.array([-0.50, -0.80, 0.18], dtype=F)
    sun /= np.linalg.norm(sun)
    side = np.clip((dx * sun[0] + dy * sun[1]) / np.maximum(d, 1e-4), -1, 1)
    halo = np.exp(-np.clip(d - 1, 0, None) / 0.055) * smooth(-0.35, 1.0, side)
    img = img + (rgb("8a6bff") * halo[..., None] + rgb("6fd0ff") * (halo**4)[..., None]) * 0.75
    z = np.sqrt(np.clip(1 - d * d, 0, 1))
    lit = np.clip(dx * sun[0] + dy * sun[1] + z * sun[2], 0, 1)
    bands = noise(rng, 7, 6, 0.55)
    swirl = 0.5 + 0.5 * np.sin((dy * 0.92 + dx * 0.38) * 15 + bands * 7)
    ground = ramp(0.6 * swirl + 0.4 * bands, (0, "1c1650"), (0.45, "4a34a8"), (0.75, "8f6ae0"), (1, "d8c4ff"))
    rim = (1 - z) ** 3 * np.clip(lit * 2.2, 0, 1)
    planet = ground * (0.012 + 1.05 * lit**1.15)[..., None] + rgb("8fd8ff") * rim[..., None] * 0.8
    mask = smooth(1.0012, 0.9988, d)[..., None]
    img = img * (1 - mask) + planet * mask
    # Anillo: elipse inclinada; la mitad de delante tapa al planeta y la de detrás no.
    a = np.deg2rad(-19)
    u, w = dx * np.cos(a) + dy * np.sin(a), (-dx * np.sin(a) + dy * np.cos(a)) / 0.17
    q = np.hypot(u, w)
    grain = np.interp(q, np.linspace(1.25, 2.0, 420), 0.35 + 0.65 * rng.random(420)).astype(F)
    ring = smooth(1.27, 1.31, q) * smooth(1.93, 1.86, q) * grain * (1 - 0.85 * np.exp(-(((q - 1.64) / 0.018) ** 2)))
    ring = ring * np.where((w < 0) & (d < 1), 0, 1) * (0.35 + 0.65 * smooth(1.4, -1.2, u))
    return img + (ramp(np.clip((q - 1.27) / 0.6, 0, 1), (0, "b8a2ff"), (1, "5f8fe0")) - img * 0.6) * (0.62 * ring)[..., None]


def facetas(rng):
    cols, rows = 17, 10
    px = np.linspace(-0.09, ASPECT + 0.09, cols)[None, :] + rng.uniform(-0.042, 0.042, (rows, cols))
    py = np.linspace(-0.09, 1.09, rows)[:, None] + rng.uniform(-0.042, 0.042, (rows, cols))
    pz = rng.uniform(0, 0.075, (rows, cols))
    sun = np.array([-0.55, -0.6, 0.58])
    image = Image.new("RGB", (W * 2, H * 2))
    draw = ImageDraw.Draw(image)
    points = np.stack([px, py, pz], axis=-1)
    for j in range(rows - 1):
        for i in range(cols - 1):
            a, b, c, d = points[j, i], points[j, i + 1], points[j + 1, i], points[j + 1, i + 1]
            for tri in ((a, b, c), (b, d, c)) if (i + j) % 2 else ((a, b, d), (a, d, c)):
                n = np.cross(tri[1] - tri[0], tri[2] - tri[0])
                n = n / np.linalg.norm(n) * np.sign(n[2])
                shade = max(0.0, float(n @ sun))
                m = np.mean(tri, axis=0)
                t = np.clip(0.75 * m[0] / ASPECT + 0.35 * m[1], 0, 1)
                base = ramp(np.full((1, 1), t, dtype=F), (0, "3b22a0"), (0.45, "6d3fd8"), (0.75, "2f6fd0"), (1, "1fa6b8"))[0, 0]
                color = base * (0.06 + 1.15 * shade**2.6)
                draw.polygon([(p[0] * H * 2, p[1] * H * 2) for p in tri], fill=tuple(int(v) for v in np.clip(color * 255, 0, 255)))
    img = np.asarray(image.resize((W, H), Image.LANCZOS), dtype=F) / 255
    return img * (1 - 0.6 * smooth(0.35, 1.2, np.hypot(X - 0.55, Y - 0.35)))[..., None]


def frecuencia(rng):
    img = np.broadcast_to(rgb("08090d"), (H, W, 3)).copy()
    img += rgb("3a1f8a") * (0.30 * np.exp(-(((X - 0.95) / 0.7) ** 2) - ((Y - 0.55) / 0.33) ** 2))[..., None]
    x = np.linspace(0, ASPECT, W, dtype=F)
    lines = 58
    slow, soft = line(rng, 3, 2, 0.4), line(rng, 5, 2, 0.4)
    for i in range(lines):
        t = i / (lines - 1)
        envelope = np.exp(-(((x - 0.62 - 0.6 * t) / 0.42) ** 2))
        y = 0.24 + 0.55 * t - envelope * (0.17 * np.sin(x * 5.2 + t * 5.5 + slow * 1.3) + 0.06 * np.sin(x * 13 - t * 8 + soft * 2))
        slope = np.gradient(y) * H
        top, bottom = max(0, int((y.min() - 0.01) * H)), min(H, int((y.max() + 0.01) * H))
        dist = np.abs(Y[top:bottom] - y[None, :]) * H / np.sqrt(1 + slope**2)[None, :]
        glow = np.clip(1.6 - dist / 1.5, 0, 1) + 0.16 * np.exp(-dist / 7)
        power = 0.16 + 0.84 * envelope
        color = ramp(np.broadcast_to(np.clip(0.55 * x / ASPECT + 0.45 * t, 0, 1), (1, W)), (0, "4f7dff"), (0.45, "8b5cf6"), (0.75, "d65cd8"), (1, "ff8a8a"))
        img[top:bottom] += color * (glow * power[None, :])[..., None] * 0.9
    return img


SCENES = {f.__name__: (f, seed) for seed, f in enumerate((aurora, cumbres, nebulosa, seda, orbita, facetas, frecuencia), 41)}


def thumb(image: Image.Image, name: str) -> None:
    image.resize((960, 540), Image.LANCZOS).save(THUMBS / f"{name}.webp", quality=82, method=6)


def backdrop(image: Image.Image, name: str, glow: float = 0) -> None:
    """El fondo, desenfocado y oscurecido, que tiñe la ventana del Manager (sin filtros en vivo)."""
    small = image.convert("RGB").resize((480, 270), Image.LANCZOS).filter(ImageFilter.GaussianBlur(13))
    img = np.asarray(ImageEnhance.Color(small).enhance(1.6), dtype=F) / 255
    img = img * np.array([1.02, 0.88, 1.1], dtype=F)  # algo más frío: los amarillos oscurecidos tiran a verde
    if glow:  # fondos casi negros: dos luces violeta y azul para que el cristal tenga qué teñir
        y, x = np.ogrid[0:1:270j, 0:1:480j]
        for cx, cy, color in ((0.2, 0.75, "7c4dff"), (0.8, 0.3, "3d6bff"), (0.62, 0.95, "a04dff")):
            img = img + rgb(color) * (glow * np.exp(-(((x - cx) / 0.3) ** 2 + ((y - cy) / 0.38) ** 2)))[..., None].astype(F)
    veil = np.linspace(0.85, 0.62, 270, dtype=F)[:, None, None]
    img = rgb("0b0a12") * (1 - veil) + img * veil
    # Tope de luminancia, con curva suave: el texto gris (--ink-3) se lee sobre cualquier fondo (AA).
    linear = np.where(img <= 0.04045, img / 12.92, ((img + 0.055) / 1.055) ** 2.4)
    light = (linear @ np.array([0.2126, 0.7152, 0.0722], dtype=F))[..., None]
    linear *= MAX_LIGHT * (1 - np.exp(-light / MAX_LIGHT)) / np.maximum(light, 1e-6)
    img = np.where(linear <= 0.0031308, linear * 12.92, 1.055 * np.clip(linear, 0, 1) ** (1 / 2.4) - 0.055)
    # Pequeño y sin pérdida: ampliado queda liso; con pérdida se veían los bloques.
    out = Image.fromarray(np.round(np.clip(img, 0, 1) * 255).astype(np.uint8), "RGB").resize((240, 135), Image.BICUBIC)
    out.save(BACKDROPS / f"{name}.webp", lossless=True, method=6)


def main() -> None:
    BACKDROPS.mkdir(parents=True, exist_ok=True)
    GALLERY.mkdir(exist_ok=True)
    THUMBS.mkdir(parents=True, exist_ok=True)
    thumb(Image.open(OUT / "kaelos_desktop_4k.png"), "topografia")
    backdrop(Image.open(OUT / "kaelos_desktop_4k.png"), "topografia", glow=0.32)
    for name in sys.argv[1:] or SCENES:
        scene, seed = SCENES[name]
        rng = np.random.default_rng(seed)
        pixels = np.asarray(scene(rng), dtype=F) * 255
        pixels = pixels + rng.random((H, W, 1), dtype=F) - rng.random((H, W, 1), dtype=F)
        image = Image.fromarray(np.clip(np.round(pixels), 0, 255).astype(np.uint8), "RGB")
        image.save(GALLERY / f"kael_{name}.png", compress_level=9)
        thumb(image, name)
        backdrop(image, name)
        print(name, (GALLERY / f"kael_{name}.png").stat().st_size, (THUMBS / f"{name}.webp").stat().st_size, "bytes")


if __name__ == "__main__":
    main()
