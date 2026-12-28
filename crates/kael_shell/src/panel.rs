//! Centro de control: usuario y tiempo encendido, volumen, brillo (solo si el monitor lo admite),
//! cuatro acciones rápidas, el cambio entre el dock y la barra de Windows (solo con el dock
//! encendido) y pie con Bloquear, Configuración y Cerrar barra.
//!
//! Solo se abre con un clic (o Intro en la barra) y cerrado no tiene temporizadores ni lecturas (0 % de CPU). El brillo
//! DDC/CI es lento y se lee en un hilo; llega con `WM_UPDATE` y la ventana nunca espera.

use crate::a11y::{self, Do, Part, Parts, Role};
use crate::bar::volume_glyph;
use crate::canvas::{
    surface_alpha, transparency_enabled, with_alpha, Canvas, Font, Painter, Rect, BORDER, BORDER_HOVER, DOT, HOVER, MUTED,
    PANEL, RED, TEXT, TILE, VIOLET, VIOLET_DEEP, VIOLET_EDGE, WHITE,
};
use crate::status::Audio;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Accessibility::UIA_WindowControlTypeId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_LWIN, VK_S, VK_SHIFT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const W: f32 = 340.0;
const PAD: f32 = 16.0;
const GAP: f32 = 8.0;
const ROW_H: f32 = 36.0;
const BTN_H: f32 = 52.0;
const FOOT_H: f32 = 36.0;
const RADIUS: f32 = 14.0;
const WM_UPDATE: u32 = WM_APP + 10;
const TIMER_FADE: usize = 12;
/// Fundido de entrada (solo opacidad) y luego nada.
const FADE: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Mute,
    Capture,
    OpenKael,
    Restart,
    Taskbar,
    Lock,
    Settings,
    CloseBar,
}
const BUTTONS: [Action; 4] = [Action::Mute, Action::Capture, Action::OpenKael, Action::Restart];
const FOOTER: [Action; 3] = [Action::Lock, Action::Settings, Action::CloseBar];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    VolumeIcon,
    Volume,
    Brightness,
    Act(Action),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Data {
    pub user: String,
    pub uptime: String,
    pub volume: Option<(u8, bool)>,
    /// `None` si el monitor no admite DDC/CI (o es el panel de un portátil): la fila no existe.
    pub brightness: Option<u8>,
    pub snapt: bool,
    /// `kael_optimizer.exe` instalado.
    pub kael: bool,
    /// El dock está abierto. `None` con el ajuste apagado: el botón de la barra de Windows no existe.
    pub dock: Option<bool>,
}

pub struct PanelLayout {
    pub h: f32,
    pub header: Rect,
    pub separators: [f32; 2],
    pub items: Vec<(Rect, Hit)>,
}

/// Disposición en DIP; la fila de brillo solo existe si hay brillo, y la de la barra, con el dock.
pub fn layout(d: &Data) -> PanelLayout {
    let inner = W - 2.0 * PAD;
    let header = Rect::new(PAD, PAD, inner, 40.0);
    let mut y = header.b + 12.0;
    let sep0 = y;
    y += 12.0;
    let mut items = Vec::new();
    let slider_row = |items: &mut Vec<(Rect, Hit)>, y: f32, icon: Option<Hit>, slider: Hit| {
        if let Some(i) = icon {
            items.push((Rect::new(PAD, y, ROW_H, ROW_H), i));
        }
        items.push((Rect::new(PAD + 44.0, y, inner - 44.0 - 48.0, ROW_H), slider));
    };
    slider_row(&mut items, y, Some(Hit::VolumeIcon), Hit::Volume);
    y += ROW_H + GAP;
    if d.brightness.is_some() {
        slider_row(&mut items, y, None, Hit::Brightness);
        y += ROW_H + GAP;
    }
    y += 6.0;
    let bw = (inner - GAP) / 2.0;
    for (i, &a) in BUTTONS.iter().enumerate() {
        let (c, r) = ((i % 2) as f32, (i / 2) as f32);
        items.push((Rect::new(PAD + c * (bw + GAP), y + r * (BTN_H + GAP), bw, BTN_H), Hit::Act(a)));
    }
    y += 2.0 * BTN_H + GAP;
    if d.dock.is_some() {
        items.push((Rect::new(PAD, y + GAP, inner, BTN_H), Hit::Act(Action::Taskbar)));
        y += GAP + BTN_H;
    }
    y += 14.0;
    let sep1 = y;
    y += 12.0;
    let fw = (inner - 2.0 * GAP) / 3.0;
    for (i, &a) in FOOTER.iter().enumerate() {
        items.push((Rect::new(PAD + i as f32 * (fw + GAP), y, fw, FOOT_H), Hit::Act(a)));
    }
    PanelLayout { h: y + FOOT_H + PAD, header, separators: [sep0, sep1], items }
}

pub fn hit(l: &PanelLayout, x: f32, y: f32) -> Option<Hit> {
    l.items.iter().find(|(r, _)| r.contains(x, y)).map(|&(_, h)| h)
}

/// Lo que se alcanza con el teclado y lee Narrador, de arriba abajo.
pub fn parts(l: &PanelLayout, d: &Data) -> Parts<Hit> {
    let mut out = vec![(None, Part::new(l.header, Role::Text, format!("{}, encendido {}", d.user, d.uptime)))];
    for &(r, h) in &l.items {
        let (role, name, on) = match h {
            Hit::VolumeIcon => (Role::Button, "Silenciar o activar el audio".into(), d.volume.is_some()),
            Hit::Volume => (Role::Slider(d.volume.map_or(0, |v| v.0)), "Volumen".into(), d.volume.is_some()),
            Hit::Brightness => (Role::Slider(d.brightness.unwrap_or(0)), "Brillo".into(), true),
            Hit::Act(a) => {
                let (_, label, sub) = action_info(a, d);
                let name = if sub.is_empty() { label.into() } else { format!("{label}, {sub}") };
                (Role::Button, name, enabled(a, d))
            }
        };
        out.push((Some(h), Part { enabled: on, ..Part::new(r, role, name) }));
    }
    out
}

/// Valor 0–1 de un deslizador según la `x` del ratón (con 8 DIP de margen a cada lado).
pub fn slider_value(r: Rect, x: f32) -> f32 {
    ((x - r.l - 8.0) / (r.r - r.l - 16.0)).clamp(0.0, 1.0)
}

/// Dónde se abre un panel de `w`×`h` píxeles bajo `anchor`: alineado por su borde derecho
/// (`right`) o izquierdo, y siempre dentro de la zona de trabajo `work` (8 px de margen a los lados
/// y abajo). Si
/// no cabe debajo, se sube hasta caber.
pub fn place(anchor: POINT, w: i32, h: i32, right: bool, work: RECT) -> POINT {
    let x = if right { anchor.x - w } else { anchor.x };
    let x = x.min(work.right - 8 - w).max(work.left + 8);
    // Arriba, la zona de trabajo ya empieza bajo la barra: el ancla manda.
    let y = anchor.y.min(work.bottom - 8 - h).max(work.top);
    POINT { x, y }
}

/// Texto, subtítulo e icono de cada acción.
pub fn action_info(a: Action, d: &Data) -> (char, &'static str, &'static str) {
    let muted = d.volume.is_none_or(|(_, m)| m);
    match a {
        Action::Mute if muted => ('\u{E74F}', "Activar audio", "Silenciado"),
        Action::Mute => ('\u{E767}', "Silenciar", "Audio activo"),
        Action::Capture => ('\u{E7A8}', "Captura", if d.snapt { "Snapt" } else { "Recortes" }),
        Action::OpenKael => ('\u{E8A7}', "Abrir KaelOS", if d.kael { "Optimizaciones" } else { "No instalado" }),
        Action::Restart => ('\u{E72C}', "Reiniciar HUD", "Relanza la barra"),
        Action::Taskbar if d.dock == Some(false) => ('\u{E90E}', "Volver al dock", "Oculta la barra de Windows"),
        Action::Taskbar => ('\u{E90E}', "Mostrar barra de Windows", "Con los iconos de la bandeja"),
        Action::Lock => ('\u{E72E}', "Bloquear", ""),
        Action::Settings => ('\u{E713}', "Ajustes", ""),
        Action::CloseBar => ('\u{E711}', "Cerrar", ""),
    }
}

/// La acción está disponible (si no, se pinta apagada y no hace nada).
pub fn enabled(a: Action, d: &Data) -> bool {
    match a {
        Action::OpenKael => d.kael,
        Action::Mute => d.volume.is_some(),
        _ => true,
    }
}

fn slider(cx: &Canvas, r: Rect, v: u8, active: bool) {
    let y = (r.t + r.b) / 2.0;
    let (a, b) = (r.l + 8.0, r.r - 8.0);
    let k = a + (b - a) * v as f32 / 100.0;
    cx.line((a, y), (b, y), DOT, 4.0);
    cx.line((a, y), (k, y), if active { VIOLET } else { MUTED }, 4.0);
    cx.circle(k, y, 7.0, WHITE);
}

pub struct Look {
    pub hover: Option<Hit>,
    /// Foco del teclado.
    pub focus: Option<Hit>,
    pub alpha: f32,
}

/// Donde empieza el tiempo encendido, justo tras «Encendido» (Inter 11,5: ~52 DIP).
const UPTIME_X: f32 = 108.0;
/// Sitio del texto dentro de un botón grande (el subtítulo no debe recortarse).
fn text_rect(r: Rect) -> Rect {
    Rect { l: r.l + 40.0, r: r.r - 8.0, ..r }
}

pub fn draw(cx: &Canvas, l: &PanelLayout, d: &Data, look: &Look) {
    cx.squircle(Rect::new(0.5, 0.5, W - 1.0, l.h - 1.0), RADIUS, with_alpha(PANEL, look.alpha), Some(VIOLET_EDGE));
    // Cabecera: inicial del usuario en un círculo, nombre y tiempo encendido.
    let h = l.header;
    cx.circle(h.l + 18.0, h.t + 20.0, 18.0, VIOLET_DEEP);
    let initial = d.user.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    cx.text(Font::Text, Rect::new(h.l, h.t + 2.0, 36.0, 36.0), &initial, WHITE);
    cx.text(Font::Left, Rect { l: h.l + 48.0, b: h.t + 21.0, ..h }, &d.user, TEXT);
    cx.text(Font::SmallLeft, Rect { l: h.l + 48.0, r: h.l + UPTIME_X, t: h.t + 21.0, ..h }, "Encendido", MUTED);
    cx.text(Font::MonoSmallLeft, Rect { l: h.l + UPTIME_X, t: h.t + 21.0, ..h }, &d.uptime, TEXT);
    for &y in &l.separators {
        cx.line((PAD, y), (W - PAD, y), BORDER, 1.0);
    }
    for &(r, hit) in &l.items {
        let hover = look.hover == Some(hit);
        match hit {
            Hit::VolumeIcon => {
                if hover {
                    cx.round(r, 10.0, HOVER, None);
                }
                cx.icon(r, volume_glyph(d.volume), TEXT);
            }
            Hit::Volume | Hit::Brightness => {
                let (v, on) = if hit == Hit::Volume {
                    d.volume.map_or((0, false), |(v, m)| (v, !m))
                } else {
                    (d.brightness.unwrap_or(0), true)
                };
                if hit == Hit::Brightness {
                    cx.icon(Rect::new(PAD, r.t, ROW_H, ROW_H), '\u{E706}', TEXT);
                }
                slider(cx, r, v, on);
                cx.text(Font::MonoSmall, Rect { l: r.r, r: W - PAD, ..r }, &format!("{v}%"), MUTED);
            }
            Hit::Act(a) => {
                let (glyph, label, sub) = action_info(a, d);
                let ok = enabled(a, d);
                let lit = match a {
                    Action::Mute => d.volume.is_some_and(|(_, m)| m),
                    Action::Taskbar => d.dock == Some(false),
                    _ => false,
                };
                let footer = FOOTER.contains(&a);
                let danger = a == Action::CloseBar;
                let (fill, edge) = match (lit, hover && ok, footer) {
                    (true, _, _) => (VIOLET_DEEP, None),
                    (_, true, _) if danger => (with_alpha(RED, 0.16), Some(with_alpha(RED, 0.5))),
                    (_, true, _) => (HOVER, Some(BORDER_HOVER)),
                    (_, false, true) => (with_alpha(TILE, 0.0), None),
                    _ => (TILE, Some(BORDER)),
                };
                cx.squircle(r, 10.0, fill, edge);
                let fg = if !ok { MUTED } else if lit { WHITE } else { TEXT };
                let ic = if !ok { MUTED } else if lit { WHITE } else if danger { RED } else { VIOLET };
                if footer {
                    cx.icon(Rect { l: r.l + 8.0, r: r.l + 32.0, ..r }, glyph, ic);
                    cx.text(Font::SmallLeft, Rect { l: r.l + 34.0, r: r.r - 6.0, ..r }, label, fg);
                } else {
                    cx.icon(Rect { l: r.l + 4.0, r: r.l + 40.0, ..r }, glyph, ic);
                    let tx = text_rect(r);
                    cx.text(Font::Left, Rect { t: r.t + 8.0, b: r.t + 27.0, ..tx }, label, fg);
                    cx.text(Font::SmallLeft, Rect { t: r.t + 27.0, b: r.b - 7.0, ..tx }, sub, if lit { WHITE } else { MUTED });
                }
            }
        }
        if look.focus == Some(hit) {
            cx.ring(r, 10.0);
        }
    }
}

// ---------- Acciones ----------

/// Snapt instalado por el Playbook (las mismas rutas que mira `Install-Apps.ps1`).
fn snapt() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    [env("LOCALAPPDATA").map(|d| d.join(r"snapt\snapt.exe")), env("LOCALAPPDATA").map(|d| d.join(r"Programs\snapt\snapt.exe")), env("ProgramFiles").map(|d| d.join(r"snapt\snapt.exe"))]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

/// `kael_optimizer.exe` en `Program Files\KaelOS`.
fn kael_exe() -> Option<PathBuf> {
    std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles")).map(|d| PathBuf::from(d).join(r"KaelOS\kael_optimizer.exe")).filter(|p| p.is_file())
}

fn shell_open(path: &std::path::Path, args: Option<PCWSTR>) {
    let exe: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    // SAFETY: `exe` acaba en 0 y vive durante la llamada; `args` es siempre una `w!`.
    unsafe { ShellExecuteW(None, w!("open"), PCWSTR(exe.as_ptr()), args.unwrap_or(PCWSTR::null()), None, SW_SHOWNORMAL) };
}

/// Captura de una región: `snapt --capture` o, sin Snapt, los Recortes de Windows (Win+Mayús+S).
/// Espera a que el panel se haya ido para no salir en la captura.
pub fn capture() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(250));
        match snapt() {
            Some(exe) => shell_open(&exe, Some(w!("--capture"))),
            None => crate::keys(&[VK_LWIN, VK_SHIFT], VK_S, 1),
        }
    });
}

// ---------- Brillo (en un hilo) ----------

/// Brillo por DDC/CI del monitor principal (sobremesa). Los paneles de portátil no lo exponen.
fn with_monitor<R>(f: impl FnOnce(HANDLE) -> Option<R>) -> Option<R> {
    // SAFETY: `list` tiene los `n` huecos que pide Windows, y al menos uno. `f` usa el monitor antes de que se
    // suelte, y no lo guarda.
    unsafe {
        let mon = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut n = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(mon, &mut n).ok()?;
        if n == 0 {
            return None;
        }
        let mut list = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(mon, &mut list).ok()?;
        let r = f(list[0].hPhysicalMonitor);
        let _ = DestroyPhysicalMonitors(&list);
        r
    }
}

fn read_range(h: HANDLE) -> Option<(u32, u32, u32)> {
    let (mut lo, mut cur, mut hi) = (0, 0, 0);
    // SAFETY: `h` lo presta `with_monitor`, sin soltar; los tres `u32` viven durante la llamada.
    (unsafe { GetMonitorBrightness(h, &mut lo, &mut cur, &mut hi) } != 0 && hi > lo).then_some((lo, cur, hi))
}

fn brightness() -> Option<u8> {
    with_monitor(|h| read_range(h).map(|(lo, cur, hi)| ((cur.clamp(lo, hi) - lo) * 100 / (hi - lo)) as u8))
}

fn set_brightness(pct: u8) {
    with_monitor(|h| {
        let (lo, _, hi) = read_range(h)?;
        // SAFETY: `h` lo presta `with_monitor`, sin soltar.
        unsafe { SetMonitorBrightness(h, lo + (hi - lo) * pct as u32 / 100) };
        Some(())
    });
}

/// Hay un hilo de brillo en marcha (DDC/CI puede tardar segundos: abrir y cerrar el panel muy
/// seguido no debe amontonar hilos esperando al monitor).
static BRIGHT_BUSY: AtomicBool = AtomicBool::new(false);
/// Último brillo pedido y aún sin aplicar (-1: ninguno).
static BRIGHT_SET: AtomicI32 = AtomicI32::new(-1);

/// Aplica el brillo pedido (si hay) y lo vuelve a leer en un hilo; el resultado llega con
/// `WM_UPDATE`. Como mucho un hilo a la vez: lo pedido mientras tanto lo recoge ese mismo hilo.
fn spawn_brightness(hwnd: HWND, set: Option<u8>) {
    if let Some(p) = set {
        BRIGHT_SET.store(p as i32, Ordering::SeqCst);
    }
    if BRIGHT_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || loop {
        if let Ok(p) = u8::try_from(BRIGHT_SET.swap(-1, Ordering::SeqCst)) {
            set_brightness(p);
        }
        let b = brightness().map_or(-1, |b| b as isize);
        // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
        let _ = unsafe { PostMessageW(Some(HWND(raw as _)), WM_UPDATE, WPARAM(0), LPARAM(b)) };
        BRIGHT_BUSY.store(false, Ordering::SeqCst);
        // Algo pedido justo después de mirar: sigue este hilo si nadie ha arrancado otro.
        if BRIGHT_SET.load(Ordering::SeqCst) < 0 || BRIGHT_BUSY.swap(true, Ordering::SeqCst) {
            break;
        }
    });
}

// ---------- Ventana ----------

struct Panel {
    painter: Painter,
    audio: Audio,
    data: Data,
    layout: PanelLayout,
    hover: Option<Hit>,
    focus: Option<Hit>,
    drag: Option<Hit>,
    anchor: POINT,
    right: bool,
    dpi: u32,
    bar: HWND,
    visible: bool,
    hidden_at: Instant,
    shown_at: Instant,
}

impl Panel {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
    fn repaint(&mut self, hwnd: HWND) {
        if !self.visible {
            return;
        }
        self.layout = layout(&self.data);
        let s = self.scale();
        let px = ((W * s).round() as i32, (self.layout.h * s).round() as i32);
        let origin = place(self.anchor, px.0, px.1, self.right, work_area(self.anchor));
        let t = (self.shown_at.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        self.painter.alpha = (255.0 * t).round() as u8;
        let look = Look { hover: self.hover, focus: self.focus, alpha: surface_alpha(transparency_enabled()) };
        let (l, d) = (&self.layout, &self.data);
        let _ = self.painter.paint(hwnd, origin, px, self.dpi as f32, |cx| draw(cx, l, d, &look));
    }
    fn read_audio(&mut self) {
        self.data.volume = self.audio.get();
    }
}

/// Zona de trabajo del monitor de `pt`.
fn work_area(pt: POINT) -> RECT {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `mi` lleva su `cbSize` y vive durante la llamada.
    unsafe {
        if GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return mi.rcWork;
        }
    }
    RECT { left: i32::MIN / 2, top: i32::MIN / 2, right: i32::MAX / 2, bottom: i32::MAX / 2 }
}

thread_local! {
    static STATE: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

/// Suelta el estado (Direct2D y COM) antes de salir: si lo hiciera la limpieza de fin de hilo,
/// COM ya estaría a medio cerrar y el proceso acabaría con 0xC000000D.
pub fn shutdown() {
    STATE.with(|p| p.borrow_mut().take());
}

fn with<R>(f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    STATE.with(|p| p.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// El panel está abierto (la barra pinta activos el emblema y su botón).
pub fn is_open() -> bool {
    with(|p| p.visible).unwrap_or(false)
}

pub fn create(inst: HINSTANCE, bar: HWND) -> Result<HWND> {
    // SAFETY: `class` vive hasta registrarse, `wndproc` tiene la firma que pide Windows y los textos son `w!`.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("KaelOS.Shell.Panel"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // Se activa al abrirlo (Esc y el clic fuera necesitan el foco); solo se abre desde la barra.
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(ex, class.lpszClassName, w!("KaelOS · Centro de control"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None)?;
        let now = Instant::now();
        let panel = Panel {
            painter: Painter::new()?,
            audio: Audio::new(),
            data: Data::default(),
            layout: layout(&Data::default()),
            hover: None,
            focus: None,
            drag: None,
            anchor: POINT::default(),
            right: true,
            dpi: 96,
            bar,
            visible: false,
            hidden_at: now - Duration::from_secs(1),
            shown_at: now,
        };
        STATE.with(|p| *p.borrow_mut() = Some(panel));
        Ok(hwnd)
    }
}

/// Abre o cierra el panel bajo `anchor` (píxeles de pantalla), alineado por su borde derecho si
/// `right`, o por el izquierdo. Con `keyboard`, el foco empieza en lo primero.
pub fn toggle(hwnd: HWND, anchor: POINT, right: bool, dpi: u32, keyboard: bool) {
    let open = with(|p| {
        if p.visible {
            return Some(false);
        }
        // El clic que lo cerró al quitarle el foco no debe volver a abrirlo.
        if !keyboard && p.hidden_at.elapsed() < Duration::from_millis(300) {
            return None;
        }
        p.anchor = anchor;
        p.right = right;
        p.dpi = dpi;
        p.visible = true;
        p.hover = None;
        p.focus = keyboard.then_some(Hit::VolumeIcon);
        p.shown_at = Instant::now();
        p.data.user = std::env::var("USERNAME").unwrap_or_default();
        p.data.uptime = crate::status::uptime();
        p.data.snapt = snapt().is_some();
        p.data.kael = kael_exe().is_some();
        p.data.dock = crate::dock::shown();
        p.read_audio();
        p.repaint(hwnd);
        Some(true)
    })
    .flatten();
    match open {
        // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
        Some(true) => unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            SetTimer(Some(hwnd), TIMER_FADE, 15, None);
            spawn_brightness(hwnd, None);
            notify_bar();
            a11y::focused(hwnd, view);
        },
        Some(false) => hide(hwnd),
        None => {}
    }
}

fn notify_bar() {
    if let Some(bar) = with(|p| p.bar) {
        // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
        let _ = unsafe { PostMessageW(Some(bar), crate::WM_REFRESH, WPARAM(0), LPARAM(0)) };
    }
}

fn hide(hwnd: HWND) {
    let was = with(|p| {
        let was = p.visible;
        p.visible = false;
        p.hidden_at = Instant::now();
        p.drag = None;
        p.hover = None;
        was
    });
    if was != Some(true) {
        return;
    }
    // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_FADE);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    notify_bar(); // volumen y estado activo en la barra
}

fn view(hwnd: HWND) -> Option<a11y::View> {
    with(|p| {
        p.visible.then(|| {
            let mut r = RECT::default();
            // SAFETY: `r` vive durante la llamada.
            let _ = unsafe { GetWindowRect(hwnd, &mut r) };
            let origin = POINT { x: r.left, y: r.top };
            a11y::View::new("Centro de control", UIA_WindowControlTypeId, origin, p.scale(), parts(&p.layout, &p.data), p.focus)
        })
    })
    .flatten()
}

fn on(hwnd: HWND, order: Do<Hit>) {
    match order {
        Do::Focus(h) => {
            with(|p| {
                p.focus = Some(h);
                p.repaint(hwnd);
            });
            a11y::focused(hwnd, view);
        }
        Do::Press(Hit::Act(a)) => {
            act(hwnd, a);
            if a == Action::Mute {
                say_mute(hwnd);
            }
        }
        Do::Press(Hit::VolumeIcon) => {
            act(hwnd, Action::Mute);
            say_mute(hwnd);
        }
        Do::Slide(h, v) => {
            with(|p| {
                if h == Hit::Volume {
                    p.audio.set_level(v as f32 / 100.0);
                    p.read_audio();
                } else {
                    p.data.brightness = Some(v);
                }
                p.repaint(hwnd);
            });
            if h == Hit::Volume {
                notify_bar();
            } else {
                spawn_brightness(hwnd, Some(v));
            }
            a11y::say(hwnd, view, &format!("{v} %"));
        }
        Do::Leave => {
            crate::back();
            hide(hwnd);
        }
        Do::Press(_) | Do::Region | Do::Nothing => {}
    }
}

fn say_mute(hwnd: HWND) {
    if let Some((_, muted)) = with(|p| p.data.volume).flatten() {
        a11y::say(hwnd, view, if muted { "Silenciado" } else { "Audio activo" });
    }
}

fn act(hwnd: HWND, a: Action) {
    let Some((d, bar)) = with(|p| (p.data.clone(), p.bar)) else { return };
    if !enabled(a, &d) {
        return;
    }
    if a == Action::Mute {
        with(|p| {
            p.audio.toggle_mute();
            p.read_audio();
            p.repaint(hwnd);
        });
        notify_bar();
        return;
    }
    hide(hwnd);
    // SAFETY: los mensajes no llevan punteros y los textos son `w!`.
    unsafe {
        match a {
            Action::Capture => capture(),
            Action::OpenKael => {
                if let Some(exe) = kael_exe() {
                    shell_open(&exe, None);
                }
            }
            Action::Restart => drop(PostMessageW(Some(bar), crate::WM_RESTART, WPARAM(0), LPARAM(0))),
            Action::Taskbar => crate::dock::toggle(crate::instance()),
            Action::Lock => drop(LockWorkStation()),
            Action::Settings => drop(ShellExecuteW(None, w!("open"), w!("ms-settings:"), None, None, SW_SHOWNORMAL)),
            Action::CloseBar => drop(PostMessageW(Some(bar), WM_CLOSE, WPARAM(0), LPARAM(0))),
            Action::Mute => {}
        }
    }
}

/// Mueve el deslizador que se está arrastrando. El volumen cambia al momento; el brillo DDC/CI
/// es lento y se envía al soltar.
fn drag(p: &mut Panel, x: f32) {
    let Some(h) = p.drag else { return };
    let Some(&(r, _)) = p.layout.items.iter().find(|(_, i)| *i == h) else { return };
    let v = slider_value(r, x);
    if h == Hit::Volume {
        p.audio.set_level(v);
        p.read_audio();
    } else {
        p.data.brightness = Some((v * 100.0).round() as u8);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pos = || {
        let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
        with(|p| (x / p.scale(), y / p.scale())).unwrap_or((x, y))
    };
    // SAFETY: Windows llama aquí en el hilo que creó la ventana, el único que toca `STATE`. Cualquier programa
    // puede mandar estos mensajes: `wp` y `lp` se usan como números, nunca como punteros.
    unsafe {
        match msg {
            WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => a11y::dismiss(hwnd),
            a11y::WM_DISMISS => {
                hide(hwnd);
                LRESULT(0)
            }
            _ if a11y::mine(msg, wp) => {
                on(hwnd, with(|p| a11y::read(msg, wp, lp, &parts(&p.layout, &p.data), p.focus)).unwrap_or(Do::Nothing));
                LRESULT(0)
            }
            WM_GETOBJECT => a11y::object(hwnd, wp, lp, view),
            WM_LBUTTONDOWN => {
                let (x, y) = pos();
                match with(|p| hit(&p.layout, x, y)).flatten() {
                    Some(Hit::VolumeIcon) => act(hwnd, Action::Mute),
                    Some(h @ (Hit::Volume | Hit::Brightness)) => {
                        SetCapture(hwnd);
                        with(|p| {
                            p.drag = Some(h);
                            drag(p, x);
                            p.repaint(hwnd);
                        });
                    }
                    Some(Hit::Act(a)) => act(hwnd, a),
                    None => {}
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = pos();
                let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                with(|p| {
                    let h = hit(&p.layout, x, y);
                    if p.drag.is_some() {
                        drag(p, x);
                        p.repaint(hwnd);
                    } else if h != p.hover {
                        p.hover = h;
                        p.repaint(hwnd);
                    }
                });
                LRESULT(0)
            }
            crate::WM_MOUSELEAVE => {
                with(|p| {
                    if p.hover.take().is_some() {
                        p.repaint(hwnd);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let set = with(|p| (p.drag.take() == Some(Hit::Brightness)).then_some(p.data.brightness).flatten()).flatten();
                let _ = ReleaseCapture();
                if let Some(pct) = set {
                    spawn_brightness(hwnd, Some(pct));
                }
                notify_bar();
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_FADE => {
                with(|p| {
                    p.repaint(hwnd);
                    if p.shown_at.elapsed() >= FADE {
                        let _ = KillTimer(Some(hwnd), TIMER_FADE); // sin animaciones en reposo
                    }
                });
                LRESULT(0)
            }
            WM_UPDATE => {
                with(|p| {
                    // Mientras se arrastra, o con otro cambio en camino, manda lo pedido y no la lectura.
                    if p.drag != Some(Hit::Brightness) && BRIGHT_SET.load(Ordering::SeqCst) < 0 {
                        p.data.brightness = u8::try_from(lp.0).ok();
                    }
                    p.repaint(hwnd);
                });
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn data(brightness: bool) -> Data {
        Data {
            user: "Usuario".into(),
            uptime: "3 h 12 min".into(),
            volume: Some((40, false)),
            brightness: brightness.then_some(50),
            snapt: true,
            kael: true,
            dock: Some(true),
        }
    }

    /// `panel` no se esconde dentro del aviso de que ha perdido el foco, sino después: con la ventana
    /// delante, lo primero anula el cambio. El aviso va a mano, para no quitarle el foco a nadie.
    pub fn se_cierra_despues_del_aviso(panel: HWND) {
        // SAFETY: `panel` es una ventana de este hilo y `msg` vive durante las llamadas.
        unsafe {
            let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
            SendMessageW(panel, WM_ACTIVATE, Some(WPARAM(WA_INACTIVE as usize)), None);
            assert!(IsWindowVisible(panel).as_bool(), "se ha escondido dentro del aviso");
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            assert!(!IsWindowVisible(panel).as_bool(), "sigue abierto");
        }
    }

    #[test]
    fn no_se_esconde_dentro_del_aviso() {
        let hwnd = create(HINSTANCE::default(), HWND::default()).unwrap();
        with(|p| p.visible = true);
        se_cierra_despues_del_aviso(hwnd);
        shutdown();
    }

    #[test]
    fn el_brillo_solo_existe_si_el_monitor_lo_admite() {
        let (sin, con) = (layout(&data(false)), layout(&data(true)));
        assert!(sin.h < con.h);
        assert!(!sin.items.iter().any(|&(_, h)| h == Hit::Brightness), "sobremesa sin DDC/CI: sin fila");
        assert!(con.items.iter().any(|&(_, h)| h == Hit::Brightness));
        // Las cuatro acciones y el pie existen siempre.
        for l in [&sin, &con] {
            for a in BUTTONS.iter().chain(FOOTER.iter()) {
                assert!(l.items.iter().any(|&(_, h)| h == Hit::Act(*a)), "{a:?}");
            }
        }
    }

    #[test]
    fn se_maneja_con_teclado_y_se_entiende_de_oido() {
        for d in [data(true), Data { dock: None, volume: None, kael: false, snapt: false, ..data(false) }] {
            let p = parts(&layout(&d), &d);
            a11y::tests::se_entiende_de_oido(&p);
            a11y::tests::tab_llega_a_todo(&p);
            assert_eq!(p.iter().filter(|p| !p.1.enabled).count(), if d.kael { 0 } else { 4 }, "sin audio ni KaelOS");
        }
        // Con las flechas se baja por la columna sin saltarse el botón ancho.
        let d = data(true);
        let p = parts(&layout(&d), &d);
        let mut at = Hit::Volume;
        for next in [Hit::Brightness, Hit::Act(Action::Mute), Hit::Act(Action::OpenKael), Hit::Act(Action::Taskbar), Hit::Act(Action::Lock)] {
            assert_eq!(a11y::read(WM_KEYDOWN, WPARAM(0x28), LPARAM(0), &p, Some(at)), Do::Focus(next));
            at = next;
        }
    }

    #[test]
    fn el_boton_de_la_barra_de_windows_solo_existe_con_el_dock() {
        let has = |dock| layout(&Data { dock, ..data(false) }).items.iter().any(|&(_, h)| h == Hit::Act(Action::Taskbar));
        assert!(!has(None) && has(Some(true)) && has(Some(false)));
        let label = |dock| action_info(Action::Taskbar, &Data { dock, ..data(false) }).1;
        assert_eq!((label(Some(true)), label(Some(false))), ("Mostrar barra de Windows", "Volver al dock"));
    }

    #[test]
    fn todo_queda_dentro_y_se_encuentra_por_su_posicion() {
        for b in [false, true] {
            let l = layout(&data(b));
            for &(r, h) in &l.items {
                assert!(r.l >= PAD - 0.01 && r.r <= W - PAD + 0.01 && r.b <= l.h - PAD + 0.01, "{h:?} fuera");
                let (x, y) = r.center();
                assert_eq!(hit(&l, x, y), Some(h));
                assert!(r.t >= l.separators[0], "{h:?} encima de la cabecera");
            }
            for (i, &(a, _)) in l.items.iter().enumerate() {
                for &(b, _) in &l.items[i + 1..] {
                    assert!(a.r <= b.l || b.r <= a.l || a.b <= b.t || b.b <= a.t, "solapados");
                }
            }
        }
    }

    /// Cabe en la pantalla más baja que se pide (1366×768 al 150 %: 512 DIP de alto menos la barra).
    #[test]
    fn cabe_en_1366x768_al_150() {
        let work_h = 768.0 / 1.5 - crate::bar::BAR_H;
        assert!(layout(&data(true)).h + 16.0 <= work_h, "{} > {work_h}", layout(&data(true)).h);
    }

    #[test]
    fn colocacion_junto_a_los_bordes() {
        let work = RECT { left: 0, top: 40, right: 1366, bottom: 728 };
        // Bajo el botón derecho, pegado al borde: no sale.
        assert_eq!(place(POINT { x: 1366, y: 44 }, 340, 400, true, work), POINT { x: 1366 - 8 - 340, y: 44 });
        // Bajo el emblema (izquierda): alineado a la izquierda.
        assert_eq!(place(POINT { x: 8, y: 44 }, 340, 400, false, work).x, 8);
        // Cerca del fondo: se sube hasta caber.
        assert_eq!(place(POINT { x: 900, y: 400 }, 340, 400, true, work).y, 728 - 8 - 400);
        // Más alto que todo el hueco: nunca se monta sobre la barra.
        assert_eq!(place(POINT { x: 900, y: 44 }, 340, 700, true, work).y, 40);
        // En un segundo monitor a la izquierda (coordenadas negativas).
        let left = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };
        let p = place(POINT { x: -5, y: 44 }, 340, 400, false, left);
        assert!(p.x + 340 <= -8 && p.x >= -1920 + 8);
    }

    #[test]
    fn faltan_snapt_kaelos_o_audio() {
        let none = Data { snapt: false, kael: false, volume: None, ..data(false) };
        assert_eq!(action_info(Action::Capture, &none).2, "Recortes", "sin Snapt: los Recortes de Windows");
        assert!(!enabled(Action::OpenKael, &none) && action_info(Action::OpenKael, &none).2 == "No instalado");
        assert!(!enabled(Action::Mute, &none), "sin dispositivo de audio no hay nada que silenciar");
        assert!(enabled(Action::Capture, &none) && enabled(Action::Restart, &none) && enabled(Action::CloseBar, &none));
        let muted = Data { volume: Some((40, true)), ..data(false) };
        assert_eq!(action_info(Action::Mute, &muted).1, "Activar audio");
        assert_eq!(action_info(Action::Mute, &data(false)).1, "Silenciar");
    }

    #[test]
    fn deslizador() {
        let r = Rect::new(0.0, 0.0, 116.0, 36.0);
        assert_eq!(slider_value(r, -50.0), 0.0);
        assert_eq!(slider_value(r, 8.0), 0.0);
        assert_eq!(slider_value(r, 58.0), 0.5);
        assert_eq!(slider_value(r, 500.0), 1.0);
    }

    /// Ningún texto del panel se recorta con las fuentes reales (Inter o la alternativa del sistema).
    #[test]
    fn los_textos_caben_sin_recortarse() {
        let p = crate::canvas::Painter::new().expect("DirectWrite");
        for (on, vol) in [(true, Some((50, false))), (false, Some((50, true))), (false, None)] {
            let d = Data { snapt: on, kael: on, dock: Some(on), volume: vol, ..data(false) };
            for (r, h) in layout(&d).items {
                let Hit::Act(a) = h else { continue };
                if FOOTER.contains(&a) {
                    continue;
                }
                let (tx, (_, label, sub)) = (text_rect(r), action_info(a, &d));
                assert!(p.measure(Font::Left, label) <= tx.r - tx.l, "{label}");
                assert!(p.measure(Font::SmallLeft, sub) <= tx.r - tx.l, "{sub}: {}", p.measure(Font::SmallLeft, sub));
            }
        }
        assert!(48.0 + p.measure(Font::SmallLeft, "Encendido") + 4.0 <= UPTIME_X);
        assert!(UPTIME_X + p.measure(Font::MonoSmallLeft, &crate::status::uptime_text(99 * 86_400_000)) <= W - 2.0 * PAD);
    }
}
