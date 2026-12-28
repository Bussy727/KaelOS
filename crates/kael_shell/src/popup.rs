//! Ventanas emergentes del dock con el tema de KaelOS: el aviso con el título (sin foco y
//! transparente al ratón) y un menú de filas (menú contextual o lista de ventanas).

use crate::a11y::{self, Do, Part, Parts, Role};
use crate::canvas::{Font, Painter, Rect, BORDER, MUTED, PANEL, TEXT, TILE};
use std::cell::RefCell;
use windows::core::{w, Result};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Accessibility::UIA_MenuControlTypeId;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Fila elegida en el menú: `wParam` = su `id`; 0 si se cerró sin elegir. `lParam` = 1 si se cerró con Esc.
pub const WM_POPUP_PICK: u32 = WM_APP + 6;
const PAD: f32 = 6.0;
const ROW: f32 = 32.0;

/// Una fila. `id` 0 es un encabezado: se ve atenuado y no se pulsa.
pub struct Item {
    pub text: String,
    pub id: u32,
}

struct Popup {
    hwnd: HWND,
    painter: Painter,
    items: Vec<Item>,
    owner: HWND,
    w: f32,
    origin: POINT,
    dpi: u32,
    hover: Option<usize>,
    focus: Option<usize>,
    menu: bool,
    /// Ya se avisó al dueño (eligió o se cerró): no se avisa dos veces.
    done: bool,
}

impl Popup {
    fn rows(&self) -> Vec<Rect> {
        (0..self.items.len()).map(|i| Rect::new(PAD, PAD + i as f32 * ROW, self.w - 2.0 * PAD, ROW)).collect()
    }
    fn parts(&self) -> Parts<usize> {
        let part = |(i, (r, it)): (usize, (Rect, &Item))| match it.id {
            0 => (None, Part::new(r, Role::Text, it.text.as_str())),
            _ => (Some(i), Part::new(r, Role::MenuItem, it.text.as_str())),
        };
        self.rows().into_iter().zip(&self.items).enumerate().map(part).collect()
    }
    fn h(&self) -> f32 {
        2.0 * PAD + self.items.len() as f32 * ROW
    }
    fn paint(&mut self) {
        let s = self.dpi as f32 / 96.0;
        let px = ((self.w * s).round() as i32, (self.h() * s).round() as i32);
        let (rows, items, hover, focus, w, h) = (self.rows(), &self.items, self.hover, self.focus, self.w, self.h());
        let _ = self.painter.paint(self.hwnd, self.origin, px, self.dpi as f32, |cx| {
            cx.round(Rect::new(0.5, 0.5, w - 1.0, h - 1.0), 10.0, PANEL, Some(BORDER));
            for (i, (r, it)) in rows.iter().zip(items).enumerate() {
                if hover == Some(i) {
                    cx.round(*r, 6.0, TILE, None);
                }
                let c = if it.id == 0 { MUTED } else { TEXT };
                cx.text(Font::Left, Rect::new(r.l + 10.0, r.t, r.r - r.l - 20.0, ROW), &it.text, c);
                if focus == Some(i) {
                    cx.ring(*r, 6.0);
                }
            }
        });
    }
}

thread_local! {
    /// [aviso, menú]
    static POPUPS: RefCell<Vec<Popup>> = const { RefCell::new(Vec::new()) };
}

fn with<R>(hwnd: HWND, f: impl FnOnce(&mut Popup) -> R) -> Option<R> {
    POPUPS.with(|p| p.try_borrow_mut().ok().and_then(|mut v| v.iter_mut().find(|p| p.hwnd == hwnd).map(f)))
}

fn hwnd_of(menu: bool) -> Option<HWND> {
    POPUPS.with(|p| p.borrow().iter().find(|p| p.menu == menu).map(|p| p.hwnd))
}

/// Muestra el aviso (`menu` = false) o el menú encima de `anchor` (píxeles de pantalla, centro
/// del borde superior del dock). El menú avisa a `owner` con `WM_POPUP_PICK`. Con `keyboard`, el
/// foco empieza en la primera fila que se puede elegir.
pub fn show(menu: bool, owner: HWND, items: Vec<Item>, anchor: POINT, dpi: u32, keyboard: bool) {
    let Some(hwnd) = hwnd_of(menu) else { return };
    let chars = items.iter().map(|i| i.text.chars().count()).max().unwrap_or(0) as f32;
    let w = if menu { 260.0 } else { (chars * 7.0 + 28.0).clamp(80.0, 420.0) };
    with(hwnd, |p| {
        let s = dpi as f32 / 96.0;
        p.focus = items.iter().position(|i| i.id != 0).filter(|_| keyboard);
        (p.items, p.owner, p.w, p.dpi, p.hover, p.done) = (items, owner, w, dpi, None, false);
        let (wp, hp) = ((w * s).round() as i32, (p.h() * s).round() as i32);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: `mi` lleva su `cbSize` y vive durante la llamada.
        let work = unsafe {
            let _ = GetMonitorInfoW(MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST), &mut mi);
            mi.rcWork
        };
        let x = (anchor.x - wp / 2).clamp(work.left + 4, (work.right - wp - 4).max(work.left));
        p.origin = POINT { x, y: anchor.y - hp - (6.0 * s) as i32 };
        p.paint();
    });
    // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
    unsafe {
        if menu {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            a11y::focused(hwnd, view);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Cierra el menú y avisa una sola vez a su dueño con la fila elegida (0: ninguna; `esc`: con Esc).
fn finish(hwnd: HWND, id: u32, esc: bool) {
    if let Some(owner) = with(hwnd, |p| (p.menu && !std::mem::replace(&mut p.done, true)).then_some(p.owner)).flatten() {
        let (id, back) = (WPARAM(id as usize), LPARAM(esc as isize));
        // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
        unsafe {
            if esc {
                // Antes de esconderse, como `crate::back`: el foco pasa directo al dock.
                SendMessageW(owner, WM_POPUP_PICK, Some(id), Some(back));
            } else {
                let _ = PostMessageW(Some(owner), WM_POPUP_PICK, id, back);
            }
        }
    }
    // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn hide(menu: bool) {
    if let Some(h) = hwnd_of(menu) {
        // SAFETY: sin punteros; si la ventana ya no existe, las llamadas fallan sin más.
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

fn row_at(p: &Popup, lp: LPARAM) -> Option<usize> {
    let s = p.dpi as f32 / 96.0;
    let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32 / s, ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / s);
    p.rows().iter().position(|r| r.contains(x, y)).filter(|&i| p.items[i].id != 0)
}

fn view(hwnd: HWND) -> Option<a11y::View> {
    with(hwnd, |p| {
        (p.menu && !p.done).then(|| a11y::View::new("Menú del dock", UIA_MenuControlTypeId, p.origin, p.dpi as f32 / 96.0, p.parts(), p.focus))
    })
    .flatten()
}

fn on(hwnd: HWND, order: Do<usize>) {
    match order {
        Do::Focus(i) => {
            with(hwnd, |p| {
                p.focus = Some(i);
                p.paint();
            });
            a11y::focused(hwnd, view);
        }
        Do::Press(i) => {
            let id = with(hwnd, |p| p.items.get(i).map(|it| it.id)).flatten();
            id.into_iter().for_each(|id| finish(hwnd, id, false));
        }
        Do::Leave => finish(hwnd, 0, true),
        Do::Slide(..) | Do::Region | Do::Nothing => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows llama aquí en el hilo que creó la ventana, el único que toca `POPUPS`. Cualquier programa
    // puede mandar estos mensajes: `wp` y `lp` se usan como números, nunca como punteros.
    unsafe {
        match msg {
            WM_MOUSEACTIVATE if with(hwnd, |p| !p.menu).unwrap_or(true) => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                with(hwnd, |p| {
                    let h = row_at(p, lp);
                    if h != p.hover {
                        p.hover = h;
                        p.paint();
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if let Some(id) = with(hwnd, |p| row_at(p, lp).map(|i| p.items[i].id)).flatten() {
                    finish(hwnd, id, false);
                }
                LRESULT(0)
            }
            WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => a11y::dismiss(hwnd),
            a11y::WM_DISMISS => {
                finish(hwnd, 0, false);
                LRESULT(0)
            }
            _ if a11y::mine(msg, wp) => {
                on(hwnd, with(hwnd, |p| a11y::read(msg, wp, lp, &p.parts(), p.focus)).unwrap_or(Do::Nothing));
                LRESULT(0)
            }
            WM_GETOBJECT => a11y::object(hwnd, wp, lp, view),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Suelta los lienzos antes de salir (con COM aún en pie).
pub fn shutdown() {
    POPUPS.with(|p| p.borrow_mut().clear());
}

/// Crea las dos ventanas (ocultas), una sola vez aunque el dock se apague y se encienda.
pub fn create(inst: HINSTANCE) -> Result<()> {
    if hwnd_of(true).is_some() {
        return Ok(());
    }
    // SAFETY: `class` vive hasta registrarse, `wndproc` tiene la firma que pide Windows y los textos son `w!`.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("KaelOS.Shell.Popup"),
            ..Default::default()
        };
        RegisterClassW(&class);
        for menu in [false, true] {
            let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            if !menu {
                ex |= WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
            }
            let hwnd = CreateWindowExW(ex, class.lpszClassName, w!("KaelOS"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None)?;
            let p = Popup { hwnd, painter: Painter::new()?, items: Vec::new(), owner: HWND::default(), w: 0.0, origin: POINT::default(), dpi: 96, hover: None, focus: None, menu, done: true };
            POPUPS.with(|v| v.borrow_mut().push(p));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_encabezado_se_lee_pero_no_se_elige() {
        let items = ["Vivaldi", "Nueva ventana", "Cerrar ventana"].iter().zip([0, 1, 4]).map(|(t, id)| Item { text: t.to_string(), id }).collect();
        let p = Popup {
            hwnd: HWND::default(), painter: Painter::new().expect("Direct2D"), items, owner: HWND::default(), w: 260.0,
            origin: POINT::default(), dpi: 96, hover: None, focus: None, menu: true, done: false,
        };
        a11y::tests::se_entiende_de_oido(&p.parts());
        a11y::tests::tab_llega_a_todo(&p.parts());
        assert_eq!((p.parts()[0].0, p.parts()[1].0), (None, Some(1)));
    }

    #[test]
    fn no_se_esconde_dentro_del_aviso() {
        create(HINSTANCE::default()).unwrap();
        let hwnd = hwnd_of(true).unwrap();
        with(hwnd, |p| p.done = false);
        crate::panel::tests::se_cierra_despues_del_aviso(hwnd);
        shutdown();
    }
}
