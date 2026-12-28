//! Teclado y lector de pantalla. Cada ventana del shell da la lista de sus partes (`Parts`): el
//! teclado se mueve por ella y Narrador la lee, así que los dos ven siempre lo mismo.
//!
//! El teclado llega con los mensajes normales de una ventana con el foco: ni ganchos ni atajos
//! globales. La barra y el dock no cogen el foco con el ratón; se lo da `take`, cuando se abre el
//! acceso «Barra de KaelOS» (`kael_shell.exe --teclado`), y `leave` lo devuelve.
//!
//! Narrador entra por UI Automation (`WM_GETOBJECT`), la vía documentada para las ventanas que se
//! dibujan solas. Sin un lector en marcha, aquí no se ejecuta nada.

// Los nombres de UI Automation son los de Windows, también dentro de un `match`.
#![allow(non_upper_case_globals)]

use crate::canvas::Rect;
use crate::fullscreen::cloaked;
use crate::log;
use std::cell::Cell;
use windows::core::{implement, Error, IUnknown, Result, BOOL, BSTR, HRESULT};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Lo que pide Narrador: `wParam` es la posición de la parte en la lista, y `lParam`, el valor.
const WM_PRESS: u32 = WM_APP + 20;
const WM_FOCUS: u32 = WM_APP + 21;
const WM_SLIDE: u32 = WM_APP + 22;
/// Cerrarse por haber perdido el foco. Lo manda `dismiss`.
pub const WM_DISMISS: u32 = WM_APP + 23;
/// Lo que mueve cada flecha un deslizador, en %.
const STEP: u8 = 5;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Button,
    MenuItem,
    /// 0–100.
    Slider(u8),
    /// Solo se lee.
    Text,
}

pub struct Part {
    /// En DIP, dentro de la ventana.
    pub rect: Rect,
    pub role: Role,
    pub name: String,
    pub enabled: bool,
}

impl Part {
    pub fn new(rect: Rect, role: Role, name: impl Into<String>) -> Self {
        Self { rect, role, name: name.into(), enabled: true }
    }
}

/// Las partes de una ventana en orden de lectura. Sin `K`, solo se lee: el teclado la salta.
pub type Parts<K> = Vec<(Option<K>, Part)>;

/// Lo que ve un lector de pantalla de una ventana.
pub struct View {
    name: &'static str,
    kind: UIA_CONTROLTYPE_ID,
    origin: POINT,
    scale: f32,
    parts: Vec<Part>,
    focus: Option<usize>,
}

impl View {
    pub fn new<K: PartialEq>(name: &'static str, kind: UIA_CONTROLTYPE_ID, origin: POINT, scale: f32, parts: Parts<K>, focus: Option<K>) -> Self {
        let focus = focus.and_then(|k| parts.iter().position(|p| p.0.as_ref() == Some(&k)));
        Self { name, kind, origin, scale, parts: parts.into_iter().map(|p| p.1).collect(), focus }
    }
}

/// De dónde sale la vista de una ventana; `None` si no está abierta.
pub type ViewOf = fn(HWND) -> Option<View>;

// ---------- Teclado ----------

/// Lo que hay que hacer con una tecla o con una orden de Narrador.
#[derive(PartialEq, Debug)]
pub enum Do<K> {
    Nothing,
    Focus(K),
    Press(K),
    Slide(K, u8),
    /// Esc o Alt+F4: cerrar, o devolver el foco.
    Leave,
    /// F6: pasar de la barra al dock o al revés.
    Region,
}

/// Mensajes que se resuelven con `read`.
pub fn mine(msg: u32, wp: WPARAM) -> bool {
    // Alt+F4 cerraría la ventana de verdad, y con la barra, todo el shell.
    matches!(msg, WM_KEYDOWN | WM_PRESS | WM_FOCUS | WM_SLIDE) || (msg == WM_SYSCOMMAND && wp.0 & 0xFFF0 == SC_CLOSE as usize)
}

pub fn read<K: Copy + PartialEq>(msg: u32, wp: WPARAM, lp: LPARAM, parts: &Parts<K>, focus: Option<K>) -> Do<K> {
    let part = || parts.get(wp.0).filter(|p| p.1.enabled).and_then(|p| p.0);
    match msg {
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            // Una tecla mantenida mueve el foco, pero no vuelve a pulsar.
            if matches!(vk, VK_RETURN | VK_SPACE) && lp.0 & (1 << 30) != 0 {
                return Do::Nothing;
            }
            // SAFETY: sin punteros.
            key(vk, unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0, parts, focus)
        }
        WM_PRESS => part().map_or(Do::Nothing, Do::Press),
        WM_FOCUS => part().map_or(Do::Nothing, Do::Focus),
        WM_SLIDE => part().map_or(Do::Nothing, |k| Do::Slide(k, lp.0.clamp(0, 100) as u8)),
        _ => Do::Leave,
    }
}

fn key<K: Copy + PartialEq>(vk: VIRTUAL_KEY, shift: bool, parts: &Parts<K>, focus: Option<K>) -> Do<K> {
    match vk {
        VK_ESCAPE => return Do::Leave,
        VK_F6 => return Do::Region,
        _ => {}
    }
    let stops: Vec<(K, &Part)> = parts.iter().filter_map(|(k, p)| k.map(|k| (k, p))).collect();
    let Some(last) = stops.len().checked_sub(1) else { return Do::Nothing };
    // Sin foco todavía, la primera tecla lo pone en un extremo.
    let Some(i) = focus.and_then(|k| stops.iter().position(|s| s.0 == k)) else {
        return match vk {
            VK_TAB if shift => Do::Focus(stops[last].0),
            VK_END => Do::Focus(stops[last].0),
            VK_TAB | VK_HOME | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => Do::Focus(stops[0].0),
            _ => Do::Nothing,
        };
    };
    let (k, part) = stops[i];
    let to = |i: usize| Do::Focus(stops[i].0);
    match (vk, part.role) {
        (VK_RETURN | VK_SPACE, _) if part.enabled => Do::Press(k),
        (VK_LEFT, Role::Slider(v)) if part.enabled => Do::Slide(k, v.saturating_sub(STEP)),
        (VK_RIGHT, Role::Slider(v)) if part.enabled => Do::Slide(k, v.saturating_add(STEP).min(100)),
        (VK_TAB, _) if shift => to(if i == 0 { last } else { i - 1 }),
        (VK_TAB, _) => to(if i == last { 0 } else { i + 1 }),
        (VK_HOME, _) => to(0),
        (VK_END, _) => to(last),
        (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN, _) => toward(vk, i, &stops).map_or(Do::Nothing, to),
        _ => Do::Nothing,
    }
}

/// La parte más cercana en esa dirección, de las que están en la misma fila (o columna).
fn toward<K>(vk: VIRTUAL_KEY, from: usize, stops: &[(K, &Part)]) -> Option<usize> {
    let a = stops[from].1.rect;
    let distance = |b: Rect| {
        let ((ax, ay), (bx, by)) = (a.center(), b.center());
        let (ahead, aligned) = match vk {
            VK_LEFT => (ax - bx, a.t < b.b && b.t < a.b),
            VK_RIGHT => (bx - ax, a.t < b.b && b.t < a.b),
            VK_UP => (ay - by, a.l < b.r && b.l < a.r),
            _ => (by - ay, a.l < b.r && b.l < a.r),
        };
        (aligned && ahead > 1.0).then_some(ahead)
    };
    let near = stops.iter().enumerate().filter_map(|(i, s)| Some((i, distance(s.1.rect)?)));
    near.min_by(|x, y| x.1.total_cmp(&y.1)).map(|n| n.0)
}

thread_local! {
    /// La ventana que tenía el foco antes de entrar en la barra o el dock.
    static PREVIOUS: Cell<isize> = const { Cell::new(0) };
}

fn in_view(h: HWND) -> bool {
    // SAFETY: sin punteros.
    unsafe { IsWindowVisible(h) }.as_bool() && !cloaked(h)
}

/// Recuerda la ventana ajena que tiene el foco. La barra lo llama también en su temporizador: con la
/// tecla rápida o desde Inicio, al entrar puede estar delante el propio Explorador y no la app.
pub fn remember() {
    // SAFETY: `pid` y `class` viven durante las llamadas. Si `fg` se cierra entre medias, fallan.
    unsafe {
        let fg = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        let mut class = [0u16; 40];
        let n = GetClassNameW(fg, &mut class) as usize;
        // La barra de Windows, y Inicio o la búsqueda.
        let explorer = matches!(String::from_utf16_lossy(&class[..n]).as_str(), "Shell_TrayWnd" | "Windows.UI.Core.CoreWindow");
        if pid != std::process::id() && !explorer && in_view(fg) {
            PREVIOUS.set(fg.0 as isize);
        }
    }
}

/// Da el foco del teclado a una ventana del shell y recuerda la ajena que lo tenía.
pub fn take(hwnd: HWND) -> bool {
    remember();
    // SAFETY: sin punteros.
    unsafe {
        let ok = SetForegroundWindow(hwnd).as_bool();
        if !ok {
            log::warn("Windows no deja dar el foco del teclado al shell");
        }
        ok
    }
}

/// Devuelve el foco a la ventana que lo tenía, o al escritorio si ya no está a la vista.
pub fn leave() {
    // SAFETY: sin punteros; `in_view` descarta una ventana que ya no existe.
    unsafe {
        let h = HWND(PREVIOUS.get() as _);
        let _ = SetForegroundWindow(if in_view(h) { h } else { GetShellWindow() });
    }
}

/// Un panel se queda sin el foco: se cierra, pero después. Si se escondiera mientras Windows cambia
/// de ventana, el cambio se anularía y el foco acabaría en cualquier otra.
pub fn dismiss(hwnd: HWND) -> LRESULT {
    // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
    let _ = log::check("cerrar el panel", unsafe { PostMessageW(Some(hwnd), WM_DISMISS, WPARAM(0), LPARAM(0)) });
    LRESULT(0)
}

// ---------- Lector de pantalla ----------

/// Respuesta a `WM_GETOBJECT`: el árbol de la ventana.
pub fn object(hwnd: HWND, wp: WPARAM, lp: LPARAM, view: ViewOf) -> LRESULT {
    // SAFETY: `wp` y `lp` llegan de Windows y se le devuelven tal cual; COM cuenta las referencias de `root`.
    unsafe {
        if lp.0 as i32 != UiaRootObjectId || view(hwnd).is_none() {
            return DefWindowProcW(hwnd, WM_GETOBJECT, wp, lp);
        }
        let root: IRawElementProviderSimple = Root { hwnd, view }.into();
        UiaReturnRawElementProvider(hwnd, wp, lp, &root)
    }
}

/// Avisa de que el foco del teclado ha cambiado de parte. Como `say`, fuera del préstamo del estado
/// de la ventana: Windows puede volver a preguntar por la parte antes de terminar.
pub fn focused(hwnd: HWND, view: ViewOf) {
    // SAFETY: COM cuenta las referencias de `part`, que vive durante la llamada.
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        let Some(i) = view(hwnd).and_then(|v| v.focus) else { return };
        let part: IRawElementProviderSimple = Element { hwnd, view, i }.into();
        let _ = log::check("aviso de foco", UiaRaiseAutomationEvent(&part, UIA_AutomationFocusChangedEventId));
    }
}

/// Dice algo que ha cambiado sin moverse el foco (el volumen, el mes).
pub fn say(hwnd: HWND, view: ViewOf, text: &str) {
    // SAFETY: `root` y los dos textos viven durante la llamada.
    unsafe {
        if !UiaClientsAreListening().as_bool() {
            return;
        }
        let root: IRawElementProviderSimple = Root { hwnd, view }.into();
        let r = UiaRaiseNotificationEvent(&root, NotificationKind_ActionCompleted, NotificationProcessing_MostRecent, &BSTR::from(text), &BSTR::from("kael"));
        let _ = log::check("aviso al lector de pantalla", r);
    }
}

/// La ventana se destruye: Windows suelta lo que guardaba de ella.
pub fn gone(hwnd: HWND) {
    // SAFETY: la forma documentada de avisar de que la ventana se va: sin proveedor.
    unsafe { UiaReturnRawElementProvider(hwnd, WPARAM(0), LPARAM(0), None) };
}

/// No hay (se devuelve nulo con `S_OK`).
fn none<T>() -> Result<T> {
    Err(Error::empty())
}

fn unavailable() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

fn options() -> ProviderOptions {
    // Las llamadas llegan al hilo de la interfaz: el estado de las ventanas es suyo.
    ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0)
}

/// La ventana. `Agile = false`: lee el estado de la ventana, que solo existe en su hilo.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot, Agile = false)]
struct Root {
    hwnd: HWND,
    view: ViewOf,
}

/// La parte `i` de la ventana. No guarda nada más: siempre se lee la vista del momento.
#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IRangeValueProvider, Agile = false)]
struct Element {
    hwnd: HWND,
    view: ViewOf,
    i: usize,
}

impl Root {
    fn view(&self) -> Result<View> {
        (self.view)(self.hwnd).ok_or_else(unavailable)
    }
    fn child(&self, i: Option<usize>) -> Result<IRawElementProviderFragment> {
        i.map_or_else(none, |i| Ok(Element { hwnd: self.hwnd, view: self.view, i }.into()))
    }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        none()
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let v = self.view()?;
        Ok(match id {
            UIA_NamePropertyId => VARIANT::from(v.name),
            UIA_ControlTypePropertyId => VARIANT::from(v.kind.0),
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(true),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: sin punteros; si la ventana ya no existe, devuelve error.
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let n = self.view()?.parts.len();
        match to {
            NavigateDirection_FirstChild => self.child((n > 0).then_some(0)),
            NavigateDirection_LastChild => self.child(n.checked_sub(1)),
            _ => none(), // el padre y los hermanos los pone Windows
        }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        none() // el de la ventana
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let mut r = RECT::default();
        // SAFETY: `r` vive durante la llamada.
        unsafe { GetWindowRect(self.hwnd, &mut r)? };
        Ok(UiaRect { left: r.left as f64, top: r.top as f64, width: (r.right - r.left) as f64, height: (r.bottom - r.top) as f64 })
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root { hwnd: self.hwnd, view: self.view }.into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let v = self.view()?;
        let dip = |p: f64, o: i32| (p as f32 - o as f32) / v.scale;
        let (x, y) = (dip(x, v.origin.x), dip(y, v.origin.y));
        self.child(v.parts.iter().position(|p| p.rect.contains(x, y)))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        self.child(self.view()?.focus)
    }
}

impl Element {
    /// La vista de ahora y esta parte, si sigue existiendo.
    fn part(&self) -> Result<(View, Part)> {
        let mut v = (self.view)(self.hwnd).ok_or_else(unavailable)?;
        if self.i >= v.parts.len() {
            return Err(unavailable());
        }
        let p = v.parts.swap_remove(self.i);
        Ok((v, p))
    }
    /// La orden va a la cola de la ventana, por el mismo camino que una tecla: el lector no espera.
    fn send(&self, msg: u32, value: isize) -> Result<()> {
        if !self.part()?.1.enabled {
            return Err(Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
        }
        // SAFETY: el mensaje no lleva punteros; si la ventana ya no existe, la llamada falla.
        unsafe { PostMessageW(Some(self.hwnd), msg, WPARAM(self.i), LPARAM(value)) }
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        match (id, self.part()?.1.role) {
            (UIA_InvokePatternId, Role::Button | Role::MenuItem) | (UIA_RangeValuePatternId, Role::Slider(_)) => {
                Ok(Element { hwnd: self.hwnd, view: self.view, i: self.i }.into())
            }
            _ => none(),
        }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let (v, p) = self.part()?;
        let kind = match p.role {
            Role::Button => UIA_ButtonControlTypeId,
            Role::MenuItem => UIA_MenuItemControlTypeId,
            Role::Slider(_) => UIA_SliderControlTypeId,
            Role::Text => UIA_TextControlTypeId,
        };
        Ok(match id {
            UIA_NamePropertyId => VARIANT::from(p.name.as_str()),
            UIA_ControlTypePropertyId => VARIANT::from(kind.0),
            UIA_IsEnabledPropertyId => VARIANT::from(p.enabled),
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(p.role != Role::Text),
            UIA_HasKeyboardFocusPropertyId => VARIANT::from(v.focus == Some(self.i)),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        none()
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let root = Root { hwnd: self.hwnd, view: self.view };
        match to {
            NavigateDirection_Parent => Ok(root.into()),
            NavigateDirection_NextSibling => root.child(Some(self.i + 1).filter(|&i| i < root.view().map_or(0, |v| v.parts.len()))),
            NavigateDirection_PreviousSibling => root.child(self.i.checked_sub(1)),
            _ => none(),
        }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // SAFETY: la matriz es de dos `VT_I4`, los índices son 0 y 1, y se copian valores vivos durante la llamada.
        // Quien la pide la libera.
        unsafe {
            let a = SafeArrayCreateVector(VT_I4, 0, 2);
            if a.is_null() {
                return Err(unavailable());
            }
            for (at, v) in [(0i32, UiaAppendRuntimeId as i32), (1, self.i as i32)] {
                SafeArrayPutElement(a, &at, &v as *const i32 as _)?;
            }
            Ok(a)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let (v, Part { rect: r, .. }) = self.part()?;
        let px = |dip: f32| (dip * v.scale) as f64;
        Ok(UiaRect { left: v.origin.x as f64 + px(r.l), top: v.origin.y as f64 + px(r.t), width: px(r.r - r.l), height: px(r.b - r.t) })
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }
    fn SetFocus(&self) -> Result<()> {
        self.send(WM_FOCUS, 0)
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Root { hwnd: self.hwnd, view: self.view }.into())
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.send(WM_PRESS, 0)
    }
}

impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, v: f64) -> Result<()> {
        self.send(WM_SLIDE, v.round() as isize)
    }
    fn Value(&self) -> Result<f64> {
        match self.part()?.1.role {
            Role::Slider(v) => Ok(v as f64),
            _ => Err(unavailable()),
        }
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.part()?.1.enabled).into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(2.0 * STEP as f64)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(STEP as f64)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::core::{w, Interface};
    use windows::Win32::System::Com::*;

    /// Todo lo que se puede pulsar tiene nombre, y ninguno se repite: a oídas no se distinguirían.
    pub fn se_entiende_de_oido<K>(parts: &Parts<K>) {
        let mut names: Vec<_> = parts.iter().filter(|p| p.0.is_some()).map(|p| p.1.name.as_str()).collect();
        assert!(!names.is_empty() && names.iter().all(|n| !n.trim().is_empty()), "{names:?}");
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "nombres repetidos: {names:?}");
        for (k, p) in parts {
            assert_eq!(k.is_none(), p.role == Role::Text, "{}", p.name);
        }
    }

    /// Con Tab se llega a todo y se vuelve al principio.
    pub fn tab_llega_a_todo<K: Copy + PartialEq + std::fmt::Debug>(parts: &Parts<K>) {
        let all: Vec<K> = parts.iter().filter_map(|p| p.0).collect();
        for shift in [false, true] {
            let (mut at, mut seen) = (None, Vec::new());
            for _ in &all {
                let Do::Focus(k) = key(VK_TAB, shift, parts, at) else { panic!("Tab no mueve desde {at:?}") };
                seen.push(k);
                at = Some(k);
            }
            if shift {
                seen.reverse();
            }
            assert_eq!(seen, all);
            assert_eq!(key(VK_TAB, shift, parts, at), Do::Focus(if shift { all[all.len() - 1] } else { all[0] }));
        }
    }

    /// Dos filas de dos botones, un deslizador encima y un texto que se salta.
    fn sample() -> Parts<u8> {
        let b = |x: f32, y: f32| Rect::new(x, y, 40.0, 20.0);
        let mut off = Part::new(b(50.0, 60.0), Role::Button, "Apagado");
        off.enabled = false;
        vec![
            (None, Part::new(Rect::new(0.0, 0.0, 90.0, 10.0), Role::Text, "Título")),
            (Some(0), Part::new(Rect::new(0.0, 10.0, 90.0, 20.0), Role::Slider(40), "Volumen")),
            (Some(1), Part::new(b(0.0, 35.0), Role::Button, "Uno")),
            (Some(2), Part::new(b(50.0, 35.0), Role::Button, "Dos")),
            (Some(3), Part::new(b(0.0, 60.0), Role::Button, "Tres")),
            (Some(4), off),
        ]
    }

    #[test]
    fn el_teclado_recorre_la_ventana() {
        let p = sample();
        se_entiende_de_oido(&p);
        tab_llega_a_todo(&p);
        let k = |vk, focus| key(vk, false, &p, focus);
        // Flechas: por la fila y la columna, sin saltar en diagonal ni dar la vuelta.
        assert_eq!(k(VK_DOWN, Some(1)), Do::Focus(3));
        assert_eq!(k(VK_RIGHT, Some(1)), Do::Focus(2));
        assert_eq!(k(VK_UP, Some(2)), Do::Focus(0));
        assert_eq!(k(VK_RIGHT, Some(2)), Do::Nothing);
        assert_eq!(k(VK_DOWN, Some(3)), Do::Nothing);
        assert_eq!((k(VK_HOME, Some(3)), k(VK_END, Some(0))), (Do::Focus(0), Do::Focus(4)));
        // Deslizador: izquierda y derecha cambian el valor.
        assert_eq!((k(VK_LEFT, Some(0)), k(VK_RIGHT, Some(0))), (Do::Slide(0, 35), Do::Slide(0, 45)));
        // Pulsar: solo lo que está disponible.
        assert_eq!((k(VK_RETURN, Some(1)), k(VK_SPACE, Some(1))), (Do::Press(1), Do::Press(1)));
        assert_eq!((k(VK_RETURN, Some(4)), k(VK_RETURN, None)), (Do::Nothing, Do::Nothing));
        // Lo que tenía el foco ya no está: se empieza otra vez.
        assert_eq!(k(VK_RIGHT, Some(9)), Do::Focus(0));
        assert_eq!((k(VK_ESCAPE, None), k(VK_F6, Some(1))), (Do::Leave, Do::Region));
        assert_eq!(key::<u8>(VK_TAB, false, &Vec::new(), None), Do::Nothing);
    }

    #[test]
    fn una_tecla_mantenida_no_pulsa_dos_veces() {
        let p = sample();
        let held = LPARAM(1 << 30);
        let enter = WPARAM(VK_RETURN.0 as usize);
        assert_eq!(read(WM_KEYDOWN, enter, LPARAM(0), &p, Some(1)), Do::Press(1));
        assert_eq!(read(WM_KEYDOWN, enter, held, &p, Some(1)), Do::Nothing);
        assert_eq!(read(WM_KEYDOWN, WPARAM(VK_RIGHT.0 as usize), held, &p, Some(1)), Do::Focus(2));
        // Alt+F4 sale en vez de destruir la ventana; las demás órdenes de sistema no se tocan.
        assert!(mine(WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize)) && !mine(WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize)));
        assert_eq!(read(WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0), &p, None), Do::Leave);
    }

    thread_local! {
        /// Solo lo tiene el hilo de la ventana, como el estado de las de verdad.
        static ORDERS: std::cell::RefCell<Option<mpsc::Sender<Do<u8>>>> = const { std::cell::RefCell::new(None) };
    }

    fn sample_view(_: HWND) -> Option<View> {
        ORDERS.with(|o| o.borrow().is_some()).then(|| {
            View::new("Prueba", UIA_ToolBarControlTypeId, POINT { x: 100, y: 200 }, 1.5, sample(), Some(1))
        })
    }

    unsafe extern "system" fn sample_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_GETOBJECT {
            return object(hwnd, wp, lp, sample_view);
        }
        if mine(msg, wp) {
            ORDERS.with(|o| o.borrow().iter().for_each(|tx| drop(tx.send(read(msg, wp, lp, &sample(), Some(1))))));
            return LRESULT(0);
        }
        // SAFETY: los parámetros que manda Windows, tal cual.
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    /// Lo mismo que hace Narrador, con el cliente de verdad de Windows y sin enseñar la ventana.
    #[test]
    fn un_lector_de_pantalla_lee_y_maneja_la_ventana() {
        let (tx, orders) = mpsc::channel();
        let (ready, window) = mpsc::channel();
        // SAFETY: `class` y `msg` viven durante las llamadas; la ventana solo se maneja desde este hilo.
        std::thread::spawn(move || unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            ORDERS.with(|o| *o.borrow_mut() = Some(tx));
            let class = WNDCLASSW { lpfnWndProc: Some(sample_proc), lpszClassName: w!("KaelOS.Shell.Test.A11y"), ..Default::default() };
            RegisterClassW(&class);
            let h = CreateWindowExW(WS_EX_NOACTIVATE, class.lpszClassName, w!("prueba"), WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
            ready.send(h.0 as isize).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        });
        let hwnd = HWND(window.recv().unwrap() as _);
        let order = || orders.recv_timeout(Duration::from_secs(5)).expect("la orden no llega a la ventana");
        // SAFETY: interfaces COM usadas en el hilo que las crea y sueltas antes de que acabe.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
            let root = uia.ElementFromHandle(hwnd).unwrap();
            assert_eq!(root.CurrentName().unwrap().to_string(), "Prueba");
            assert_eq!(root.CurrentControlType().unwrap(), UIA_ToolBarControlTypeId);

            let all = root.FindAll(TreeScope_Children, &uia.CreateTrueCondition().unwrap()).unwrap();
            let get = |i| all.GetElement(i).unwrap();
            let names: Vec<_> = (0..all.Length().unwrap()).map(|i| get(i).CurrentName().unwrap().to_string()).collect();
            assert_eq!(names, ["Título", "Volumen", "Uno", "Dos", "Tres", "Apagado"]);
            assert_eq!(get(0).CurrentControlType().unwrap(), UIA_TextControlTypeId);
            assert!(!get(0).CurrentIsKeyboardFocusable().unwrap().as_bool());
            assert!(get(2).CurrentHasKeyboardFocus().unwrap().as_bool() && !get(3).CurrentHasKeyboardFocus().unwrap().as_bool());
            // (50, 35) DIP al 150 % desde (100, 200).
            let r = get(3).CurrentBoundingRectangle().unwrap();
            assert_eq!((r.left, r.top, r.right, r.bottom), (175, 252, 235, 282));

            let press: IUIAutomationInvokePattern = get(4).GetCurrentPattern(UIA_InvokePatternId).unwrap().cast().unwrap();
            press.Invoke().unwrap();
            assert_eq!(order(), Do::Press(3));
            get(3).SetFocus().unwrap();
            assert_eq!(order(), Do::Focus(2));
            let volume: IUIAutomationRangeValuePattern = get(1).GetCurrentPattern(UIA_RangeValuePatternId).unwrap().cast().unwrap();
            assert_eq!(volume.CurrentValue().unwrap(), 40.0);
            volume.SetValue(70.0).unwrap();
            assert_eq!(order(), Do::Slide(0, 70));
            // Un botón apagado se lee, pero no se pulsa.
            assert!(!get(5).CurrentIsEnabled().unwrap().as_bool());
            let off: IUIAutomationInvokePattern = get(5).GetCurrentPattern(UIA_InvokePatternId).unwrap().cast().unwrap();
            assert!(off.Invoke().is_err());
            PostMessageW(Some(hwnd), WM_QUIT, WPARAM(0), LPARAM(0)).unwrap();
        }
    }
}
