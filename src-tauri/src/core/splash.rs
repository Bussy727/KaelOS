//! Animación «KAELOS» al iniciar sesión.
//!
//! Es una marca **dentro de Windows**, tras iniciar sesión; no toca nada del arranque
//! (ni logo, ni `bootres.dll`, ni BCD). Una ventana nativa sin WebView2 (con la app en
//! la bandeja no existe ninguno), sin bordes, sin foco y transparente al ratón que
//! hace un fundido de entrada, se mantiene un instante y hace un fundido de salida.
//! Solo se anima la **opacidad** de la ventana (`SetLayeredWindowAttributes`), un
//! temporizador de ~30 Hz durante ~2,2 s y después la ventana desaparece: es
//! de un solo disparo, sin bucles permanentes.
//!
//! Solo suena si el usuario la activó en Ajustes y el inicio con Windows está puesto; se
//! anula con el *Modo Rendimiento* (`reduce_motion`) y con «Efectos de animación» de
//! Windows desactivado.

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetDeviceCaps, ReleaseDC,
    SelectObject, SetBkMode, SetTextCharacterExtra, SetTextColor, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DEFAULT_QUALITY, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_BOLD, LOGPIXELSX, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, KillTimer, PostQuitMessage,
    RegisterClassW, SetLayeredWindowAttributes, SetTimer, ShowWindow, SystemParametersInfoW, TranslateMessage, LWA_ALPHA, MSG,
    SM_CXSCREEN, SM_CYSCREEN, SPI_GETCLIENTAREAANIMATION, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_DESTROY,
    WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// Fundido de entrada, tiempo visible y fundido de salida, en milisegundos.
pub const FADE_IN_MS: u64 = 600;
pub const HOLD_MS: u64 = 900;
pub const FADE_OUT_MS: u64 = 700;
pub const TOTAL_MS: u64 = FADE_IN_MS + HOLD_MS + FADE_OUT_MS;
/// Opacidad máxima (de 255): se queda un poco translúcida para no ser agresiva.
const MAX_ALPHA: u32 = 235;
const TICK_MS: u32 = 33;
const TEXT: &str = "KAELOS";
/// Colores del HUD: base obsidiana `#09090D` y el acento morado de *Kael Tactical*.
const BACKGROUND: u32 = rgb(0x09, 0x09, 0x0D);
const ACCENT: u32 = rgb(0xA7, 0x8B, 0xFA);

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

/// Opacidad (0–255) en el instante `elapsed_ms`: sube linealmente, se mantiene y baja.
pub fn alpha_at(elapsed_ms: u64) -> u8 {
    let level = if elapsed_ms < FADE_IN_MS {
        elapsed_ms * u64::from(MAX_ALPHA) / FADE_IN_MS
    } else if elapsed_ms < FADE_IN_MS + HOLD_MS {
        u64::from(MAX_ALPHA)
    } else if elapsed_ms < TOTAL_MS {
        (TOTAL_MS - elapsed_ms) * u64::from(MAX_ALPHA) / FADE_OUT_MS
    } else {
        0
    };
    level as u8
}

static STARTED: Mutex<Option<Instant>> = Mutex::new(None);
/// Una sola animación a la vez.
static PLAYING: Mutex<bool> = Mutex::new(false);

/// ¿Windows tiene activados los efectos de animación (Accesibilidad › Efectos visuales)?
pub fn windows_animations_enabled() -> bool {
    let mut on: i32 = 1;
    // SAFETY: para esta consulta Windows escribe un `BOOL`: los 4 bytes de `on`.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut i32 as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    ok.is_err() || on != 0
}

/// Lanza la animación en su propio hilo y vuelve enseguida. No hace nada si ya hay una
/// en marcha. El llamador decide si procede (ajuste del usuario y Modo Rendimiento).
pub fn play() {
    {
        let mut playing = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
        if *playing {
            return;
        }
        *playing = true;
    }
    std::thread::spawn(|| {
        let _ = run();
        *PLAYING.lock().unwrap_or_else(|e| e.into_inner()) = false;
    });
}

fn run() -> windows::core::Result<()> {
    // SAFETY: todo ocurre en el hilo de la animación. `window_proc` tiene la firma que pide Windows, los textos
    // son `w!`, y `wc` y `msg` viven durante las llamadas.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let instance = HINSTANCE(module.0);
        let class = w!("KaelOSLogonSplash");
        let wc = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: class, ..Default::default() };
        // Si la clase ya existe (segunda reproducción) el registro falla y se reutiliza.
        let _ = RegisterClassW(&wc);

        let screen = GetDC(None);
        let dpi = GetDeviceCaps(Some(screen), LOGPIXELSX).max(96);
        ReleaseDC(None, screen);
        let (width, height) = (520 * dpi / 96, 140 * dpi / 96);
        let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            class,
            w!("KAELOS"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?;
        *STARTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA)?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, TICK_MS, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Windows llama aquí en el hilo que creó la ventana. Los parámetros no se usan como punteros:
    // pasan tal cual a `DefWindowProcW`.
    unsafe {
        match message {
            WM_TIMER => {
                let elapsed = STARTED.lock().unwrap_or_else(|e| e.into_inner()).map_or(TOTAL_MS, |s| s.elapsed().as_millis() as u64);
                if elapsed >= TOTAL_MS {
                    let _ = KillTimer(Some(hwnd), 1);
                    let _ = DestroyWindow(hwnd);
                } else {
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha_at(elapsed), LWA_ALPHA);
                }
                LRESULT(0)
            }
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn paint(hwnd: HWND) {
    // SAFETY: `ps`, `rect` y `text` viven durante las llamadas. El pincel y la letra son nuestros y se borran
    // una sola vez, cuando `hdc` ya no los usa.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rect = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);
        let background = CreateSolidBrush(COLORREF(BACKGROUND));
        FillRect(hdc, &rect, background);
        let _ = DeleteObject(background.into());

        let dpi = GetDeviceCaps(Some(hdc), LOGPIXELSX).max(96);
        // Bahnschrift (la tipografía de títulos del HUD); si falta, Windows elige otra.
        let font = CreateFontW(
            -(56 * dpi / 96),
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Bahnschrift"),
        );
        let old = SelectObject(hdc, font.into());
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(ACCENT));
        SetTextCharacterExtra(hdc, 10 * dpi / 96);
        let mut text: Vec<u16> = TEXT.encode_utf16().collect();
        DrawTextW(hdc, &mut text, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(hdc, old);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(hwnd, &ps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn el_fundido_sube_se_mantiene_y_baja_sin_saltos() {
        assert_eq!(alpha_at(0), 0);
        assert_eq!(alpha_at(FADE_IN_MS), MAX_ALPHA as u8);
        assert_eq!(alpha_at(FADE_IN_MS + HOLD_MS - 1), MAX_ALPHA as u8);
        assert_eq!(alpha_at(TOTAL_MS), 0);
        assert_eq!(alpha_at(TOTAL_MS + 5_000), 0);
        let mut previous = 0u8;
        for t in 0..FADE_IN_MS {
            let a = alpha_at(t);
            assert!(a >= previous, "la entrada no puede bajar ({t} ms)");
            previous = a;
        }
        for t in (FADE_IN_MS + HOLD_MS)..TOTAL_MS {
            let a = alpha_at(t);
            assert!(a <= previous || t == FADE_IN_MS + HOLD_MS, "la salida no puede subir ({t} ms)");
            previous = a;
        }
        // Una sola ola: dura poco y nunca es totalmente opaca.
        assert!(TOTAL_MS <= 2_500 && u32::from(alpha_at(FADE_IN_MS)) < 255);
    }

    /// Abre una ventana de verdad durante ~2 s: solo con `KAEL_SPLASH_TEST=1`.
    #[test]
    fn la_animacion_real_se_muestra_y_termina_sola() {
        if std::env::var_os("KAEL_SPLASH_TEST").is_none() {
            eprintln!("omitido: define KAEL_SPLASH_TEST=1 para ver la animación real");
            return;
        }
        // Crea de verdad la ventana (en una sesión sin escritorio el hilo termina con error y no pasa nada).
        play();
        play(); // la segunda llamada se ignora mientras la primera sigue
        let started = Instant::now();
        while *PLAYING.lock().unwrap() && started.elapsed() < Duration::from_millis(TOTAL_MS + 5_000) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!*PLAYING.lock().unwrap(), "la animación debe terminar sola");
        assert!(started.elapsed() < Duration::from_millis(TOTAL_MS + 4_000));
    }
}
