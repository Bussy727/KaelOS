"""Escenas ilustradas de la galería de fondos: paisajes originales, sin personajes ni marcas.

Mismas salidas que generate_gallery.py, salvo que el 4K va en JPG: con tanto detalle, cada PNG pasaría de 7 MB.
Uso: python scripts/generate_scenes.py [id ...]   (necesita Pillow, numpy y scipy)
"""

import sys

import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import gaussian_filter

from generate_gallery import ASPECT, F, GALLERY, H, W, X, Y, backdrop, line, noise, ramp, rgb, smooth, stars, thumb

K = H / 2160  # las medidas en píxeles son las del 4K
YY, XX = np.broadcast_to(Y, (H, W)), np.broadcast_to(X, (H, W))
LINE = np.linspace(0, ASPECT, W)


# ───────────── Piezas comunes ─────────────


def blur(a, s):
    sigma = (s * K, s * K, 0)[: a.ndim]
    return gaussian_filter(a.astype(F), sigma, truncate=3)


def over(img, color, alpha):
    return img + (color - img) * alpha[..., None]


def tint(t, *codes):
    """Degradado con los colores repartidos por igual."""
    return ramp(t, *zip(np.linspace(0, 1, len(codes)), codes))


def below(edge):
    """Máscara de lo que queda por debajo de un perfil (W,)."""
    return smooth(-0.0007, 0.0007, YY - edge[None, :])


def spot(cx, cy, rx, ry=None):
    return np.exp(-(((XX - cx) / rx) ** 2 + ((YY - cy) / (ry or rx)) ** 2))


def shift(field, dx, dy):
    """Muestrea `field` desplazado (dx, dy), en unidades de altura."""
    iy = np.clip((YY + dy) * H, 0, H - 1).astype(np.int32)
    ix = np.clip((XX + dx) * H, 0, W - 1).astype(np.int32)
    return field[iy, ix]


def stretch(rng, cells, octaves, times, gain=0.6):
    """Ruido alargado a lo ancho, en [-0.5, 0.5]: agua, bruma y nubes finas."""
    part = Image.fromarray(noise(rng, cells, octaves, gain)[:, : W // times])
    return np.asarray(part.resize((W, H), Image.BICUBIC), dtype=F) - 0.5


def draw(img, shapes, top=0.0, soft=0.0, gain=1.0):
    """Compone lo que pinta `shapes(dibujo, punto)`, hecho al doble de tamaño."""
    y0 = int(top * H)
    layer = Image.new("RGBA", (W * 2, (H - y0) * 2), (0, 0, 0, 0))
    shapes(ImageDraw.Draw(layer), lambda x, y: (x * H * 2, (y * H - y0) * 2))
    a = np.asarray(layer.resize((W, H - y0), Image.LANCZOS), dtype=F) / 255
    color, alpha = a[..., :3] * a[..., 3:], a[..., 3:] * F(gain)
    if soft:
        color, alpha = blur(color, soft), blur(alpha, soft)
    img = img.copy()
    img[y0:] = img[y0:] * (1 - alpha) + color * F(gain)
    return img


def paint(color, alpha=1.0):
    color = rgb(color) if isinstance(color, str) else color
    return tuple(int(v) for v in np.clip(color * 255, 0, 255)) + (int(255 * alpha),)


def puffs(rng, balls, cells=18, amount=0.05, soft=1.6):
    """Volumen de miles de esferas deshilachadas con ruido: nubes y copas. Devuelve la máscara y la normal."""
    z = np.full((H, W), -1.0, dtype=F)
    normal = [np.zeros((H, W), dtype=F) for _ in range(3)]
    for x, y, r in balls:
        x0, x1 = (int(np.clip(v, 0, W)) for v in ((x - r) * H, (x + r) * H + 1))
        y0, y1 = (int(np.clip(v, 0, H)) for v in ((y - r) * H, (y + r) * H + 1))
        if x1 <= x0 or y1 <= y0:
            continue
        part = np.s_[y0:y1, x0:x1]
        dx, dy = (XX[part] - x) / r, (YY[part] - y) / r
        q = 1 - dx * dx - dy * dy
        h = np.sqrt(np.clip(q, 0, 1))
        depth = h * r + rng.uniform(0, 0.03)
        hit = (q > 0) & (depth > z[part])
        for to, value in zip((z, *normal), (depth, dx, dy, h)):
            to[part][hit] = value[hit]
    wx, wy = noise(rng, cells, 7, 0.68) - 0.5, noise(rng, cells, 7, 0.68) - 0.5
    alpha = blur(shift((z > 0).astype(F), wx * amount, wy * amount), soft)
    normal = [shift(n, wx * amount, wy * amount) for n in normal]
    return alpha, *(0.45 * blur(n, 4) + 0.55 * blur(n, 22) for n in normal)


def heap(rng, cx, base, half, height, count):
    """Esferas amontonadas como en una nube de verano."""
    profile = np.clip(0.62 + 0.38 * line(rng, 5, 3, 0.55), 0.05, 1)
    for _ in range(count):
        a = rng.normal(0, 0.45)
        x = cx + half * a
        if not 0 <= x < ASPECT or abs(a) > 1.15:
            continue
        top = height * np.exp(-((a / 0.62) ** 2)) * profile[int(x / ASPECT * (W - 1))]
        v = rng.random() ** 0.7
        r = max(0.006, height * rng.choice((0.20, 0.11, 0.055, 0.028), p=(0.10, 0.18, 0.34, 0.38)) * (1.05 - 0.45 * v))
        yield x, base - top * v, r


def cloud(rng, img, place, count, sun, near, far, up=-0.15, haze=0.96, bias=0.0):
    """`place`: centro, base, media anchura y altura. `near` y `far`: colores junto al sol y lejos de él."""
    cx, base, half, height = place
    alpha, nx, ny, nz = puffs(rng, heap(rng, cx, base, half, height, count))
    side = np.clip((sun - XX) * 2.2, -1, 1)
    rise = np.clip((base - YY) / height, 0, 1)
    lit = np.clip((0.42 + 0.42 * nx * side - up * ny + 0.20 * nz) * 0.86 + 0.20 * rise, 0, 1)
    t = np.clip((lit - 0.18 + bias) / 0.77, 0, 1)
    color = tint(t, *far)
    color = color + (tint(t, *near) - color) * np.exp(-(((XX - sun) / 0.7) ** 2))[..., None]
    return over(img, color, alpha * smooth(-0.02, 0.38, rise) * haze)


def dots(rng, count, place, colors, sizes=(1, 2, 3), glow=(1.25, 1.5, 3.2), halo=(1, 0.67, 0.42)):
    """Luces pequeñas con halo. `place()` da la posición de cada una."""
    img = np.zeros((H, W, 3), dtype=F)
    left = count
    while left:
        x, y = place()
        i, j, s = int(y * H), int(x * H), max(1, round(rng.choice(sizes) * K))
        if 2 <= i < H - 2 and 2 <= j < W - 2:
            img[i : i + s, j : j + s] = rgb(rng.choice(colors)) * rng.uniform(0.5, 1)
            left -= 1
    halo = np.array(halo, dtype=F)
    return blur(img, 1.1) * glow[0] + blur(img, 6) * glow[1] * halo + blur(img, 34) * glow[2] * halo


def sparks(rng, count, area, color, size=2.6, power=1.0):
    """Puntos de luz flotando: luciérnagas, esporas y pavesas."""
    x0, x1, y0, y1 = area
    a = np.zeros((H, W), dtype=F)
    for _ in range(count):
        a[int(rng.uniform(y0, y1) * (H - 1)), int(rng.uniform(x0, x1) / ASPECT * (W - 1))] = rng.uniform(0.3, 1)
    a *= (2 * K) ** 2  # igual de brillantes a cualquier tamaño
    s = size / 2.6
    return rgb(color) * ((blur(a, size) * 34 + blur(a, 4.2 * size) * 95) * power * s * s)[..., None]


def grass(rng, img, hill, bodies, blades, per_row=2600, step=0.020, rim=("ffb08a", 1.30), tall=1.0, top=0.78):
    """Hierba por filas, de lejos a cerca. `rim`: color y posición de la luz de detrás."""
    wind = line(rng, 6, 3, 0.5)
    xs = np.linspace(-0.02, ASPECT + 0.02, 400)

    def shapes(d, p):
        for row, (body, blade) in enumerate(zip(bodies, blades)):
            lift = step * row
            d.polygon([p(x, hill(x) + lift) for x in xs] + [p(ASPECT + 0.02, 1.02), p(-0.02, 1.02)], fill=paint(body))
            for _ in range(per_row):
                x = rng.uniform(-0.02, ASPECT + 0.02)
                y = hill(x) + lift + rng.uniform(0.002, step * 1.1)
                w = wind[int(np.clip(x / ASPECT, 0, 1) * (W - 1))]
                h = rng.gamma(5, 0.0052) * (0.8 + 0.16 * row) * tall
                lean = h * (0.35 + 0.35 * w + rng.normal(0, 0.16))
                t = np.linspace(0, 1, 7)
                cx, cy = x + lean * t**1.8, y - h * t * (1 - 0.12 * t)
                half = 0.00105 * (0.7 + 0.15 * row) * (1 - t) ** 0.8
                edge = np.exp(-(((x - rim[1]) / 0.55) ** 2)) * (1 - row / (len(bodies) + 2)) * rng.random()
                c = rgb(blade) + (rgb(rim[0]) - rgb(blade)) * edge * 0.62
                d.polygon([p(a - b, e) for a, b, e in zip(cx, half, cy)] + [p(a + b, e) for a, b, e in zip(cx[::-1], half[::-1], cy[::-1])], fill=paint(c))

    return draw(img, shapes, top)


def finish(rng, img, bloom=0.55, knee=0.72, corners=0.30):
    glow = blur(np.clip(img - knee, 0, 1), 36)
    img = img + glow * bloom
    return img * (1 - corners * smooth(0.75, 1.25, np.hypot(XX - ASPECT / 2, YY - 0.5)))[..., None]


# ───────────── Escenas ─────────────


def cometa(rng):
    sun, horizon, shore = 1.30, 0.625, 0.672
    grain = noise(rng, 40, 4, 0.7)[H // 2, :600].astype(F)
    t = YY / horizon
    west = np.exp(-(((XX - sun) / 0.75) ** 2))[..., None]
    img = ramp(t, (0, "080e2c"), (0.4, "14286a"), (0.75, "4a5cb0"), (1, "b48ac0"))
    warm = ramp(t, (0, "0a1236"), (0.28, "182a6c"), (0.52, "3d4fa6"), (0.70, "8a6bb8"), (0.84, "e08aa6"), (0.94, "ffb487"), (1, "ffe2ae"))
    img = img + (warm - img) * (0.30 + 0.70 * west) + rgb("ffcf90") * (0.50 * spot(sun, horizon, 0.42, 0.15))[..., None]
    fade = smooth(0.80, 0.15, t)[..., None]
    milky = np.exp(-(((YY - 0.10) - (XX - 0.35) * 0.42) / 0.12) ** 2) * noise(rng, 5, 6, 0.6)
    img = img + rgb("7f8cff") * (0.22 * milky)[..., None] * fade + stars(rng, 9000, 230) * fade

    def comet(img, hx, hy, dive, bend, length, width, power):
        # Cada píxel se mide a lo largo (s) y a lo ancho (d) de una cola curva.
        ux, uy = np.array([0.90, dive]) / np.hypot(0.90, dive)
        px, py = XX - hx, YY - hy
        s = px * ux + py * uy
        u = np.clip(s / length, 0, 1)
        d = px * -uy + py * ux - bend * u**2
        spread = width * (0.05 + 0.95 * u**0.85)
        long = (1 - u) ** 1.5 * smooth(-0.002, 0.004, s)
        ion = np.exp(-((d / (spread * 0.22)) ** 2)) * long
        dust = np.exp(-(((d - spread * 0.35) / (spread * 0.75)) ** 2)) * long * (0.55 + 0.45 * np.interp(d / spread, np.linspace(-3, 3, 600), grain))
        tail = rgb("7fd4ff") * ion[..., None] * 0.95 + ramp(u, (0, "e8f4ff"), (0.3, "9fc0ff"), (0.7, "c98be8"), (1, "ff9ac0")) * dust[..., None] * 0.80
        r, core = np.hypot(px, py), 0.0042 * power**0.5
        head = np.exp(-((r / core) ** 2)) * 1.7 + 0.55 * np.exp(-r / (core * 4.5)) + 0.16 * np.exp(-r / (core * 18))
        return (img + tail * power + rgb("dcf2ff") * (head * min(1, power * 1.1))[..., None]).astype(F)

    img = comet(img, 0.545, 0.335, -0.36, -0.200, 1.25, 0.170, 1.0)
    for hx, hy, power, length in ((0.505, 0.383, 0.34, 0.46), (0.462, 0.372, 0.18, 0.26), (0.528, 0.425, 0.17, 0.32), (0.440, 0.425, 0.12, 0.22)):
        img = comet(img, hx, hy, -0.36 + (hy - 0.335) * 1.4, -0.045, length, 0.026, power)
    noise(rng, 3, 6, 0.55)  # sin uso: conserva la secuencia de la muestra que se dio por buena
    near = ("6d5a9c", "b9749f", "f39a8e", "ffc79a", "fff0cf")
    far = ("3a4588", "6468ac", "a583bb", "e0a3b8", "ffd9cc")
    img = cloud(rng, img, (0.16, 0.640, 0.46, 0.250), 5200, sun, near, far)
    img = cloud(rng, img, (1.66, 0.640, 0.40, 0.215), 4600, sun, near, far)
    img = cloud(rng, img, (0.95, 0.640, 0.60, 0.080), 3600, sun, near, far, haze=0.90)
    img = ranges(rng, img, sun, "ffb894", ((0.600, 0.030, 5, "5a4f94", "c98fb4"), (0.622, 0.026, 7, "3c3a7c", "9a74ac"), (0.645, 0.020, 8, "272a62", "6e5f9e")))

    lake = below(shore + 0.004 * line(rng, 9, 5, 0.5))
    deep = np.clip(YY - shore, 0, None)
    fine, wide = stretch(rng, 90, 4, 8), stretch(rng, 14, 3, 5)
    lights = ("ffd08a", "ffd08a", "ffe3b0", "ffb066", "fff4dc", "bfe0ff")
    town = dots(rng, 520, lambda: (rng.normal(0.70, 0.20), shore - 0.001 - abs(rng.normal(0, 0.0065))), lights)
    town += dots(rng, 230, lambda: (abs(rng.normal(0, 0.17)) + 0.05, shore + 0.006 - abs(rng.normal(0, 0.012))), lights, (2, 3, 4))
    town += dots(rng, 150, lambda: (1.50 + rng.normal(0, 0.09), shore + 0.002 - abs(rng.normal(0, 0.008))), lights, (2, 3))
    img = img + town
    # El lago es el cielo volteado, con ondas que crecen hacia el que mira.
    mirror = shore - deep * 3.1 + (fine * 0.085 + wide * 0.03) * (0.25 + deep * 7)
    water = shift(img, wide * 0.010, mirror - YY) * np.array([0.72, 0.78, 0.92], dtype=F) + rgb("0d1742") * 0.12
    water = water + rgb("ffd9b0") * (np.clip(fine * 2.4, 0, 1) ** 2 * np.exp(-(((XX - sun) / 0.26) ** 2)) * 0.9)[..., None]
    img = over(img, water, lake)
    streak, top = np.zeros_like(town), int(shore * H)
    for k in range(1, int(0.075 * H)):
        streak[top + k] = town[top - k // 6 - int(0.001 * H)] * np.exp(-k / (0.026 * H))
    img = img + streak * ((0.35 + 1.1 * (fine + 0.5)) * 0.55 * lake)[..., None]
    img = over(img, rgb("ffc9b4"), 0.34 * np.exp(-(((YY - shore) / 0.016) ** 2)) * noise(rng, 4, 4))

    for lift, dark, mist, rough, cells in ((0.0, "1b1f50", "5a4f92", 0.010, 14), (0.055, "10133a", "2f2f6c", 0.013, 22)):
        edge = 0.80 + lift - 0.105 * np.clip(np.abs(LINE - 0.90) / 0.90, 0, 1) ** 1.7 - rough * line(rng, cells, 7, 0.6) - 0.006 * np.abs(line(rng, 160, 3, 0.7))
        body = rgb(dark) * (0.75 + 0.5 * noise(rng, 60, 4, 0.65)[..., None])
        img = over(img, body + (rgb(mist) - rgb(dark)) * smooth(0, 0.07, YY - edge[None, :])[..., None] * 0.6, below(edge))
    hill = lambda x: 0.955 - 0.085 * np.exp(-(((x - 0.10) / 0.42) ** 2)) - 0.050 * np.exp(-(((x - 1.70) / 0.34) ** 2))
    img = grass(rng, img, hill, ("20265c", "1a1f4f", "151942", "111436", "0d102b", "0a0c21", "070818"), ("30377c", "2a306e", "232860", "1d2150", "171a42", "121434", "0d0f28"))
    return finish(rng, img + sparks(rng, 34, (0, ASPECT, 0.80, 0.97), "ffd070"))


def ranges(rng, img, sun, glow, layers):
    """Cordilleras con bruma al pie. Cada capa: altura, relieve, picos, color y bruma."""
    for height, amp, cells, dark, mist in layers:
        edge = height - amp * line(rng, cells, 8, 0.47)
        near = np.exp(-(((XX - sun) / 0.6) ** 2))[..., None]
        haze = rgb(mist) + (rgb(glow) - rgb(mist)) * near * 0.40
        color = rgb(dark) * (0.80 + 0.40 * noise(rng, 30, 5, 0.6)[..., None])
        img = over(img, color + (haze - rgb(dark)) * smooth(0.0, 0.085, YY - edge[None, :])[..., None] * 0.62, below(edge))
    return img


def medianoche(rng):
    mx, my, mr = 1.24, 0.315, 0.150
    img = ramp(YY, (0, "07071f"), (0.30, "1a1450"), (0.55, "4a2a90"), (0.74, "a34fb0"), (0.86, "f08ab0"))
    img = img + stars(rng, 8000, 200) * smooth(0.62, 0.10, YY)[..., None]
    r = np.hypot(XX - mx, YY - my)
    img = img + rgb("b9a0ff") * (0.62 * np.exp(-np.clip(r - mr, 0, None) / 0.075) + 0.22 * np.exp(-np.clip(r - mr, 0, None) / 0.30))[..., None]
    field = 0.74 * blur(noise(rng, 8, 4, 0.5), 10) + 0.26 * noise(rng, 26, 5, 0.6)
    low, high = np.quantile(field[r < mr], (0.48, 0.74))
    seas = smooth(low, high, field)
    pits = np.zeros((H, W), dtype=F)
    for _ in range(90):  # cráteres: borde claro del lado de la luz y fondo oscuro
        a, q, s = rng.uniform(0, 6.3), mr * rng.random() ** 0.5 * 0.95, mr * rng.gamma(1.5, 0.014)
        ox, oy = XX - mx - q * np.cos(a), YY - my - q * np.sin(a)
        rows, cols = (slice(max(0, int((c - 2 * s) * H)), int((c + 2 * s) * H) + 2) for c in (my + q * np.sin(a), mx + q * np.cos(a)))
        ox, oy = ox[rows, cols], oy[rows, cols]
        u = np.hypot(ox, oy) / s
        pits[rows, cols] += np.exp(-(((u - 1) / 0.22) ** 2)) * (0.5 + 0.5 * (ox - oy) / (s * np.maximum(u, 0.2))) - 0.45 * np.exp(-((u / 0.8) ** 4))
    limb = 1 - 0.34 * np.clip(r / mr, 0, 1) ** 5
    moon = rgb("fbf0d4") + (rgb("bba6cc") - rgb("fbf0d4")) * (0.66 * seas)[..., None]
    moon = moon * (0.95 + 0.035 * pits + 0.12 * (noise(rng, 60, 4, 0.65) - 0.5))[..., None] * limb[..., None]
    img = over(img, moon, smooth(mr + 0.0008, mr - 0.0008, r))
    veil = np.clip(stretch(rng, 7, 6, 4, 0.55) * 2.4, 0, 1) * smooth(0.10, 0.35, YY) * smooth(0.74, 0.50, YY)
    img = over(img, tint(np.clip(np.exp(-r / 0.35), 0, 1), "5a3a9c", "a77fd0", "f5dcff"), veil * 0.62)

    windows = ("ffd98a", "ffe9b8", "ffb870", "ff9ac8", "8fe0ff", "ffd98a", "ffe9b8")

    def city(d, light, p, base, low, high, wide, face, lit, cell):
        x = -0.03
        while x < ASPECT + 0.03:
            w, h = rng.uniform(*wide), rng.uniform(low, high) * (1.35 if rng.random() < 0.15 else 1)
            top, shade = base - h, rng.uniform(0.82, 1.15)
            d.rectangle([*p(x, top), *p(x + w, 1.02)], fill=paint(rgb(face) * shade))
            d.rectangle([*p(x + w * 0.86, top), *p(x + w, 1.02)], fill=paint(rgb(face) * shade * 1.28))
            d.line([p(x, top), p(x + w, top)], fill=paint(rgb(face) * 0.5 + rgb("b49af0") * 0.45), width=max(1, round(5 * K)))
            light.rectangle([*p(x, top), *p(x + w, 1.02)], fill=(0, 0, 0, 255))
            for _ in range(rng.integers(0, 4)):  # depósitos, casetas y antenas
                a, b = x + rng.uniform(0.05, 0.75) * w, rng.uniform(0.10, 0.24) * w
                if rng.random() < 0.45:
                    d.line([p(a, top), p(a, top - w * rng.uniform(0.3, 0.8))], fill=paint(rgb(face) * shade), width=max(1, round(5 * K)))
                else:
                    d.rectangle([*p(a, top - b * 0.7), *p(a + b, top)], fill=paint(rgb(face) * shade * 0.92))
            if h > high * 0.85:  # baliza roja
                q = cell * 0.16
                for layer in (d, light):
                    layer.ellipse([*p(x + w / 2 - q, top - 3 * q), *p(x + w / 2 + q, top - q)], fill=paint("ff4a5a"))
            cols, rows = max(2, int(w / cell)), int((1.0 - top) / (cell * 1.25))
            busy = rng.uniform(0.3, 1.5) * lit
            for i in range(cols):
                for j in range(1, rows):
                    a, b = x + w * (i + 0.28) / cols, top + j * cell * 1.25
                    box = [*p(a, b), *p(a + w / cols * 0.5, b + cell * 0.62)]
                    if rng.random() < busy:
                        c = rgb(rng.choice(windows)) * rng.uniform(0.55, 1)
                        d.rectangle(box, fill=paint(c))
                        light.rectangle(box, fill=paint(c))
                    else:
                        d.rectangle(box, fill=paint(rgb(face) * shade * 0.78))
            x += w + rng.choice((0, 0.002, 0.012))

    for args, haze in (
        ((0.78, 0.05, 0.22, (0.035, 0.085), "5b3a96", 0.16, 0.0085), 0.40),
        ((0.86, 0.06, 0.27, (0.055, 0.120), "38246f", 0.20, 0.0120), 0.30),
        ((0.97, 0.05, 0.25, (0.090, 0.190), "1c1448", 0.19, 0.0180), 0.0),
    ):
        glow = Image.new("RGBA", (W * 2, H * 2), (0, 0, 0, 0))
        img = draw(img, lambda d, p: city(d, ImageDraw.Draw(glow), p, *args))
        g = np.asarray(glow.resize((W, H), Image.LANCZOS).convert("RGB"), dtype=F) / 255
        img = img + blur(g, 9) * 0.55 + blur(g, 40) * 0.75
        img = over(img, rgb("d070c0"), haze * smooth(0.62, 0.92, YY) * (0.6 + 0.8 * noise(rng, 5, 4)))

    def roofs(d, p):
        dark, edge = paint("0a0822"), paint("3b2a78")
        for x, w, y in ((-0.05, 0.50, 0.925), (1.30, 0.55, 0.905)):
            d.polygon([p(x, 1.02), p(x, y + 0.05), p(x + w * 0.5, y - 0.03), p(x + w, y + 0.05), p(x + w, 1.02)], fill=dark)
            for k in range(1, 9):  # hileras de tejas
                d.line([p(x, y + 0.05 + 0.017 * k), p(x + w * 0.5, y - 0.03 + 0.017 * k), p(x + w, y + 0.05 + 0.017 * k)], fill=paint("1b1440"), width=round(3 * K) + 1)
            d.line([p(x, y + 0.05), p(x + w * 0.5, y - 0.03), p(x + w, y + 0.05)], fill=edge, width=round(9 * K) + 1)
        poles = ((0.33, 0.40, 1.0), (1.60, 0.52, 0.74))
        for x, top, s in poles:
            d.polygon([p(x - 0.0075 * s, 1.02), p(x - 0.0055 * s, top), p(x + 0.0055 * s, top), p(x + 0.0075 * s, 1.02)], fill=dark)
            d.line([p(x + 0.0058 * s, top), p(x + 0.0078 * s, 1.02)], fill=paint("6a4fb0"), width=round(4 * K) + 1)
            for k, w in ((0.03, 0.085), (0.075, 0.065), (0.12, 0.045)):
                d.rectangle([*p(x - w * s, top + k * s), *p(x + w * s, top + k * s + 0.0065 * s)], fill=dark)
                for q in (-0.92, -0.45, 0.45, 0.92):
                    d.rectangle([*p(x + q * w * s - 0.003 * s, top + k * s - 0.012 * s), *p(x + q * w * s + 0.003 * s, top + k * s)], fill=dark)
            d.rounded_rectangle([*p(x + 0.010 * s, top + 0.15 * s), *p(x + 0.045 * s, top + 0.225 * s)], radius=round(16 * K), fill=dark)
        (xa, ya, sa), (xb, yb, sb) = poles
        for k, w in ((0.03, 0.085), (0.075, 0.065), (0.12, 0.045)):
            for q in (-0.92, -0.45, 0.45, 0.92):
                u = np.linspace(0, 1, 60)
                a, b = (xa + q * w * sa, ya + (k - 0.012) * sa), (xb + q * w * sb, yb + (k - 0.012) * sb)
                for (x0, y0), (x1, y1), sag in ((a, b, 0.10), (a, (-0.3, a[1] - 0.06), 0.05), (b, (ASPECT + 0.2, b[1] - 0.02), 0.02)):
                    d.line([p(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t + 4 * sag * t * (1 - t)) for t in u], fill=dark, width=round(4.5 * K) + 1)

    return finish(rng, draw(img, roofs), 0.45)


def pradera(rng):
    sun = 0.30
    img = ramp(YY, (0, "1a56bd"), (0.30, "3f8fe6"), (0.55, "8cc6f5"), (0.70, "d8f0fb"))
    img = img + rgb("fff3d0") * (0.28 * spot(sun, 0.02, 0.55, 0.45))[..., None]
    wisps = np.clip(stretch(rng, 6, 6, 5, 0.58) * 2.2, 0, 1) * smooth(0.60, 0.10, YY)
    img = over(img, rgb("ffffff"), wisps * 0.38)
    near, far = ("7ea2d8", "a6c2ea", "d3e1f6", "f3f7fd", "ffffff"), ("6d94d0", "95b5e4", "c4d7f2", "ebf2fc", "ffffff")
    img = cloud(rng, img, (1.28, 0.690, 0.62, 0.500), 9000, sun, near, far, up=0.38, bias=-0.17)
    img = cloud(rng, img, (0.10, 0.690, 0.42, 0.260), 5000, sun, near, far, up=0.38, bias=-0.17)
    img = cloud(rng, img, (0.70, 0.690, 0.60, 0.110), 3600, sun, near, far, up=0.38, haze=0.92, bias=-0.17)
    img = ranges(rng, img, sun, "e8f4ff", ((0.655, 0.040, 5, "6f9fd0", "b9d8ee"), (0.690, 0.026, 7, "4f86a8", "a6d0cf")))
    shadow = smooth(0.42, 0.62, noise(rng, 2.4, 3, 0.5))
    for i, (height, amp, dark, light) in enumerate(((0.725, 0.022, "4d9a72", "a5d88c"), (0.765, 0.030, "358a55", "8fd268"), (0.825, 0.040, "23783f", "78c84c"))):
        edge = height - amp * line(rng, 3 + i, 3, 0.4)
        depth = YY - edge[None, :]
        texture = 0.70 * shift(shadow, 0.3 * i, 0) + 0.30 * (stretch(rng, 160, 4, 5) + 0.5)
        color = tint(np.clip(1.05 - texture - 1.6 * depth, 0, 1), dark, light, "d6f08c")
        img = over(img, color, below(edge))
        if i < 2:  # arboledas lejanas
            balls = [(x, edge[int(np.clip(x / ASPECT, 0, 1) * (W - 1))] - rng.uniform(0, 0.012) * (1 + i), rng.uniform(0.004, 0.010) * (1 + 0.6 * i))
                     for c in rng.uniform(0, ASPECT, 7) for x in rng.normal(c, 0.05, 60)]
            alpha, nx, ny, nz = puffs(rng, balls, 60, 0.012, 1)
            img = over(img, tint(np.clip(0.45 - 0.5 * ny - 0.2 * nx, 0, 1), "1f5a44", "3a8a50", "9ad46a"), alpha)
    # Árbol solitario en la loma.
    tx, ty = 0.42, 0.835
    img = over(img, rgb("1f6a34"), 0.55 * spot(tx + 0.045, ty + 0.012, 0.150, 0.010))
    img = draw(img, lambda d, p: trunk(d, p, rng, tx, ty, 0.0135, 0.20, "4a3a30"))
    lobes = [(tx + 0.150 * np.cos(a) * q, ty - 0.250 + 0.095 * np.sin(a) * q, rng.uniform(0.036, 0.056)) for a, q in zip(np.linspace(0, 6.28 * 3, 24), np.linspace(0.05, 1, 24) ** 0.6)]
    balls = []
    for x, y, r in lobes:
        balls.append((x, y, r))
        for _ in range(90):
            a, s = rng.uniform(0, 6.3), rng.uniform(0.006, 0.014)
            balls.append((x + (r - 0.3 * s) * np.cos(a) * rng.uniform(0.3, 1), y + (r - 0.3 * s) * np.sin(a) * rng.uniform(0.3, 1), s))
    alpha, nx, ny, nz = puffs(rng, balls, 90, 0.012, 1.0)
    height = np.clip((ty - 0.14 - YY) / 0.24, 0, 1)
    leaf = np.clip(0.20 - 0.34 * ny - 0.22 * nx + 0.40 * height + 0.45 * (noise(rng, 170, 3, 0.75) - 0.5), 0, 1)
    img = over(img, tint(leaf, "0f3f34", "1f6b3c", "4aa53e", "a5d650", "ecf79a"), alpha)
    hill = lambda x: 0.880 + 0.022 * np.sin(x * 2.3 + 0.6)
    bodies = ("4aa03c", "3f9636", "358b31", "2b7e2c", "226f27", "1a5f22")
    blades = ("a4dc5c", "92d150", "7fc646", "6cb93e", "58a836", "44922e")
    img = grass(rng, img, hill, bodies, blades, 3000, 0.022, ("f4ffb0", sun), 0.95, 0.80)
    beds = rng.uniform(0, ASPECT, 15)
    petals = ("ffffff", "ffffff", "bfd6ff", "7fa8ff", "ffe27a", "ffc4dc")

    def flowers(count, low, high, size):
        def shapes(d, p):
            for y in np.sort(rng.uniform(low, high, count)):
                x, s = rng.choice(beds) + rng.normal(0, 0.075), size * (0.35 + 1.9 * (y - 0.86) / 0.14) * rng.uniform(0.7, 1.2)
                d.line([p(x, y), p(x - s * 0.6, y + s * 5)], fill=paint("2f7d2c"), width=max(1, round(s * H * 0.35)))
                flower(d, p, rng, x, y, s, rgb(rng.choice(petals)), "ffcf4a", squash=0.62)
        return shapes

    img = draw(img, flowers(1050, 0.875, 0.985, 0.0052), 0.78)
    img = draw(img, flowers(15, 0.99, 1.03, 0.017), 0.78, soft=13)

    def seeds(d, p):
        for _ in range(110):
            x, y, s = rng.uniform(0, ASPECT), rng.uniform(0.25, 0.92), rng.uniform(0.0014, 0.0042)
            petal(d, p, x, y, s * 2, rng.uniform(0, 6.3), s * 0.9, rgb("ffffff"), 0.92)

    return finish(rng, draw(img, seeds), 0.10, 0.92, 0.22)


def trunk(d, p, rng, x, y, w, h, color):
    """Tronco con tres ramas, para copas de árbol."""
    d.polygon([p(x - w * 1.5, y + 0.01), p(x - w * 0.7, y - h * 0.3), p(x - w * 0.45, y - h), p(x + w * 0.45, y - h), p(x + w * 0.7, y - h * 0.3), p(x + w * 1.6, y + 0.01)], fill=paint(color))
    for side, up, reach in ((-1, 0.45, 5), (1, 0.55, 4.5), (-1, 0.75, 3)):
        a, b = p(x, y - h * up), p(x + side * w * reach, y - h * (up + 0.45))
        d.line([a, b], fill=paint(color), width=max(1, round(w * H * 0.9)))


def petal(d, p, x, y, length, angle, width, color, alpha=1.0, fold=0.86):
    """Pétalo u hoja: dos mitades; la segunda, en sombra (`fold`), da el pliegue."""
    c, s = np.cos(angle), np.sin(angle)
    t = np.linspace(0, 1, 9)
    half = width * np.sin(np.pi * t**0.8)
    for sign, shade in ((1, 1.0), (-1, fold)):
        pts = [(x + c * length * u - s * sign * v, y + s * length * u + c * sign * v) for u, v in zip(t, half)]
        d.polygon([p(*q) for q in pts], fill=paint(color * shade, alpha))


def flower(d, p, rng, x, y, size, color, heart, squash=1.0, count=5):
    turn = rng.uniform(0, 6.3)
    for k in range(count):
        a = turn + k * 2 * np.pi / count
        petal(d, p, x, y, size * (squash + (1 - squash) * abs(np.cos(a))), a, size * 0.36, color * rng.uniform(0.92, 1.0), fold=np.array([0.95, 0.85, 0.91]))
    r = size * 0.22
    d.ellipse([*p(x - r, y - r * squash), *p(x + r, y + r * squash)], fill=paint(heart))


def mar(rng):
    sx, horizon = 0.66, 0.640
    t = YY / horizon
    img = ramp(t, (0, "16305e"), (0.30, "35598c"), (0.55, "8a86a4"), (0.75, "e2a07c"), (0.90, "ffc070"), (1, "ffe09a"))
    side = np.exp(-(((XX - sx) / 0.8) ** 2))[..., None]
    img = over(img, ramp(t, (0, "122650"), (0.5, "4a6294"), (0.85, "a88aa4"), (1, "d8a08c")), 0.75 * (1 - side[..., 0]))
    wisps = np.clip(stretch(rng, 6, 6, 5, 0.58) * 2.0, 0, 1) * smooth(0.60, 0.15, YY)
    img = over(img, tint(np.clip(t, 0, 1), "7f93bc", "ffc79a", "ffe0a8"), wisps * 0.55)
    near = ("7a5a78", "c47e70", "f7a864", "ffd488", "fff4cc")
    far = ("3c4c7c", "6c6c98", "ae8a9c", "eeb498", "ffe4bc")
    img = cloud(rng, img, (1.50, 0.655, 0.62, 0.520), 9000, sx, near, far)
    img = cloud(rng, img, (0.02, 0.655, 0.44, 0.330), 6000, sx, near, far)
    img = cloud(rng, img, (0.78, 0.655, 0.70, 0.085), 4000, sx, near, far, haze=0.90)
    r = np.hypot(XX - sx, YY - 0.575)
    img = img + rgb("ffd080") * (0.75 * np.exp(-r / 0.075) + 0.30 * np.exp(-r / 0.25))[..., None]
    img = over(img, rgb("fff8e0"), smooth(0.0405, 0.0390, r))
    island = lambda c, w, h: h * np.exp(-(((LINE - c) / w) ** 2)) * (1 + 0.25 * line(rng, 30, 5, 0.6))
    land = horizon + 0.0015 - island(0.22, 0.10, 0.030) - island(0.32, 0.05, 0.017) - island(1.62, 0.09, 0.024)
    img = over(img, tint(smooth(0, 0.03, YY - land[None, :]), "4e4a72", "a87c86"), below(land) * (land < horizon - 0.001)[None, :])
    ship = lambda d, p: galleon(d, p, 1.14, horizon + 0.014, 0.250)
    img = np.clip(draw(img, ship), 0, 1)

    # Olas en perspectiva: el mismo ruido, muestreado según la distancia al horizonte.
    deep = np.clip(YY - horizon, 1e-4, None)
    waves = noise(rng, 26, 6, 0.62)
    far_v = 0.075 / (deep + 0.012)
    def swell(scale, drift):
        u = ((XX - 0.89) * far_v * scale + drift) * H
        v = far_v * scale * 3.2 * H
        fold = lambda a, n: np.abs((a.astype(np.int64)) % (2 * n - 2) - (n - 1))
        return waves[fold(v, H), fold(u, W)] - 0.5
    slope = swell(0.42, 0.2) * 0.6 + swell(1.1, 1.4) * 0.4
    mirror = horizon - deep * 1.5 + slope * (0.06 + deep * 1.3)
    sea = shift(img, slope * 0.03, np.minimum(mirror, horizon - 0.002) - YY)
    body = tint(np.clip(deep / 0.36, 0, 1), "c98a78", "5f6a8c", "24406e", "12254c")
    sea = body + (sea * np.array([0.80, 0.80, 0.88], dtype=F) - body) * (0.62 - 0.55 * deep)[..., None]
    sea = sea * (1 + 1.1 * slope)[..., None]
    path = np.exp(-(((XX - sx) / (0.035 + deep * 0.75)) ** 2))
    glint = smooth(0.02, 0.16, slope + 0.05 * path) * path
    sea = sea + rgb("ffcf7c") * (glint * 0.80)[..., None] + rgb("ffe9b0") * (0.30 * path * np.exp(-deep / 0.05))[..., None]
    foam = smooth(0.17, 0.24, slope) * smooth(0.10, 0.30, deep)
    sea = over(sea, rgb("e8c8b8"), foam * 0.35)
    img = over(img, sea, smooth(-0.0006, 0.0006, YY - horizon))
    img = draw(img, ship)
    img = draw(img, lambda d, p: d.polygon([p(1.045, horizon + 0.0135), p(1.245, horizon + 0.0135), p(1.205, horizon + 0.019), p(1.08, horizon + 0.019)], fill=paint("1c2142", 0.75)), soft=1.5)
    img = over(img, rgb("ffd49a"), 0.30 * np.exp(-(((YY - horizon) / 0.010) ** 2)))

    def gulls(d, p):
        for x, y, s in ((0.98, 0.33, 0.017), (1.04, 0.29, 0.012), (0.93, 0.27, 0.010), (1.09, 0.35, 0.009), (0.43, 0.42, 0.010), (0.47, 0.40, 0.007)):
            for side in (-1, 1):
                u = np.linspace(0, 1, 10)
                up = [(x + side * s * k, y - s * (0.75 * np.sin(np.pi * k * 0.75) - 0.25 * k)) for k in u]
                low = [(a, b + s * 0.11 * (1 - k)) for (a, b), k in zip(up, u)]
                d.polygon([p(*q) for q in up + low[::-1]], fill=paint("2a2c50"))

    return finish(rng, draw(img, gulls), 0.40, 0.80)


def galleon(d, p, x, y, size):
    """Velero de tres palos a contraluz."""
    q = lambda a, b: p(x + a * size, y - b * size)
    hull, wood = paint("1b1c38"), paint("2b2748")
    d.polygon([q(-0.36, 0.13), q(-0.33, 0.0), q(0.30, 0.0), q(0.41, 0.115), q(0.34, 0.10), q(0.20, 0.075), q(-0.18, 0.075), q(-0.22, 0.14)], fill=hull)
    d.line([q(0.36, 0.105), q(0.62, 0.21)], fill=wood, width=round(7 * K) + 1)
    thin = max(1, round(2.4 * K))
    for mx, top, wide, sails in ((-0.20, 0.66, 0.105, 2), (0.02, 0.86, 0.150, 3), (0.22, 0.74, 0.125, 3)):
        d.line([q(mx, 0.07), q(mx, top)], fill=wood, width=round(8 * K) + 1)
        for foot in (-0.09, 0.09):
            d.line([q(mx + foot, 0.08), q(mx, top - 0.05)], fill=wood, width=thin)
        level = 0.135
        for k in range(sails):
            h, w = (top - 0.165) / sails, wide * (1 - 0.24 * k)
            u = np.linspace(0, 1, 9)
            head = [(mx - w * 0.84 + 1.68 * w * a, level + h * 0.90) for a in u]
            right = [(mx + w * (0.84 + 0.16 * a) + 0.030 * np.sin(np.pi * a), level + h * (0.90 - 0.90 * a)) for a in u]
            foot = [(mx + w - 2 * w * a, level + 0.030 * np.sin(np.pi * a)) for a in u]
            left = [(mx - w * (1 - 0.16 * a) + 0.030 * np.sin(np.pi * a), level + h * 0.90 * a) for a in u]
            d.polygon([q(*c) for c in head + right + foot + left], fill=paint("c98a78"))
            d.polygon([q(*c) for c in [(mx + w * 0.25, level + h * 0.90)] + right + foot[:4]], fill=paint("8f5f70"))
            d.line([q(mx - w, level + h * 0.93), q(mx + w, level + h * 0.93)], fill=wood, width=round(5 * K) + 1)
            level += h
        d.polygon([q(mx, top + 0.045), q(mx, top + 0.005), q(mx - 0.085, top + 0.018)], fill=paint("a84848"))
    for a, b in ((0.24, 0.62), (0.24, 0.42)):
        d.polygon([q(a, b), q(0.58, 0.195), q(0.30, 0.14)], fill=paint("b87c74" if b > 0.5 else "95667a"))


def eclipse(rng):
    cx, cy, r0 = 0.89, 0.350, 0.128
    dx, dy = XX - cx, YY - cy
    r = np.hypot(dx, dy)
    # Nubes en espiral: el ruido se muestrea girado, cada vez más cuanto más cerca del disco.
    turn = 2.3 * np.log(r + 0.06)
    c, s = np.cos(turn), np.sin(turn)
    base, detail = noise(rng, 3.2, 7, 0.56), noise(rng, 9, 6, 0.6)
    ax, ay = c * dx - s * dy, (s * dx + c * dy) * 1.0
    swirl = 0.68 * shift(base, ax * 0.75 + ASPECT / 2 - XX, ay * 0.75 + 0.5 - YY) + 0.32 * shift(detail, ax * 0.6 + ASPECT / 2 - XX, ay * 0.6 + 0.5 - YY)
    near = np.exp(-np.clip(r - r0, 0, None) / 0.30)
    glow = np.clip(1.9 * (swirl - 0.36), 0, 1) * (0.25 + 0.95 * near) + 0.10 * near + 0.42 * smooth(0.45, 0.80, YY) * (0.4 + swirl)
    img = tint(np.clip(glow, 0, 1), "0a0206", "3a0610", "8a1016", "dc3a1c", "ff9a48", "ffe0a0")
    angle = np.arctan2(dy, dx)
    rays = sum(np.cos(k * angle + rng.uniform(0, 6.3)) / k**0.45 for k in range(3, 26))
    rays = (rays - rays.min()) / (rays.max() - rays.min())
    out = np.clip(r - r0, 0, None)
    corona = np.exp(-out / 0.006) * 1.5 + np.exp(-out / (0.018 + 0.075 * rays**2)) * 0.95 + np.exp(-out / 0.16) * 0.28
    img = img + tint(np.clip(np.exp(-out / 0.045), 0, 1), "c0280f", "ff7a2a", "ffd9a0", "fff8ec") * corona[..., None]
    img = over(img, rgb("050104"), smooth(r0 + 0.0012, r0 - 0.0012, r))
    bead = np.hypot(XX - cx - r0 * 0.72, YY - cy + r0 * 0.70)
    img = img + rgb("fff2dc") * (1.6 * np.exp(-((bead / 0.010) ** 2)) + 0.55 * np.exp(-bead / 0.030))[..., None]
    img = ranges(rng, img, cx, "ff6a30", ((0.760, 0.075, 9, "4a0d14", "a82a1c"), (0.810, 0.070, 11, "2a070e", "701814")))

    def ruins(base, low, high, count, color):
        def shapes(d, p):
            fill = paint(color)
            for x in np.sort(rng.uniform(-0.05, ASPECT + 0.05, count)):
                away = np.clip(abs(x - cx) / 0.5, 0.25, 1)
                w = rng.uniform(0.016, 0.040)
                h = max(rng.uniform(low, high) * away, w * 1.8)
                top = base - h
                kind = rng.random()
                if kind < 0.42:  # torre con aguja
                    d.rectangle([*p(x, top), *p(x + w, 1.02)], fill=fill)
                    d.polygon([p(x - w * 0.12, top), p(x + w / 2, top - w * rng.uniform(1.3, 2.3)), p(x + w * 1.12, top)], fill=fill)
                    for k in (0, 1):
                        d.polygon([p(x + k * w - w * 0.10, top + w * 0.4), p(x + k * w, top - w * 0.9), p(x + k * w + w * 0.10, top + w * 0.4)], fill=fill)
                elif kind < 0.72:  # torre partida
                    cut = [(x + w * k / 6, top + rng.uniform(0, w * 1.3)) for k in range(7)]
                    d.polygon([p(*q) for q in cut] + [p(x + w, 1.02), p(x, 1.02)], fill=fill)
                else:  # muralla almenada
                    long = w * rng.uniform(2.5, 4.5)
                    d.rectangle([*p(x, base - h * 0.45), *p(x + long, 1.02)], fill=fill)
                    for k in np.arange(0, long, 0.0105):
                        if rng.random() < 0.82:
                            d.rectangle([*p(x + k, base - h * 0.45 - 0.0085), *p(x + k + 0.0058, base - h * 0.45)], fill=fill)
        return shapes

    img = draw(img, ruins(0.88, 0.05, 0.20, 34, "24060c"))
    img = over(img, rgb("b8301c"), 0.34 * smooth(0.74, 0.95, YY) * noise(rng, 5, 5))
    img = draw(img, ruins(0.95, 0.05, 0.24, 26, "0d0206"))
    edge = 0.940 - 0.030 * line(rng, 9, 8, 0.55)
    img = over(img, rgb("060103"), below(edge))

    def birds(d, p):
        for _ in range(46):
            a, q = rng.uniform(0, 6.3), rng.uniform(0.19, 0.50)
            bird(d, p, rng, cx + q * 1.25 * np.cos(a), cy + 0.02 + q * 0.62 * np.sin(a), rng.uniform(0.004, 0.011), "0b0205")

    img = draw(img, birds)
    img = img + sparks(rng, 90, (0, ASPECT, 0.45, 0.98), "ff7a30", 1.7) + sparks(rng, 26, (0, ASPECT, 0.60, 0.98), "ffb060", 3.0, 0.8)
    return finish(rng, img, 0.50, 0.70, 0.42)


def bough(rng, x, y, angle, length, width, bend=0.0, split=0.22):
    """Rama que se divide: tramos con su grosor y puntos donde brotan hojas o flores."""
    parts, buds, todo = [], [], [(x, y, angle, length, width)]
    while todo:
        x, y, a, long, w = todo.pop()
        for k in range(12):
            a += rng.normal(0, 0.10) + bend
            x1, y1, thick = x + np.cos(a) * long / 12, y + np.sin(a) * long / 12, w * (1 - 0.05 * k)
            parts.append((x, y, x1, y1, thick))
            if thick < 0.0042:
                buds.append((x1, y1, a))
            if k > 1 and long > 0.07 and rng.random() < split:
                todo.append((x1, y1, a + rng.choice((-1, 1)) * rng.uniform(0.35, 0.85), long * rng.uniform(0.40, 0.62), thick * 0.58))
            x, y = x1, y1
    return parts, buds


def branches(d, p, parts, color, light):
    for x0, y0, x1, y1, w in parts:
        d.line([p(x0, y0), p(x1, y1)], fill=paint(color), width=max(1, round(w * H * 2)))
        r = w / 2
        d.ellipse([*p(x1 - r, y1 - r), *p(x1 + r, y1 + r)], fill=paint(color))
        if w > 0.003:
            d.line([p(x0, y0 - w * 0.30), p(x1, y1 - w * 0.30)], fill=paint(light), width=max(1, round(w * H * 0.4)))


def rain(d, p, rng, count, length, width, alpha, color="e8f6ff", slant=-0.10):
    for _ in range(count):
        x, y, s = rng.uniform(-0.05, ASPECT + 0.05), rng.uniform(-0.1, 1), length * rng.uniform(0.6, 1.3)
        d.line([p(x, y), p(x + slant * s, y + s)], fill=paint(color, alpha * rng.uniform(0.4, 1)), width=max(1, round(width * K)))


def grove(rng, img, base, height, count, sizes, colors, light=(-0.15, -0.45), cells=45, amount=0.016):
    """Masa de copas de árbol. `base` y `height` son perfiles (W,)."""
    at = lambda v, x: v[int(np.clip(x / ASPECT, 0, 1) * (W - 1))]
    balls = []
    for _ in range(count):
        x, v = rng.uniform(-0.03, ASPECT + 0.03), rng.random() ** 0.8
        r = rng.choice(sizes)
        balls.append((x, at(base, x) - max(0.0, at(height, x) * v - r), r))
    alpha, nx, ny, nz = puffs(rng, balls, cells, amount, 1.1)
    leaf = np.clip(0.40 + light[1] * ny + light[0] * nx + 0.10 * nz + 0.62 * (noise(rng, 130, 3, 0.75) - 0.5), 0, 1)
    return over(img, tint(leaf, *colors), alpha)


def lluvia(rng):
    shore = 0.600
    img = tint(np.clip(YY / shore, 0, 1), "e6f5dc", "c2e4c6", "93ccae")
    for base, tall, count, sizes, colors, mist in (
        (0.610, 0.42, 1500, (0.050, 0.030, 0.016), ("6fb59a", "8ccbaa", "b4e2bd", "d6f2cc"), 0.50),
        (0.612, 0.27, 1700, (0.042, 0.024, 0.012), ("2f7d68", "4ba07a", "84c886", "c4eb9c"), 0.42),
        (0.614, 0.125, 1500, (0.028, 0.016, 0.009), ("0f4a40", "1f7050", "4fa858", "a8dc6c"), 0.10),
    ):
        profile = tall * (0.68 + 0.32 * line(rng, 4, 4, 0.55)) + 0.10 * tall * ((LINE - 0.95) / 0.9) ** 2 * 6
        img = grove(rng, img, np.full(W, base), profile, count, sizes, colors)
        img = over(img, rgb("dcf2dc"), mist * smooth(base - tall, base, YY) * (0.4 + 0.9 * noise(rng, 4, 5)) * (YY < base))
    deep = np.clip(YY - shore, 0, None)
    fine, wide = stretch(rng, 80, 4, 7), stretch(rng, 12, 3, 5)
    mirror = shore - deep * 1.45 + (fine * 0.060 + wide * 0.030) * (0.25 + deep * 4)
    water = shift(img, wide * 0.012, mirror - YY)
    water = water * np.array([0.52, 0.70, 0.66], dtype=F) * (1 - 0.95 * deep)[..., None] + rgb("0c4a48") * 0.10
    img = over(img, water, below(shore + 0.002 * line(rng, 12, 4)))
    img = over(img, rgb("e4f6e0"), 0.30 * np.exp(-(((YY - shore) / 0.014) ** 2)) * noise(rng, 5, 4))
    img = draw(img, lambda d, p: rain(d, p, rng, 1500, 0.035, 1.6, 0.42))

    def pond(d, p):
        near = lambda y: (y - shore) / (1 - shore)
        for y in np.sort(shore + 0.02 + (0.42 - 0.02) * rng.random(330) ** 0.85):  # ondas
            x, s = rng.uniform(0, ASPECT), 0.10 + 0.95 * near(y)
            big, a = rng.uniform(0.012, 0.062) * s, rng.uniform(0.25, 0.75)
            for k, q in enumerate((1.0, 0.62, 0.30)):
                box = [*p(x - big * q, y - big * q * 0.30), *p(x + big * q, y + big * q * 0.30)]
                d.ellipse([box[0], box[1] + 3 * K + 1, box[2], box[3] + 3 * K + 1], outline=paint("0a3a3a", a * 0.55), width=max(1, round(3.2 * K * s)) + 1)
                d.ellipse(box, outline=paint("e2fbf0", a * (1 - 0.22 * k)), width=max(1, round(2.6 * K * s)) + 1)
            if rng.random() < 0.35:  # salpicadura
                for _ in range(5):
                    ax, ay, q = x + rng.normal(0, 0.006) * s, y - rng.uniform(0.002, 0.020) * s, 0.0011 * s
                    d.ellipse([*p(ax - q, ay - q), *p(ax + q, ay + q)], fill=paint("f4fffa", 0.85))
        spots = [(cx + rng.normal(0, 0.12), cy + rng.normal(0, 0.030)) for cx, cy, n in ((0.24, 0.80, 17), (1.48, 0.74, 15), (1.10, 0.93, 11)) for _ in range(n)]
        for x, y in sorted(spots, key=lambda q: q[1]):  # nenúfares
            if y < shore + 0.04:
                continue
            r, cut = 0.052 * (0.25 + 0.9 * near(y)) * rng.uniform(0.6, 1.1), rng.uniform(200, 330)
            box = lambda dy, q=1.0: [*p(x - r * q, y - r * 0.31 * q + dy), *p(x + r * q, y + r * 0.31 * q + dy)]
            d.ellipse(box(0.006 * (0.3 + near(y)), 1.03), fill=paint("062a2c", 0.55))
            d.pieslice(box(0), cut + 24, cut + 360, fill=paint("8fcf62"))
            d.pieslice(box(0.0012, 0.95), cut + 24, cut + 360, fill=paint(rgb("3c8f4c") * rng.uniform(0.85, 1.15)))
            for a in np.linspace(cut + 40, cut + 344, 9):
                b = np.deg2rad(a)
                d.line([p(x, y), p(x + r * 0.86 * np.cos(b), y + r * 0.31 * 0.86 * np.sin(b))], fill=paint("2c7440"), width=max(1, round(2.4 * K)))
            if rng.random() < 0.16:
                s = r * 0.62
                for ring, tone in ((1.0, "f7a8c8"), (0.72, "ffd0e2")):
                    for a in np.linspace(np.pi * 1.04, np.pi * 1.96, 9):
                        petal(d, p, x, y - s * 0.10, s * ring * (0.75 + 0.25 * abs(np.sin(a))), a, s * 0.17, rgb(tone))

    img = draw(img, pond, shore)
    img = draw(img, lambda d, p: rain(d, p, rng, 420, 0.085, 2.4, 0.36))

    greens = [rgb(c) for c in ("2f8038", "4a9f3c", "74c043", "a4dc55", "d2f27a")]

    def leaves(d, p, specs, size):
        for args in specs:
            parts, buds = bough(rng, *args)
            branches(d, p, parts, "23392c", "56704c")
            for x, y, a in buds:
                for _ in range(2):
                    s = size * rng.uniform(0.65, 1.25)
                    turn = np.pi / 2 + rng.normal(0, 0.55) + 0.35 * np.cos(a)
                    tone = greens[rng.integers(0, 5)]
                    petal(d, p, x, y, s, turn, s * 0.25, tone)
                    d.line([p(x, y), p(x + np.cos(turn) * s * 0.92, y + np.sin(turn) * s * 0.92)], fill=paint(tone * 0.72), width=max(1, round(2 * K)))
                    if rng.random() < 0.05:
                        q, ex, ey = 0.0020, x + np.cos(turn) * s, y + np.sin(turn) * s
                        d.ellipse([*p(ex - q, ey - q), *p(ex + q, ey + q * 1.6)], fill=paint("f2fff6", 0.95))

    left = [(-0.05, 0.02, 0.28, 0.62, 0.014, 0.010), (-0.05, 0.16, 0.10, 0.36, 0.010, 0.014), (0.25, -0.05, 0.55, 0.34, 0.009, 0.0)]
    right = [(ASPECT + 0.05, -0.01, np.pi - 0.30, 0.50, 0.012, -0.010), (1.52, -0.05, np.pi - 0.75, 0.24, 0.008, 0.0)]
    img = draw(img, lambda d, p: leaves(d, p, left + right, 0.033))
    img = draw(img, lambda d, p: leaves(d, p, [(-0.10, -0.06, 0.5, 0.20, 0.010, 0.0), (ASPECT + 0.08, 0.10, np.pi + 0.1, 0.16, 0.010, 0.0)], 0.120), soft=15)
    img = draw(img, lambda d, p: rain(d, p, rng, 60, 0.20, 5, 0.30), soft=2)
    return finish(rng, img, 0.35, 0.80, 0.42)


def petalos(rng):
    sun, shore = 0.62, 0.720
    img = ramp(YY / shore, (0, "4f7fd8"), (0.35, "93b4f0"), (0.62, "d6c8f0"), (0.82, "ffd3da"), (1, "ffe9d2"))
    img = img + rgb("ffe2b8") * (0.16 * spot(sun, shore - 0.03, 0.50, 0.22))[..., None]
    img = over(img, rgb("fff4fa"), np.clip(stretch(rng, 6, 6, 5, 0.58) * 2.2, 0, 1) * smooth(0.60, 0.10, YY) * 0.55)
    near, far = ("b79ccc", "dcb2cf", "f8cfd4", "ffe8dc", "fffaf0"), ("94a0d6", "b9b6e2", "e2cbe6", "fae4ec", "ffffff")
    img = cloud(rng, img, (1.02, 0.735, 0.50, 0.300), 7000, sun, near, far, up=0.12)
    img = cloud(rng, img, (0.10, 0.735, 0.40, 0.170), 4200, sun, near, far, up=0.12)
    img = ranges(rng, img, sun, "ffe4d8", ((0.680, 0.034, 5, "8c8fcc", "e6c4dc"), (0.708, 0.022, 7, "6a72b0", "c9a8cc")))
    img = grove(rng, img, np.full(W, 0.732), 0.055 * (0.75 + 0.25 * line(rng, 9, 4)), 1900, (0.018, 0.011, 0.006), ("a85f92", "e08fb4", "ffc4d8", "fff0f4"), (-0.10, -0.40), 60, 0.012)
    img = over(img, rgb("ffe6e4"), 0.40 * np.exp(-(((YY - shore) / 0.022) ** 2)) * noise(rng, 5, 4))
    deep = np.clip(YY - shore, 0, None)
    fine, wide = stretch(rng, 80, 4, 8), stretch(rng, 12, 3, 5)
    mirror = shore - deep * 2.3 + (fine * 0.070 + wide * 0.030) * (0.25 + deep * 5)
    water = shift(img, wide * 0.010, mirror - YY) * np.array([0.80, 0.80, 0.92], dtype=F)
    water = water + rgb("ffe8cc") * (np.clip(fine * 2.4, 0, 1) ** 2 * np.exp(-(((XX - sun) / 0.30) ** 2)) * 0.6)[..., None]
    img = over(img, water, below(shore + 0.002 * line(rng, 12, 4)))
    pinks = [rgb(c) for c in ("f79cc0", "ffb7d2", "ffcfe0", "ffe3ec", "fff5f8")]

    def floating(d, p):
        rng = np.random.default_rng(9)  # aparte: cuántos caen en cada calle depende del tamaño de la imagen
        lanes = stretch(rng, 9, 3, 6)
        for y in np.sort(shore + 0.015 + (0.985 - shore) * rng.random(9000) ** 0.8):
            x = rng.uniform(0, ASPECT - 0.001)
            if y < 1 and lanes[int(y * (H - 1)), int(x * H)] > 0.02:
                s = 0.0085 * (0.18 + 1.1 * (y - shore) / (1 - shore)) * rng.uniform(0.7, 1.2)
                d.ellipse([*p(x - s, y - s * 0.30), *p(x + s, y + s * 0.30)], fill=paint(pinks[rng.integers(0, 5)] * rng.uniform(0.86, 1), 0.92))

    img = draw(img, floating, shore)

    def blossom(d, p, specs, size, each):
        for args in specs:
            parts, buds = bough(rng, *args)
            branches(d, p, parts, "3a2338", "7a5670")
            for back in (True, False):  # primero las flores en sombra
                for x, y, _ in buds:
                    for _ in range(each):
                        s = size * rng.uniform(0.7, 1.15)
                        tone = pinks[rng.integers(0, 2)] * 0.84 if back else pinks[rng.integers(1, 5)]
                        flower(d, p, rng, x + rng.normal(0, size * 0.95), y + rng.normal(0, size * 0.85), s, tone, "c74a78" if back else "e8709a", squash=rng.uniform(0.6, 1))

    main = [(ASPECT + 0.05, 0.10, np.pi - 0.05, 0.92, 0.026, -0.006), (ASPECT + 0.05, 0.30, np.pi + 0.10, 0.50, 0.018, -0.020), (1.45, -0.06, np.pi - 0.60, 0.42, 0.014, 0.0)]
    side = [(-0.05, 0.03, 0.18, 0.46, 0.015, 0.010)]
    img = draw(img, lambda d, p: blossom(d, p, main + side, 0.0125, 2))
    img = draw(img, lambda d, p: blossom(d, p, [(ASPECT + 0.06, -0.05, np.pi - 0.6, 0.20, 0.016, 0.0)], 0.050, 1), soft=14)

    def flying(count, low, high):
        def shapes(d, p):
            for _ in range(count):
                s = rng.uniform(low, high)
                petal(d, p, rng.uniform(0, ASPECT), rng.uniform(0.05, 1), s, rng.uniform(0, 6.3), s * rng.uniform(0.18, 0.42), pinks[rng.integers(0, 5)], 0.96)
        return shapes

    img = draw(img, flying(230, 0.006, 0.014))
    img = draw(img, flying(16, 0.035, 0.060), soft=12)
    return finish(rng, img, 0.14, 0.90, 0.20)


def neon(rng):
    vx, vy, f, eye, street = 0.93, 0.585, 0.95, 1.7, 6.0
    colors = ("ff3d9a", "24e0ff", "ffb03a", "9a5cff", "ff5a5a", "3dffb8")
    fog = lambda z: 1 - np.exp(-z / 75)
    img = ramp(YY / vy, (0, "070818"), (0.40, "1a1040"), (0.75, "5a1f78"), (1, "d8489c"))
    img = img + rgb("ff6ab0") * (0.55 * spot(vx, vy, 0.28, 0.20))[..., None]
    blocks = []
    for side in (-1, 1):
        z = 4.5
        while z < 300:
            deep = rng.uniform(7, 15)
            signs = [(rng.uniform(0.5, deep - 0.5), rng.uniform(4, 9), rng.uniform(4, 13), rng.uniform(1.0, 2.0), rng.choice(colors), rng.integers(1 << 30)) for _ in range(rng.integers(2, 5))]
            blocks.append((z, z + deep, side, street + rng.uniform(0, 1.8), rng.uniform(17, 46) * (1 + z / 160), rng.choice(colors), signs, rng.integers(1 << 30)))
            z += deep + rng.choice((0, 0, 2.0))
    blocks.sort(key=lambda b: -b[0])
    people = [(rng.uniform(-3.6, 3.6), rng.uniform(15, 60), rng.choice(colors)) for _ in range(20)]

    def world(flip):
        """Pinta la calle y, aparte, solo lo que da luz. Con `flip`, su reflejo en el suelo mojado."""
        def shapes(d, p, e):
            def quad(points, color, light=None, alpha=1.0):
                pts = [p(vx + f * a / c, vy - f * ((-b if flip else b) - eye) / c) for a, b, c in points]
                d.polygon(pts, fill=paint(color, alpha))
                e.polygon(pts, fill=paint(light if light is not None else "000000", alpha))
            for z0, z1, side, wall, tall, main, signs, seed in blocks:
                local, air = np.random.default_rng(seed), rgb("8a3a9c")
                mix = lambda c, k=1.0: (rgb(c) if isinstance(c, str) else c) * (1 - fog(z0) * k) + air * fog(z0) * k
                a, b = side * wall, side * (wall + 16)
                quad([(a, 0, z0), (a, tall, z0), (b, tall, z0), (b, 0, z0)], mix("120d2a"))
                quad([(a, 0, z0), (a, tall, z0), (a, tall, z1), (a, 0, z1)], mix("1c1440"))
                if z0 < 170:
                    step, floor = local.choice((0.9, 1.2, 1.6)), local.choice((2.2, 2.7))
                    tones, busy = (main, "ffe0a8", "a8e8ff"), local.uniform(0.18, 0.55)
                    for y in np.arange(4.6, tall - 1.5, floor):
                        band = local.random() < 0.10
                        for q in np.arange(z0 + 0.4, z1 - step * 0.6, step):
                            c = rgb(local.choice(tones)) * local.uniform(0.35, 0.95)
                            if band or local.random() < busy:
                                quad([(a, y, q), (a, y + floor * 0.56, q), (a, y + floor * 0.56, q + step * 0.66), (a, y, q + step * 0.66)], mix(c, 0.6), c * (1 - fog(z0)) * 0.35)
                            elif z0 < 45:
                                quad([(a, y, q), (a, y + floor * 0.56, q), (a, y + floor * 0.56, q + step * 0.66), (a, y, q + step * 0.66)], mix("0c0920"))
                    if local.random() < 0.85:  # escaparates
                        c = rgb(local.choice((main, "ffd9a0", "ff8ac0", "8ae8ff")))
                        wall_z = lambda y0, y1, q0, q1, tone, k=0.0: quad([(a, y0, q0), (a, y1, q0), (a, y1, q1), (a, y0, q1)], mix(tone, 0.6), tone * k * (1 - fog(z0)))
                        for q in np.arange(z0 + 0.3, z1 - 1.2, 2.1):
                            for k in range(6):  # más luz arriba, donde están los tubos
                                wall_z(0.35 + k * 0.46, 0.83 + k * 0.46, q, q + 1.8, c * (0.24 + 0.095 * k), 0.30)
                            for _ in range(7):  # género y clientes, a contraluz
                                w0, h0 = q + local.uniform(0, 1.5), local.uniform(0.3, 1.5)
                                wall_z(0.35, 0.35 + h0, w0, w0 + local.uniform(0.10, 0.34), c * local.uniform(0.06, 0.20))
                            wall_z(1.95, 2.02, q, q + 1.8, c * 0.12)
                    for k in (3.7, tall):  # cornisas de luz
                        quad([(a, k, z0), (a, k + 0.16, z0), (a, k + 0.16, z1), (a, k, z1)], mix(main, 0.6), rgb(main) * (1 - fog(z0)))
                for at, low, high, wide, color, glyphs in sorted(signs, key=lambda s: -s[0]):
                    z, one = z0 + at, np.random.default_rng(glyphs)
                    if low + high > tall or z > 190:
                        continue
                    x0, x1 = side * (wall - wide), side * (wall - 0.1)
                    c = rgb(color)
                    quad([(x0, low, z), (x0, low + high, z), (x1, low + high, z), (x1, low, z)], mix(c * 0.13 + 0.01), c * 0.05)
                    t = 0.085
                    bar = lambda a0, b0, a1, b1, tone: quad([(a0, b0, z), (a0, b1, z), (a1, b1, z), (a1, b0, z)], mix(tone, 0.45), tone * (1 - 0.7 * fog(z)))
                    lo, hi = min(x0, x1), max(x0, x1)
                    for box in ((lo, low, hi, low + t), (lo, low + high - t, hi, low + high), (lo, low, lo + t, low + high), (hi - t, low, hi, low + high)):
                        bar(*box, c)
                    cell = hi - lo
                    hot = c * 0.35 + 0.65
                    for y in np.arange(low + 0.2, low + high - cell * 0.8, cell * 0.95):  # trazos inventados, no son letras
                        g = lambda u: lo + cell * (0.20 + 0.60 * u)
                        v = lambda u: y + cell * 0.72 * u
                        s = cell * 0.075
                        for _ in range(one.integers(3, 6)):
                            if one.random() < 0.55:
                                a0, a1, h = sorted(one.choice((0, 0.33, 0.66, 1), 2, replace=False)) + [one.choice((0.05, 0.35, 0.65, 0.95))]
                                bar(g(a0), v(h), g(a1), v(h) + s, hot)
                            else:
                                b0, b1, h = sorted(one.choice((0, 0.33, 0.66, 1), 2, replace=False)) + [one.choice((0, 0.5, 1))]
                                bar(g(h), v(b0), g(h) + s, v(b1), hot)
            for x, z, tone in sorted(people, key=lambda q: -q[1]):  # gente con paraguas
                c = rgb("080614") * (1 - fog(z)) + rgb("8a3a9c") * fog(z)
                coat = ((-0.06, 0), (-0.09, 0.62), (-0.25, 0.60), (-0.22, 1.05), (-0.23, 1.32), (-0.10, 1.44), (-0.10, 1.50), (-0.115, 1.60), (-0.07, 1.71), (0.07, 1.71), (0.115, 1.60), (0.10, 1.50), (0.10, 1.44), (0.23, 1.32), (0.22, 1.05), (0.25, 0.60), (0.12, 0.62), (0.15, 0), (0.05, 0), (0.02, 0.60), (0.0, 0.60), (0.02, 0))
                quad([(x + a, b, z) for a, b in coat], c)
                u = np.linspace(0, np.pi, 14)
                quad([(x + 0.62 * np.cos(q), 1.86 + 0.34 * np.sin(q), z) for q in u], c * 0.6 + rgb(tone) * 0.16, rgb(tone) * 0.06)
                quad([(x - 0.62, 1.86, z), (x - 0.62, 1.89, z), (x + 0.62, 1.89, z), (x + 0.62, 1.86, z)], c * 0.4 + rgb(tone) * 0.6, rgb(tone) * 0.5)
        return shapes

    def compose(img, flip):
        lamp = Image.new("RGBA", (W * 2, H * 2), (0, 0, 0, 0))
        e = ImageDraw.Draw(lamp)
        img = draw(img, lambda d, p: world(flip)(d, p, e))
        return img, np.asarray(lamp.resize((W, H), Image.LANCZOS).convert("RGB"), dtype=F) / 255

    # Torres lejanas en la niebla.
    def far(d, p):
        for x, w, top, tone in ((0.80, 0.075, 0.20, "6a2f8c"), (1.03, 0.060, 0.27, "7a3592"), (0.905, 0.052, 0.07, "4f2478"), (0.71, 0.05, 0.33, "8a3c9a"), (1.12, 0.05, 0.36, "8a3c9a")):
            d.polygon([p(x - w / 2, 0.7), p(x - w / 2, top + 0.05), p(x - w * 0.28, top), p(x + w * 0.28, top), p(x + w / 2, top + 0.05), p(x + w / 2, 0.7)], fill=paint(tone))
            d.line([p(x, top), p(x, top - 0.06)], fill=paint(tone), width=round(6 * K) + 1)
            for k in (-0.30, 0.0, 0.30):
                d.line([p(x + k * w, top + 0.03), p(x + k * w, 0.6)], fill=paint("ff9ad0", 0.55), width=round(4 * K) + 1)
    img = draw(img, far, soft=1.5)
    img = over(img, rgb("c0489c"), 0.55 * smooth(0.10, vy, YY))
    back, glow = compose(img, True)
    back = back + blur(glow, 10) * 0.6
    wet = smooth(0.30, 0.62, noise(rng, 7, 6, 0.6))
    ripple = stretch(rng, 120, 4, 8)
    back = shift(back, ripple * 0.016, ripple * 0.050)
    ground = np.stack([gaussian_filter(back[..., k], (30 * K, 4 * K)) for k in range(3)], -1)
    ground = rgb("0b0a1e") * 0.75 + ground * (0.30 + 0.62 * wet)[..., None]
    img = np.where((YY > vy)[..., None], ground, img).astype(F)
    img, glow = compose(img, False)
    img = img + blur(glow, 5) * 0.55 + blur(glow, 22) * 0.75 + blur(glow, 90) * 1.0

    def cables(d, p):
        for z in (9, 13, 18, 26, 37, 52):
            for _ in range(3):
                a, b, sag = rng.uniform(9, 22), rng.uniform(9, 22), rng.uniform(0.8, 2.6)
                u = np.linspace(0, 1, 40)
                d.line([p(vx + f * (-7 + 14 * t) / z, vy - f * (a + (b - a) * t - 4 * sag * t * (1 - t) - eye) / z) for t in u], fill=paint("0a0718"), width=max(1, round(60 * K / z)) + 1)
    img = draw(img, cables)
    steam = np.clip(noise(rng, 5, 6, 0.55) - 0.35, 0, 1) * smooth(0.30, 0.62, YY) * smooth(0.95, 0.60, YY)
    img = over(img, rgb("ff7ac4"), steam * 0.42 * np.exp(-(((XX - vx) / 0.45) ** 2)))
    img = draw(img, lambda d, p: rain(d, p, rng, 1100, 0.055, 1.8, 0.26, "d8c8ff"))
    img = draw(img, lambda d, p: rain(d, p, rng, 90, 0.17, 4, 0.22, "ffd0f0"), soft=1.5)
    return finish(rng, img, 0.45, 0.75, 0.45)


def bosque(rng):
    lx, ly = 1.02, 0.17
    r = np.hypot(XX - lx, YY - ly)
    img = tint(np.clip(r / 1.15, 0, 1), "fbffe0", "cdf0b0", "86cc98", "3f8f7c", "1a5052", "0b2c34")
    bark = np.asarray(Image.fromarray(noise(rng, 90, 5, 0.65)[: H // 9]).resize((W, H), Image.BICUBIC), dtype=F)
    angle = np.arctan2(XX - lx, YY - ly + 0.12)
    beams = np.interp(angle, np.linspace(-1.7, 1.7, W), np.clip(line(rng, 26, 4, 0.65) * 1.3 + 0.1, 0, 1)).astype(F)
    beams *= np.exp(-r / 0.62) * smooth(-0.05, 0.20, YY - ly)
    x1 = LINE
    for i, (count, width, tall) in enumerate(((34, 0.0055, 0.10), (22, 0.0095, 0.16), (14, 0.016, 0.22), (8, 0.028, 0.26), (4, 0.052, 0.24))):
        t = i / 4
        tone = ramp(np.full((1, 1), t, dtype=F), (0, "86c69c"), (0.3, "4a947e"), (0.6, "1f5a54"), (1, "07201f"))[0, 0]
        edge = 0.690 + 0.225 * t**1.1 - (0.016 + 0.022 * t) * line(rng, 5, 6, 0.5) - (0.003 + 0.004 * t) * np.abs(line(rng, 220, 3, 0.7))
        spots = np.linspace(-0.02, ASPECT + 0.02, count) + rng.normal(0, 0.45 * ASPECT / count, count)
        if i == 4:
            spots = np.array([0.075, 0.40, 1.47, 1.735])
        for x in spots:
            if i and abs(x - lx) < 0.10 + 0.10 * t:  # el claro queda libre
                continue
            w, lean, foot = width * rng.uniform(0.7, 1.35), rng.normal(0, 0.05), edge[int(np.clip(x / ASPECT, 0, 1) * (W - 1))] + 0.012
            a, b = (int(np.clip((x + q * (w * 5 + 0.05)) * H, 0, W)) for q in (-1, 1))
            if b <= a:
                continue
            y, xx = YY[:, a:b], XX[:, a:b]
            rise = np.clip(foot - y, 0, None)
            half = w * (0.72 + 0.28 * y) + w * 1.9 * np.exp(-rise / (0.022 + w * 0.9)) + w * 0.24 * (bark[:, a:b] - 0.5)
            d = (xx - x - lean * (0.6 - y) - 0.4 * w * np.sin(y * 9 + x * 40)) / half
            lit = np.clip(d * np.sign(lx - x), 0, 1) ** 2.2 * np.exp(-abs(x - lx) / 0.9)
            moss = smooth(0.52, 0.70, bark[:, a:b] + 0.22 * np.exp(-rise / 0.10))
            color = tone * (0.62 + 0.75 * bark[:, a:b])[..., None]
            color = color + (rgb("5f9a3c") * (0.35 + 0.5 * (1 - t)) - color) * (0.55 * moss)[..., None]
            color = color + rgb("d8f5a0") * (0.50 * lit * (0.4 + 0.9 * bark[:, a:b]))[..., None]
            img[:, a:b] = over(img[:, a:b], color, smooth(1.03, 0.97, np.abs(d)) * (y < foot))
        depth = YY - edge[None, :]
        turf = noise(rng, 70, 5, 0.68)
        sun = np.exp(-(((XX - lx) / (0.30 + 0.2 * t)) ** 2))
        moss = tint(np.clip(0.15 + 0.75 * turf + 0.35 * sun - 2.2 * depth, 0, 1), "0c3230", "1f6244", "5aa048", "c0e86c")
        img = over(img, moss * (1 - 0.62 * t) + tone * 0.32 * (1 - t), below(edge))
        if i:
            gap = 0.25 + 0.75 * smooth(0.10, 0.45, np.abs(x1 - lx))
            crown = tall * gap * (0.80 + 0.30 * line(rng, 7, 4))
            dark = [tone * k + rgb(c) * q for k, c, q in ((0.45, "0c3a2c", 0.3), (0.85, "2a7a40", 0.35), (1.1, "8fd050", 0.45), (1.2, "e4f8a0", 0.6))]
            codes = ["".join(f"{int(np.clip(v, 0, 1) * 255):02x}" for v in c * (1 - 0.35 * t)) for c in dark]
            before = img
            img = grove(rng, img, crown, crown + 0.06, 900 + 500 * i, (0.030 + 0.02 * t, 0.018, 0.010), codes, (0.0, 0.30), 60, 0.022)
            covered = smooth(0, 0.06, np.abs(img - before).sum(-1))
            img = img + rgb("b4e060") * (covered * np.exp(-r / 0.26) * (0.35 + 0.5 * noise(rng, 90, 4, 0.7)))[..., None]
        if i < 4:
            haze = (0.50 - 0.09 * i) * smooth(0.40, 0.72, YY) * (0.35 + 0.9 * noise(rng, 4, 5))
            img = over(img, tint(np.clip(r / 0.9, 0, 1), "f0ffd0", "a8dcae", "4f9c8c"), haze * np.exp(-((r / 0.95) ** 2)))
        if i == 2:
            img = img + rgb("f0ffc4") * (beams * 0.46)[..., None]
        if i == 3:
            img = img + rgb("e4ffb8") * (beams * 0.20)[..., None]

    def ferns(d, p):
        for _ in range(64):
            x = rng.choice((rng.normal(0.18, 0.20), rng.normal(1.60, 0.16), rng.uniform(0, ASPECT)))
            y, s, side = rng.uniform(0.955, 1.05), rng.uniform(0.09, 0.19), rng.choice((-1, 1))
            u = np.linspace(0, 1, 24)
            cx, cy = x + side * s * (0.25 * u + 0.75 * u**2), y - s * (1.15 * u - 0.55 * u**2.4)
            near = np.exp(-abs(x - lx) / 0.7)
            tone = rgb("0e3b2a") + (rgb("7cc04c") - rgb("0e3b2a")) * np.clip(near * rng.uniform(0.3, 1.1), 0, 1)
            d.line([p(a, b) for a, b in zip(cx, cy)], fill=paint(tone * 0.7), width=max(1, round(5 * K)))
            for k in range(2, 24):
                turn = np.arctan2(cy[k] - cy[k - 1], cx[k] - cx[k - 1])
                long = s * 0.30 * np.sin(np.pi * (0.12 + 0.88 * u[k])) + 0.002
                for q in (-1, 1):
                    petal(d, p, cx[k], cy[k], long, turn + q * 1.05, long * 0.16, tone * (1.0 if q < 0 else 0.8))

    def hanging(d, p):
        for x, y, a, long in ((0.10, 0.02, 1.0, 0.34), (0.42, 0.04, 1.2, 0.30), (0.66, 0.03, 0.8, 0.24), (1.36, 0.02, 2.0, 0.26), (1.60, 0.05, 1.7, 0.34), (1.76, 0.02, 2.2, 0.32)):
            parts, buds = bough(rng, x, y, a, long, 0.0085, 0.0, 0.34)
            branches(d, p, parts, "0c1f1a", "21433a")
            for bx, by, turn in buds:
                near = np.clip(1.25 * np.exp(-np.hypot(bx - lx, by - ly) / 0.42), 0, 1)
                tone = rgb("164a2e") + (rgb("d6f47c") - rgb("164a2e")) * near * rng.uniform(0.55, 1)
                for _ in range(2):
                    size = rng.uniform(0.014, 0.024)
                    petal(d, p, bx, by, size, turn + rng.normal(0, 0.9), size * 0.24, tone)

    img = draw(img, ferns, 0.70)
    img = draw(img, hanging)
    img = img + sparks(rng, 95, (0.1, 1.7, 0.30, 0.95), "d8ff8a", 2.2) + sparks(rng, 22, (0.2, 1.6, 0.45, 0.95), "9affc8", 4.2, 0.55)
    return finish(rng, img, 0.40, 0.78, 0.48)


def abismo(rng):
    cx = 0.92
    air = tint(YY, "d9f5e2", "a0ddd2", "5abcc8", "2b86ac", "155488", "0b2c60", "07163c")
    img = air + rgb("fffbe0") * (0.20 * spot(cx, -0.05, 0.50, 0.34))[..., None]
    img = over(img, rgb("ffffff"), np.clip(noise(rng, 4, 6, 0.55) - 0.42, 0, 1) * 0.7 * smooth(0.55, 0.05, YY))
    column = lambda cells, octaves, gain=0.5: np.interp(np.linspace(0, 1, H), np.linspace(0, 1, W), line(rng, cells, octaves, gain))
    strata, cracks = noise(rng, 34, 5, 0.62), noise(rng, 60, 5, 0.65)
    pillars = np.asarray(Image.fromarray(noise(rng, 70, 5, 0.6)[: H // 7]).resize((W, H), Image.BICUBIC), dtype=F)
    strata = 0.35 * strata + 0.65 * shift(pillars, 0.05 * (cracks - 0.5), 0)  # columnas de roca
    fall = np.asarray(Image.fromarray(noise(rng, 150, 4, 0.7)[: H // 14]).resize((W, H), Image.BICUBIC), dtype=F)
    lamps = ("ffd070", "ff9ad8", "8affea", "b8ff8a")
    ys = np.linspace(0, 1, H)
    for i, gap in enumerate((0.15, 0.27, 0.41, 0.57, 0.76)):
        t = i / 4
        mask, ledges = np.zeros((H, W), dtype=F), []
        for side in (-1, 1):
            wall = gap * (1.12 - 0.30 * ys) + (0.030 + 0.030 * t) * column(6, 6) + 0.010 * column(60, 3, 0.7)
            for y in np.sort(rng.uniform(0.04, 0.97, 7)):
                reach = rng.uniform(0.03, 0.10) * (0.55 + 0.9 * t)
                wall = wall - np.where(ys > y, reach * np.exp(-(ys - y) / rng.uniform(0.03, 0.11)), 0)
                ledges.append((side, y, reach))
            mask = np.maximum(mask, smooth(-0.0008, 0.0008, side * (XX - cx) - wall[:, None].astype(F)))
            for k in [q for q, l in enumerate(ledges) if l[0] == side]:
                y = ledges[k][1]
                ledges[k] += (cx + side * float(wall[min(H - 1, int((y + 0.004) * H))]),)
        rock = tint(np.clip(0.5 + 2.1 * (strata - 0.5) + 0.9 * (cracks - 0.5), 0, 1), "071c30", "1d4256", "4d7f80", "a9d0b4")
        color = air * (1 - 0.30 - 0.62 * t) + rock * (0.30 + 0.62 * t) * (1.05 - 0.75 * YY)[..., None]
        edge = np.clip(2 - 2 * blur(mask, 46), 0, 1)  # la luz llega por el borde que da al vacío
        color = color * ((1 - 0.42 * t) * (0.62 + 0.75 * edge))[..., None]
        cap = np.clip(mask - shift(mask, 0, -0.006 - 0.006 * t - 0.040 * np.clip(cracks - 0.52, 0, 1)), 0, 1)
        drip = np.clip(mask - shift(mask, 0, -0.045 * smooth(0.40, 0.75, fall)), 0, 1) * smooth(0.35, 0.6, cracks)
        green = tint(np.clip(cracks + 0.1, 0, 1), "2f7a58", "6fbf62", "d0f08c")
        color = color + (green * (1.05 - 0.70 * YY)[..., None] * (1 - 0.40 * t) + air * 0.25 * (1 - t) - color) * np.clip(cap + 0.75 * drip, 0, 1)[..., None]
        img = over(img, color, mask)
        for side, y, reach, x in ledges:  # cascadas y plantas que brillan
            if rng.random() < (0.55 if i < 4 else 0.25):
                w = rng.uniform(0.004, 0.012) * (0.7 + 1.4 * t)
                px = x + side * rng.uniform(0.2, 0.7) * reach
                drop = np.clip(YY - y, 0, None)
                body = np.exp(-(np.abs((XX - px) / (w * (1 + 2.2 * drop))) ** 3)) * (YY > y) * np.exp(-drop / rng.uniform(0.25, 0.6))
                img = over(img, rgb("f0fffc") * (1.05 - 0.55 * YY[..., None]), np.clip(body * (0.45 + 1.0 * fall), 0, 1) * 0.95)
        spots = [l for l in ledges if 0 < l[3] < ASPECT]
        if spots:
            def place():
                side, y, reach, x = spots[rng.integers(0, len(spots))]
                return x + side * rng.uniform(0, 1.3) * reach, y - rng.uniform(-0.004, 0.006)
            img = img + dots(rng, 60, place, lamps, (2, 3, 4), (1.1, 1.4, 2.6), (1, 0.9, 0.8)) * (0.25 + YY)[..., None]
        if i < 4:
            haze = 0.34 * (0.3 + noise(rng, 4, 5)) * smooth(0.15, 0.95, YY)
            img = over(img, air * 1.08 + 0.03, haze)
        if i == 2:
            angle = np.arctan2(XX - cx, YY + 0.30)
            beams = np.interp(angle, np.linspace(-1.2, 1.2, W), np.clip(line(rng, 22, 4, 0.6) * 1.2, 0, 1)).astype(F)
            img = img + rgb("fdffe0") * (0.20 * beams * np.exp(-YY / 0.55))[..., None]

    def flock(d, p):
        for _ in range(15):
            bird(d, p, rng, cx + rng.normal(0, 0.14), rng.uniform(0.16, 0.52), rng.uniform(0.005, 0.013), "16405e")

    img = draw(img, flock)
    hill = lambda x: 0.905 + 0.16 * smooth(0.36, 0.86, x) - 0.03 * smooth(0.30, 0.0, x) - 0.10 * smooth(1.42, 1.78, x)
    img = grass(rng, img, hill, ("0e3a44", "0c3038", "09262e", "071c24", "05141b"), ("2f8a70", "26705e", "1d584c", "15423c", "0e2e2c"), 1700, 0.022, ("c8ffd0", cx), 0.95, 0.74)

    def bells(d, p):  # flores que brillan
        for _ in range(46):
            x = rng.choice((rng.uniform(0, 0.52), rng.uniform(1.52, ASPECT)))
            y, s = hill(x) + rng.uniform(0.0, 0.05), rng.uniform(0.007, 0.013)
            top = y - rng.uniform(0.030, 0.070)
            d.line([p(x, y + 0.01), p(x + s * 0.3, top)], fill=paint("1d5a50"), width=max(1, round(4 * K)))
            flower(d, p, rng, x + s * 0.3, top, s, rgb(rng.choice(("a8fff0", "d8fff8", "ffc8f0"))), "fffbd0", squash=0.7)

    lit = draw(np.zeros((H, W, 3), dtype=F), bells, 0.70)
    img = draw(img, bells, 0.70) + blur(lit, 14) * 1.1 + blur(lit, 50) * 1.2
    img = img + sparks(rng, 110, (0.2, 1.6, 0.30, 0.98), "b0fff0", 2.0) + sparks(rng, 20, (0.2, 1.6, 0.50, 0.98), "ffe0a0", 3.6, 0.6)
    return finish(rng, img, 0.35, 0.82, 0.40)


def bird(d, p, rng, x, y, s, color):
    lift = rng.uniform(0.25, 0.8)
    wing = ((-1, -lift), (-0.35, -0.12), (0, 0), (0.35, -0.12), (1, -lift), (0.3, 0.16), (0, 0.30), (-0.3, 0.16))
    d.polygon([p(x + a * s, y + b * s) for a, b in wing], fill=paint(color))


def fuego(rng):
    cx, cy = ASPECT / 2, 0.515
    dx, dy = (XX - cx) / 1.42, YY - cy
    r, angle = np.hypot(dx, dy), np.arctan2(dy, dx)
    img = np.broadcast_to(rgb("05050c"), (H, W, 3)).astype(F)
    smoke = noise(rng, 4, 6, 0.55)
    img = img + rgb("5a1408") * (smoke * 0.60 * spot(1.35, 0.42, 0.60, 0.55))[..., None] + rgb("08306a") * (smoke * 0.60 * spot(0.42, 0.62, 0.60, 0.55))[..., None]
    tongues, detail, curl = noise(rng, 9, 5, 0.55), noise(rng, 16, 6, 0.62), noise(rng, 5, 4, 0.5)

    def ribbon(img, start, sweep, colors, wild, ink):
        """Cinta que sigue un arco. `u` va a lo largo y `rho` hacia fuera, en unidades de su grosor."""
        u = np.mod(angle - start + (curl - 0.5) * 0.35, 2 * np.pi) / sweep
        inside = (u < 1).astype(F)
        body = np.clip(np.sin(np.pi * np.clip(u, 0, 1) ** 1.7), 0, 1) ** 0.75
        rho = (r - 0.290 - 0.055 * (u - 0.5) + (curl - 0.5) * 0.05) / (0.012 + 0.092 * body)
        fold = lambda v: 1 - np.abs(np.mod(v, 2) - 1)
        row = lambda k, lean: (fold(0.03 + u * k - lean * np.clip(rho, -1, 4) * 0.045) * 0.98 * ASPECT - XX, np.clip(0.30 + 0.10 * rho, 0.02, 0.98) - YY)
        lick = shift(tongues, *row(1.35, 1.0))
        grain = shift(detail, *row(1.0, 1.5))
        reach = 0.35 + wild * np.clip(lick - 0.30, 0, 1) ** 1.25 * 4.2
        power = smooth(-1.15, -0.35, rho + 0.7 * (grain - 0.5)) * smooth(1.0, 0.12, np.clip(rho, 0, None) / reach) * inside * smooth(0, 0.07, u) * smooth(1, 0.86, u)
        power = np.clip(power * (0.10 + 1.25 * grain) * (0.40 + 0.70 * body), 0, 1)
        color = tint(np.clip(power * 1.05, 0, 1), *colors)
        img = over(img, color, smooth(0.02, 0.26, power))
        if ink:  # líneas de espuma, como en un grabado
            wave = np.abs(np.mod(grain * 5 + rho * 1.1, 1) - 0.5)
            img = over(img, rgb("eafcff"), smooth(0.075, 0.02, wave) * smooth(0.18, 0.45, power) * 0.85)
        glow = blur(color * power[..., None], 60)
        return img + glow * 0.42 + blur(color * power[..., None], 16) * 0.12

    img = ribbon(img, 0.10, 3.35, ("020a24", "082a78", "0f5fc8", "2fa8f0", "9fe8ff", "ffffff"), 0.72, True)
    img = ribbon(img, 0.10 + np.pi, 3.35, ("240404", "7a1006", "d83408", "ff7a18", "ffc650", "fff8dc"), 1.0, False)

    def motes(colors, side, count):
        def shapes(d, p):
            for _ in range(count):
                a = (rng.uniform(-3.0, 0.2) if side > 0 else rng.uniform(0.1, 3.2))
                q = 0.30 + abs(rng.normal(0.06, 0.13))
                x, y = cx + 1.42 * q * np.cos(a), cy + q * np.sin(a)
                s, turn = rng.gamma(2, 0.0011), a + np.pi / 2 + rng.normal(0.35, 0.35)
                petal(d, p, x, y, s * 3.0, turn, s * 0.40, rgb(rng.choice(colors)), rng.uniform(0.5, 1), fold=1)
        return shapes

    for colors, side in ((("ffb040", "ff7a20", "ffe6a0"), 1), (("8fe0ff", "ffffff", "3fa8f0"), -1)):
        lit = draw(np.zeros((H, W, 3), dtype=F), motes(colors, side, 420))
        img = img + lit + blur(lit, 7) * 0.9
    return finish(rng, img, 0.22, 0.80, 0.35)


SCENES = {f.__name__: (f, seed) for f, seed in (
    (cometa, 77), (lluvia, 51), (petalos, 65), (medianoche, 53), (neon, 58), (bosque, 59), (pradera, 54), (mar, 55), (abismo, 60), (eclipse, 56), (fuego, 61),
)}


def main() -> None:
    for name in sys.argv[1:] or SCENES:
        scene, seed = SCENES[name]
        rng = np.random.default_rng(seed)
        img = np.clip(scene(rng) + (rng.random((H, W, 1), dtype=F) - 0.5) * 2 / 255, 0, 1)
        image = Image.fromarray(np.round(img * 255).astype(np.uint8), "RGB")
        path = GALLERY / f"kael_{name}.jpg"
        image.save(path, quality=93, subsampling=0, optimize=True)
        thumb(image, name)
        backdrop(image, name)
        print(name, path.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
