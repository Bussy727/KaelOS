//! ¿Qué pantallas tienen algo a pantalla completa? Solo consulta la ventana activa y las que ya
//! cubrían una pantalla: sin ganchos de eventos ni nada que toque a otros procesos. La barra lo
//! pregunta al recibir `ABN_FULLSCREENAPP` (Windows no siempre lo envía) y en su temporizador de 750 ms.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Pantallas cubiertas y la ventana que cubre cada una: (`HMONITOR`, `HWND`).
pub type Covered = Vec<(isize, isize)>;

/// Rectángulo de la ventana frente al de su monitor (`rcMonitor`). Una maximizada normal con
/// barra de título ocupa `rcWork` (y sus bordes invisibles sobresalen unos píxeles), así que no
/// cuenta.
pub fn covers(w: RECT, mon: RECT, maximized_with_caption: bool) -> bool {
    !maximized_with_caption && w.left <= mon.left && w.top <= mon.top && w.right >= mon.right && w.bottom >= mon.bottom
}

/// Ventanas que nunca cuentan como «pantalla completa»: el escritorio y la barra de Windows
/// ocupan todo su monitor o su borde, y las propias del shell (un panel abierto) tampoco.
pub fn excluded(class: &str, own_process: bool) -> bool {
    own_process || matches!(class, "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Decisión completa a partir de lo leído de la ventana.
pub fn hides(class: &str, own_process: bool, w: RECT, mon: RECT, maximized_with_caption: bool) -> bool {
    !excluded(class, own_process) && covers(w, mon, maximized_with_caption)
}

/// Oculta por DWM: está en otro escritorio virtual o es una app suspendida.
pub fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    // SAFETY: el atributo es un `u32`: se pasa `v`, vivo durante la llamada, con sus 4 bytes.
    let _ = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut u32 as _, 4) };
    v != 0
}

/// La pantalla de una ventana, su rectángulo y si la cubre entera (un juego a pantalla completa o
/// sin bordes, F11, un vídeo). `None`: no se puede leer o es de las que nunca cuentan.
fn look(h: HWND) -> Option<(isize, RECT, bool)> {
    // SAFETY: `r`, `mi` (con su `cbSize`), `class` y `pid` viven durante las llamadas. Si `h` se cierra entre
    // medias, fallan.
    unsafe {
        let mut r = RECT::default();
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        if h.is_invalid() || GetWindowRect(h, &mut r).is_err() || !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(h, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let own = pid == std::process::id();
        let caption = GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let full = hides(&class, own, r, mi.rcMonitor, IsZoomed(h).as_bool() && caption);
        (!excluded(&class, own)).then_some((mon.0 as isize, mi.rcMonitor, full))
    }
}

/// La ventana sigue cubriendo esa pantalla y es lo que se ve en su centro.
fn in_view(mon: isize, h: HWND) -> bool {
    let Some((m, r, true)) = look(h) else { return false };
    let center = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
    // SAFETY: sin punteros.
    m == mon && !cloaked(h) && unsafe { GetAncestor(WindowFromPoint(center), GA_ROOT) } == h
}

/// La ventana activa decide en su pantalla. Las demás siguen cubiertas mientras lo que las cubría
/// siga a la vista: usar la segunda pantalla no saca la barra encima del juego de la primera.
fn next(prev: &Covered, active: Option<(isize, isize, bool)>, in_view: impl Fn(isize, isize) -> bool) -> Covered {
    let mut out: Covered = prev.iter().copied().filter(|&(m, h)| active.is_none_or(|a| a.0 != m) && in_view(m, h)).collect();
    if let Some((m, h, true)) = active {
        out.push((m, h));
    }
    out
}

/// Pantallas cubiertas ahora, a partir de las de la última vez.
pub fn update(prev: &Covered) -> Covered {
    // SAFETY: sin parámetros.
    let h = unsafe { GetForegroundWindow() };
    // Direct3D exclusivo cuenta aunque su ventana no mida lo que la pantalla (cambio de resolución).
    // Windows no dice en cuál es: solo se le hace caso en la principal.
    // SAFETY: sin parámetros.
    let exclusive = |m: isize| m == crate::appbar::primary().0 as isize && unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
    let active = look(h).map(|(m, _, full)| (m, h.0 as isize, full || exclusive(m)));
    next(prev, active, |m, h| in_view(m, HWND(h as _)))
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::RECT;

    #[test]
    fn rc_monitor_frente_a_rc_work() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let work = RECT { left: 0, top: 40, right: 1920, bottom: 1032 };
        assert!(super::covers(mon, mon, false));
        assert!(!super::covers(work, mon, true));
        assert!(!super::covers(work, mon, false));
        let spill = RECT { left: -8, top: -8, right: 1928, bottom: 1088 };
        assert!(!super::covers(spill, mon, true));
        let m2 = RECT { left: 1920, top: 0, right: 4480, bottom: 1440 };
        assert!(super::covers(m2, m2, false) && !super::covers(mon, m2, false));
    }

    #[test]
    fn escritorio_maximizada_borderless_y_exclusiones() {
        use super::hides;
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let work = RECT { left: -8, top: 32, right: 1928, bottom: 1040 };
        assert!(hides("Chrome_WidgetWin_1", false, mon, mon, false), "F11 / sin bordes");
        assert!(hides("UnityWndClass", false, RECT { left: -1, top: -1, right: 1921, bottom: 1081 }, mon, false));
        assert!(!hides("Chrome_WidgetWin_1", false, work, mon, true), "maximizada normal");
        assert!(!hides("Notepad", false, RECT { left: 100, top: 100, right: 900, bottom: 700 }, mon, false));
        for class in ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
            assert!(!hides(class, false, mon, mon, false), "{class}");
        }
        assert!(!hides("KaelOS.Shell.Panel", true, mon, mon, false), "ventana propia");
    }

    #[test]
    fn cada_pantalla_por_su_cuenta() {
        use super::next;
        let (juego, video, chat) = (10, 20, 30);
        let on_view = |_, _| true;
        let one = next(&vec![], Some((1, juego, true)), on_view);
        assert_eq!(one, [(1, juego)]);
        assert_eq!(next(&one, Some((2, chat, false)), on_view), [(1, juego)], "usar la segunda no descubre la primera");
        assert_eq!(next(&one, Some((2, video, true)), on_view), [(1, juego), (2, video)]);
        assert_eq!(next(&one, None, on_view), [(1, juego)], "clic en el escritorio de la segunda");
        assert_eq!(next(&one, None, |_, _| false), [], "Win+D, minimizada u otro escritorio virtual");
        assert_eq!(next(&one, Some((1, chat, false)), on_view), [], "otra ventana en la misma pantalla");
        assert_eq!(next(&one, Some((1, juego, true)), on_view), [(1, juego)], "no se repite");
    }
}
