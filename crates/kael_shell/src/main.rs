//! `kael_shell.exe`: barra superior de KaelOS y, si se activa su ajuste, el dock.
//!
//! Son AppBars documentadas (`SHAppBarMessage`) que reservan una franja de su pantalla: la barra, en
//! la principal; el dock, en la principal o en todas (`dock.rs`).
//! No inyecta nada en `explorer.exe` ni lo sustituye y no pone ganchos de teclado ni de eventos.
//! Solo con el dock activo se oculta la barra de tareas de Windows (`taskbar.rs`), y vuelve al
//! cerrarlo, al apagar el ajuste, en un pánico, en una caída nativa o, si otro programa mata el
//! proceso, en el siguiente arranque del shell.

#![windows_subsystem = "windows"]

mod a11y;
mod appbar;
mod bar;
mod calendar;
mod canvas;
mod dock;
mod fullscreen;
mod log;
mod osinfo;
mod panel;
mod popup;
mod status;
mod taskbar;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{w, Result};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET,
    RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Accessibility::UIA_ToolBarControlTypeId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, TrackMouseEvent, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, TME_LEAVE, TRACKMOUSEEVENT,
    VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_SHIFT,
};
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_ACTIVATE, ABM_WINDOWPOSCHANGED, ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::UI::WindowsAndMessaging::*;

use a11y::Do;
use appbar::{State, WM_APPBAR};
use bar::{Item, Layout, Look, BAR_H};
use canvas::{surface_alpha, transparency_enabled, Font, Painter};
use status::{Sampler, Status};

/// Pide a la barra que vuelva a pintarse (volumen cambiado o centro de control abierto/cerrado).
pub const WM_REFRESH: u32 = WM_APP + 2;
/// «Reiniciar HUD» del centro de control: cerrar limpio y arrancar otra copia.
pub const WM_RESTART: u32 = WM_APP + 4;
/// Se abrió el acceso «Barra de KaelOS» o se pulsó F6: el teclado pasa a la barra o, si ya está en
/// ella, al dock.
const WM_KEYBOARD: u32 = WM_APP + 8;
/// Se cerró con Esc un panel de la barra: si se abrió con el teclado, el foco vuelve a su botón.
const WM_BACK: u32 = WM_APP + 9;
/// Con este argumento, si ya hay una copia en marcha, solo se le manda `WM_KEYBOARD`.
const KEYBOARD_ARG: &str = "--teclado";
const TIMER_CLOCK: usize = 1;
const TIMER_STATUS: usize = 2;
const TIMER_TITLE: usize = 3;
/// CPU, RAM, red y volumen: cada 2 s, y nada mientras la barra está oculta.
const STATUS_MS: u32 = 2000;
/// Título de la ventana activa y pantalla completa (dos llamadas baratas, sin ganchos).
const TITLE_MS: u32 = 750;
const MENU_CLOSE: usize = 1;
/// `WM_MOUSELEAVE` (0x02A3): llega tras `TrackMouseEvent(TME_LEAVE)`; el crate no lo exporta aquí.
pub const WM_MOUSELEAVE: u32 = 0x02A3;

static RESTART: AtomicBool = AtomicBool::new(false);

struct Bar {
    painter: Painter,
    sampler: Sampler,
    status: Status,
    layout: Layout,
    title: String,
    title_w: f32,
    hover: Option<Item>,
    /// Foco del teclado; `None` mientras lo tiene otra ventana.
    focus: Option<Item>,
    /// Botón que se pulsó con el teclado, para volver a él.
    back: Option<Item>,
    alpha: f32,
    origin: POINT,
    px: (i32, i32),
    dpi: u32,
    hidden: bool,
    /// Pantallas con algo a pantalla completa.
    covered: fullscreen::Covered,
}

impl Bar {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
    fn paint(&mut self, hwnd: HWND) {
        if self.px.0 == 0 || self.hidden {
            return;
        }
        self.layout = bar::layout(self.px.0 as f32 / self.scale(), &self.status, self.title_w);
        let look = Look { title: &self.title, hover: self.hover, focus: self.focus, panel_open: panel::is_open(), alpha: self.alpha };
        let (l, s) = (&self.layout, &self.status);
        let _ = self.painter.paint(hwnd, self.origin, self.px, self.dpi as f32, |cx| bar::draw(cx, l, s, &look));
    }
    /// La barra se esconde con algo a pantalla completa en la pantalla principal y cada dock, en la
    /// suya; vuelven al salir.
    fn check_fullscreen(&mut self, hwnd: HWND) {
        self.covered = fullscreen::update(&self.covered);
        dock::set_hidden(&self.covered);
        let main = appbar::primary().0 as isize;
        let full = self.covered.iter().any(|c| c.0 == main);
        if full == self.hidden {
            return;
        }
        self.hidden = full;
        // SAFETY: sin punteros ni función propia en los temporizadores.
        unsafe {
            let _ = ShowWindow(hwnd, if full { SW_HIDE } else { SW_SHOWNOACTIVATE });
            if full {
                let _ = KillTimer(Some(hwnd), TIMER_CLOCK);
                let _ = KillTimer(Some(hwnd), TIMER_STATUS);
            } else {
                SetTimer(Some(hwnd), TIMER_CLOCK, status::ms_to_next_minute_now(), None);
                SetTimer(Some(hwnd), TIMER_STATUS, STATUS_MS, None);
            }
        }
        if !full {
            self.title(hwnd, true);
            self.refresh(hwnd, true);
        }
    }

    fn refresh(&mut self, hwnd: HWND, force: bool) {
        let s = self.sampler.read();
        if force || s != self.status {
            self.status = s;
            self.paint(hwnd);
        }
    }

    /// Título de la ventana activa. Con una ventana propia delante (el centro de control) se
    /// conserva el anterior.
    fn title(&mut self, hwnd: HWND, force: bool) {
        let Some(t) = status::active_title() else { return };
        if !force && t == self.title {
            return;
        }
        self.title_w = if t.is_empty() { 0.0 } else { self.painter.measure(Font::Title, &t) };
        self.title = t;
        self.paint(hwnd);
    }
}

thread_local! {
    static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static BAR_HWND: Cell<isize> = const { Cell::new(0) };
    static PANEL_HWND: Cell<isize> = const { Cell::new(0) };
    static CALENDAR_HWND: Cell<isize> = const { Cell::new(0) };
}

/// Acceso al estado; si ya está en uso (mensaje reentrante) no hace nada.
fn with<R>(f: impl FnOnce(&mut Bar) -> R) -> Option<R> {
    BAR.with(|b| b.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// Coloca la barra en su franja superior.
fn place(hwnd: HWND) {
    if let Some((origin, px, dpi)) = appbar::BAR.place(hwnd, BAR_H, appbar::primary()) {
        with(|b| {
            b.origin = origin;
            b.px = px;
            b.dpi = dpi;
            b.paint(hwnd);
        });
    }
}

pub fn keys(mods: &[VIRTUAL_KEY], key: VIRTUAL_KEY, times: usize) {
    let ev = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() },
        },
    };
    let mut seq: Vec<INPUT> = mods.iter().map(|&m| ev(m, false)).collect();
    for _ in 0..times {
        seq.push(ev(key, false));
        seq.push(ev(key, true));
    }
    seq.extend(mods.iter().rev().map(|&m| ev(m, true)));
    // SAFETY: `seq` son `INPUT` de teclado completos y se pasa el tamaño de cada uno.
    unsafe { SendInput(&seq, size_of::<INPUT>() as i32) };
}

/// Dónde se abren los paneles, en píxeles de pantalla, justo bajo la barra: el centro de control
/// alineado al borde izquierdo de la isla del emblema o al derecho de la isla de controles, y el
/// calendario centrado bajo el reloj.
struct Anchors {
    left: POINT,
    right: POINT,
    clock: POINT,
    dpi: u32,
}

impl Bar {
    fn anchors(&self) -> Anchors {
        let s = self.scale();
        let y = self.origin.y + self.px.1 + (4.0 * s).round() as i32;
        let x = |dip: f32| self.origin.x + (dip * s).round() as i32;
        let [left, center, right] = self.layout.pills;
        Anchors {
            left: POINT { x: x(left.l), y },
            right: POINT { x: x(right.r), y },
            clock: POINT { x: x((center.l + center.r) / 2.0), y },
            dpi: self.dpi,
        }
    }
}

/// Clics (o Intro, con `keyboard`): el centro de control y el calendario propios, o lo que Windows ya trae.
fn act(item: Item, a: Anchors, keyboard: bool) {
    let panel = HWND(PANEL_HWND.get() as _);
    match item {
        Item::Logo => panel::toggle(panel, a.left, false, a.dpi, keyboard),
        Item::Control | Item::Net | Item::Volume | Item::Battery => panel::toggle(panel, a.right, true, a.dpi, keyboard),
        Item::Clock | Item::Date => calendar::toggle(HWND(CALENDAR_HWND.get() as _), a.clock, a.dpi, keyboard),
        Item::Cpu | Item::Ram => keys(&[VK_CONTROL, VK_SHIFT], VK_ESCAPE, 1),
        Item::Snapt => panel::capture(),
        Item::Title | Item::Sep => {}
    }
}

fn view(_: HWND) -> Option<a11y::View> {
    with(|b| {
        let parts = bar::parts(&b.layout, &b.status, &b.title);
        a11y::View::new("Barra de KaelOS", UIA_ToolBarControlTypeId, b.origin, b.scale(), parts, b.focus)
    })
}

/// Pone el foco del teclado en `item`. Con un juego a pantalla completa la barra no está: no se le quita.
fn enter(hwnd: HWND, item: Item) {
    if with(|b| b.hidden) != Some(false) || !a11y::take(hwnd) {
        return;
    }
    with(|b| {
        b.focus = Some(item);
        b.paint(hwnd);
    });
    a11y::focused(hwnd, view);
}

fn on(hwnd: HWND, order: Do<Item>) {
    match order {
        Do::Focus(i) => enter(hwnd, i),
        Do::Press(i) => {
            let anchors = with(|b| {
                b.back = Some(i);
                b.anchors()
            });
            anchors.into_iter().for_each(|a| act(i, a, true));
        }
        Do::Leave => a11y::leave(),
        Do::Region => keyboard(),
        Do::Slide(..) | Do::Nothing => {}
    }
}

/// Lleva el teclado a la barra o, si ya está en ella, al dock.
pub fn keyboard() {
    // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
    let _ = unsafe { PostMessageW(Some(HWND(BAR_HWND.get() as _)), WM_KEYBOARD, WPARAM(0), LPARAM(0)) };
}

/// Se va a cerrar un panel con Esc. Se espera a la barra y el panel se esconde después: si se quedara
/// sin foco escondido, Windows se lo daría a cualquier otra ventana.
pub fn back() {
    // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
    unsafe { SendMessageW(HWND(BAR_HWND.get() as _), WM_BACK, None, None) };
}

/// Pide a la copia en marcha que coja el teclado; `false` si no hay ninguna. Este proceso lo ha
/// abierto el usuario y por eso puede cederle el permiso para ponerse delante.
fn wake() -> bool {
    // SAFETY: la clase es una `w!` y `pid` vive durante la llamada; el mensaje no lleva punteros.
    unsafe {
        let Ok(bar) = FindWindowW(w!("KaelOS.Shell.Bar"), None) else { return false };
        let mut pid = 0;
        GetWindowThreadProcessId(bar, Some(&mut pid));
        let _ = log::check("AllowSetForegroundWindow", AllowSetForegroundWindow(pid));
        let _ = log::check("avisar a la barra", PostMessageW(Some(bar), WM_KEYBOARD, WPARAM(0), LPARAM(0)));
        true
    }
}

/// Entrada de inicio de sesión que escribe el ajuste `ui.shell.kael_shell` de la app.
const RUN_KEY: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: windows::core::PCWSTR = w!("KaelShell");
/// Cambió la clave de inicio de sesión.
const WM_AUTOSTART: u32 = WM_APP + 3;
/// Cambió la clave del shell: puede que se haya encendido o apagado el dock.
const WM_SHELLKEY: u32 = WM_APP + 5;
/// Cambió el escritorio virtual.
const WM_DESKTOP: u32 = WM_APP + 7;

fn start_timers(hwnd: HWND) {
    // SAFETY: sin punteros ni función propia en los temporizadores.
    unsafe {
        SetTimer(Some(hwnd), TIMER_CLOCK, status::ms_to_next_minute_now(), None);
        SetTimer(Some(hwnd), TIMER_STATUS, STATUS_MS, None);
        SetTimer(Some(hwnd), TIMER_TITLE, TITLE_MS, None);
    }
}

fn autostart_enabled() -> bool {
    // SAFETY: clave y valor son `w!`; los nulos son datos que no se piden.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, None, None).is_ok() }
}

/// Avisa a la ventana con `msg` cada vez que cambia la clave `key` de HKCU (sin sondeo).
pub fn watch(hwnd: HWND, key: windows::core::PCWSTR, msg: u32) {
    let (raw, key) = (hwnd.0 as isize, key.0 as usize);
    std::thread::spawn(move || {
        // Un fallo al avisar es que la ventana ya no existe.
        // SAFETY: `key` sale de una `w!`, que dura todo el programa. El mensaje no lleva punteros.
        watch_key(windows::core::PCWSTR(key as _), || unsafe { PostMessageW(Some(HWND(raw as _)), msg, WPARAM(0), LPARAM(0)) }.is_ok())
    });
}

/// Espera cambios en `key` y llama a `changed` con cada uno, hasta que devuelva `false`.
fn watch_key(key: windows::core::PCWSTR, changed: impl Fn() -> bool) {
    // SAFETY: `key` la mantiene viva quien llama, y `h`, este hilo. `ev` no se cierra: dura lo que la escucha, y
    // `h` se cierra solo antes de abrir otra.
    unsafe {
        let mut h = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key, None, KEY_NOTIFY, &mut h).is_err() {
            log::warn(&format!("no se puede vigilar la clave {}", key.display()));
            return;
        }
        let Ok(ev) = log::check("CreateEventW", CreateEventW(None, false, false, None)) else { return };
        let listen = |h| RegNotifyChangeKeyValue(h, false, REG_NOTIFY_CHANGE_LAST_SET, Some(ev), true).is_ok();
        loop {
            // La app borra la clave si se queda vacía al deshacer un ajuste: se crea de nuevo y se
            // avisa ya, porque el ajuste ha podido volver entre medias.
            if !listen(h) {
                let _ = RegCloseKey(h);
                if RegCreateKeyW(HKEY_CURRENT_USER, key, &mut h).is_err() || !listen(h) {
                    log::error("RegNotifyChangeKeyValue: se deja de vigilar la clave");
                    return;
                }
                let _ = SetEvent(ev);
            }
            WaitForSingleObject(ev, INFINITE);
            if !changed() {
                return;
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows llama aquí en el hilo que creó la ventana, el único que toca `BAR`. Cualquier programa
    // puede mandar estos mensajes: `wp` y `lp` se usan como números, nunca como punteros.
    unsafe {
        match msg {
            _ if a11y::mine(msg, wp) => {
                let order = with(|b| a11y::read(msg, wp, lp, &bar::parts(&b.layout, &b.status, &b.title), b.focus));
                on(hwnd, order.unwrap_or(Do::Nothing));
                LRESULT(0)
            }
            WM_GETOBJECT => a11y::object(hwnd, wp, lp, view),
            WM_KEYBOARD => {
                if with(|b| b.focus.is_none()) == Some(true) || !dock::enter() {
                    enter(hwnd, Item::Logo);
                }
                LRESULT(0)
            }
            WM_BACK => {
                if let Some(i) = with(|b| b.back.take()).flatten() {
                    enter(hwnd, i);
                }
                LRESULT(0)
            }
            WM_APPBAR => {
                match wp.0 as u32 {
                    ABN_POSCHANGED => place(hwnd),
                    // El aviso de Windows no siempre llega: solo sirve para volver a mirar.
                    ABN_FULLSCREENAPP => {
                        with(|b| b.check_fullscreen(hwnd));
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TIMER => {
                // Windows ha puesto o quitado su barra en otra pantalla. Con un juego delante, espera.
                if wp.0 == TIMER_TITLE && with(|b| !b.hidden) == Some(true) {
                    dock::sync(instance());
                }
                with(|b| match wp.0 {
                    TIMER_CLOCK => {
                        SetTimer(Some(hwnd), TIMER_CLOCK, status::ms_to_next_minute_now(), None);
                        b.refresh(hwnd, false);
                    }
                    // En pantalla completa solo se mira si sigue: ni título, ni audio, ni red, ni CPU.
                    TIMER_TITLE => {
                        b.check_fullscreen(hwnd);
                        if !b.hidden {
                            taskbar::keep_hidden();
                            a11y::remember();
                            b.title(hwnd, false);
                        }
                    }
                    _ if !b.hidden => b.refresh(hwnd, false),
                    _ => {}
                });
                LRESULT(0)
            }
            WM_AUTOSTART => {
                // Se apagó el ajuste en la app (o «Restaurar todo»): cerrar.
                if !autostart_enabled() {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_SHELLKEY => {
                dock::sync(instance());
                with(|b| dock::set_hidden(&b.covered));
                LRESULT(0)
            }
            WM_DESKTOP => {
                dock::desktop_changed();
                LRESULT(0)
            }
            WM_REFRESH => {
                with(|b| b.refresh(hwnd, true));
                LRESULT(0)
            }
            WM_RESTART => {
                log::info("reiniciar HUD");
                RESTART.store(true, Ordering::SeqCst);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                // Transparencia de Windows activada o desactivada.
                with(|b| {
                    b.alpha = surface_alpha(transparency_enabled());
                    b.paint(hwnd);
                });
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                with(|b| {
                    let s = b.scale();
                    let h = bar::hit(&b.layout, x / s, y / s);
                    if h != b.hover {
                        b.hover = h;
                        b.paint(hwnd);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with(|b| {
                    if b.hover.take().is_some() {
                        b.paint(hwnd);
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
                let found = with(|b| {
                    let s = b.scale();
                    b.back = None;
                    bar::hit(&b.layout, x / s, y / s).map(|i| (i, b.anchors()))
                });
                if let Some((item, anchors)) = found.flatten() {
                    act(item, anchors, false);
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = AppendMenuW(menu, MF_STRING, MENU_CLOSE, w!("Cerrar barra"));
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = SetForegroundWindow(hwnd);
                    let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, None, hwnd, None);
                    let _ = DestroyMenu(menu);
                }
                LRESULT(0)
            }
            WM_COMMAND if wp.0 & 0xFFFF == MENU_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_ACTIVATE | WM_WINDOWPOSCHANGED => {
                if msg == WM_ACTIVATE && wp.0 & 0xFFFF == WA_INACTIVE as usize {
                    with(|b| {
                        if b.focus.take().is_some() {
                            b.paint(hwnd);
                        }
                    });
                }
                if appbar::BAR.state() == State::Reserved {
                    let m = if msg == WM_ACTIVATE { ABM_ACTIVATE } else { ABM_WINDOWPOSCHANGED };
                    SHAppBarMessage(m, &mut appbar::BAR.data(hwnd));
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                place(hwnd);
                dock::sync(instance());
                LRESULT(0)
            }
            WM_CLOSE => {
                appbar::release();
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            // Cierre de sesión o apagado: puede que no llegue WM_DESTROY.
            WM_ENDSESSION if wp.0 != 0 => {
                appbar::release();
                taskbar::restore();
                log::info("fin de sesión");
                LRESULT(0)
            }
            WM_DESTROY => {
                a11y::gone(hwnd);
                dock::close();
                appbar::release();
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if msg != 0 && msg == TASKBAR_CREATED.get() => {
                // El Explorador se reinició: hay que volver a pedir la franja.
                appbar::BAR.reregister(hwnd);
                place(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Caída nativa (p. ej. una violación de acceso en un controlador): ahí no hay pánico de Rust ni
/// `Drop`. Se devuelve la barra y Windows sigue con su tratamiento normal del fallo.
/// shortcut: no cubre `TerminateProcess` ni `__fastfail`; si llegan casos reales, un proceso vigía.
unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    taskbar::restore();
    appbar::release();
    // SAFETY: Windows da un puntero válido mientras dura el filtro; si fuera nulo, no se lee.
    let code = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) }.map_or(0, |r| r.ExceptionCode.0);
    log::error(&format!("caída nativa 0x{code:08X}: barra de Windows devuelta"));
    0 // EXCEPTION_CONTINUE_SEARCH
}

fn main() -> Result<()> {
    // Antes que nada: esta copia solo avisa y no debe tocar la barra de Windows ni en un pánico.
    if std::env::args().any(|a| a == KEYBOARD_ARG) && wake() {
        return Ok(());
    }
    // Con `panic = "abort"` no llega WM_DESTROY: el gancho devuelve las franjas y la barra de Windows
    // antes de abortar.
    std::panic::set_hook(Box::new(|info| {
        log::error(&format!("pánico: {info}")); // `info` lleva archivo y línea
        appbar::release();
        taskbar::restore();
    }));
    // SAFETY: `on_crash` tiene la firma que pide Windows y dura todo el programa.
    unsafe { SetUnhandledExceptionFilter(Some(on_crash)) };
    log::info(&format!("arranca (inicio de sesión: {})", autostart_enabled()));
    let r = run();
    match &r {
        Ok(()) => log::info("cerrada"),
        Err(e) => log::hr("el shell termina con error", e),
    }
    r
}

/// Devuelve las franjas y la barra de Windows al salir de `run` por cualquier camino.
struct Release;
impl Drop for Release {
    fn drop(&mut self) {
        appbar::release();
        taskbar::restore();
    }
}

fn instance() -> HINSTANCE {
    // SAFETY: sin nombre: el módulo del propio programa.
    unsafe { GetModuleHandleW(None) }.unwrap_or_default().into()
}

fn run() -> Result<()> {
    // SAFETY: todo ocurre en el hilo principal: COM, las ventanas y sus mensajes. `class`, `msg` y `key` viven
    // durante las llamadas, los textos son `w!`, y `mutex` y `key` se cierran una sola vez.
    unsafe {
        // Antes de crear cualquier ventana: coordenadas y DPI reales en cada monitor.
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            log::last("SetProcessDpiAwarenessContext");
        }
        let mutex = CreateMutexW(None, true, w!(r"Local\KaelOS.Shell.Bar"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            log::info("ya había otra barra en marcha");
            return Ok(());
        }
        taskbar::cleanup();
        let _ = log::check("CoInitializeEx", CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok());

        let inst = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("KaelOS.Shell.Bar"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            log::last("RegisterClassW");
        }
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(ex, class.lpszClassName, w!("KaelOS"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None)?;
        BAR_HWND.set(hwnd.0 as isize);
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        PANEL_HWND.set(log::check("crear panel", panel::create(inst, hwnd))?.0 as isize);
        CALENDAR_HWND.set(log::check("crear calendario", calendar::create(inst))?.0 as isize);

        let mut sampler = Sampler::new();
        let status = sampler.read();
        let bar = Bar {
            painter: log::check("Direct2D/DirectWrite", Painter::new())?,
            sampler,
            layout: bar::layout(0.0, &status, 0.0),
            status,
            title: String::new(),
            title_w: 0.0,
            hover: None,
            focus: None,
            back: None,
            alpha: surface_alpha(transparency_enabled()),
            origin: POINT::default(),
            px: (0, 0),
            dpi: 96,
            hidden: false,
            covered: Vec::new(),
        };
        BAR.with(|b| *b.borrow_mut() = Some(bar));

        let _release = Release; // también si `run` termina con error tras registrar la franja
        appbar::BAR.register(hwnd);
        place(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        start_timers(hwnd);
        if autostart_enabled() {
            watch(hwnd, RUN_KEY, WM_AUTOSTART);
        }
        // La clave tiene que existir para vigilarla: en un equipo nuevo aún no hay ningún valor.
        let mut key = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, taskbar::KEY, &mut key).is_ok() {
            let _ = RegCloseKey(key);
            watch(hwnd, taskbar::KEY, WM_SHELLKEY);
        }
        // Aquí y no en el dock: se abre y se cierra, y cada vez dejaría un hilo esperando.
        watch(hwnd, dock::DESKTOPS_KEY, WM_DESKTOP);
        dock::sync(inst);
        // Un juego abierto antes que el shell: no llega ningún aviso, se mira ya.
        with(|b| {
            b.check_fullscreen(hwnd);
            b.title(hwnd, true);
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            // Un mensaje lento congela la barra y los paneles: se anota.
            let t = std::time::Instant::now();
            DispatchMessageW(&msg);
            let ms = t.elapsed().as_millis();
            // El menú «Cerrar barra» es modal (espera al usuario): no cuenta.
            if ms > 200 && msg.message != WM_RBUTTONUP {
                let mut class = [0u16; 40];
                let n = GetClassNameW(msg.hwnd, &mut class) as usize;
                log::warn(&format!("hilo de la interfaz bloqueado {ms} ms (mensaje 0x{:X}, {})", msg.message, String::from_utf16_lossy(&class[..n])));
            }
        }
        BAR.with(|b| *b.borrow_mut() = None);
        panel::shutdown();
        calendar::shutdown();
        popup::shutdown();
        drop(_release);
        // «Reiniciar HUD»: la franja ya está libre; se suelta el mutex antes de lanzar la copia nueva.
        let _ = CloseHandle(mutex);
        if RESTART.load(Ordering::SeqCst) {
            match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn()) {
                Ok(_) => log::info("HUD relanzado"),
                Err(e) => log::error(&format!("no se pudo relanzar el HUD: {e}")),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Se ejecuta en un proceso aparte, que es el que se rompe, con su propio registro.
    #[test]
    fn una_caida_nativa_devuelve_la_barra() {
        if std::env::var_os("KAEL_TEST_CRASH").is_some() {
            // SAFETY: el fallo de acceso es a propósito: es lo que se prueba, y en un proceso aparte.
            unsafe {
                SetUnhandledExceptionFilter(Some(on_crash));
                (16 as *mut u8).write_volatile(1);
            }
        }
        let dir = std::env::temp_dir().join(format!("kael_shell_caida_{}", std::process::id()));
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::una_caida_nativa_devuelve_la_barra"])
            .env("KAEL_TEST_CRASH", "1")
            .env("LOCALAPPDATA", &dir)
            .output()
            .unwrap();
        let log = std::fs::read_to_string(dir.join(r"KaelOS\shell.log")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(out.status.code().map(|c| c as u32), Some(0xC000_0005));
        assert!(log.contains("caída nativa 0xC0000005"), "{log}");
    }

    /// La app borra la clave al deshacer un ajuste si se queda vacía: encenderlo otra vez también tiene que verse.
    #[test]
    fn se_sigue_vigilando_una_clave_borrada_y_creada_de_nuevo() {
        use std::time::Duration;
        use windows::Win32::System::Registry::{RegDeleteKeyW, RegSetKeyValueW, REG_DWORD};
        let key = windows::core::HSTRING::from(format!(r"Software\KaelOSTest\watch_{}", std::process::id()));
        // SAFETY: se escriben los 4 bytes de `v`, vivo durante la llamada; `key` acaba en 0.
        let set = |v: u32| unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, w!("Dock"), REG_DWORD.0, Some(&v as *const u32 as _), 4) };
        assert!(set(1).is_ok());
        let (tx, rx) = std::sync::mpsc::channel();
        let k = key.clone();
        std::thread::spawn(move || watch_key(windows::core::PCWSTR(k.as_ptr()), || tx.send(()).is_ok()));
        // Hasta que el hilo está escuchando, un cambio puede perderse: se repite.
        assert!((2..40).any(|v| set(v).is_ok() && rx.recv_timeout(Duration::from_millis(100)).is_ok()), "no llega ningún aviso");
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}
        // SAFETY: `key` acaba en 0 y vive durante la llamada.
        assert!(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &key) }.is_ok());
        assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok(), "el borrado también avisa");
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {}
        assert!(set(1).is_ok());
        let seen = rx.recv_timeout(Duration::from_secs(3)).is_ok();
        drop(rx);
        // SAFETY: `key` acaba en 0 y vive durante la llamada.
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &key) };
        assert!(seen, "encender el ajuste de nuevo no se ve");
    }
}
