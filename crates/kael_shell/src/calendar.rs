//! Reloj y calendario de la barra: la hora con segundos y la fecha completa, el mes en cuadrícula
//! (lunes primero) con `< mes año >` y «Hoy», y un botón a las notificaciones de Windows. Se abre al
//! pulsar el reloj y se cierra al perder el foco o con Esc. El segundero es un temporizador que solo
//! existe con el pop-up abierto. Solo lee la hora local; nada más.

use crate::a11y::{self, Do, Part, Parts, Role};
use crate::canvas::{Font, Painter, Rect, BORDER, MUTED, PANEL, TEXT, TILE, VIOLET, WHITE};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Accessibility::UIA_WindowControlTypeId;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_N, VK_NEXT, VK_PRIOR};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const W: f32 = 320.0;
const PAD: f32 = 16.0;
const CELL: f32 = (W - 2.0 * PAD) / 7.0;
const ROW: f32 = 36.0;
pub const MONTHS: [&str; 12] =
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
pub const DAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
pub const DAY_LETTERS: [&str; 7] = ["L", "M", "X", "J", "V", "S", "D"];

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Día de la semana con el lunes = 0 (Sakamoto).
pub fn weekday(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let sunday0 = (y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d as i32).rem_euclid(7) as u32;
    (sunday0 + 6) % 7
}

/// Las 42 casillas del mes: (día, es de este mes). Empieza en el lunes de la primera semana.
pub fn grid(y: i32, m: u32) -> Vec<(u32, bool)> {
    let first = weekday(y, m, 1);
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let prev = days_in_month(py, pm);
    let n = days_in_month(y, m);
    (0..42)
        .map(|i| {
            let d = i - first as i32 + 1;
            if d < 1 {
                ((prev as i32 + d) as u32, false)
            } else if d as u32 > n {
                (d as u32 - n, false)
            } else {
                (d as u32, true)
            }
        })
        .collect()
}

fn shift(y: i32, m: u32, by: i32) -> (i32, u32) {
    let k = y * 12 + m as i32 - 1 + by;
    (k.div_euclid(12), (k.rem_euclid(12) + 1) as u32)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Prev,
    Next,
    Today,
    Notifications,
}

pub struct Layout {
    pub clock: Rect,
    pub date: Rect,
    pub today: Rect,
    pub month: Rect,
    pub prev: Rect,
    pub next: Rect,
    pub letters: f32,
    pub cells: Vec<Rect>,
    pub notif: Rect,
    pub h: f32,
}

pub fn layout() -> Layout {
    let clock = Rect::new(PAD, PAD, W - 2.0 * PAD, 40.0);
    let date = Rect::new(PAD, clock.b, W - 2.0 * PAD, 22.0);
    let my = date.b + 12.0;
    // < mes año >  [Hoy]
    let today = Rect::new(W - PAD - 48.0, my + 2.0, 48.0, 28.0);
    let prev = Rect::new(PAD, my, 32.0, 32.0);
    let next = Rect::new(today.l - 8.0 - 32.0, my, 32.0, 32.0);
    let month = Rect::new(prev.r, my, next.l - prev.r, 32.0);
    let letters = month.b + 4.0;
    let top = letters + 24.0;
    let cells = (0..42).map(|i| Rect::new(PAD + (i % 7) as f32 * CELL, top + (i / 7) as f32 * ROW, CELL, ROW)).collect();
    let notif = Rect::new(PAD, top + 6.0 * ROW + 10.0, W - 2.0 * PAD, 36.0);
    Layout { clock, date, today, month, prev, next, letters, cells, notif, h: notif.b + PAD }
}

pub fn hit(l: &Layout, x: f32, y: f32) -> Option<Hit> {
    [(l.prev, Hit::Prev), (l.next, Hit::Next), (l.today, Hit::Today), (l.month, Hit::Today), (l.notif, Hit::Notifications)]
        .into_iter()
        .find(|(r, _)| r.contains(x, y))
        .map(|(_, h)| h)
}

fn long_date((y, m, d, w): (i32, u32, u32, u32)) -> String {
    format!("{}, {} de {} de {}", DAYS[w as usize], d, MONTHS[m as usize - 1], y)
}

fn month_name((y, m): (i32, u32)) -> String {
    format!("{} de {}", MONTHS[m as usize - 1], y)
}

/// Lo que se alcanza con el teclado y lee Narrador: los botones y, solo para leer, la fecha de hoy
/// y los días del mes a la vista.
pub fn parts(l: &Layout, shown: (i32, u32), today: (i32, u32, u32, u32)) -> Parts<Hit> {
    let (y, m) = shown;
    let button = |r, h, name: &str| (Some(h), Part::new(r, Role::Button, name));
    let text = |r, name: String| (None, Part::new(r, Role::Text, name));
    let mut out = vec![
        text(l.date, format!("Hoy es {}", long_date(today))),
        button(l.prev, Hit::Prev, "Mes anterior"),
        text(l.month, month_name(shown)),
        button(l.next, Hit::Next, "Mes siguiente"),
        button(l.today, Hit::Today, "Volver a hoy"),
    ];
    for (r, (d, _)) in l.cells.iter().zip(grid(y, m)).filter(|c| c.1 .1) {
        let mark = if (y, m, d) == (today.0, today.1, today.2) { ", hoy" } else { "" };
        out.push(text(*r, format!("{} {d}{mark}", DAYS[weekday(y, m, d) as usize])));
    }
    out.push(button(l.notif, Hit::Notifications, "Notificaciones"));
    out
}

// ---------- Ventana ----------

struct Calendar {
    painter: Painter,
    layout: Layout,
    /// Mes a la vista.
    shown: (i32, u32),
    hover: Option<Hit>,
    focus: Option<Hit>,
    origin: POINT,
    dpi: u32,
    visible: bool,
    hidden_at: Instant,
}

fn today() -> (i32, u32, u32, u32) {
    // SAFETY: sin parámetros.
    let t = unsafe { GetLocalTime() };
    // wDayOfWeek: domingo = 0.
    (t.wYear as i32, t.wMonth as u32, t.wDay as u32, (t.wDayOfWeek as u32 + 6) % 7)
}

/// «HH:MM:SS» y los milisegundos que faltan para el próximo segundo.
fn clock() -> (String, u32) {
    // SAFETY: sin parámetros.
    let t = unsafe { GetLocalTime() };
    (format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond), 1000 - (t.wMilliseconds as u32).min(999))
}

const TIMER_TICK: usize = 1;

/// Zona de trabajo (`rcWork`, sin la franja de la barra superior ni la de la barra de tareas) del monitor de `pt`.
pub fn work_area(pt: POINT) -> (i32, i32) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: `mi` lleva su `cbSize` y vive durante la llamada.
    unsafe {
        if GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            return (mi.rcWork.left, mi.rcWork.right);
        }
    }
    (i32::MIN / 2, i32::MAX / 2)
}

/// Mueve `x` para que un pop-up de `w` píxeles quepa dentro de `(left, right)` con 8 px de margen.
pub fn fit(x: i32, w: i32, (left, right): (i32, i32)) -> i32 {
    x.min(right - 8 - w).max(left + 8)
}

/// Programa el siguiente tic justo al cambiar de segundo (sin deriva).
fn tick(hwnd: HWND, ms: u32) {
    // SAFETY: sin función propia: el aviso llega como `WM_TIMER`.
    unsafe { SetTimer(Some(hwnd), TIMER_TICK, ms.max(10), None) };
}

impl Calendar {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn repaint(&mut self, hwnd: HWND) {
        let now = today();
        let (ty, tm, td, _) = now;
        let (time, _) = clock();
        let (y, m) = self.shown;
        let days = grid(y, m);
        let (l, hover, focus) = (&self.layout, self.hover, self.focus);
        let s = self.scale();
        let px = ((W * s).round() as i32, (l.h * s).round() as i32);
        let _ = self.painter.paint(hwnd, self.origin, px, self.dpi as f32, |cx| {
            cx.round(Rect::new(0.5, 0.5, W - 1.0, l.h - 1.0), 14.0, PANEL, Some(BORDER));
            cx.text(Font::MonoBig, l.clock, &time, TEXT);
            cx.text(Font::Left, l.date, &long_date(now), MUTED);
            cx.line((PAD, l.date.b + 6.0), (W - PAD, l.date.b + 6.0), BORDER, 1.0);
            let month = format!("{} {}", MONTHS[m as usize - 1], y);
            cx.text(Font::Text, l.month, &month, TEXT);
            let on_today = (y, m) == (ty, tm);
            cx.round(l.today, 8.0, TILE, Some(if hover == Some(Hit::Today) && !on_today { VIOLET } else { BORDER }));
            cx.text(Font::Small, l.today, "Hoy", if on_today { MUTED } else { TEXT });
            for (r, glyph, h) in [(l.prev, '\u{E76B}', Hit::Prev), (l.next, '\u{E76C}', Hit::Next)] {
                if hover == Some(h) {
                    cx.round(r, 8.0, TILE, Some(VIOLET));
                }
                cx.icon(r, glyph, TEXT);
            }
            for (i, letter) in DAY_LETTERS.iter().enumerate() {
                cx.text(Font::Small, Rect::new(PAD + i as f32 * CELL, l.letters, CELL, 24.0), letter, MUTED);
            }
            for (r, &(d, here)) in l.cells.iter().zip(&days) {
                let is_today = here && (y, m, d) == (ty, tm, td);
                if is_today {
                    let (x, cy) = r.center();
                    cx.circle(x, cy, 14.0, VIOLET);
                }
                let color = if is_today { WHITE } else if here { TEXT } else { MUTED };
                cx.text(Font::Text, *r, &d.to_string(), color);
            }
            let over = hover == Some(Hit::Notifications);
            cx.round(l.notif, 8.0, TILE, over.then_some(VIOLET));
            cx.icon(Rect::new(l.notif.l + 8.0, l.notif.t, 28.0, 36.0), '\u{E7E7}', MUTED);
            cx.text(Font::Left, Rect::new(l.notif.l + 40.0, l.notif.t, 200.0, 36.0), "Notificaciones", TEXT);
            for (r, h) in [(l.prev, Hit::Prev), (l.next, Hit::Next), (l.today, Hit::Today), (l.notif, Hit::Notifications)] {
                if focus == Some(h) {
                    cx.ring(r, 8.0);
                }
            }
        });
    }
}

thread_local! {
    static STATE: RefCell<Option<Calendar>> = const { RefCell::new(None) };
}

/// Suelta el estado (Direct2D y COM) antes de salir: si lo hiciera la limpieza de fin de hilo,
/// COM ya estaría a medio cerrar y el proceso acabaría con 0xC000000D.
pub fn shutdown() {
    STATE.with(|p| p.borrow_mut().take());
}

fn with<R>(f: impl FnOnce(&mut Calendar) -> R) -> Option<R> {
    STATE.with(|p| p.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn create(inst: HINSTANCE) -> Result<HWND> {
    // SAFETY: `class` vive hasta registrarse, `wndproc` tiene la firma que pide Windows y los textos son `w!`.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("KaelOS.Shell.Calendar"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(ex, class.lpszClassName, w!("KaelOS · Calendario"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None)?;
        let cal = Calendar {
            painter: Painter::new()?,
            layout: layout(),
            shown: (2026, 1),
            hover: None,
            focus: None,
            origin: POINT::default(),
            dpi: 96,
            visible: false,
            hidden_at: Instant::now() - Duration::from_secs(1),
        };
        STATE.with(|p| *p.borrow_mut() = Some(cal));
        Ok(hwnd)
    }
}

/// Abre o cierra el calendario centrado bajo `center` (píxeles de pantalla). Con `keyboard`, el foco
/// empieza en el primer botón.
pub fn toggle(hwnd: HWND, center: POINT, dpi: u32, keyboard: bool) {
    let open = with(|p| {
        if p.visible {
            return Some(false);
        }
        if !keyboard && p.hidden_at.elapsed() < Duration::from_millis(300) {
            return None;
        }
        let (y, m, _, _) = today();
        p.shown = (y, m);
        p.focus = keyboard.then_some(Hit::Prev);
        p.dpi = dpi;
        let w = (W * p.scale()).round() as i32;
        p.origin = POINT { x: fit(center.x - w / 2, w, work_area(center)), y: center.y };
        p.visible = true;
        p.repaint(hwnd);
        tick(hwnd, clock().1);
        Some(true)
    })
    .flatten();
    match open {
        // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
        Some(true) => unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            a11y::focused(hwnd, view);
        },
        Some(false) => hide(hwnd),
        None => {}
    }
}

fn hide(hwnd: HWND) {
    with(|p| {
        p.visible = false;
        p.hidden_at = Instant::now();
        p.hover = None;
    });
    // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_TICK);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn view(_: HWND) -> Option<a11y::View> {
    with(|p| {
        p.visible.then(|| a11y::View::new("Calendario", UIA_WindowControlTypeId, p.origin, p.scale(), parts(&p.layout, p.shown, today()), p.focus))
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
        Do::Press(h) => press(hwnd, h),
        Do::Leave => {
            crate::back();
            hide(hwnd);
        }
        Do::Slide(..) | Do::Region | Do::Nothing => {}
    }
}

fn press(hwnd: HWND, h: Hit) {
    if h == Hit::Notifications {
        hide(hwnd);
        return crate::keys(&[VK_LWIN], VK_N, 1);
    }
    let shown = with(|p| {
        let (y, m, _, _) = today();
        p.shown = match h {
            Hit::Prev => shift(p.shown.0, p.shown.1, -1),
            Hit::Next => shift(p.shown.0, p.shown.1, 1),
            _ => (y, m),
        };
        p.repaint(hwnd);
        p.shown
    });
    shown.into_iter().for_each(|s| a11y::say(hwnd, view, &month_name(s)));
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pos = || {
        let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
        with(|p| hit(&p.layout, x / p.scale(), y / p.scale())).flatten()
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
            WM_KEYDOWN if [VK_PRIOR, VK_NEXT].iter().any(|k| k.0 as usize == wp.0) => {
                press(hwnd, if wp.0 == VK_PRIOR.0 as usize { Hit::Prev } else { Hit::Next });
                LRESULT(0)
            }
            _ if a11y::mine(msg, wp) => {
                on(hwnd, with(|p| a11y::read(msg, wp, lp, &parts(&p.layout, p.shown, today()), p.focus)).unwrap_or(Do::Nothing));
                LRESULT(0)
            }
            WM_GETOBJECT => a11y::object(hwnd, wp, lp, view),
            WM_TIMER if wp.0 == TIMER_TICK => {
                with(|p| if p.visible { p.repaint(hwnd) });
                tick(hwnd, clock().1);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let h = pos();
                with(|p| {
                    if p.hover != h {
                        p.hover = h;
                        p.repaint(hwnd);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                pos().into_iter().for_each(|h| press(hwnd, h));
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_maneja_con_teclado_y_se_entiende_de_oido() {
        let p = parts(&layout(), (2026, 12), (2026, 12, 25, 4));
        a11y::tests::se_entiende_de_oido(&p);
        a11y::tests::tab_llega_a_todo(&p);
        let names: Vec<_> = p.iter().map(|p| p.1.name.as_str()).collect();
        assert_eq!(names[0], "Hoy es viernes, 25 de diciembre de 2026");
        assert!(names.contains(&"diciembre de 2026") && names.contains(&"viernes 25, hoy") && names.contains(&"jueves 31"));
        assert_eq!(names.len(), 5 + 31 + 1, "solo los días de este mes");
    }

    #[test]
    fn no_se_esconde_dentro_del_aviso() {
        let hwnd = create(HINSTANCE::default()).unwrap();
        with(|p| p.visible = true);
        crate::panel::tests::se_cierra_despues_del_aviso(hwnd);
        shutdown();
    }

    #[test]
    fn el_popup_no_sale_de_la_zona_de_trabajo() {
        assert_eq!(fit(500, 320, (0, 1920)), 500);
        assert_eq!(fit(1800, 320, (0, 1920)), 1592);
        assert_eq!(fit(-40, 320, (0, 1920)), 8);
        assert_eq!(fit(1900, 320, (1920, 3840)), 1928, "segundo monitor");
    }

    #[test]
    fn fechas_conocidas() {
        assert_eq!(weekday(2026, 12, 19), 5); // sábado
        assert_eq!(weekday(2024, 2, 29), 3); // jueves
        assert_eq!(weekday(2000, 1, 1), 5); // sábado
        assert_eq!((days_in_month(2024, 2), days_in_month(2100, 2), days_in_month(2000, 2), days_in_month(2026, 4)), (29, 28, 29, 30));
        assert_eq!(shift(2026, 12, 1), (2027, 1));
        assert_eq!(shift(2026, 1, -1), (2025, 12));
    }

    #[test]
    fn la_cuadricula_empieza_en_lunes_y_tiene_el_mes_entero() {
        // Diciembre de 2026 empieza en martes: un día de noviembre delante.
        let g = grid(2026, 12);
        assert_eq!(g[0], (30, false));
        assert_eq!(g[1], (1, true));
        assert_eq!(g.iter().filter(|c| c.1).count(), 31);
        assert_eq!(g[32], (1, false)); // 1 de enero detrás del 31
    }

    #[test]
    fn el_calendario_cabe_y_los_botones_se_encuentran() {
        let l = layout();
        assert!(l.cells.iter().all(|c| c.l >= 0.0 && c.r <= W + 0.01 && c.b <= l.notif.t));
        for (r, h) in [(l.prev, Hit::Prev), (l.next, Hit::Next), (l.today, Hit::Today), (l.notif, Hit::Notifications)] {
            let (x, y) = r.center();
            assert_eq!(hit(&l, x, y), Some(h));
        }
        assert!(l.prev.r <= l.month.l && l.month.r <= l.next.l && l.next.r <= l.today.l && l.today.r <= W, "< mes año > Hoy");
        assert!(l.clock.b <= l.date.t && l.date.b < l.month.t);
        let (t, ms) = clock();
        assert_eq!((t.len(), &t[2..3], &t[5..6]), (8, ":", ":"));
        assert!((1..=1000).contains(&ms));
    }

    /// Abre el pop-up de verdad 5 s para mirarlo en pantalla; solo con `KAEL_CALENDAR_DEMO=1`.
    #[test]
    fn muestra() {
        if std::env::var_os("KAEL_CALENDAR_DEMO").is_none() {
            return;
        }
        // SAFETY: sin nombre: el módulo del propio programa.
        let inst = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }.unwrap().into();
        let hwnd = create(inst).unwrap();
        toggle(hwnd, POINT { x: 960, y: 48 }, 96, true);
        let end = Instant::now() + Duration::from_secs(5);
        let mut msg = MSG::default();
        while Instant::now() < end {
            // SAFETY: `msg` vive durante las llamadas.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
