//! Lienzo compartido: Direct2D por software sobre un DIB con alfa por píxel, entregado a una
//! ventana en capas con `UpdateLayeredWindow`. Lo usan la barra, el dock y los paneles.

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    ID2D1PathGeometry,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, UpdateLayeredWindow, DI_NORMAL, HICON, ULW_ALPHA};
use windows_numerics::Vector2;

pub type Color = D2D1_COLOR_F;

pub const fn rgb(hex: u32, a: f32) -> Color {
    Color {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}
// Regla 80/15/5 de KaelOS. 80 %: base neutra oscura (`BASE` es el fondo de referencia de KaelOS;
// aquí solo lo usa el test de contraste).
#[cfg_attr(not(test), allow(dead_code))]
pub const BASE: Color = rgb(0x0A0B0E, 1.0);
/// Cápsulas de la barra (sólido mate; con la transparencia de Windows activa, ver `surface_alpha`).
pub const PILL: Color = rgb(0x111318, 1.0);
/// Superficie de los paneles desplegables.
pub const PANEL: Color = rgb(0x12131A, 1.0);
/// Botones y filas dentro de un panel.
pub const TILE: Color = rgb(0x1A1D24, 1.0);
pub const HOVER: Color = rgb(0x22262F, 1.0);
pub const BORDER: Color = rgb(0x1E222B, 1.0);
pub const BORDER_HOVER: Color = rgb(0x363E52, 1.0);
pub const TEXT: Color = rgb(0xE6E8EE, 1.0);
pub const WHITE: Color = rgb(0xFFFFFF, 1.0);
/// Texto secundario: 7:1 sobre `PILL` (el gris anterior, `#6B7280`, no llegaba a AA).
pub const MUTED: Color = rgb(0x9AA1AE, 1.0);
pub const DOT: Color = rgb(0x3A404E, 1.0);
// 15 %: acento. `VIOLET` solo en iconos, trazos y bordes (≥3:1); con texto blanco encima, `VIOLET_DEEP`.
pub const VIOLET: Color = rgb(0x8B5CF6, 1.0);
pub const VIOLET_DEEP: Color = rgb(0x6D28D9, 1.0);
pub const VIOLET_EDGE: Color = rgb(0x8B5CF6, 0.35);
// 5 %: semánticos.
pub const EMERALD: Color = rgb(0x22C55E, 1.0);
pub const CYAN: Color = rgb(0x0EA5E9, 1.0);
pub const AMBER: Color = rgb(0xF59E0B, 1.0);
pub const RED: Color = rgb(0xEF4444, 1.0);

/// Opacidad de las cápsulas: con la transparencia de Windows activa dejan ver un poco el fondo
/// (sin desenfoque: ver la nota de `Painter`); si está apagada, sólido mate. 0,96 es lo más
/// translúcido con lo que el rojo semántico sigue en 4,5:1 sobre un fondo de escritorio blanco.
pub fn surface_alpha(transparency: bool) -> f32 {
    if transparency { 0.96 } else { 1.0 }
}

/// `EnableTransparency` de Personalización (1 si no se puede leer: es lo de serie).
pub fn transparency_enabled() -> bool {
    crate::osinfo::reg_dword(
        windows::Win32::System::Registry::HKEY_CURRENT_USER,
        w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        w!("EnableTransparency"),
    )
    .is_none_or(|v| v != 0)
}

/// Color con otra opacidad.
pub const fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl Rect {
    pub fn new(l: f32, t: f32, w: f32, h: f32) -> Self {
        Self { l, t, r: l + w, b: t + h }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn center(&self) -> (f32, f32) {
        ((self.l + self.r) / 2.0, (self.t + self.b) / 2.0)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.l, top: self.t, right: self.r, bottom: self.b }
    }
}

#[derive(Clone, Copy)]
pub enum Font {
    Icon,
    Text,
    Mono,
    /// Texto alineado a la izquierda, una línea con puntos suspensivos.
    Left,
    Small,
    SmallLeft,
    /// Cifras grandes (reloj del calendario).
    MonoBig,
    /// Cifras pequeñas (CPU, RAM, fecha, uptime): monoespaciadas, así no bailan.
    MonoSmall,
    /// Título de la ventana activa: Inter, alineado a la izquierda, con puntos suspensivos.
    Title,
    /// Cifras pequeñas alineadas a la izquierda (tiempo encendido).
    MonoSmallLeft,
}
const FONTS: usize = 10;

/// Emblema de KaelOS («Hyper K») en una caja de 0 a 100: la banda diagonal (cerrada) y la línea
/// continua. Coordenadas de `scripts/generate_icon.py`, con la curva del asta simplificada.
pub const KAEL_BAND: [(f32, f32); 4] = [(10.0, 66.3), (60.8, 14.1), (90.0, 14.1), (10.0, 84.6)];
pub const KAEL_LINE: [(f32, f32); 11] = [
    (26.3, 50.1), (26.3, 31.0), (10.0, 14.1), (10.0, 46.1), (12.3, 51.8), (18.0, 54.1),
    (50.7, 54.1), (56.1, 56.8), (83.2, 85.9), (60.2, 85.9), (36.0, 61.1),
];

pub struct Canvas<'a> {
    rt: &'a ID2D1DCRenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    fonts: &'a [IDWriteTextFormat; FONTS],
    factory: &'a ID2D1Factory,
}

impl Canvas<'_> {
    pub fn round(&self, r: Rect, radius: f32, fill: Color, border: Option<Color>) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        // SAFETY: `rt` y `brush` los presta `Painter`, vivos; `rr` y los colores viven durante las llamadas.
        unsafe {
            self.brush.SetColor(&fill);
            self.rt.FillRoundedRectangle(&rr, self.brush);
            if let Some(b) = border {
                self.brush.SetColor(&b);
                self.rt.DrawRoundedRectangle(&rr, self.brush, 1.0, None);
            }
        }
    }
    /// Rectángulo con esquinas continuas (estilo *squircle*): la curva empieza antes que un arco
    /// circular del mismo radio y entra más suave en los lados.
    pub fn squircle(&self, r: Rect, radius: f32, fill: Color, border: Option<Color>) {
        let Some(geo) = squircle_path(self.factory, r, radius) else {
            return self.round(r, radius, fill, border);
        };
        // SAFETY: como en `round`; `geo` ya está cerrada.
        unsafe {
            self.brush.SetColor(&fill);
            self.rt.FillGeometry(&geo, self.brush, None);
            if let Some(b) = border {
                self.brush.SetColor(&b);
                self.rt.DrawGeometry(&geo, self.brush, 1.0, None);
            }
        }
    }
    /// Aro del foco del teclado: blanco, para que se vea sobre cualquier fondo del shell.
    pub fn ring(&self, r: Rect, radius: f32) {
        let r = Rect { l: r.l + 1.0, t: r.t + 1.0, r: r.r - 1.0, b: r.b - 1.0 };
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius };
        // SAFETY: como en `round`.
        unsafe {
            self.brush.SetColor(&WHITE);
            self.rt.DrawRoundedRectangle(&rr, self.brush, 2.0, None);
        }
    }
    pub fn circle(&self, x: f32, y: f32, radius: f32, c: Color) {
        // SAFETY: como en `round`.
        unsafe {
            self.brush.SetColor(&c);
            let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: radius, radiusY: radius };
            self.rt.FillEllipse(&e, self.brush);
        }
    }
    pub fn line(&self, a: (f32, f32), b: (f32, f32), c: Color, width: f32) {
        // SAFETY: como en `round`.
        unsafe {
            self.brush.SetColor(&c);
            self.rt.DrawLine(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 }, self.brush, width, None);
        }
    }
    pub fn text(&self, font: Font, r: Rect, s: &str, c: Color) {
        let t: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: como en `round`; `t` va con su longitud y `f` es uno de los formatos de `Painter`.
        unsafe {
            self.brush.SetColor(&c);
            let f = &self.fonts[font as usize];
            self.rt.DrawText(&t, f, &r.d2d(), self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }
    /// Emblema de KaelOS («Hyper K»), de `h` de alto y centrado en `c`. Sin el entrelazado del icono:
    /// a 16–20 px los huecos no se verían.
    pub fn kael_logo(&self, (x, y): (f32, f32), h: f32, c: Color, width: f32) {
        let k = h / 72.0; // la K ocupa 72 de los 100 de su caja
        let map = |&(px, py): &(f32, f32)| (x + (px - 50.0) * k, y + (py - 50.0) * k);
        let mut band: Vec<(f32, f32)> = KAEL_BAND.iter().map(map).collect();
        band.push(band[0]);
        self.polyline(&band, c, width);
        self.polyline(&KAEL_LINE.iter().map(map).collect::<Vec<_>>(), c, width);
    }
    /// Línea quebrada con uniones redondeadas (emblema de KaelOS).
    pub fn polyline(&self, pts: &[(f32, f32)], c: Color, width: f32) {
        for w in pts.windows(2) {
            self.line(w[0], w[1], c, width);
        }
        for &(x, y) in pts {
            self.circle(x, y, width / 2.0, c); // tapa las juntas entre tramos
        }
    }
    pub fn icon(&self, r: Rect, glyph: char, c: Color) {
        self.text(Font::Icon, r, &glyph.to_string(), c);
    }
}

/// Esquinas de `squircle`: cada una ocupa 1,6 × `radius` y sus controles quedan cerca del
/// vértice, lo que da la curva continua (sin el «codo» de un arco circular).
pub fn squircle_corners(r: Rect, radius: f32) -> f32 {
    (radius * 1.6).min((r.r - r.l) / 2.0).min((r.b - r.t) / 2.0).max(0.0)
}

fn squircle_path(f: &ID2D1Factory, r: Rect, radius: f32) -> Option<ID2D1PathGeometry> {
    let e = squircle_corners(r, radius);
    let k = 0.16 * e; // controles a esta distancia del vértice
    let p = |x: f32, y: f32| Vector2 { X: x, Y: y };
    let bz = |a: Vector2, b: Vector2, c: Vector2| D2D1_BEZIER_SEGMENT { point1: a, point2: b, point3: c };
    // SAFETY: `f` está viva. La figura se abre, se cierra y se termina antes de devolver `geo`.
    unsafe {
        let geo = f.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        sink.BeginFigure(p(r.l + e, r.t), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(p(r.r - e, r.t));
        sink.AddBezier(&bz(p(r.r - k, r.t), p(r.r, r.t + k), p(r.r, r.t + e)));
        sink.AddLine(p(r.r, r.b - e));
        sink.AddBezier(&bz(p(r.r, r.b - k), p(r.r - k, r.b), p(r.r - e, r.b)));
        sink.AddLine(p(r.l + e, r.b));
        sink.AddBezier(&bz(p(r.l + k, r.b), p(r.l, r.b - k), p(r.l, r.b - e)));
        sink.AddLine(p(r.l, r.t + e));
        sink.AddBezier(&bz(p(r.l, r.t + k), p(r.l + k, r.t), p(r.l + e, r.t)));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close().ok()?;
        Some(geo)
    }
}

/// Dibuja en una ventana en capas (`UpdateLayeredWindow`, alfa por píxel). El fondo translúcido
/// de DWM (`DWMWA_SYSTEMBACKDROP_TYPE`, Acrylic/Mica) no se aplica a este tipo de ventana, y
/// además Windows lo vuelve sólido en las ventanas inactivas (la barra nunca se activa): por eso
/// las superficies son el sólido mate de la paleta, con un toque de opacidad si Windows tiene la
/// transparencia activa.
pub struct Painter {
    factory: ID2D1Factory,
    dw: IDWriteFactory,
    fonts: [IDWriteTextFormat; FONTS],
    target: Option<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)>,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    px: (i32, i32),
    /// Opacidad de toda la ventana (fundido de entrada del centro de control).
    pub alpha: u8,
}

fn installed(dw: &IDWriteFactory, names: &[PCWSTR]) -> PCWSTR {
    // SAFETY: `names` son `w!` acabadas en 0; `coll`, `idx` y `found` viven durante las llamadas.
    unsafe {
        let mut coll = None;
        if dw.GetSystemFontCollection(&mut coll, false).is_ok() {
            if let Some(coll) = coll {
                for &n in names {
                    let (mut idx, mut found) = (0u32, windows::core::BOOL(0));
                    if coll.FindFamilyName(n, &mut idx, &mut found).is_ok() && found.as_bool() {
                        return n;
                    }
                }
            }
        }
    }
    names.last().copied().unwrap_or(w!("Segoe UI"))
}

fn format(dw: &IDWriteFactory, family: PCWSTR, weight: DWRITE_FONT_WEIGHT, size: f32, align: DWRITE_TEXT_ALIGNMENT) -> Result<IDWriteTextFormat> {
    // SAFETY: `family` y el idioma son `w!`; `trim` vive durante la llamada y DirectWrite guarda su copia.
    unsafe {
        let f = dw.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
        f.SetTextAlignment(align)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let ellipsis = dw.CreateEllipsisTrimmingSign(&f)?;
        let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
        f.SetTrimming(&trim, &ellipsis)?;
        Ok(f)
    }
}

impl Painter {
    pub fn new() -> Result<Self> {
        // SAFETY: fábricas de un solo hilo, el de la interfaz, que es donde vive `Painter`; las fuentes son `w!`.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let icon = installed(&dw, &[w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")]);
            let text = installed(&dw, &[w!("Inter"), w!("Segoe UI Variable Text"), w!("Segoe UI")]);
            let mono = installed(&dw, &[w!("JetBrains Mono"), w!("Cascadia Mono"), w!("Consolas")]);
            // Si falta Inter o JetBrains Mono, las alternativas son de la misma familia de métricas:
            // sans del sistema y otra monoespaciada (las cifras siguen siendo de ancho fijo).
            let (c, l) = (DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING);
            let (n, sb) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD);
            // Mismo orden que `Font`.
            let fonts = [
                format(&dw, icon, n, 14.0, c)?,
                format(&dw, text, sb, 12.5, c)?,
                format(&dw, mono, sb, 14.0, c)?,
                format(&dw, text, sb, 13.0, l)?,
                format(&dw, text, n, 11.5, c)?,
                format(&dw, text, n, 11.5, l)?,
                format(&dw, mono, sb, 32.0, l)?,
                format(&dw, mono, n, 11.5, c)?,
                format(&dw, text, DWRITE_FONT_WEIGHT_MEDIUM, 12.5, l)?,
                format(&dw, mono, n, 11.5, l)?,
            ];
            Ok(Self { factory, dw, fonts, target: None, dc: CreateCompatibleDC(None), bitmap: HBITMAP::default(), old: HGDIOBJ::default(), px: (0, 0), alpha: 255 })
        }
    }

    /// Ancho en DIP de `s` escrito con `font` (para ajustar la cápsula del título).
    pub fn measure(&self, font: Font, s: &str) -> f32 {
        let t: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: `t` va con su longitud y `m` vive durante la llamada.
        unsafe {
            self.dw
                .CreateTextLayout(&t, &self.fonts[font as usize], 10_000.0, 100.0)
                .and_then(|l| {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    l.GetMetrics(&mut m).map(|()| m.widthIncludingTrailingWhitespace)
                })
                .unwrap_or(s.chars().count() as f32 * 7.0)
        }
    }

    fn surface(&mut self, px: (i32, i32), dpi: f32) -> Result<()> {
        if self.px == px && self.target.is_some() {
            return Ok(());
        }
        self.target = None; // dibuja en el mapa que se va a borrar
        // SAFETY: `dc` y `bitmap` son nuestros y solo se usan aquí y en `drop`; un mapa se borra cuando ya no está
        // puesto en `dc`, y se olvida a la vez. `info` describe 32 bits por píxel, y de `bits` no se lee nada.
        unsafe {
            if !self.bitmap.is_invalid() {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(std::mem::take(&mut self.bitmap).into());
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: px.0,
                    biHeight: -px.1, // de arriba abajo
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            self.bitmap = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            self.old = SelectObject(self.dc, self.bitmap.into());
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, // sin memoria de GPU: las superficies son pequeñas
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: dpi,
                dpiY: dpi,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = self.factory.CreateDCRenderTarget(&props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&TEXT, None)?;
            self.target = Some((rt, brush));
            self.px = px;
        }
        Ok(())
    }

    /// Pinta con `draw` (en DIP) y lo entrega a la ventana en capas en `origin` (píxeles de pantalla).
    pub fn paint(&mut self, hwnd: HWND, origin: POINT, px: (i32, i32), dpi: f32, draw: impl FnOnce(&Canvas)) -> Result<()> {
        self.paint_icons(hwnd, origin, px, dpi, draw, &[])
    }

    /// Como `paint`, y después dibuja iconos de Windows (con su alfa) en los rectángulos dados (DIP).
    pub fn paint_icons(&mut self, hwnd: HWND, origin: POINT, px: (i32, i32), dpi: f32, draw: impl FnOnce(&Canvas), icons: &[(Rect, HICON)]) -> Result<()> {
        // Quien pinta descarta el resultado: el fallo se anota aquí, una vez para todas las ventanas.
        crate::log::check("pintar ventana", self.present(hwnd, origin, px, dpi, draw, icons))
    }

    fn present(&mut self, hwnd: HWND, origin: POINT, px: (i32, i32), dpi: f32, draw: impl FnOnce(&Canvas), icons: &[(Rect, HICON)]) -> Result<()> {
        self.surface(px, dpi)?;
        let Some((rt, brush)) = self.target.as_ref() else { return Err(E_FAIL.into()) };
        // SAFETY: `dc` tiene puesto el mapa de `px` que acaba de preparar `surface`, y a `BeginDraw` le sigue siempre
        // `EndDraw`.
        let result = unsafe {
            rt.BindDC(self.dc, &RECT { left: 0, top: 0, right: px.0, bottom: px.1 })?;
            rt.BeginDraw();
            rt.Clear(Some(&rgb(0, 0.0)));
            draw(&Canvas { rt, brush, fonts: &self.fonts, factory: &self.factory });
            rt.EndDraw(None, None)
        };
        if result.is_err() {
            self.target = None; // D2DERR_RECREATE_TARGET: se rehace en el siguiente pintado
            return result;
        }
        let s = dpi / 96.0;
        for (r, icon) in icons {
            let (x, y, side) = ((r.l * s).round() as i32, (r.t * s).round() as i32, ((r.r - r.l) * s).round() as i32);
            // SAFETY: `dc` está vivo; con un icono que ya no vale, la llamada falla.
            unsafe {
                let _ = DrawIconEx(self.dc, x, y, *icon, side, side, 0, None, DI_NORMAL);
            }
        }
        // SAFETY: todo lo que se pasa por puntero vive durante la llamada, y `dc` tiene un mapa de `px`.
        unsafe {
            let size = SIZE { cx: px.0, cy: px.1 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: self.alpha, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            UpdateLayeredWindow(hwnd, None, Some(&origin), Some(&size), Some(self.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        // SAFETY: nadie más usa `dc` ni `bitmap`. Antes se suelta el lienzo que dibuja en ellos.
        unsafe {
            self.target = None;
            if !self.bitmap.is_invalid() {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bitmap.into());
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color) -> f32 {
        let f = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    /// `fg` con su opacidad sobre `bg` opaco, redondeado a 8 bits como en la pantalla.
    fn over(fg: Color, bg: Color) -> Color {
        let m = |f: f32, b: f32| ((f * fg.a + b * (1.0 - fg.a)) * 255.0).round() / 255.0;
        Color { r: m(fg.r, bg.r), g: m(fg.g, bg.g), b: m(fg.b, bg.b), a: 1.0 }
    }

    /// WCAG 2.1: texto ≥ 4,5:1 y elementos que no son texto (iconos, trazos del acento) ≥ 3:1,
    /// en cada superficie, también con la cápsula translúcida sobre un fondo blanco o negro.
    #[test]
    fn sin_imagen_nueva_no_se_guarda_la_borrada() {
        let mut p = Painter::new().unwrap();
        p.surface((20, 20), 96.0).unwrap();
        assert!(p.surface((0, 20), 96.0).is_err(), "Windows no crea imágenes sin ancho");
        assert!(p.bitmap.is_invalid() && p.target.is_none());
        p.surface((20, 20), 96.0).unwrap();
        assert!(!p.bitmap.is_invalid() && p.target.is_some(), "se rehace");
    }

    #[test]
    fn contraste_wcag_de_la_paleta() {
        let pill = with_alpha(PILL, surface_alpha(true));
        let mut surfaces = vec![("BASE", BASE), ("PILL", PILL), ("PANEL", PANEL), ("TILE", TILE), ("HOVER", HOVER)];
        for (name, wall) in [("blanco", WHITE), ("negro", rgb(0, 1.0))] {
            surfaces.push((if name == "blanco" { "PILL sobre blanco" } else { "PILL sobre negro" }, over(pill, wall)));
        }
        let text = [("TEXT", TEXT), ("MUTED", MUTED), ("AMBER", AMBER), ("RED", RED), ("EMERALD", EMERALD), ("CYAN", CYAN)];
        for &(bn, bg) in &surfaces {
            for &(tn, fg) in &text {
                // El rojo como texto solo sale en las cápsulas de la barra (cifras de carga, sin
                // relleno de hover debajo); en los paneles es un icono y basta con 3:1.
                if tn == "RED" && !bn.starts_with("PILL") {
                    continue;
                }
                let c = contrast(fg, bg);
                assert!(c >= 4.5, "{tn} sobre {bn}: {c:.2}:1");
            }
            for (n, fg) in [("VIOLET", VIOLET), ("RED (icono)", RED)] {
                let c = contrast(fg, bg);
                assert!(c >= 3.0, "{n} sobre {bn}: {c:.2}:1");
            }
        }
        // Botones encendidos del centro de control: texto blanco sobre el violeta profundo.
        assert!(contrast(WHITE, VIOLET_DEEP) >= 4.5);
        // El violeta claro no sirve de fondo para texto blanco (por eso se usa VIOLET_DEEP).
        assert!(contrast(WHITE, VIOLET) < 4.5);
        // Texto sobre el emblema activo (violeta al 18 % sobre la cápsula).
        assert!(contrast(TEXT, over(with_alpha(VIOLET, 0.18), PILL)) >= 4.5);
    }
}
