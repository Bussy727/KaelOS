//! La barra de tareas de Windows mientras el dock la sustituye: único sitio que la toca.
//!
//! Se pone en ocultación automática (`ABM_SETSTATE`, el mismo ajuste de su menú) y además se
//! esconde su ventana, desde fuera y sin inyección. El estado original se guarda antes en
//! `HKCU\Software\KaelOS\Shell\TaskbarState`, que existe solo mientras está oculta: si el shell
//! muere de golpe, el siguiente arranque lo ve y la devuelve (`cleanup`).

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::{log, osinfo};

/// Clave del shell; también guarda el interruptor del dock (`dock::enabled`).
pub const KEY: PCWSTR = w!(r"Software\KaelOS\Shell");
const VALUE: PCWSTR = w!("TaskbarState");

fn saved() -> Option<u32> {
    osinfo::reg_dword(HKEY_CURRENT_USER, KEY, VALUE)
}

/// Las barras de Windows: la principal y una por cada monitor secundario.
fn trays() -> Vec<HWND> {
    // SAFETY: la clase es una `w!` y el título, nulo (cualquiera).
    let mut out: Vec<HWND> = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.into_iter().collect();
    let mut h = HWND::default();
    // SAFETY: como arriba; si `h` ya no existe, falla y se termina.
    while let Ok(next) = unsafe { FindWindowExW(None, Some(h), w!("Shell_SecondaryTrayWnd"), None) } {
        out.push(next);
        h = next;
    }
    out
}

/// Windows enseña su barra en todas las pantallas (Personalización › Barra de tareas ›
/// Comportamientos): el Explorador crea una por cada pantalla secundaria, esté oculta o no.
pub fn everywhere() -> bool {
    trays().len() > 1
}

fn data(state: u32) -> APPBARDATA {
    // SAFETY: la clase es una `w!` y el título, nulo (cualquiera).
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap_or_default();
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: tray, lParam: LPARAM(state as isize), ..Default::default() }
}

/// Oculta la barra de Windows. Sin poder guardar antes su estado, no se toca nada.
pub fn hide() {
    let orig = match saved() {
        Some(v) => v,
        None => {
            // SAFETY: `data` lleva su `cbSize` y vive durante la llamada.
            let cur = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(0)) } as u32;
            // SAFETY: se escriben los 4 bytes de `cur`, vivo durante la llamada; clave y valor son `w!`.
            if unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, VALUE, REG_DWORD.0, Some(&cur as *const u32 as _), 4) }.is_err() {
                log::error("no se pudo guardar el estado de la barra de Windows: se deja visible");
                return;
            }
            cur
        }
    };
    // SAFETY: `data` lleva su `cbSize` y vive durante la llamada.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data(orig | ABS_AUTOHIDE)) };
    keep_hidden();
}

/// El Explorador vuelve a mostrar su barra a veces (tecla Windows, cambio de pantalla): se esconde
/// otra vez. Solo si está oculta por el dock.
pub fn keep_hidden() {
    if saved().is_none() {
        return;
    }
    for h in trays() {
        // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}

/// Devuelve la barra de Windows a como estaba. Idempotente; sirve desde el gancho de pánico.
pub fn restore() -> bool {
    let Some(state) = saved() else { return false };
    // SAFETY: `data` lleva su `cbSize` y vive durante la llamada; clave y valor son `w!`. Lo demás no lleva punteros.
    unsafe {
        for h in trays() {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
        SHAppBarMessage(ABM_SETSTATE, &mut data(state));
        // La clave se queda: tiene el interruptor del dock y valores que `backups.db` sabe devolver.
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, VALUE);
    }
    log::info(&format!("barra de Windows devuelta (estado {state})"));
    true
}

unsafe extern "system" fn reset_border(h: HWND, _: LPARAM) -> BOOL {
    // SAFETY: `color` son los 4 bytes que pide el atributo. Si `h` se cierra entre medias, las llamadas fallan.
    unsafe {
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        if IsWindowVisible(h).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0 {
            let color = DWMWA_COLOR_DEFAULT;
            let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &color as *const u32 as _, 4);
        }
    }
    true.into()
}

/// Al arrancar: si un shell anterior murió con la barra oculta, se devuelve. Las versiones hasta
/// la 1.1 pintaban además bordes violetas en las ventanas; se quitan de paso.
pub fn cleanup() {
    if restore() {
        log::warn("un shell anterior no se cerró bien: barra de Windows y bordes de serie");
        // SAFETY: `reset_border` tiene la firma que pide Windows y no usa el `LPARAM`.
        unsafe {
            let _ = EnumWindows(Some(reset_border), LPARAM(0));
        }
    }
}
