//! Ejecución reversible de un playbook en el sistema en marcha.
//!
//! **Misma decisión que la vista previa.** Antes de cada paso se vuelve a leer y
//! juzgar con `preview::assess` (hardware, elevación, cuenta, choques, dueños de
//! respaldo, bloqueo propio del tweak): solo se ejecuta lo que sigue en «cambiaría».
//! Lo que el usuario vio no es una promesa, es una condición que se revalida.
//!
//! **Todo pasa por `BackupEngine`.**
//! - Las acciones `tweak` usan `catalog::apply_confirmed`, como cualquier ajuste.
//! - El resto (Registro permitido, servicios, energía, tema, fondo, datos OEM,
//!   nombre del equipo) respalda **todos** sus destinos en una transacción antes de
//!   escribir el primero, bajo el dueño `playbook:<id>`; si una escritura falla se
//!   restaura lo ya escrito.
//! - Quitar una aplicación no tiene respaldo posible: exige confirmación aparte y
//!   un punto de restauración reciente, y nunca la da el fichero.
//!
//! Deshacer es cosa de «Copias de seguridad»: cada cambio tiene allí su respaldo.

use crate::core::backup::{utf16_bytes, BackupEngine, BackupError, Hive, Target};
use crate::core::platform::{self, SystemApi};
use crate::core::playbook::model::{Info, Playbook, Step};
use crate::core::playbook::preview::{assess, Confirmation, Context, ItemStatus, Judged, Row, Write, OWNER_PREFIX};
use crate::core::tweaks::{catalog, ApplyOutcome, RiskLevel, TweakError};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io;
use winreg::enums::{KEY_SET_VALUE, KEY_WOW64_64KEY, REG_SZ};
use winreg::RegValue;

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// El usuario aceptó en dos pasos los riesgos de los ajustes avanzados.
    pub confirm_advanced: bool,
    /// El usuario aceptó que lo irreversible (quitar apps) no se puede deshacer.
    pub confirm_irreversible: bool,
    /// Primer arranque de una instalación nueva (`--firstboot`): no hay nada que proteger,
    /// así que no se exige punto de restauración. Nunca lo activa la interfaz.
    pub fresh_install: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepOutcome {
    Applied,
    /// Ya estaba así: no se escribió nada.
    Unchanged,
    /// No se puede en este equipo o ahora mismo (nada cambió).
    Skipped,
    /// Falló la escritura; lo que ese paso había escrito quedó restaurado.
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepReport {
    pub index: usize,
    pub kind: &'static str,
    pub title: String,
    pub outcome: StepOutcome,
    pub detail: Option<String>,
    pub needs_reboot: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    pub playbook: Info,
    pub steps: Vec<StepReport>,
    /// Copia de `backups.db` tomada antes de empezar.
    pub database_copy: Option<String>,
}

enum Done {
    Applied,
    Unchanged,
}

enum Stop {
    Skipped(String),
    Failed(String),
}

fn failed(e: impl ToString) -> Stop {
    Stop::Failed(e.to_string())
}

pub fn owner_of(playbook_id: &str) -> String {
    format!("{OWNER_PREFIX}{playbook_id}")
}

pub(crate) fn write_text(sys: &dyn SystemApi, hive: Hive, path: &str, name: &str, text: &str) -> io::Result<()> {
    let (hive, path) = sys.reg_location(hive, path);
    platform::check_registry_write(hive, &path);
    // Si la clave es nueva, el snapshot ya anotó desde dónde borrarla.
    let (key, _) = hive.root().create_subkey_with_flags(path, KEY_SET_VALUE | KEY_WOW64_64KEY)?;
    key.set_raw_value(name, &RegValue { bytes: Cow::Owned(utf16_bytes(text)), vtype: REG_SZ })
}

/// Respalda todos los destinos pendientes en una transacción y los escribe en
/// orden; si uno falla, restaura en orden inverso.
fn apply_rows(backup: &BackupEngine, owner: &str, rows: &[Row]) -> Result<Done, Stop> {
    let sys = backup.system();
    let mut pending: Vec<(&Row, Target)> = Vec::new();
    for row in rows.iter().filter(|r| !r.view.satisfied) {
        let Some(target) = &row.target else { continue };
        if let Write::Change(change) = &row.write {
            change.validate().map_err(failed)?;
        }
        match backup.active_snapshot(target).map_err(failed)? {
            // Nunca un segundo snapshot: capturaría el valor ya modificado.
            Some(s) if s.tweak_id == owner => {}
            Some(s) => return Err(Stop::Skipped(format!("«{}» ya tiene respaldado este destino", s.tweak_id))),
            None => pending.push((row, target.clone())),
        }
    }
    if pending.is_empty() {
        return Ok(Done::Unchanged);
    }
    let targets: Vec<Target> = pending.iter().map(|(_, t)| t.clone()).collect();
    // Regla de oro: todos los respaldos confirmados ANTES de la primera escritura.
    let snaps = backup.snapshot_many(owner, &targets).map_err(failed)?;
    for (row, _) in &pending {
        let written = match &row.write {
            Write::Change(change) => change.write(sys),
            Write::Text { hive, path, name, text } => write_text(sys, *hive, path, name, text),
            Write::App(_) => Err(io::Error::other("una aplicación no tiene destino respaldable")),
        };
        if let Err(source) = written {
            let message = source.to_string();
            backup.abort_many(&snaps, &message).map_err(failed)?;
            return Err(Stop::Failed(message));
        }
    }
    for snap in &snaps {
        backup.mark_applied(snap).map_err(failed)?;
    }
    Ok(Done::Applied)
}

fn execute(step: &Step, judged: &Judged, owner: &str, ctx: &Context, opts: &Options) -> Result<Done, Stop> {
    if let Step::Tweak(id) = step {
        if judged.item.risk == RiskLevel::Advanced && !opts.confirm_advanced {
            return Err(Stop::Skipped("exige la confirmación en dos pasos de los ajustes avanzados".into()));
        }
        return match catalog::apply_confirmed(id, ctx.backup, ctx.hw, ctx.elevated) {
            Ok(ApplyOutcome::Applied) => Ok(Done::Applied),
            Ok(ApplyOutcome::AlreadyApplied | ApplyOutcome::AlreadyInDesiredState) => Ok(Done::Unchanged),
            Err(
                e @ (TweakError::NotApplicable(_)
                | TweakError::Blocked(_)
                | TweakError::NeedsElevation
                | TweakError::TargetOwnedBy(_)),
            ) => Err(Stop::Skipped(e.to_string())),
            Err(e) => Err(failed(e)),
        };
    }
    if judged.item.confirmation == Some(Confirmation::Irreversible) {
        if !opts.confirm_irreversible {
            return Err(Stop::Skipped("no se puede deshacer: falta tu confirmación aparte".into()));
        }
        if judged.item.restore_point && !opts.fresh_install && !ctx.backup.has_recent_restore_point().map_err(failed)? {
            return Err(Stop::Skipped("crea antes un punto de restauración (hace falta uno de las últimas 24 h)".into()));
        }
    }
    if matches!(step, Step::Wallpaper) {
        // El fondo viaja en el binario: se deja en la carpeta de datos antes de apuntar a él.
        ctx.backup.system().install_bundled_wallpaper().map_err(failed)?;
    }
    if let [Row { write: Write::App(package), .. }] = judged.rows.as_slice() {
        // Sin respaldo posible: por eso el punto de restauración y la confirmación.
        return match ctx.backup.system().remove_app(package) {
            Ok(()) => Ok(Done::Applied),
            // El Registro de la cuenta sigue listando un rato las apps ya quitadas para todos los
            // usuarios (Remove-Bloat del Playbook): si Windows dice que no está, ya se cumple.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Done::Unchanged),
            Err(e) => Err(failed(e)),
        };
    }
    apply_rows(ctx.backup, owner, &judged.rows)
}

/// Avisa al escritorio tras un tema o un fondo; un fallo aquí no deshace nada.
fn refresh_after(step: &Step, sys: &dyn SystemApi) -> Option<String> {
    let wallpaper = match step {
        Step::Theme { .. } => false,
        Step::Wallpaper => true,
        _ => return None,
    };
    sys.refresh_desktop(wallpaper)
        .err()
        .map(|e| format!("Aplicado, pero Windows no pudo refrescar el escritorio ({e}): se verá al volver a iniciar sesión."))
}

/// Ejecuta el playbook. `progress(hechos, total, nombre)` se llama antes de cada paso.
pub fn run(
    playbook: &Playbook,
    ctx: &Context,
    opts: &Options,
    mut progress: impl FnMut(usize, usize, &str),
) -> Result<RunReport, BackupError> {
    let owner = owner_of(&playbook.info().id);
    // Si no se puede copiar la base de datos, no se empieza el lote.
    let database_copy = ctx.backup.archive()?.map(|p| p.display().to_string());
    let total = playbook.steps.len();
    let mut claimed = BTreeMap::new();
    let mut steps = Vec::with_capacity(total);

    for (position, step) in playbook.steps.iter().enumerate() {
        let judged = assess(position + 1, step, ctx, &mut claimed)?;
        progress(position, total, &judged.item.title);
        let mut detail = judged.item.reason.clone();
        let outcome = match judged.item.status {
            ItemStatus::AlreadyOk => StepOutcome::Unchanged,
            ItemStatus::NotApplicable | ItemStatus::Blocked | ItemStatus::Unknown => StepOutcome::Skipped,
            ItemStatus::WillChange => match execute(step, &judged, &owner, ctx, opts) {
                Ok(Done::Applied) => {
                    detail = refresh_after(step, ctx.backup.system()).or(detail);
                    StepOutcome::Applied
                }
                Ok(Done::Unchanged) => StepOutcome::Unchanged,
                Err(Stop::Skipped(reason)) => {
                    detail = Some(reason);
                    StepOutcome::Skipped
                }
                Err(Stop::Failed(reason)) => {
                    detail = Some(reason);
                    StepOutcome::Failed
                }
            },
        };
        steps.push(StepReport {
            index: position + 1,
            kind: judged.item.kind,
            title: judged.item.title,
            outcome,
            detail,
            needs_reboot: judged.item.needs_reboot,
        });
    }
    Ok(RunReport { playbook: playbook.info().clone(), steps, database_copy })
}
