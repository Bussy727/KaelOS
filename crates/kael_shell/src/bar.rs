//! Barra superior en tres islas: emblema y ventana activa · reloj y fecha · telemetría y controles.
//! Disposición pura (con tests) y dibujo.

use crate::a11y::{Part, Parts, Role};
use crate::canvas::{
    with_alpha, Canvas, Color, Font, Rect, AMBER, BORDER, BORDER_HOVER, CYAN, DOT, EMERALD, HOVER, MUTED, PILL, RED, TEXT,
    VIOLET,
};
use crate::status::{Net, Status};

/// Alto de la barra (y de la franja que reserva) en DIP.
pub const BAR_H: f32 = 40.0;
const PILL_H: f32 = 30.0;
const PILL_Y: f32 = (BAR_H - PILL_H) / 2.0;
const MARGIN: f32 = 8.0;
/// Relleno a cada lado dentro de una isla.
const PAD: f32 = 5.0;
/// Separación mínima entre islas.
const GAP: f32 = 8.0;
/// Ancho máximo de la cápsula del título; más largo, puntos suspensivos.
pub const MAX_TITLE: f32 = 440.0;
/// Por debajo de esto el título no se muestra (sería solo «…»).
const MIN_TITLE: f32 = 56.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Logo,
    Title,
    Clock,
    Date,
    Cpu,
    Ram,
    /// Separador entre telemetría y controles (no recibe clics).
    Sep,
    Net,
    Volume,
    Battery,
    Snapt,
    Control,
}

pub struct Layout {
    pub pills: [Rect; 3],
    pub items: Vec<(Rect, Item)>,
}

fn width(item: Item) -> f32 {
    match item {
        Item::Logo => 32.0,
        Item::Title => 0.0, // lo da el texto medido
        Item::Clock => 50.0,
        Item::Date => 78.0,
        Item::Cpu | Item::Ram => 66.0,
        Item::Sep => 9.0,
        Item::Battery => 62.0,
        Item::Net | Item::Volume | Item::Snapt | Item::Control => 30.0,
    }
}

fn span(list: &[(Item, f32)]) -> f32 {
    if list.is_empty() { 0.0 } else { list.iter().map(|&(_, w)| w).sum::<f32>() + 2.0 * PAD }
}

fn row(x0: f32, list: &[(Item, f32)]) -> (Rect, Vec<(Rect, Item)>) {
    let mut x = x0 + PAD;
    let mut out = Vec::with_capacity(list.len());
    for &(it, w) in list {
        out.push((Rect { l: x, t: PILL_Y, r: x + w, b: PILL_Y + PILL_H }, it));
        x += w;
    }
    (Rect { l: x0, t: PILL_Y, r: x + PAD, b: PILL_Y + PILL_H }, out)
}

/// Coloca las tres islas en una barra de `w` DIP. `title_w` es el ancho medido del título (0 si
/// no hay). En pantallas estrechas se quita, por orden: la fecha, la RAM, la CPU, el botón de
/// captura, el título y, como último recurso, el reloj. Nada se solapa ni sale de la barra, y el
/// emblema, la red, el volumen y el centro de control siempre están.
pub fn layout(w: f32, s: &Status, title_w: f32) -> Layout {
    let fixed = |list: &[Item]| list.iter().map(|&i| (i, width(i))).collect::<Vec<_>>();
    let mut center = fixed(&[Item::Clock, Item::Date]);
    let mut right = fixed(&[Item::Cpu, Item::Ram, Item::Sep, Item::Net, Item::Volume]);
    if s.battery.is_some() {
        right.push((Item::Battery, width(Item::Battery)));
    }
    right.extend(fixed(&[Item::Snapt, Item::Control]));

    let fits = |center: &[(Item, f32)], right: &[(Item, f32)]| w - MARGIN - span(right) >= (w + span(center)) / 2.0 + GAP;
    for drop in [Item::Date, Item::Ram, Item::Cpu, Item::Snapt] {
        if fits(&center, &right) {
            break;
        }
        center.retain(|&(i, _)| i != drop);
        right.retain(|&(i, _)| i != drop);
        if !right.iter().any(|&(i, _)| matches!(i, Item::Cpu | Item::Ram)) {
            right.retain(|&(i, _)| i != Item::Sep);
        }
    }
    if !fits(&center, &right) {
        center.clear();
    }

    let logo = width(Item::Logo);
    let left_end = if center.is_empty() { w - MARGIN - span(&right) - GAP } else { (w - span(&center)) / 2.0 - GAP };
    let room = left_end - MARGIN - logo - 2.0 * PAD;
    let title = (title_w + 12.0).min(MAX_TITLE).min(room);
    let mut left = vec![(Item::Logo, logo)];
    if title_w > 0.0 && title >= MIN_TITLE {
        left.push((Item::Title, title));
    }

    let (lp, mut items) = row(MARGIN, &left);
    let (cp, ci) = row((w - span(&center)) / 2.0, &center);
    let (rp, ri) = row(w - MARGIN - span(&right), &right);
    items.extend(ci);
    items.extend(ri);
    // Sin reloj, su isla queda vacía y sin anchura (no se pinta ni recibe clics).
    let cp = if center.is_empty() { let x = (lp.r + rp.l) / 2.0; Rect { l: x, r: x, ..cp } } else { cp };
    Layout { pills: [lp, cp, rp], items }
}

pub fn hit(l: &Layout, x: f32, y: f32) -> Option<Item> {
    l.items.iter().filter(|&&(_, i)| i != Item::Sep).find(|(r, _)| r.contains(x, y)).map(|&(_, i)| i)
}

/// Lo que se alcanza con el teclado y lee Narrador, en el orden de la barra.
pub fn parts(l: &Layout, s: &Status, title: &str) -> Parts<Item> {
    let name = |it: Item| match it {
        Item::Logo => "KaelOS".into(),
        Item::Title => format!("Ventana activa: {title}"),
        Item::Clock => format!("Reloj, {}", s.clock),
        Item::Date => format!("Calendario, {}", s.date),
        Item::Cpu => format!("Procesador al {} %", s.cpu),
        Item::Ram => format!("Memoria al {} %", s.ram),
        Item::Net => match s.net {
            Net::Wifi => "Red: Wi-Fi",
            Net::Ethernet => "Red: cable",
            Net::None => "Red: sin conexión",
        }
        .into(),
        Item::Volume => match s.volume {
            Some((v, false)) => format!("Volumen al {v} %"),
            Some((_, true)) => "Volumen silenciado".into(),
            None => "Sin dispositivo de audio".into(),
        },
        Item::Battery => {
            let (pct, charging) = s.battery.unwrap_or((0, false));
            format!("Batería al {pct} %{}", if charging { ", cargando" } else { "" })
        }
        Item::Snapt => "Captura de pantalla".into(),
        Item::Control => "Centro de control".into(),
        Item::Sep => String::new(),
    };
    let part = |&(r, it): &(Rect, Item)| match it {
        Item::Title => (None, Part::new(r, Role::Text, name(it))),
        _ => (Some(it), Part::new(r, Role::Button, name(it))),
    };
    l.items.iter().filter(|i| i.1 != Item::Sep).map(part).collect()
}

/// Color de una carga 0–100: normal, media (≥70 %, ámbar) o crítica (≥90 %, rojo).
pub fn load_color(pct: u8) -> Color {
    match pct {
        0..70 => TEXT,
        70..90 => AMBER,
        _ => RED,
    }
}

/// Lo que cambia el dibujo además del estado.
pub struct Look<'a> {
    pub title: &'a str,
    pub hover: Option<Item>,
    /// Foco del teclado.
    pub focus: Option<Item>,
    /// Centro de control abierto: el emblema y su botón se ven activos.
    pub panel_open: bool,
    /// Opacidad de las islas (`canvas::surface_alpha`).
    pub alpha: f32,
}

/// Dibuja la barra entera.
pub fn draw(cx: &Canvas, l: &Layout, s: &Status, look: &Look) {
    let hovered_pill = look.hover.and_then(|h| l.items.iter().find(|&&(_, i)| i == h)).map(|&(r, _)| r);
    for &p in &l.pills {
        if p.r - p.l < 1.0 {
            continue;
        }
        let edge = if hovered_pill.is_some_and(|r| r.l >= p.l && r.r <= p.r) { BORDER_HOVER } else { BORDER };
        cx.round(p, PILL_H / 2.0, with_alpha(PILL, look.alpha), Some(edge));
    }
    for &(r, it) in &l.items {
        let active = look.panel_open && matches!(it, Item::Logo | Item::Control);
        if active || (look.hover == Some(it) && !matches!(it, Item::Title | Item::Sep)) {
            let inner = Rect { t: r.t + 3.0, b: r.b - 3.0, ..r };
            match (active, it) {
                (true, _) => cx.round(inner, (PILL_H - 6.0) / 2.0, with_alpha(VIOLET, 0.18), None),
                // Las cifras de carga pueden ir en rojo: sin relleno debajo para no bajar de AA.
                (false, Item::Cpu | Item::Ram) => cx.round(inner, (PILL_H - 6.0) / 2.0, with_alpha(PILL, 0.0), Some(BORDER_HOVER)),
                _ => cx.round(inner, (PILL_H - 6.0) / 2.0, HOVER, None),
            }
        }
        item(cx, r, it, s, look);
        if look.focus == Some(it) {
            cx.ring(Rect { t: r.t + 2.0, b: r.b - 2.0, ..r }, (PILL_H - 4.0) / 2.0);
        }
    }
}

/// Etiqueta corta en cian y cifra (ancho fijo) a la derecha.
fn metric(cx: &Canvas, r: Rect, label: &str, value: u8) {
    let split = r.l + 28.0;
    cx.text(Font::MonoSmall, Rect { l: r.l + 4.0, r: split, ..r }, label, CYAN);
    cx.text(Font::MonoSmall, Rect { l: split, r: r.r - 4.0, ..r }, &format!("{value}%"), load_color(value));
}

fn item(cx: &Canvas, r: Rect, it: Item, s: &Status, look: &Look) {
    let icon = |g: char, c| cx.icon(r, g, c);
    match it {
        Item::Logo => cx.kael_logo(r.center(), 16.0, VIOLET, 1.4),
        Item::Title => cx.text(Font::Title, Rect { l: r.l + 6.0, r: r.r - 6.0, ..r }, look.title, TEXT),
        Item::Clock => cx.text(Font::Mono, r, &s.clock, TEXT),
        Item::Date => cx.text(Font::MonoSmall, r, &s.date, MUTED),
        Item::Cpu => metric(cx, r, "CPU", s.cpu),
        Item::Ram => metric(cx, r, "RAM", s.ram),
        Item::Sep => {
            let x = (r.l + r.r) / 2.0;
            cx.line((x, r.t + 8.0), (x, r.b - 8.0), DOT, 1.0);
        }
        Item::Net => match s.net {
            Net::Wifi => icon('\u{E701}', EMERALD),
            Net::Ethernet => icon('\u{E839}', EMERALD),
            Net::None => icon('\u{E871}', MUTED),
        },
        Item::Volume => icon(volume_glyph(s.volume), if matches!(s.volume, Some((_, false))) { TEXT } else { MUTED }),
        Item::Battery => {
            let (pct, charging) = s.battery.unwrap_or((0, false));
            let step = (pct as usize + 5) / 10; // 0–10
            let g = match (charging, step) {
                (false, 10) => '\u{E83F}',
                (true, 10) => '\u{E83E}',
                (false, n) => char::from_u32(0xE850 + n as u32).unwrap_or('\u{E850}'),
                (true, n) => char::from_u32(0xE85A + n as u32).unwrap_or('\u{E85A}'),
            };
            let c = if charging { EMERALD } else if pct <= 10 { RED } else if pct <= 20 { AMBER } else { TEXT };
            cx.icon(Rect { r: r.l + 24.0, ..r }, g, c);
            cx.text(Font::MonoSmall, Rect { l: r.l + 24.0, r: r.r - 4.0, ..r }, &format!("{pct}%"), TEXT);
        }
        Item::Snapt => icon('\u{E7A8}', TEXT),
        Item::Control => icon('\u{E700}', if look.panel_open { VIOLET } else { TEXT }),
    }
}

/// Icono de volumen según nivel y silencio.
pub fn volume_glyph(v: Option<(u8, bool)>) -> char {
    match v {
        Some((_, true)) | None => '\u{E74F}',
        Some((v, false)) => ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'][volume_step(v)],
    }
}

/// 0 = casi nada … 3 = alto.
pub fn volume_step(v: u8) -> usize {
    match v {
        0 => 0,
        1..=33 => 1,
        34..=66 => 2,
        _ => 3,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::status::Net;

    pub fn status(battery: bool) -> Status {
        Status {
            clock: "17:24".into(),
            date: "mié 31 dic".into(),
            cpu: 5,
            ram: 48,
            net: Net::Wifi,
            volume: Some((50, false)),
            battery: battery.then_some((80, false)),
        }
    }

    fn assert_clean(l: &Layout, w: f32, what: &str) {
        let mut rects: Vec<Rect> = l.items.iter().map(|&(r, _)| r).collect();
        rects.sort_by(|a, b| a.l.total_cmp(&b.l));
        assert!(rects.windows(2).all(|p| p[0].r <= p[1].l + 0.01), "solape: {what}");
        assert!(rects.first().is_some_and(|r| r.l >= 0.0) && rects.last().is_some_and(|r| r.r <= w), "sale: {what}");
        let [a, b, c] = l.pills;
        let ok = if b.r - b.l < 1.0 { a.r + GAP <= c.l + 0.01 } else { a.r + GAP <= b.l + 0.01 && b.r + GAP <= c.l + 0.01 };
        assert!(ok, "islas pegadas: {what}");
        for &(r, it) in &l.items {
            assert!(r.l >= l.pills.iter().find(|p| r.l >= p.l && r.r <= p.r).map_or(f32::MAX, |p| p.l), "{it:?} fuera de su isla: {what}");
        }
        for must in [Item::Logo, Item::Net, Item::Volume, Item::Control] {
            assert!(l.items.iter().any(|&(_, i)| i == must), "falta {must:?}: {what}");
        }
    }

    /// Las 4 resoluciones pedidas a 100, 125 y 150 %, con y sin batería, sin título, con uno
    /// normal y con uno de 200 caracteres.
    #[test]
    fn se_maneja_con_teclado_y_se_entiende_de_oido() {
        for (w, battery) in [(1920.0, None), (1366.0, Some((80, true))), (800.0, Some((9, false)))] {
            let s = Status { battery, ..status(false) };
            let p = parts(&layout(w, &s, 200.0), &s, "Documento");
            crate::a11y::tests::se_entiende_de_oido(&p);
            crate::a11y::tests::tab_llega_a_todo(&p);
        }
    }

    #[test]
    fn resoluciones_y_escalados() {
        for px in [1366.0, 1920.0, 2560.0, 3840.0] {
            for scale in [1.0, 1.25, 1.5] {
                let w = px / scale;
                for battery in [false, true] {
                    for title_w in [0.0, 180.0, 200.0 * 7.0] {
                        let l = layout(w, &status(battery), title_w);
                        let what = format!("{px} px al {} %, batería {battery}, título {title_w}", scale * 100.0);
                        assert_clean(&l, w, &what);
                        // En todas ellas cabe todo: nada se quita salvo que el título se recorta.
                        for it in [Item::Clock, Item::Date, Item::Cpu, Item::Ram, Item::Snapt] {
                            assert!(l.items.iter().any(|&(_, i)| i == it), "{it:?} quitado: {what}");
                        }
                        let t = l.items.iter().find(|&&(_, i)| i == Item::Title).map(|&(r, _)| r.r - r.l);
                        assert_eq!(t.is_some(), title_w > 0.0, "{what}");
                        assert!(t.is_none_or(|t| t <= MAX_TITLE + 0.01), "título sin límite: {what}");
                        assert!(((l.pills[1].l + l.pills[1].r) / 2.0 - w / 2.0).abs() < 0.01, "reloj centrado: {what}");
                    }
                }
            }
        }
    }

    #[test]
    fn pantallas_estrechas_degradan_en_orden() {
        for w in [320.0, 480.0, 640.0, 700.0, 800.0, 911.0] {
            let l = layout(w, &status(true), 1400.0);
            assert_clean(&l, w, &format!("{w} DIP"));
        }
        let has = |w: f32, it: Item| layout(w, &status(false), 300.0).items.iter().any(|&(_, i)| i == it);
        // La fecha se va antes que la RAM, la RAM antes que la CPU, y el reloj el último.
        let first_without = |it: Item| (200..2000).map(|w| w as f32).rfind(|&w| !has(w, it)).unwrap_or(0.0);
        let (date, ram, cpu, clock) = (first_without(Item::Date), first_without(Item::Ram), first_without(Item::Cpu), first_without(Item::Clock));
        assert!(date >= ram && ram >= cpu && cpu >= clock, "orden: fecha {date}, RAM {ram}, CPU {cpu}, reloj {clock}");
        assert!(!has(1366.0 / 1.5, Item::Title) || has(1366.0 / 1.5, Item::Date));
    }

    #[test]
    fn cada_elemento_se_encuentra_por_su_posicion() {
        let l = layout(1920.0, &status(true), 200.0);
        for &(r, it) in &l.items {
            let found = hit(&l, (r.l + r.r) / 2.0, BAR_H / 2.0);
            if it == Item::Sep {
                assert_eq!(found, None, "el separador no recibe clics");
            } else {
                assert_eq!(found, Some(it));
            }
        }
        assert_eq!(hit(&l, 700.0, BAR_H / 2.0), None, "el hueco no es de nadie");
        assert!(!layout(1920.0, &status(false), 0.0).items.iter().any(|&(_, i)| i == Item::Battery), "sin batería no hay icono");
    }

    #[test]
    fn colores_de_carga() {
        assert_eq!([0, 69, 70, 89, 90, 100].map(|v| load_color(v) == TEXT), [true, true, false, false, false, false]);
        assert!(load_color(75) == AMBER && load_color(95) == RED);
    }

    #[test]
    fn pasos_de_volumen() {
        assert_eq!([0, 1, 33, 34, 66, 67, 100].map(volume_step), [0, 1, 1, 2, 2, 3, 3]);
    }
}
