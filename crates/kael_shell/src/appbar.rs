//! Franjas reservadas (`SHAppBarMessage`), la de la barra arriba y una del dock abajo por pantalla,
//! y su liberación garantizada.
//!
//! Estados: sin registrar, reservada (Windows encoge `rcWork`) o flotante (si `ABM_NEW` falla:
//! la barra se pinta encima sin reservar nada). `release` quita la reserva una sola vez y sirve
//! desde `WM_CLOSE`, `WM_DESTROY`, `WM_ENDSESSION`, un `Drop` y el gancho de pánico, así que
//! `rcWork` nunca se queda encogido aunque el shell termine mal. Si el proceso muere sin
//! ejecutar nada (lo matan), el Explorador libera la franja al desaparecer la ventana.

use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABE_BOTTOM, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, WM_APP};

use crate::log;

pub const WM_APPBAR: u32 = WM_APP + 1;
/// Variable de entorno para probar el modo flotante: hace como si `ABM_NEW` fallara.
pub const FAIL_ENV: &str = "KAEL_SHELL_FAIL_APPBAR";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Off,
    Reserved,
    Floating,
}

#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// `ABM_NEW` al arrancar o tras reiniciarse el Explorador; `ok` = Windows lo aceptó.
    New { ok: bool },
    /// La reserva se quitó (`ABM_REMOVE`).
    Removed,
}

/// Máquina de estados de la franja.
pub fn next(s: State, e: Event) -> State {
    match (s, e) {
        // Ya registrada y el Explorador la volvió a aceptar (o el ABM_NEW repetido «falla»
        // porque sigue registrada): sigue reservada.
        (State::Reserved, Event::New { .. }) => State::Reserved,
        (_, Event::New { ok: true }) => State::Reserved,
        (_, Event::New { ok: false }) => State::Floating,
        (_, Event::Removed) => State::Off,
    }
}

/// Hay que llamar a `ABM_REMOVE` al salir.
pub fn must_remove(s: State) -> bool {
    s == State::Reserved
}

/// Altura en píxeles físicos para `dip` a `dpi`, al menos 1 y como mucho la del monitor.
pub fn px(dip: f32, dpi: u32, mon_h: i32) -> i32 {
    ((dip * dpi.max(96) as f32 / 96.0).round() as i32).clamp(1, mon_h.max(1))
}

/// Franja de altura `h` pegada al borde `edge` del monitor.
pub fn proposal(mon: RECT, h: i32, edge: u32) -> RECT {
    if edge == ABE_BOTTOM { RECT { top: mon.bottom - h, ..mon } } else { RECT { bottom: mon.top + h, ..mon } }
}

/// Ajusta lo que devuelve Windows (`ABM_QUERYPOS`/`ABM_SETPOS`, que puede apartarla si hay otra
/// AppBar en ese borde) a la altura `h` y dentro del monitor. Un resultado sin anchura o fuera del
/// monitor se descarta y vuelve la propuesta: nunca una ventana fuera de pantalla ni con hueco.
pub fn fit(mon: RECT, got: RECT, h: i32, edge: u32) -> RECT {
    let h = h.min(mon.bottom - mon.top);
    let (left, right) = (got.left.max(mon.left), got.right.min(mon.right));
    if right <= left || got.top >= mon.bottom || got.bottom <= mon.top {
        return proposal(mon, h, edge);
    }
    let top = if edge == ABE_BOTTOM { got.bottom - h } else { got.top }.clamp(mon.top, mon.bottom - h);
    RECT { left, top, right, bottom: top + h }
}

/// Una franja: su borde, su estado y su ventana.
pub struct Strip {
    edge: u32,
    state: AtomicU8,
    hwnd: AtomicIsize,
}

pub static BAR: Strip = Strip::new(ABE_TOP);
/// Las de los docks, uno por pantalla. Fijas y sin cerrojo para poder quitarlas desde un pánico.
/// shortcut: hasta 8 pantallas; con más, las que sobran se quedan sin dock.
pub static DOCKS: [Strip; 8] = [const { Strip::new(ABE_BOTTOM) }; 8];

/// La franja registrada de ese dock.
pub fn dock(hwnd: HWND) -> Option<&'static Strip> {
    DOCKS.iter().find(|s| s.state() != State::Off && s.hwnd.load(Ordering::SeqCst) == hwnd.0 as isize)
}

/// Quita todas las reservas. Idempotente y segura desde cualquier hilo (gancho de pánico).
pub fn release() {
    BAR.release();
    DOCKS.iter().for_each(Strip::release);
}

pub fn primary() -> HMONITOR {
    // SAFETY: sin punteros.
    unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
}

unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    // SAFETY: `lp` es el `Vec` de `screens`, vivo y sin otro uso mientras dura la enumeración.
    unsafe { (*(lp.0 as *mut Vec<HMONITOR>)).push(m) };
    true.into()
}

/// Las pantallas conectadas, la principal primero.
pub fn screens() -> Vec<HMONITOR> {
    let mut all: Vec<HMONITOR> = Vec::new();
    // SAFETY: `collect` solo usa `all` durante esta llamada, que no vuelve hasta terminar.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut all as *mut _ as isize)) };
    let main = primary();
    all.sort_by_key(|&m| m != main);
    all
}

/// DPI efectivo de un monitor, o el de la ventana si no se puede leer.
fn monitor_dpi(hwnd: HWND, mon: HMONITOR) -> u32 {
    let (mut x, mut y) = (0u32, 0u32);
    // SAFETY: `x` e `y` viven durante la llamada.
    match unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x >= 96 => x,
        // SAFETY: sin punteros.
        _ => unsafe { GetDpiForWindow(hwnd) }.max(96),
    }
}

impl Strip {
    const fn new(edge: u32) -> Self {
        Self { edge, state: AtomicU8::new(0), hwnd: AtomicIsize::new(0) }
    }

    fn name(&self) -> &'static str {
        if self.edge == ABE_BOTTOM { "dock" } else { "barra" }
    }

    pub fn state(&self) -> State {
        match self.state.load(Ordering::SeqCst) {
            1 => State::Reserved,
            2 => State::Floating,
            _ => State::Off,
        }
    }

    fn store(&self, s: State) {
        self.state.store(s as u8, Ordering::SeqCst);
    }

    pub fn data(&self, hwnd: HWND) -> APPBARDATA {
        APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: hwnd,
            uCallbackMessage: WM_APPBAR,
            uEdge: self.edge,
            ..Default::default()
        }
    }

    /// Registra la ventana como AppBar (`ABM_NEW`). Si Windows no la acepta, queda flotante.
    pub fn register(&self, hwnd: HWND) -> State {
        let ok = if std::env::var_os(FAIL_ENV).is_some() {
            log::warn("ABM_NEW simulado como fallido (prueba)");
            false
        } else if self.state() == State::Reserved {
            true
        } else {
            // `ABM_NEW` no fija el último error: no hay código que anotar.
            // SAFETY: `data` lleva su `cbSize` y vive durante la llamada.
            let ok = unsafe { SHAppBarMessage(ABM_NEW, &mut self.data(hwnd)) } != 0;
            if !ok {
                log::warn(&format!("ABM_NEW rechazado por el Explorador ({})", self.name()));
            }
            ok
        };
        let s = next(self.state(), Event::New { ok });
        if s == State::Floating {
            log::warn(&format!("sin franja reservada: {} flota encima sin encoger el área de trabajo", self.name()));
        }
        self.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
        self.store(s);
        s
    }

    /// Tras reiniciarse el Explorador: la reserva anterior ya no existe y hay que pedirla de nuevo.
    /// `TaskbarCreated` también llega sin reinicio real (otro programa lo difunde): entonces la
    /// ventana sigue registrada y `ABM_NEW` fallaría. Por eso antes se quita la anterior.
    pub fn reregister(&self, hwnd: HWND) -> State {
        // SAFETY: `data` lleva su `cbSize` y vive durante la llamada.
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut self.data(hwnd)) };
        self.store(next(self.state(), Event::Removed));
        self.register(hwnd)
    }

    /// Quita la reserva si la hay. Idempotente y segura desde cualquier hilo.
    pub fn release(&self) {
        let prev = match self.state.swap(next(State::Off, Event::Removed) as u8, Ordering::SeqCst) {
            1 => State::Reserved,
            _ => State::Off,
        };
        let hwnd = HWND(self.hwnd.load(Ordering::SeqCst) as _);
        if must_remove(prev) && !hwnd.is_invalid() {
            // SAFETY: `data` lleva su `cbSize` y vive durante la llamada.
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut self.data(hwnd)) };
            log::info(&format!("franja liberada (ABM_REMOVE, {})", self.name()));
        }
    }

    /// Coloca la ventana en su borde del monitor `mon` (reservando la franja si está
    /// registrada). Devuelve origen, tamaño en píxeles y DPI.
    pub fn place(&self, hwnd: HWND, h_dip: f32, mon: HMONITOR) -> Option<(POINT, (i32, i32), u32)> {
        // SAFETY: `mi` y `d` llevan su `cbSize` y viven durante las llamadas.
        unsafe {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(mon, &mut mi).as_bool() {
                log::last("GetMonitorInfoW");
                return None;
            }
            let m = mi.rcMonitor;
            let dpi = monitor_dpi(hwnd, mon);
            let h = px(h_dip, dpi, m.bottom - m.top);
            let mut r = proposal(m, h, self.edge);
            if self.state() == State::Reserved {
                let mut d = self.data(hwnd);
                d.rc = r;
                SHAppBarMessage(ABM_QUERYPOS, &mut d);
                d.rc = fit(m, d.rc, h, self.edge);
                if SHAppBarMessage(ABM_SETPOS, &mut d) == 0 {
                    log::last("ABM_SETPOS");
                }
                r = fit(m, d.rc, h, self.edge);
            }
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let _ = log::check("SetWindowPos (AppBar)", SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, w, h, SWP_NOACTIVATE));
            Some((POINT { x: r.left, y: r.top }, (w, h), dpi))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FHD: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };

    /// Lectura real: hay pantallas, la principal va primero y ninguna se repite.
    #[test]
    fn las_pantallas_empiezan_por_la_principal() {
        let all = screens();
        assert_eq!(all.first(), Some(&primary()));
        assert!(all.iter().enumerate().all(|(i, m)| !all[..i].contains(m)));
    }

    #[test]
    fn maquina_de_estados() {
        use Event::*;
        use State::*;
        assert_eq!(next(Off, New { ok: true }), Reserved);
        assert_eq!(next(Off, New { ok: false }), Floating);
        // Reinicio del Explorador: un flotante puede pasar a reservado; un reservado no se pierde.
        assert_eq!(next(Floating, New { ok: true }), Reserved);
        assert_eq!(next(Reserved, New { ok: false }), Reserved);
        for s in [Off, Reserved, Floating] {
            assert_eq!(next(s, Removed), Off);
        }
        assert!(must_remove(Reserved) && !must_remove(Floating) && !must_remove(Off));
    }

    #[test]
    fn altura_por_dpi() {
        // 100 %, 125 %, 150 %, 200 % y 4K al 300 %.
        let got: Vec<i32> = [96, 120, 144, 192, 288].iter().map(|&d| px(40.0, d, 2160)).collect();
        assert_eq!(got, [40, 50, 60, 80, 120]);
        assert_eq!(px(40.0, 0, 1080), 40, "DPI ilegible = 96");
        assert_eq!(px(40.0, 96, 30), 30, "nunca más alta que el monitor");
        assert_eq!(px(0.0, 96, 1080), 1);
    }

    #[test]
    fn franja_en_cada_monitor() {
        assert_eq!(proposal(FHD, 40, ABE_TOP), RECT { left: 0, top: 0, right: 1920, bottom: 40 });
        // Principal a la derecha o arriba de otro (coordenadas negativas).
        let m = RECT { left: -2560, top: -1440, right: 0, bottom: 0 };
        assert_eq!(proposal(m, 60, ABE_TOP), RECT { left: -2560, top: -1440, right: 0, bottom: -1380 });
        // Ultra-estrecho y 4K.
        let narrow = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        assert_eq!(fit(narrow, proposal(narrow, 40, ABE_TOP), 40, ABE_TOP), proposal(narrow, 40, ABE_TOP));
        let uhd = RECT { left: 0, top: 0, right: 3840, bottom: 2160 };
        assert_eq!(fit(uhd, proposal(uhd, 60, ABE_TOP), 60, ABE_TOP).bottom, 60);
    }

    #[test]
    fn windows_baja_la_franja_por_otra_appbar() {
        let got = RECT { left: 0, top: 48, right: 1920, bottom: 1080 }; // QUERYPOS: hay otra arriba
        assert_eq!(fit(FHD, got, 40, ABE_TOP), RECT { left: 0, top: 48, right: 1920, bottom: 88 });
    }

    #[test]
    fn resultados_absurdos_vuelven_a_la_propuesta() {
        let p = proposal(FHD, 40, ABE_TOP);
        for got in [
            RECT::default(),                                            // vacío
            RECT { left: 2000, top: 0, right: 3000, bottom: 40 },        // otro monitor
            RECT { left: 0, top: 1200, right: 1920, bottom: 1240 },      // por debajo
            RECT { left: 500, top: 0, right: 400, bottom: 40 },          // invertido
        ] {
            assert_eq!(fit(FHD, got, 40, ABE_TOP), p, "{got:?}");
        }
        // Más ancho que el monitor: se recorta; demasiado abajo: se sube hasta caber.
        assert_eq!(fit(FHD, RECT { left: -50, top: 0, right: 2000, bottom: 40 }, 40, ABE_TOP), p);
        assert_eq!(fit(FHD, RECT { left: 0, top: 1070, right: 1920, bottom: 1080 }, 40, ABE_TOP).bottom, 1080);
    }

    #[test]
    fn el_dock_se_pega_abajo_y_sube_si_hay_otra_appbar() {
        let p = proposal(FHD, 60, ABE_BOTTOM);
        assert_eq!(p, RECT { left: 0, top: 1020, right: 1920, bottom: 1080 });
        assert_eq!(fit(FHD, p, 60, ABE_BOTTOM), p);
        // Windows devuelve el borde inferior más arriba: la franja conserva su altura.
        let got = RECT { left: 0, top: 1020, right: 1920, bottom: 1032 };
        assert_eq!(fit(FHD, got, 60, ABE_BOTTOM), RECT { left: 0, top: 972, right: 1920, bottom: 1032 });
        assert_eq!(fit(FHD, RECT::default(), 60, ABE_BOTTOM), p);
    }
}
