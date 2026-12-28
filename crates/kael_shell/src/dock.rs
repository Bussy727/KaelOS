//! Dock inferior: la barra de tareas de KaelOS. A la izquierda las apps ancladas (Vivaldi,
//! Spotifast, Yapfast y rustyfiles), luego un separador y el resto de apps abiertas, agrupadas por
//! ejecutable. Es otra AppBar documentada (borde inferior), así que las ventanas maximizadas no
//! quedan debajo. Se enciende y se apaga en vivo con el ajuste `ui.shell.dock`; mientras está
//! abierto, `taskbar.rs` oculta la barra de Windows, y al cerrarse la devuelve.
//!
//! Hay uno en la pantalla principal y, si Windows está puesto para enseñar su barra en todas, uno
//! por pantalla. Todos muestran las mismas apps y ventanas, como la barra de Windows de serie.
//!
//! Las ventanas se descubren con `EnumWindows` y las reglas de la barra de Windows, y se vuelven a
//! leer solo cuando el Explorador avisa (`RegisterShellHookWindow`, un mensaje: no es un gancho) o
//! cambia el escritorio virtual. El ejecutable de cada ventana sale de una instantánea ToolHelp: el
//! dock **no abre ningún proceso** (tampoco el de un juego).
//!
//! A las ventanas ajenas solo se les envían las órdenes de su propio menú de sistema
//! (`SC_MINIMIZE`, `SC_RESTORE`, `SC_CLOSE`). Windows las deja pasar hacia una ventana de
//! administrador; `ShowWindow` y `WM_CLOSE` los bloquea (UIPI).

use crate::a11y::{self, Do, Part, Parts, Role};
use crate::appbar::{self, State, WM_APPBAR};
use crate::canvas::{rgb, surface_alpha, transparency_enabled, with_alpha, Color, Painter, Rect, BORDER, PILL, TILE, VIOLET};
use crate::popup::{self, Item, WM_POPUP_PICK};
use crate::fullscreen::{cloaked, Covered};
use crate::{log, osinfo, taskbar, WM_MOUSELEAVE};
use std::cell::RefCell;
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{w, Interface, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Accessibility::UIA_ToolBarControlTypeId;
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHAppBarMessage, SHGetFileInfoW, SHGetImageList, ShellExecuteW, ShellLink, ABM_ACTIVATE, ABM_WINDOWPOSCHANGED,
    ABN_POSCHANGED, SHFILEINFOW, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("KaelOS.Shell.Dock");
const DOCK_H: f32 = 60.0;
const PILL_H: f32 = 52.0;
const SLOT: f32 = 48.0;
const MIN_SLOT: f32 = 30.0;
const ICON: f32 = 32.0;
const PAD: f32 = 6.0;
/// Hueco del separador entre ancladas y abiertas.
const GAP: f32 = 13.0;
const MARGIN: f32 = 16.0;
/// Accesos del menú Inicio, por el principio del nombre (`Spotifast*`, como `Set-Layout.ps1`).
const APPS: [&str; 4] = ["vivaldi", "spotifast", "yapfast", "rustyfiles"];
/// Apps con icono propio que no se anclan: (ejecutable, clave del `.ico`).
const ICONS: [(&str, &str); 8] = [
    ("explorer.exe", "explorer"),
    ("everything.exe", "everything"),
    ("bcuninstaller.exe", "bcuninstaller"),
    ("snapt.exe", "snapt"),
    ("7zfm.exe", "7zip"),
    ("jpegview.exe", "jpegview"),
    ("notepad3.exe", "notepad3"),
    ("mpc-hc64.exe", "mpc-hc"),
];
/// Una ventana pide atención (`FlashWindow`).
const FLASH: Color = rgb(0xF59E0B, 0.30);
/// Cambia con el escritorio virtual; la vigila `main.rs`.
pub const DESKTOPS_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops");
const TIMER_REFRESH: usize = 1;
const TIMER_TIP: usize = 2;
/// Menú: 1 nueva ventana, 2 minimizar, 3 restaurar, 4 cerrar, 5 como administrador; `PICK + i`: la ventana i.
const PICK: u32 = 100;
/// Avisos de `RegisterShellHookWindow` que el crate no declara (`HSHELL_HIGHBIT` | …).
const HSHELL_FLASH: u32 = 0x8006;
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;

/// Píldora centrada, un hueco por grupo y la x del separador. Si no caben, los huecos encogen
/// hasta `MIN_SLOT` y los que siguen sin caber se quedan fuera (los últimos abiertos).
pub fn layout(w: f32, pinned: usize, open: usize) -> (Rect, Vec<Rect>, Option<f32>) {
    let n = pinned + open;
    let gap = if pinned > 0 && open > 0 { GAP } else { 0.0 };
    let room = w - 2.0 * MARGIN - 2.0 * PAD - gap;
    let slot = (room / n.max(1) as f32).clamp(MIN_SLOT, SLOT);
    let shown = n.min((room / slot).floor().max(0.0) as usize);
    let pw = shown as f32 * slot + 2.0 * PAD + if shown > pinned { gap } else { 0.0 };
    let (l, t) = ((w - pw) / 2.0, (DOCK_H - PILL_H) / 2.0);
    let x = |i: usize| l + PAD + i as f32 * slot + if i >= pinned { gap } else { 0.0 };
    let slots = (0..shown).map(|i| Rect::new(x(i), t + (PILL_H - SLOT) / 2.0, slot, SLOT)).collect();
    let sep = (gap > 0.0 && shown > pinned).then(|| x(pinned) - gap / 2.0);
    (Rect::new(l, t, pw, PILL_H), slots, sep)
}

fn icon_rect(slot: Rect) -> Rect {
    let side = (slot.r - slot.l - 16.0).min(ICON);
    let (x, y) = slot.center();
    Rect::new(x - side / 2.0, y - 2.0 - side / 2.0, side, side)
}

/// Lo que la barra de Windows mira de una ventana para decidir si sale.
#[derive(Default)]
pub struct Win {
    pub visible: bool,
    pub cloaked: bool,
    pub tool: bool,
    pub appwindow: bool,
    pub owned: bool,
    pub titled: bool,
    pub own: bool,
    pub class: String,
}

/// Reglas de la barra de Windows: visible, no oculta por DWM (otro escritorio virtual, app
/// suspendida), con título y, o con `WS_EX_APPWINDOW`, o ni de herramientas ni con dueño.
pub fn shows(w: &Win) -> bool {
    w.visible
        && !w.cloaked
        && w.titled
        && !w.own
        && (w.appwindow || (!w.tool && !w.owned))
        && !matches!(w.class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW")
}

/// Un hueco del dock: una app anclada (con o sin ventanas) o un ejecutable abierto.
#[derive(Debug, PartialEq)]
pub struct Group {
    pub exe: String,
    pub pinned: Option<usize>,
    pub wins: Vec<isize>,
}

/// Agrupa las ventanas por ejecutable: primero las ancladas en su orden (sin repetir su
/// ejecutable más adelante), luego el resto en el orden en que aparecieron (`order` lo recuerda
/// entre llamadas, para que los huecos no bailen con el orden Z).
pub fn group(pinned: &[String], order: &mut Vec<String>, wins: &[(isize, String)]) -> Vec<Group> {
    let of = |exe: &str| wins.iter().filter(|(_, e)| e == exe).map(|(h, _)| *h).collect::<Vec<_>>();
    let mut out: Vec<Group> = pinned.iter().enumerate().map(|(i, e)| Group { exe: e.clone(), pinned: Some(i), wins: of(e) }).collect();
    order.retain(|e| wins.iter().any(|(_, x)| x == e));
    for (_, e) in wins {
        if !pinned.contains(e) && !order.contains(e) {
            order.push(e.clone());
        }
    }
    out.extend(order.iter().map(|e| Group { exe: e.clone(), pinned: None, wins: of(e) }));
    out
}

/// Lo que dice Narrador de un hueco: lo mismo que cuentan los puntos y el fondo ámbar.
fn describe(name: &str, titles: &[String], flash: bool) -> String {
    let open = match titles {
        [] => "cerrada".into(),
        [t] => format!("abierta: {t}"),
        t => format!("{} ventanas abiertas", t.len()),
    };
    format!("{name}, {open}{}", if flash { ", pide atención" } else { "" })
}

/// El acceso de una app: el nombre exacto o, si no, el más corto que empiece por él.
pub fn pick<'a>(links: &'a [(String, PathBuf)], name: &str) -> Option<&'a Path> {
    links.iter().filter(|(s, _)| s.starts_with(name)).min_by_key(|(s, _)| s.len()).map(|(_, p)| p.as_path())
}

fn walk(dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
            if let Some(stem) = p.file_stem() {
                out.push((stem.to_string_lossy().to_lowercase(), p));
            }
        }
    }
}

fn links() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for var in ["ProgramData", "APPDATA"] {
        if let Some(root) = std::env::var_os(var) {
            walk(&Path::new(&root).join(r"Microsoft\Windows\Start Menu\Programs"), &mut out);
        }
    }
    out
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Icono de 48 px que el Explorador muestra para ese acceso.
fn icon(link: &[u16]) -> Option<HICON> {
    // SAFETY: `link` acaba en 0 (`wide`) e `info` va con su tamaño. El icono que da `GetIcon` es nuestro.
    unsafe {
        let mut info = SHFILEINFOW::default();
        let size = size_of::<SHFILEINFOW>() as u32;
        if SHGetFileInfoW(PCWSTR(link.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), size, SHGFI_SYSICONINDEX) == 0 {
            return None;
        }
        let list: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
        list.GetIcon(info.iIcon, ILD_TRANSPARENT.0).ok()
    }
}

/// Icono propio de una app abierta que no está anclada, por su ejecutable en minúsculas.
fn exe_key(exe: &str) -> Option<&'static str> {
    ICONS.iter().find(|i| i.0 == exe).map(|i| i.1)
}

/// Icono propio de KaelOS al tamaño exacto en píxeles (el `.ico` trae de 16 a 256 px y Windows
/// elige el más cercano). Están en `icons\` junto al ejecutable; el Playbook los copia ahí.
fn custom_icon(key: &str, px: i32) -> Option<HICON> {
    let path = std::env::current_exe().ok()?.parent()?.join("icons").join(format!("{key}.ico"));
    // SAFETY: la ruta acaba en 0 y vive hasta el final de la instrucción. Sin `LR_SHARED`, el icono es nuestro.
    let h = unsafe { LoadImageW(None, PCWSTR(wide(&path).as_ptr()), IMAGE_ICON, px, px, LR_LOADFROMFILE) }.ok()?;
    Some(HICON(h.0))
}

/// Ejecutable al que apunta un acceso `.lnk`, en minúsculas (`vivaldi.exe`).
fn link_exe(link: &[u16]) -> Option<String> {
    // SAFETY: `link` acaba en 0 (`wide`) y `buf` va con su tamaño; el puntero nulo es un dato opcional.
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        sl.cast::<IPersistFile>().ok()?.Load(PCWSTR(link.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 260];
        sl.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let path = String::from_utf16_lossy(&buf[..len]);
        Path::new(&path).file_name().map(|f| f.to_string_lossy().to_lowercase())
    }
}

/// Nombre del ejecutable de cada proceso (instantánea ToolHelp: no abre ningún proceso).
fn process_names() -> HashMap<u32, String> {
    let mut out = HashMap::new();
    // SAFETY: `e` lleva su `dwSize` y vive durante las llamadas; `snap` se cierra una sola vez.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.insert(e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase());
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

unsafe extern "system" fn collect(h: HWND, lp: LPARAM) -> BOOL {
    // SAFETY: `lp` es el `Vec` de `taskbar_windows`, vivo y sin otro uso mientras dura la enumeración.
    unsafe { (*(lp.0 as *mut Vec<HWND>)).push(h) };
    true.into()
}

/// Las ventanas que saldrían en la barra de Windows, con su ejecutable.
fn taskbar_windows() -> Vec<(isize, String)> {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `collect` solo usa `all` durante esta llamada, que no vuelve hasta terminar.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
    }
    let names = process_names();
    let me = std::process::id();
    all.into_iter()
        // SAFETY: `class` y `pid` viven durante las llamadas. Si `h` se cierra entre medias, fallan.
        .filter_map(|h| unsafe {
            let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
            let mut class = [0u16; 64];
            let n = GetClassNameW(h, &mut class) as usize;
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let win = Win {
                visible: IsWindowVisible(h).as_bool(),
                cloaked: cloaked(h),
                tool: ex.contains(WS_EX_TOOLWINDOW),
                appwindow: ex.contains(WS_EX_APPWINDOW),
                owned: GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()),
                titled: GetWindowTextLengthW(h) > 0,
                own: pid == me,
                class: String::from_utf16_lossy(&class[..n]),
            };
            shows(&win).then(|| (h.0 as isize, names.get(&pid).cloned().unwrap_or_default()))
        })
        .collect()
}

/// Icono de la ventana (el de la clase o el que da `WM_GETICON`), copiado para que siga siendo
/// válido cuando se cierre. Mensaje con tiempo máximo: una ventana colgada no bloquea el dock.
fn window_icon(h: HWND) -> Option<HICON> {
    // SAFETY: `r` vive durante la llamada, que no vuelve hasta tener respuesta o agotar el tiempo. El icono es de
    // otro programa y puede desaparecer: solo se copia, y `CopyIcon` falla si ya no vale.
    unsafe {
        let mut raw = GetClassLongPtrW(h, GCLP_HICON);
        for size in [ICON_BIG, ICON_SMALL2] {
            if raw == 0 {
                let mut r = 0usize;
                SendMessageTimeoutW(h, WM_GETICON, WPARAM(size as usize), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 100, Some(&mut r));
                raw = r;
            }
        }
        if raw == 0 {
            raw = GetClassLongPtrW(h, GCLP_HICONSM);
        }
        (raw != 0).then(|| CopyIcon(HICON(raw as _)).ok()).flatten()
    }
}

fn title(h: isize) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: `buf` va con su tamaño y vive durante la llamada.
    let n = unsafe { GetWindowTextW(HWND(h as _), &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

// --- Ventana ---

struct Pin {
    name: String,
    key: &'static str,
    link: Vec<u16>,
    exe: String,
    icon: Option<HICON>,
}

enum Act {
    Nothing,
    Open(Vec<u16>),
    Focus(isize),
    Minimize(isize),
    Menu(Vec<Item>, POINT, u32),
}

struct Dock {
    hwnd: HWND,
    /// Su pantalla (`HMONITOR`).
    mon: isize,
    painter: Painter,
    pins: Vec<Pin>,
    order: Vec<String>,
    groups: Vec<Group>,
    /// Iconos de las apps abiertas no ancladas, por ejecutable (copias propias).
    icons: HashMap<String, Option<HICON>>,
    fallback: HICON,
    flashing: Vec<isize>,
    slots: Vec<Rect>,
    pill_t: f32,
    origin: POINT,
    px: (i32, i32),
    dpi: u32,
    icon_dpi: u32,
    hidden: bool,
    hover: Option<usize>,
    /// Foco del teclado; `None` mientras lo tiene otra ventana.
    focus: Option<usize>,
    /// Hueco cuyo menú se abrió con el teclado, para volver a él.
    back: Option<usize>,
    /// Acceso y ventanas del grupo del menú abierto.
    menu: (Option<Vec<u16>>, Vec<isize>),
    taskbar_created: u32,
    shellhook: u32,
    alpha: f32,
}

fn destroy(i: HICON) {
    // SAFETY: solo llegan iconos nuestros (`icon`, `custom_icon` y `window_icon`), sacados antes de donde estaban:
    // no se destruyen dos veces. El de reserva es de Windows y no pasa por aquí.
    unsafe {
        let _ = DestroyIcon(i);
    }
}

fn inset(r: Rect, by: f32) -> Rect {
    Rect::new(r.l + by, r.t + by, r.r - r.l - 2.0 * by, r.b - r.t - 2.0 * by)
}

/// Orden del menú de sistema de una ventana. Es un mensaje: una ventana colgada no bloquea el dock.
fn command(h: isize, sc: u32) {
    // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
    let r = unsafe { PostMessageW(Some(HWND(h as _)), WM_SYSCOMMAND, WPARAM(sc as usize), LPARAM(0)) };
    let _ = log::check("orden a una ventana", r);
}

fn focus(h: isize) {
    // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
    unsafe {
        if IsIconic(HWND(h as _)).as_bool() {
            command(h, SC_RESTORE); // la restaura y la trae delante
        } else {
            let _ = SetForegroundWindow(HWND(h as _));
        }
    }
}

fn open(link: &[u16]) {
    // SAFETY: `link` acaba en 0 (`wide`) y vive durante la llamada.
    unsafe { ShellExecuteW(None, w!("open"), PCWSTR(link.as_ptr()), None, None, SW_SHOWNORMAL) };
}

impl Dock {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn free_icons(&mut self) {
        self.pins.iter_mut().filter_map(|p| p.icon.take()).for_each(destroy);
        self.icons.drain().filter_map(|(_, i)| i).for_each(destroy);
    }

    /// Agrupa las ventanas abiertas y carga los iconos que falten.
    fn refresh(&mut self, wins: &[(isize, String)]) {
        let px = (ICON * self.scale()).round() as i32;
        if self.icon_dpi != self.dpi {
            self.free_icons();
            self.icon_dpi = self.dpi;
            for p in &mut self.pins {
                p.icon = custom_icon(p.key, px).or_else(|| icon(&p.link));
            }
        }
        let pinned: Vec<String> = self.pins.iter().map(|p| p.exe.clone()).collect();
        let focused = self.focus.and_then(|i| self.groups.get(i)).map(|g| g.exe.clone());
        self.groups = group(&pinned, &mut self.order, wins);
        // El foco sigue a su app aunque otra se abra o se cierre.
        self.focus = focused.and_then(|e| self.groups.iter().position(|g| g.exe == e));
        let gone: Vec<String> = self.icons.keys().filter(|k| !self.order.contains(k)).cloned().collect();
        for k in gone {
            self.icons.remove(&k).flatten().into_iter().for_each(destroy);
        }
        for g in self.groups.iter().filter(|g| g.pinned.is_none()) {
            if !self.icons.contains_key(&g.exe) {
                let custom = exe_key(&g.exe).and_then(|k| custom_icon(k, px));
                self.icons.insert(g.exe.clone(), custom.or_else(|| window_icon(HWND(g.wins[0] as _))));
            }
        }
        self.flashing.retain(|h| wins.iter().any(|(w, _)| w == h));
    }

    fn icon_of(&self, g: &Group) -> HICON {
        match g.pinned {
            Some(i) => self.pins[i].icon,
            None => self.icons.get(&g.exe).copied().flatten(),
        }
        .unwrap_or(self.fallback)
    }

    fn name(&self, g: &Group) -> String {
        match g.pinned {
            Some(i) => self.pins[i].name.clone(),
            None => g.exe.trim_end_matches(".exe").to_string(),
        }
    }

    fn paint(&mut self) {
        if self.px.0 == 0 || self.hidden {
            return;
        }
        let pinned = self.pins.len();
        let (pill, slots, sep) = layout(self.px.0 as f32 / self.scale(), pinned, self.groups.len().saturating_sub(pinned));
        // SAFETY: sin parámetros.
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        let icons: Vec<_> = slots.iter().zip(&self.groups).map(|(&r, g)| (icon_rect(r), self.icon_of(g))).collect();
        let marks: Vec<_> = slots
            .iter()
            .zip(&self.groups)
            .map(|(&r, g)| (r, g.wins.len(), g.wins.contains(&fg), g.wins.iter().any(|h| self.flashing.contains(h))))
            .collect();
        let [hover, focus] = [self.hover, self.focus].map(|h| h.and_then(|i| slots.get(i).copied()));
        (self.slots, self.pill_t) = (slots, pill.t);
        let fill = with_alpha(PILL, self.alpha);
        let draw = |cx: &crate::canvas::Canvas| {
            cx.round(pill, 14.0, fill, Some(BORDER));
            if let Some(x) = sep {
                cx.line((x, pill.t + 12.0), (x, pill.b - 12.0), BORDER, 1.0);
            }
            if let Some(r) = hover {
                cx.round(inset(r, 2.0), 10.0, TILE, None);
            }
            if let Some(r) = focus {
                cx.ring(inset(r, 2.0), 10.0);
            }
            for &(r, n, active, flash) in &marks {
                if flash {
                    cx.round(inset(r, 2.0), 10.0, FLASH, None);
                }
                if n > 0 {
                    // Activa: raya larga; varias ventanas: un segundo punto.
                    let main = if active { 16.0 } else { 6.0 };
                    let total = main + if n > 1 { 7.0 } else { 0.0 };
                    let (l, y) = (r.center().0 - total / 2.0, r.b - 5.0);
                    cx.round(Rect::new(l, y, main, 3.0), 1.5, VIOLET, None);
                    if n > 1 {
                        cx.round(Rect::new(l + main + 3.0, y, 4.0, 3.0), 1.5, VIOLET, None);
                    }
                }
            }
        };
        let _ = self.painter.paint_icons(self.hwnd, self.origin, self.px, self.dpi as f32, draw, &icons);
    }

    fn hit(&self, lp: LPARAM) -> Option<usize> {
        let s = self.scale();
        let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32 / s, ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / s);
        self.slots.iter().position(|r| r.contains(x, y))
    }

    /// Centro del borde superior del hueco `i`, en píxeles de pantalla (para las ventanas emergentes).
    fn anchor(&self, i: usize) -> POINT {
        let s = self.scale();
        POINT { x: self.origin.x + (self.slots[i].center().0 * s) as i32, y: self.origin.y + (self.pill_t * s) as i32 }
    }

    fn link_of(&self, g: &Group) -> Option<Vec<u16>> {
        g.pinned.map(|i| self.pins[i].link.clone())
    }

    /// Lo que se alcanza con el teclado y lee Narrador: una app por hueco y qué tiene abierto.
    fn parts(&self) -> Parts<usize> {
        let part = |(i, (&r, g)): (usize, (&Rect, &Group))| {
            let titles: Vec<String> = g.wins.iter().map(|&h| title(h)).collect();
            let flash = g.wins.iter().any(|h| self.flashing.contains(h));
            (Some(i), Part::new(r, Role::Button, describe(&self.name(g), &titles, flash)))
        };
        self.slots.iter().zip(&self.groups).enumerate().map(part).collect()
    }

    fn click(&mut self, msg: u32, i: usize) -> Act {
        let Some(g) = self.groups.get(i) else { return Act::Nothing };
        // SAFETY: sin parámetros.
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        let link = self.link_of(g);
        let wins = g.wins.clone();
        match msg {
            WM_LBUTTONUP => match wins.as_slice() {
                [] => link.map_or(Act::Nothing, Act::Open),
                // SAFETY: sin punteros.
                [h] if *h == fg && !unsafe { IsIconic(HWND(*h as _)) }.as_bool() => Act::Minimize(*h),
                [h] => Act::Focus(*h),
                _ => {
                    let items = wins.iter().enumerate().map(|(k, &h)| Item { text: title(h), id: PICK + k as u32 }).collect();
                    self.menu = (link, wins);
                    Act::Menu(items, self.anchor(i), self.dpi)
                }
            },
            WM_MBUTTONUP => link.map_or(Act::Nothing, Act::Open),
            _ => {
                let mut items = vec![Item { text: self.name(g), id: 0 }];
                if link.is_some() {
                    items.push(Item { text: "Nueva ventana".into(), id: 1 });
                    items.push(Item { text: "Ejecutar como administrador".into(), id: 5 });
                }
                if !wins.is_empty() {
                    // SAFETY: sin punteros.
                    let all_min = wins.iter().all(|&h| unsafe { IsIconic(HWND(h as _)) }.as_bool());
                    items.push(if all_min { Item { text: "Restaurar".into(), id: 3 } } else { Item { text: "Minimizar".into(), id: 2 } });
                    let close = if wins.len() == 1 { "Cerrar ventana".into() } else { format!("Cerrar {} ventanas", wins.len()) };
                    items.push(Item { text: close, id: 4 });
                }
                self.menu = (link, wins);
                Act::Menu(items, self.anchor(i), self.dpi)
            }
        }
    }

    fn tip(&self) -> Option<(String, POINT)> {
        let i = self.focus.or(self.hover)?;
        let g = self.groups.get(i)?;
        // SAFETY: sin parámetros.
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        let h = g.wins.iter().find(|&&h| h == fg).or(g.wins.first());
        let text = h.map(|&h| title(h)).filter(|t| !t.is_empty()).unwrap_or_else(|| self.name(g));
        Some((text, self.anchor(i)))
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        self.free_icons();
    }
}

thread_local! {
    /// Uno por pantalla, en el orden de `appbar::screens`.
    static DOCKS: RefCell<Vec<Dock>> = const { RefCell::new(Vec::new()) };
}

fn docks<R>(f: impl FnOnce(&mut Vec<Dock>) -> R) -> Option<R> {
    DOCKS.with(|d| d.try_borrow_mut().ok().map(|mut v| f(&mut v)))
}

fn with<R>(hwnd: HWND, f: impl FnOnce(&mut Dock) -> R) -> Option<R> {
    docks(|v| v.iter_mut().find(|d| d.hwnd == hwnd).map(f)).flatten()
}

/// El de la pantalla principal.
fn first() -> Option<HWND> {
    docks(|v| v.first().map(|d| d.hwnd)).flatten()
}

fn place(hwnd: HWND) {
    let i = docks(|v| v.iter().position(|d| d.hwnd == hwnd)).flatten();
    // Sin pantalla para él (la han quitado), lo cierra `sync`.
    let Some(mon) = i.and_then(|i| appbar::screens().get(i).copied()) else { return };
    let Some((origin, px, dpi)) = appbar::dock(hwnd).and_then(|s| s.place(hwnd, DOCK_H, mon)) else { return };
    with(hwnd, |d| (d.origin, d.px, d.dpi, d.mon) = (origin, px, dpi, mon.0 as isize));
    // Un cambio de pantalla trae decenas de avisos seguidos: se pinta una vez, al final.
    schedule();
}

/// Vuelve a leer las ventanas abiertas, una vez para todos los docks, y los pinta.
fn refresh() {
    if docks(|v| v.iter().all(|d| d.hidden)).unwrap_or(true) {
        return;
    }
    taskbar::keep_hidden();
    let wins = taskbar_windows();
    docks(|v| {
        for d in v {
            d.refresh(&wins);
            d.paint();
        }
    });
}

/// Junta varios avisos seguidos del Explorador, y los de todos los docks, en una sola lectura.
fn schedule() {
    if let Some(h) = first() {
        // SAFETY: sin función propia: el aviso llega como `WM_TIMER`.
        unsafe { SetTimer(Some(h), TIMER_REFRESH, 60, None) };
    }
}

fn view(hwnd: HWND) -> Option<a11y::View> {
    with(hwnd, |d| a11y::View::new("Dock de KaelOS", UIA_ToolBarControlTypeId, d.origin, d.scale(), d.parts(), d.focus))
}

/// Lleva el teclado al dock de la pantalla principal. `false` si no está a la vista o está vacío.
/// shortcut: a los de otras pantallas no se llega con el teclado; todos enseñan las mismas ventanas.
pub fn enter() -> bool {
    let ready = docks(|v| v.first().filter(|d| !d.hidden && !d.slots.is_empty()).map(|d| d.hwnd)).flatten();
    ready.is_some_and(|h| focus_on(h, 0))
}

fn focus_on(hwnd: HWND, i: usize) -> bool {
    if !a11y::take(hwnd) {
        return false;
    }
    let tip = with(hwnd, |d| {
        d.focus = Some(i.min(d.slots.len().saturating_sub(1)));
        d.paint();
        d.tip().map(|(text, at)| (text, at, d.dpi))
    });
    if let Some((text, at, dpi)) = tip.flatten() {
        popup::show(false, hwnd, vec![Item { text, id: 1 }], at, dpi, false);
    }
    a11y::focused(hwnd, view);
    true
}

/// Clic con un botón del ratón en el hueco `i`, o su tecla.
fn press(hwnd: HWND, msg: u32, i: usize, keyboard: bool) {
    // SAFETY: sin punteros.
    let _ = unsafe { KillTimer(Some(hwnd), TIMER_TIP) };
    popup::hide(false);
    match with(hwnd, |d| d.click(msg, i)).unwrap_or(Act::Nothing) {
        Act::Nothing => {}
        Act::Open(link) => open(&link),
        Act::Focus(h) => focus(h),
        Act::Minimize(h) => command(h, SC_MINIMIZE),
        Act::Menu(items, at, dpi) => {
            with(hwnd, |d| d.back = keyboard.then_some(i));
            popup::show(true, hwnd, items, at, dpi, keyboard);
        }
    }
}

fn on(hwnd: HWND, order: Do<usize>) {
    match order {
        Do::Focus(i) => {
            focus_on(hwnd, i);
        }
        Do::Press(i) => press(hwnd, WM_LBUTTONUP, i, true),
        Do::Leave => a11y::leave(),
        Do::Region => crate::keyboard(),
        Do::Slide(..) | Do::Nothing => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows llama aquí en el hilo que creó la ventana, el único que toca `DOCKS`. Cualquier programa
    // puede mandar estos mensajes: `wp` y `lp` se usan como números, nunca como punteros.
    // Los accesos acaban en 0 (`wide`).
    unsafe {
        match msg {
            _ if a11y::mine(msg, wp) => {
                on(hwnd, with(hwnd, |d| a11y::read(msg, wp, lp, &d.parts(), d.focus)).unwrap_or(Do::Nothing));
                LRESULT(0)
            }
            WM_GETOBJECT => a11y::object(hwnd, wp, lp, view),
            // Tecla de menú o Mayús+F10: con el ratón, el menú sale en WM_RBUTTONUP.
            WM_CONTEXTMENU => {
                let i = with(hwnd, |d| d.focus).flatten();
                i.into_iter().for_each(|i| press(hwnd, WM_RBUTTONUP, i, true));
                LRESULT(0)
            }
            WM_APPBAR => {
                if wp.0 as u32 == ABN_POSCHANGED {
                    place(hwnd);
                }
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                with(hwnd, |d| {
                    d.alpha = surface_alpha(transparency_enabled());
                    d.paint();
                });
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = KillTimer(Some(hwnd), wp.0);
                if wp.0 == TIMER_REFRESH {
                    refresh();
                } else if let Some((text, at, dpi)) = with(hwnd, |d| d.tip().map(|(t, a)| (t, a, d.dpi))).flatten() {
                    popup::show(false, hwnd, vec![Item { text, id: 1 }], at, dpi, false);
                }
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, ..Default::default() };
                let _ = TrackMouseEvent(&mut tme);
                let changed = with(hwnd, |d| {
                    let h = d.hit(lp);
                    let changed = h != d.hover;
                    if changed {
                        d.hover = h;
                        d.paint();
                    }
                    (changed, h.is_some())
                });
                if let Some((true, over)) = changed {
                    popup::hide(false);
                    if over {
                        SetTimer(Some(hwnd), TIMER_TIP, 500, None);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let _ = KillTimer(Some(hwnd), TIMER_TIP);
                popup::hide(false);
                with(hwnd, |d| {
                    d.hover = None;
                    d.paint();
                });
                LRESULT(0)
            }
            WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
                let i = with(hwnd, |d| d.hit(lp)).flatten();
                i.into_iter().for_each(|i| press(hwnd, msg, i, false));
                LRESULT(0)
            }
            WM_POPUP_PICK => {
                let ((link, wins), back) = with(hwnd, |d| (std::mem::take(&mut d.menu), d.back.take())).unwrap_or_default();
                let all = |sc| wins.iter().for_each(|&h| command(h, sc));
                match wp.0 as u32 {
                    0 if lp.0 == 1 => back.into_iter().for_each(|i| {
                        focus_on(hwnd, i);
                    }),
                    1 => link.iter().for_each(|l| open(l)),
                    5 => link.iter().for_each(|l| {
                        ShellExecuteW(None, w!("runas"), PCWSTR(l.as_ptr()), None, None, SW_SHOWNORMAL);
                    }),
                    2 => all(SC_MINIMIZE),
                    3 => all(SC_RESTORE),
                    4 => all(SC_CLOSE),
                    id if id >= PICK => wins.get((id - PICK) as usize).into_iter().for_each(|&h| focus(h)),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_ACTIVATE | WM_WINDOWPOSCHANGED => {
                if msg == WM_ACTIVATE && wp.0 & 0xFFFF == WA_INACTIVE as usize {
                    let had = with(hwnd, |d| {
                        let had = d.focus.take().is_some();
                        if had {
                            d.paint();
                        }
                        had
                    });
                    if had == Some(true) {
                        popup::hide(false);
                    }
                }
                if let Some(s) = appbar::dock(hwnd).filter(|s| s.state() == State::Reserved) {
                    let m = if msg == WM_ACTIVATE { ABM_ACTIVATE } else { ABM_WINDOWPOSCHANGED };
                    SHAppBarMessage(m, &mut s.data(hwnd));
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                place(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                a11y::gone(hwnd);
                let _ = DeregisterShellHookWindow(hwnd);
                popup::hide(false);
                popup::hide(true);
                appbar::dock(hwnd).into_iter().for_each(appbar::Strip::release);
                let last = docks(|v| {
                    v.retain(|d| d.hwnd != hwnd);
                    v.is_empty()
                });
                if last.unwrap_or(true) {
                    taskbar::restore();
                }
                LRESULT(0)
            }
            _ if msg != 0 && Some(msg) == with(hwnd, |d| d.shellhook) => {
                let (code, h) = (wp.0 as u32, lp.0);
                with(hwnd, |d| match code {
                    HSHELL_FLASH if !d.flashing.contains(&h) => d.flashing.push(h),
                    HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => d.flashing.retain(|&x| x != h),
                    _ => {}
                });
                schedule();
                LRESULT(0)
            }
            _ if msg != 0 && Some(msg) == with(hwnd, |d| d.taskbar_created) => {
                // Explorador reiniciado: su barra es nueva y está a la vista.
                taskbar::hide();
                let _ = DeregisterShellHookWindow(hwnd);
                let _ = RegisterShellHookWindow(hwnd);
                appbar::dock(hwnd).map(|s| s.reregister(hwnd));
                place(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Interruptor del ajuste `ui.shell.dock` de la app. Sin el valor, no hay dock.
fn enabled() -> bool {
    osinfo::reg_dword(HKEY_CURRENT_USER, taskbar::KEY, w!("Dock")) == Some(1)
}

/// Cuántos docks: uno por pantalla solo si Windows también enseña su barra en todas.
fn wanted(everywhere: bool, screens: usize) -> usize {
    if everywhere { screens.clamp(1, appbar::DOCKS.len()) } else { 1 }
}

/// El dock cedió su sitio a la barra de Windows (`toggle`, o no se pudo crear), hasta volver a pulsar,
/// apagar el ajuste o reiniciar el shell. Sin esta marca, devolver la barra cambia `taskbar::KEY` y `sync` lo reabriría.
static PAUSED: AtomicBool = AtomicBool::new(false);

/// Con el ajuste encendido, si el dock está abierto; sin él, `None`.
pub fn shown() -> Option<bool> {
    enabled().then(|| first().is_some())
}

/// Cambia entre el dock y la barra de Windows (botón del centro de control).
pub fn toggle(inst: HINSTANCE) {
    PAUSED.store(first().is_some(), Ordering::SeqCst);
    sync(inst);
}

/// Cambió el escritorio virtual: otras ventanas.
pub fn desktop_changed() {
    schedule();
}

/// Crea o cierra docks según el ajuste y las pantallas. Si uno no se puede crear, vuelve la barra de
/// Windows. Barato cuando no hay nada que cambiar: la barra lo llama en su temporizador, porque el
/// Explorador no avisa de que ha puesto o quitado su barra en otra pantalla.
pub fn sync(inst: HINSTANCE) {
    let on = enabled();
    if !on {
        PAUSED.store(false, Ordering::SeqCst);
    }
    let on = on && !PAUSED.load(Ordering::SeqCst);
    let want = if on { wanted(taskbar::everywhere(), appbar::screens().len()) } else { 0 };
    let Some(have) = docks(|v| v.len()) else { return };
    keep(want);
    for _ in have..want {
        if log::check("crear dock", create(inst)).is_err() {
            PAUSED.store(true, Ordering::SeqCst);
            close();
            taskbar::restore();
            break;
        }
    }
}

/// Deja los `n` primeros docks. Al cerrar el último vuelve la barra de Windows.
fn keep(n: usize) {
    for h in docks(|v| v.iter().skip(n).map(|d| d.hwnd).collect::<Vec<_>>()).unwrap_or_default() {
        // SAFETY: `h` es una ventana de este hilo, como pide `DestroyWindow`.
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Cierra todos los docks y devuelve la barra de Windows.
pub fn close() {
    keep(0);
}

/// Cada dock se esconde con algo a pantalla completa en su pantalla y vuelve al salir.
pub fn set_hidden(covered: &Covered) {
    let mut changed = Vec::new();
    docks(|v| {
        for d in v {
            let full = covered.iter().any(|c| c.0 == d.mon);
            if d.hidden != full {
                d.hidden = full;
                changed.push((d.hwnd, full));
            }
        }
    });
    if changed.is_empty() {
        return;
    }
    popup::hide(false);
    popup::hide(true);
    for (h, full) in changed {
        // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
        unsafe {
            let _ = ShowWindow(h, if full { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
    }
    refresh();
}

fn create(inst: HINSTANCE) -> Result<()> {
    // SAFETY: `class` vive hasta registrarse, `wndproc` tiene la firma que pide Windows y los textos son `w!`.
    unsafe {
        // Primero lo que puede fallar: así no queda una ventana suelta.
        popup::create(inst)?;
        let painter = Painter::new()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_HAND)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(ex, class.lpszClassName, w!("KaelOS Dock"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None)?;

        let all = links();
        let mut pins: Vec<Pin> = Vec::new();
        for key in APPS {
            let Some(p) = pick(&all, key) else { continue };
            let link = wide(p);
            let exe = link_exe(&link).unwrap_or_else(|| format!("{key}.exe"));
            if pins.iter().all(|q| q.exe != exe) {
                let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                pins.push(Pin { name, key, link, exe, icon: None });
            }
        }
        let dock = Dock {
            hwnd,
            mon: 0,
            painter,
            pins,
            // El mismo orden que los demás docks.
            order: docks(|v| v.first().map(|d| d.order.clone())).flatten().unwrap_or_default(),
            groups: Vec::new(),
            icons: HashMap::new(),
            fallback: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            flashing: Vec::new(),
            slots: Vec::new(),
            pill_t: 0.0,
            origin: POINT::default(),
            px: (0, 0),
            dpi: 96,
            icon_dpi: 0,
            hidden: false,
            hover: None,
            focus: None,
            back: None,
            menu: (None, Vec::new()),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            shellhook: RegisterWindowMessageW(w!("SHELLHOOK")),
            alpha: surface_alpha(transparency_enabled()),
        };
        docks(|v| v.push(dock));
        taskbar::hide();
        if !RegisterShellHookWindow(hwnd).as_bool() {
            log::last("RegisterShellHookWindow");
        }
        if let Some(s) = appbar::DOCKS.iter().find(|s| s.state() == State::Off) {
            s.register(hwnd);
        }
        place(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrador_dice_lo_que_tiene_abierto_cada_app() {
        let t = |n: usize| (0..n).map(|i| format!("Pestaña {i}")).collect::<Vec<_>>();
        assert_eq!(describe("Vivaldi", &t(0), false), "Vivaldi, cerrada");
        assert_eq!(describe("Vivaldi", &t(1), false), "Vivaldi, abierta: Pestaña 0");
        assert_eq!(describe("Vivaldi", &t(3), true), "Vivaldi, 3 ventanas abiertas, pide atención");
    }

    #[test]
    fn el_dock_queda_centrado_y_sin_solapes() {
        let (pill, slots, sep) = layout(1920.0, 4, 3);
        assert!(((pill.l + pill.r) / 2.0 - 960.0).abs() < 0.01);
        assert!(pill.t >= 0.0 && pill.b <= DOCK_H);
        assert_eq!(slots.len(), 7);
        for w in slots.windows(2) {
            assert!(w[0].r <= w[1].l);
        }
        // El separador va entre la última anclada y la primera abierta.
        let x = sep.unwrap();
        assert!(slots[3].r < x && x < slots[4].l);
        for s in &slots {
            assert!(s.l >= pill.l && s.r <= pill.r && s.t >= pill.t && s.b <= pill.b);
            let i = icon_rect(*s);
            assert!(i.l >= s.l && i.r <= s.r);
        }
        assert!(layout(1920.0, 4, 0).2.is_none());
    }

    #[test]
    fn si_no_caben_encogen_y_luego_se_quedan_fuera() {
        let (pill, slots, _) = layout(800.0, 4, 30);
        assert!(pill.l >= 0.0 && pill.r <= 800.0);
        assert!(slots.len() < 34 && slots.len() > 4);
        assert!((slots[0].r - slots[0].l - MIN_SLOT).abs() < 0.01);
        let (_, slots, _) = layout(900.0, 4, 16);
        assert_eq!(slots.len(), 20, "20 caben encogiendo");
        assert!(slots[0].r - slots[0].l < SLOT);
    }

    #[test]
    fn filtra_como_la_barra_de_windows() {
        let normal = || Win { visible: true, titled: true, class: "Chrome_WidgetWin_1".into(), ..Default::default() };
        assert!(shows(&normal()));
        assert!(!shows(&Win { visible: false, ..normal() }));
        assert!(!shows(&Win { cloaked: true, ..normal() }), "otro escritorio virtual");
        assert!(!shows(&Win { titled: false, ..normal() }));
        assert!(!shows(&Win { own: true, ..normal() }), "el propio shell");
        assert!(!shows(&Win { tool: true, ..normal() }));
        assert!(!shows(&Win { owned: true, ..normal() }), "diálogo con dueño");
        assert!(shows(&Win { owned: true, appwindow: true, ..normal() }));
        assert!(shows(&Win { tool: true, appwindow: true, ..normal() }));
        for c in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Progman", "WorkerW"] {
            assert!(!shows(&Win { class: c.into(), ..normal() }), "{c}");
        }
    }

    #[test]
    fn agrupa_sin_repetir_las_ancladas_y_con_orden_estable() {
        let pinned = vec!["vivaldi.exe".to_string(), "spotifast.exe".to_string()];
        let mut order = Vec::new();
        let w = |h: isize, e: &str| (h, e.to_string());
        let g = group(&pinned, &mut order, &[w(1, "code.exe"), w(2, "vivaldi.exe"), w(3, "discord.exe"), w(4, "vivaldi.exe")]);
        let exes: Vec<&str> = g.iter().map(|g| g.exe.as_str()).collect();
        assert_eq!(exes, ["vivaldi.exe", "spotifast.exe", "code.exe", "discord.exe"]);
        assert_eq!(g[0].wins, [2, 4]);
        assert!(g[1].wins.is_empty(), "anclada sin abrir sigue en su sitio");
        assert_eq!(g[2].pinned, None);
        // Cambia el orden Z: los huecos no bailan; uno se cierra y otro se abre al final.
        let g = group(&pinned, &mut order, &[w(3, "discord.exe"), w(5, "steam.exe"), w(2, "vivaldi.exe")]);
        let exes: Vec<&str> = g.iter().map(|g| g.exe.as_str()).collect();
        assert_eq!(exes, ["vivaldi.exe", "spotifast.exe", "discord.exe", "steam.exe"]);
    }

    #[test]
    fn un_dock_por_pantalla_solo_si_windows_ensena_su_barra_en_todas() {
        assert_eq!(wanted(false, 3), 1);
        assert_eq!(wanted(true, 3), 3);
        assert_eq!(wanted(true, 1), 1);
        assert_eq!(wanted(true, 0), 1, "sin pantallas un momento (suspensión): el primero no se cierra");
        assert_eq!(wanted(true, 20), appbar::DOCKS.len());
    }

    #[test]
    fn elige_el_acceso_exacto_o_el_mas_corto() {
        let l = |s: &str| (s.to_string(), PathBuf::from(format!("{s}.lnk")));
        let links = [l("vivaldi uninstall"), l("vivaldi"), l("spotifast v2"), l("yapfast")];
        assert_eq!(pick(&links, "vivaldi"), Some(Path::new("vivaldi.lnk")));
        assert_eq!(pick(&links, "spotifast"), Some(Path::new("spotifast v2.lnk")));
        assert_eq!(pick(&links, "rustyfiles"), None);
        assert_eq!(exe_key("explorer.exe"), Some("explorer"));
        assert_eq!(exe_key("7zfm.exe"), Some("7zip"));
        assert_eq!(exe_key("vivaldi.exe"), None); // las ancladas usan el icono de su anclaje
    }

    /// Lado de cada imagen del directorio de un `.ico` (0 = 256) y sus bits por píxel.
    fn ico_entries(ico: &[u8]) -> Vec<(u32, u16)> {
        assert_eq!(&ico[..4], &[0, 0, 1, 0], "cabecera de icono");
        let n = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        (0..n)
            .map(|i| {
                let e = &ico[6 + 16 * i..];
                (if e[0] == 0 { 256 } else { e[0] as u32 }, u16::from_le_bytes([e[6], e[7]]))
            })
            .collect()
    }

    #[test]
    fn los_iconos_de_kaelos_traen_de_16_a_256_px_con_alfa() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/branding/icons");
        for key in APPS.iter().chain(ICONS.iter().map(|i| &i.1)) {
            let bytes = std::fs::read(dir.join(format!("{key}.ico"))).unwrap();
            let mut e = ico_entries(&bytes);
            e.sort();
            assert_eq!(e.iter().map(|e| e.0).collect::<Vec<_>>(), [16, 24, 32, 48, 64, 128, 256], "{key}");
            assert!(e.iter().all(|e| e.1 == 32), "{key}: 32 bits (con alfa)");
        }
    }
}
