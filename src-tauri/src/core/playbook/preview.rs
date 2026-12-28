//! Vista previa: valor actual frente a deseado de cada acción, y qué impediría
//! ejecutarla en **este** equipo. **Solo lee** (a través de `SystemApi`): no toma
//! snapshots ni escribe. Hardware, elevación y reglas anti-cheat se deciden aquí,
//! nunca en la interfaz.
//!
//! Cada acción se compara con el estado actual; no se simula el efecto de las
//! anteriores.

use crate::core::backup::{
    describe_target, format_reg_value, scheme_label, utf16_bytes, utf16_text, BackupEngine, BackupError, Hive, Target,
};
use crate::core::hardware::HardwareProfile;
use crate::core::platform::SystemApi;
use crate::core::playbook::allowed::PlanChoice;
use crate::core::playbook::model::{Mode, OemField, Step};
use crate::core::tweaks::catalog::{self, ChangeView};
use crate::core::tweaks::change::{read_value, DesiredValue};
use crate::core::tweaks::{Change, Desired, OptimizationTweak, RiskLevel};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io;
use winreg::enums::{KEY_READ, KEY_WOW64_64KEY, REG_SZ};

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const DESKTOP: &str = r"Control Panel\Desktop";
const OEM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation";
const COMPUTER_NAME: &str = r"SYSTEM\CurrentControlSet\Control\ComputerName\ComputerName";
/// Nombre de red (DNS) del equipo y dominio al que pertenece, si lo hay.
const TCPIP: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters";
/// Paquetes registrados para la cuenta actual (una subclave por paquete).
pub(super) use crate::core::platform::PACKAGES_KEY as PACKAGES;

/// Lo que no consta en el inventario anti-cheat se trata como precaución hasta
/// que se confirme otro veredicto.
const NO_VERDICT: &str = "Sin veredicto todavía: no consta en el inventario anti-cheat, así que se trata como precaución.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    WillChange,
    AlreadyOk,
    Blocked,
    NotApplicable,
    /// No se pudo leer: nunca se presenta como «ya está».
    Unknown,
}

/// Confirmación propia que exigirá la ejecución. El fichero no puede darla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confirmation {
    Advanced,
    Irreversible,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Posición en el playbook, desde 1.
    pub index: usize,
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub status: ItemStatus,
    /// Por qué está bloqueada, no aplica o no se pudo leer.
    pub reason: Option<String>,
    pub warnings: Vec<String>,
    pub risk: RiskLevel,
    pub anticheat_safe: bool,
    pub anticheat_notes: String,
    pub reversible: bool,
    /// Exige un punto de restauración reciente antes de ejecutarla (quitar apps).
    pub restore_point: bool,
    pub confirmation: Option<Confirmation>,
    pub requires_admin: bool,
    pub needs_reboot: bool,
    pub changes: Vec<ChangeView>,
}

#[cfg(test)]
#[derive(Debug, Default)]
pub struct Summary {
    pub will_change: usize,
    pub already_ok: usize,
    pub blocked: usize,
    pub not_applicable: usize,
    pub unknown: usize,
}

/// La vista previa entera: hoy solo la piden los tests, para comprobar `assess` sin ejecutar nada.
#[cfg(test)]
#[derive(Debug)]
pub struct Preview {
    pub items: Vec<Item>,
    pub summary: Summary,
    /// Hay cambios pendientes que no se podrán deshacer.
    pub requires_restore_point: bool,
}

pub struct Context<'a> {
    pub backup: &'a BackupEngine,
    pub hw: &'a HardwareProfile,
    pub elevated: bool,
}

// ───────────────────────────── Borradores ─────────────────────────────

/// Cómo se escribe un destino al ejecutar (la vista previa nunca lo usa).
#[derive(Clone)]
pub(super) enum Write {
    /// Un cambio del motor de tweaks: se respalda y se escribe como cualquier tweak.
    Change(Change),
    /// Texto que viene del playbook o de la app (datos OEM, nombre del equipo,
    /// ruta del fondo). `DesiredValue` solo admite cadenas fijas.
    Text { hive: Hive, path: &'static str, name: &'static str, text: String },
    /// Aplicación de la cuenta: no hay respaldo posible.
    App(&'static str),
}

/// Un destino leído. `target` es `None` cuando no es algo respaldable (apps).
pub(super) struct Row {
    pub(super) view: ChangeView,
    pub(super) target: Option<Target>,
    pub(super) write: Write,
}

/// Una acción descrita y leída, antes de decidir su estado.
struct Draft {
    kind: &'static str,
    title: String,
    detail: String,
    warnings: Vec<String>,
    risk: RiskLevel,
    anticheat_safe: bool,
    anticheat_notes: String,
    reversible: bool,
    restore_point: bool,
    requires_admin: bool,
    needs_reboot: bool,
    /// Afecta a la cuenta que ejecuta la app.
    user_scoped: bool,
    /// Solo en acciones `tweak`.
    tweak: Option<&'static dyn OptimizationTweak>,
    /// Por qué no corresponde a este equipo.
    unsupported: Option<String>,
    rows: Result<Vec<Row>, String>,
}

impl Draft {
    /// Acción propia de playbooks: reversible, sin veredicto anti-cheat.
    fn new(kind: &'static str, title: impl Into<String>, detail: impl Into<String>, risk: RiskLevel) -> Self {
        Draft {
            kind,
            title: title.into(),
            detail: detail.into(),
            warnings: Vec::new(),
            risk,
            anticheat_safe: false,
            anticheat_notes: NO_VERDICT.into(),
            reversible: true,
            restore_point: false,
            requires_admin: false,
            needs_reboot: false,
            user_scoped: false,
            tweak: None,
            unsupported: None,
            rows: Ok(Vec::new()),
        }
    }

    /// Lee los destinos; HKCU marca la acción como de usuario.
    fn read(mut self, rows: io::Result<Vec<Row>>) -> Self {
        if let Ok(rows) = &rows {
            self.user_scoped |= rows.iter().any(|r| matches!(r.target, Some(Target::Registry { hive: Hive::HKCU, .. })));
        }
        self.rows = rows.map_err(|e| e.to_string());
        self
    }
}

fn change_row(sys: &dyn SystemApi, change: Change) -> io::Result<Row> {
    Ok(Row { view: catalog::change_view(sys, &change)?, target: Some(change.target.clone()), write: Write::Change(change) })
}

/// Fila de una cadena que viene del playbook (`DesiredValue` solo admite fijas).
fn text_row(
    sys: &dyn SystemApi,
    hive: Hive,
    path: &'static str,
    value: &'static str,
    desired: &str,
    matches: impl Fn(Option<&str>) -> bool,
) -> io::Result<Row> {
    let current = read_value(sys, hive, path, value)?;
    let text = current.as_ref().filter(|raw| raw.vtype == REG_SZ).map(|raw| utf16_text(&raw.bytes));
    // Un valor de otro tipo nunca cuenta como satisfecho.
    let satisfied = if current.is_some() && text.is_none() { false } else { matches(text.as_deref()) };
    let target = Target::registry(hive, path, value);
    let (location, name) = describe_target(&target);
    Ok(Row {
        view: ChangeView {
            location,
            name,
            current: current.map_or_else(|| "(no existe)".into(), |v| format_reg_value(v.vtype as u32, &v.bytes)),
            desired: format_reg_value(REG_SZ as u32, &utf16_bytes(desired)),
            satisfied,
        },
        target: Some(target),
        write: Write::Text { hive, path, name: value, text: desired.to_string() },
    })
}

fn installed_packages(sys: &dyn SystemApi) -> io::Result<Vec<String>> {
    let (hive, path) = sys.reg_location(Hive::HKCU, PACKAGES);
    let key = hive.root().open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)?;
    key.enum_keys().collect()
}

/// `Nombre_Versión_Arquitectura_Recurso_Editor` → versión, si es ese paquete.
fn version_of<'a>(full_name: &'a str, package: &str) -> Option<&'a str> {
    let (name, rest) = full_name.split_once('_')?;
    name.eq_ignore_ascii_case(package).then(|| rest.split('_').next().unwrap_or(rest))
}

fn app_row(sys: &dyn SystemApi, package: &'static str) -> io::Result<Row> {
    let packages = installed_packages(sys)?;
    let version = packages.iter().find_map(|full| version_of(full, package));
    Ok(Row {
        view: ChangeView {
            location: "Aplicaciones de esta cuenta".into(),
            name: package.into(),
            current: version.map_or_else(|| "No instalada".into(), |v| format!("Instalada ({v})")),
            desired: "No instalada".into(),
            satisfied: version.is_none(),
        },
        target: None,
        write: Write::App(package),
    })
}

fn tweak_draft(id: &'static str, ctx: &Context) -> Draft {
    let sys = ctx.backup.system();
    // `parse()` solo deja pasar ids del catálogo.
    let (Ok(tweak), Ok(info)) = (catalog::handler(id), catalog::entry(id)) else {
        let mut draft = Draft::new("tweak", id, "", RiskLevel::Advanced);
        draft.unsupported = Some("este ajuste no existe en el catálogo".into());
        return draft;
    };
    let mut draft = Draft::new("tweak", &*info.name, &*info.description, tweak.risk_level());
    draft.warnings = info.warnings.clone();
    draft.anticheat_safe = tweak.anticheat_safe();
    draft.anticheat_notes = info.anticheat_notes.clone();
    draft.needs_reboot = tweak.needs_reboot();
    draft.requires_admin = info.requires.admin;
    draft.tweak = Some(tweak);
    if !ctx.hw.meets(&tweak.requirements()) {
        draft.unsupported = Some("el hardware o la versión de Windows no cumplen los requisitos".into());
        return draft;
    }
    match tweak.changes(sys) {
        Ok(changes) => {
            draft.requires_admin |= catalog::requires_admin(&changes);
            if changes.is_empty() {
                draft.unsupported = Some("no hay ningún destino compatible en este equipo".into());
            }
            draft.read(changes.into_iter().map(|c| change_row(sys, c)).collect())
        }
        Err(e) => {
            draft.rows = Err(e.to_string());
            draft
        }
    }
}

fn theme_changes(apps: Option<Mode>, system: Option<Mode>, transparency: Option<bool>) -> Vec<Change> {
    let value = |name: &str, on: bool| {
        // Sin el valor, Windows usa el tema claro y las transparencias.
        Change::registry(Hive::HKCU, PERSONALIZE, name, DesiredValue::Dword(u32::from(on)), on)
    };
    [
        apps.map(|m| value("AppsUseLightTheme", m == Mode::Light)),
        system.map(|m| value("SystemUsesLightTheme", m == Mode::Light)),
        transparency.map(|t| value("EnableTransparency", t)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Las tres filas de un fondo con imagen.
fn image_rows(sys: &dyn SystemApi, path: &str) -> io::Result<Vec<Row>> {
    Ok(vec![
        text_row(sys, Hive::HKCU, DESKTOP, "WallPaper", path, |c| c.is_some_and(|c| c.eq_ignore_ascii_case(path)))?,
        // «Rellenar» y sin mosaico: la imagen cubre la pantalla.
        text_row(sys, Hive::HKCU, DESKTOP, "WallpaperStyle", "10", |c| c == Some("10"))?,
        text_row(sys, Hive::HKCU, DESKTOP, "TileWallpaper", "0", |c| c == Some("0"))?,
    ])
}

/// El nombre se escribe donde lo lee el arranque: `ComputerName` (NetBIOS, en
/// mayúsculas) y el nombre de red (`NV Hostname`). Se aplica al reiniciar.
fn computer_rows(sys: &dyn SystemApi, name: &str) -> io::Result<Vec<Row>> {
    let same = |c: Option<&str>| c.is_some_and(|c| c.eq_ignore_ascii_case(name));
    Ok(vec![
        text_row(sys, Hive::HKLM, COMPUTER_NAME, "ComputerName", &name.to_ascii_uppercase(), same)?,
        text_row(sys, Hive::HKLM, TCPIP, "NV Hostname", name, same)?,
    ])
}

fn oem_rows(sys: &dyn SystemApi, fields: &[(OemField, String)]) -> io::Result<Vec<Row>> {
    fields
        .iter()
        .map(|(field, text)| text_row(sys, Hive::HKLM, OEM, field.value_name(), text, |c| c == Some(text.as_str())))
        .collect()
}

fn plan_draft(plan: PlanChoice, ctx: &Context) -> Draft {
    let sys = ctx.backup.system();
    let guid = plan.guid();
    let name = scheme_label(guid);
    let risk = if plan == PlanChoice::HighPerformance { RiskLevel::Moderate } else { RiskLevel::Safe };
    let mut draft = Draft::new("power_plan", format!("Activar el plan «{name}»"), "Cambia el plan de energía activo sin modificarlo.", risk);
    // Los planes de energía están en la lista verde anti-cheat.
    draft.anticheat_safe = true;
    draft.anticheat_notes = "Solo cambia el plan activo de Windows.".into();
    draft.requires_admin = true;
    if plan == PlanChoice::HighPerformance {
        draft.warnings.push("Aumenta el consumo y la temperatura; en portátil acorta la batería.".into());
        if ctx.hw.cpu.asymmetric_x3d() {
            draft.unsupported = Some("en Ryzen X3D de dos CCD este plan estorba al reparto entre núcleos".into());
            return draft;
        }
    }
    match sys.power_scheme_exists(guid) {
        Ok(false) => {
            draft.unsupported = Some("este equipo no tiene ese plan de energía".into());
            draft
        }
        Ok(true) => draft.read(sys.active_power_scheme().map(|active| {
            vec![Row {
                view: ChangeView {
                    location: "Energía".into(),
                    name: "Plan activo".into(),
                    current: scheme_label(active),
                    desired: name,
                    satisfied: active == guid,
                },
                target: Some(Target::ActivePowerScheme { managed: guid }),
                write: Write::Change(Change {
                    target: Target::ActivePowerScheme { managed: guid },
                    desired: Desired::ActivePlan(guid),
                }),
            }]
        })),
        Err(e) => draft.read(Err(e)),
    }
}

fn draft(step: &Step, ctx: &Context) -> Draft {
    let sys = ctx.backup.system();
    match step {
        Step::Tweak(id) => tweak_draft(id, ctx),
        Step::Registry { setting, value } => {
            let mut draft = Draft::new("registry", setting.label, "Preferencia de Windows.", RiskLevel::Safe);
            draft.requires_admin = setting.hive == Hive::HKLM;
            if setting.min_build.is_some_and(|build| ctx.hw.os.build < build) {
                draft.unsupported = Some("la versión de Windows no admite este ajuste".into());
                return draft;
            }
            let change = Change::registry(setting.hive, setting.path, setting.value, *value, false);
            draft.read(change_row(sys, change).map(|row| vec![row]))
        }
        Step::DisableService(choice) => {
            let mut draft =
                Draft::new("disable_service", format!("Desactivar «{}»", choice.label), choice.detail, RiskLevel::Moderate);
            draft.requires_admin = true;
            let change = Change { target: Target::Service { name: choice.name.into() }, desired: Desired::ServiceDisabled };
            match sys.service_config(choice.name) {
                Ok(None) => {
                    draft.unsupported = Some("el servicio no está instalado en este equipo".into());
                    draft
                }
                Ok(Some(_)) => draft.read(change_row(sys, change).map(|row| vec![row])),
                Err(e) => draft.read(Err(e)),
            }
        }
        Step::PowerPlan(plan) => plan_draft(*plan, ctx),
        Step::RemoveApp(choice) => {
            let mut draft = Draft::new(
                "remove_app",
                format!("Quitar «{}»", choice.label),
                "Desinstala una aplicación incluida con Windows.",
                RiskLevel::Moderate,
            );
            draft.reversible = false;
            draft.restore_point = true;
            draft.user_scoped = true;
            draft.warnings.push("No se puede deshacer desde la app: habría que reinstalarla desde la tienda.".into());
            draft.read(app_row(sys, choice.package).map(|row| vec![row]))
        }
        Step::Theme { apps, system, transparency } => {
            let draft = Draft::new("theme", "Tema de Windows", "Colores de las aplicaciones y de la barra de tareas.", RiskLevel::Safe);
            draft.read(theme_changes(*apps, *system, *transparency).into_iter().map(|c| change_row(sys, c)).collect())
        }
        Step::Wallpaper => Draft::new("wallpaper", "Fondo de escritorio", "El fondo de KaelOS.", RiskLevel::Safe)
            .read(sys.bundled_wallpaper_path().and_then(|path| image_rows(sys, &path))),
        Step::OemInfo(fields) => {
            let mut draft = Draft::new(
                "oem_info",
                "Información del equipo (OEM)",
                "Lo que Windows muestra en Sistema > Información.",
                RiskLevel::Safe,
            );
            draft.requires_admin = true;
            draft.read(oem_rows(sys, fields))
        }
        Step::ComputerName(name) => {
            let mut draft = Draft::new("computer_name", "Nombre del equipo", "Cómo se identifica en la red.", RiskLevel::Moderate);
            draft.requires_admin = true;
            draft.needs_reboot = true;
            draft.warnings.push("Puede romper accesos a carpetas o impresoras compartidas por el nombre anterior.".into());
            let domain = read_value(sys, Hive::HKLM, TCPIP, "Domain")
                .ok()
                .flatten()
                .filter(|raw| raw.vtype == REG_SZ)
                .map(|raw| utf16_text(&raw.bytes))
                .unwrap_or_default();
            if !domain.trim().is_empty() {
                // Renombrar así un equipo de dominio rompe su relación de confianza.
                draft.unsupported = Some("el equipo tiene sufijo de dominio: no se renombra desde un playbook".into());
                return draft;
            }
            draft.read(computer_rows(sys, name))
        }
    }
}

// ───────────────────────────── Decisión ─────────────────────────────

/// Prefijo del dueño de los respaldos de las acciones propias de un playbook
/// (las acciones `tweak` conservan el id del tweak).
pub(super) const OWNER_PREFIX: &str = "playbook:";

fn tweak_name(id: &str) -> String {
    match id.strip_prefix(OWNER_PREFIX) {
        Some(playbook) => format!("playbook {playbook}"),
        None => catalog::entry(id).map_or(id, |e| &e.name).to_string(),
    }
}

/// Respaldos vivos que impedirían escribir los destinos pendientes.
fn ownership(draft: &Draft, rows: &[Row], backup: &BackupEngine) -> Result<(Option<String>, Vec<String>), BackupError> {
    let own = draft.tweak.map(|t| t.id());
    let group = draft.tweak.and_then(|t| t.group());
    let (mut pending, mut modified) = (0usize, 0usize);
    let mut notes = Vec::new();
    for row in rows.iter().filter(|r| !r.view.satisfied) {
        pending += 1;
        let Some(snapshot) = row.target.as_ref().map(|t| backup.active_snapshot(t)).transpose()?.flatten() else {
            continue;
        };
        let owner = snapshot.tweak_id.as_str();
        if Some(owner) == own {
            modified += 1;
        } else if group.is_some() && catalog::handler(owner).is_ok_and(|o| o.group() == group) {
            notes.push(format!("Sustituye a «{}», que se restaurará antes.", tweak_name(owner)));
        } else {
            let reason = format!("«{}» ya tiene respaldado este destino: restáuralo antes", tweak_name(owner));
            return Ok((Some(reason), notes));
        }
    }
    notes.dedup();
    let reason = (pending > 0 && pending == modified)
        .then(|| "ya se aplicó y otro programa lo cambió: restáuralo antes".to_string());
    Ok((reason, notes))
}

/// Una acción juzgada: lo que se enseña y lo que haría falta para ejecutarla.
pub(super) struct Judged {
    pub item: Item,
    pub rows: Vec<Row>,
}

/// Lee y juzga una acción. La vista previa y la ejecución usan **esta misma**
/// decisión, así que lo que se enseñó es lo que se ejecuta (y se revalida justo
/// antes de cada paso).
pub(super) fn assess(
    index: usize,
    step: &Step,
    ctx: &Context,
    claimed: &mut BTreeMap<String, usize>,
) -> Result<Judged, BackupError> {
    judge(index, draft(step, ctx), ctx, claimed)
}

/// `claimed`: destino → número de la primera acción que lo toca.
fn judge(
    index: usize,
    mut draft: Draft,
    ctx: &Context,
    claimed: &mut BTreeMap<String, usize>,
) -> Result<Judged, BackupError> {
    let sys = ctx.backup.system();
    let rows = std::mem::replace(&mut draft.rows, Ok(Vec::new()));
    let mut warnings = std::mem::take(&mut draft.warnings);

    let (status, reason, rows) = if let Some(reason) = draft.unsupported.take() {
        (ItemStatus::NotApplicable, Some(reason), Vec::new())
    } else {
        match rows {
            Err(error) => (ItemStatus::Unknown, Some(error), Vec::new()),
            Ok(rows) => {
                let mut clash = None;
                for target in rows.iter().filter_map(|r| r.target.as_ref()) {
                    let first = *claimed.entry(target.canonical_key()).or_insert(index);
                    if first != index {
                        clash = Some(format!("toca lo mismo que la acción {first}"));
                    }
                }
                let account = if draft.user_scoped { sys.foreign_session_user() } else { None };
                let (status, reason) = if let Some(reason) = clash {
                    (ItemStatus::Blocked, Some(reason))
                } else if rows.iter().all(|r| r.view.satisfied) {
                    (ItemStatus::AlreadyOk, None)
                } else if let Some(user) = account {
                    let reason = format!("la app usa otra cuenta de administrador y cambiaría la suya, no la de {user}");
                    (ItemStatus::Blocked, Some(reason))
                } else if draft.requires_admin && !ctx.elevated {
                    (ItemStatus::Blocked, Some("requiere ejecutar KaelOS como administrador".into()))
                } else {
                    let (owned, notes) = ownership(&draft, &rows, ctx.backup)?;
                    warnings.extend(notes);
                    match owned.map_or_else(|| draft.tweak.map_or(Ok(None), |t| t.blocked(sys)), |r| Ok(Some(r))) {
                        Ok(Some(reason)) => (ItemStatus::Blocked, Some(reason)),
                        Ok(None) => (ItemStatus::WillChange, None),
                        Err(e) => (ItemStatus::Unknown, Some(e.to_string())),
                    }
                };
                (status, reason, rows)
            }
        }
    };

    let confirmation = if draft.risk == RiskLevel::Advanced {
        Some(Confirmation::Advanced)
    } else if !draft.reversible {
        Some(Confirmation::Irreversible)
    } else {
        None
    };
    let item = Item {
        index,
        kind: draft.kind,
        title: draft.title,
        detail: draft.detail,
        status,
        reason,
        warnings,
        risk: draft.risk,
        anticheat_safe: draft.anticheat_safe,
        anticheat_notes: draft.anticheat_notes,
        reversible: draft.reversible,
        restore_point: draft.restore_point,
        confirmation,
        requires_admin: draft.requires_admin,
        needs_reboot: draft.needs_reboot,
        changes: rows.iter().map(|r| r.view.clone()).collect(),
    };
    Ok(Judged { item, rows })
}

#[cfg(test)]
/// ¿Queda algo por cambiar? (aunque ahora mismo esté bloqueado o no se lea).
fn pending(item: &Item) -> bool {
    !matches!(item.status, ItemStatus::AlreadyOk | ItemStatus::NotApplicable)
}

#[cfg(test)]
pub fn preview(playbook: &super::Playbook, ctx: &Context) -> Result<Preview, BackupError> {
    let mut claimed = BTreeMap::new();
    let items = playbook
        .steps
        .iter()
        .enumerate()
        .map(|(i, step)| assess(i + 1, step, ctx, &mut claimed).map(|judged| judged.item))
        .collect::<Result<Vec<_>, _>>()?;
    let mut summary = Summary::default();
    for item in &items {
        *match item.status {
            ItemStatus::WillChange => &mut summary.will_change,
            ItemStatus::AlreadyOk => &mut summary.already_ok,
            ItemStatus::Blocked => &mut summary.blocked,
            ItemStatus::NotApplicable => &mut summary.not_applicable,
            ItemStatus::Unknown => &mut summary.unknown,
        } += 1;
    }
    Ok(Preview {
        requires_restore_point: items.iter().any(|i| i.restore_point && pending(i)),
        summary,
        items,
    })
}
