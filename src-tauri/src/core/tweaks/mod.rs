//! Catálogo modular de optimizaciones. Cada tweak describe **qué** destinos
//! cambia (`changes`) y el trait aporta el flujo, igual para todos:
//! ningún tweak puede escribir sin que antes exista su snapshot.

pub mod catalog;
pub mod change;
pub mod gpu_msi;
pub mod input;
pub mod network;
pub mod power;
pub mod registry;
pub mod services;

use crate::core::backup::{BackupEngine, BackupError, Hive, Target};
use crate::core::platform::SystemApi;
use serde::{Deserialize, Serialize};
use std::io;

pub use change::{Change, Desired};

/// Verde / Ámbar / Rojo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    Safe,
    Moderate,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyOutcome {
    /// Se tomó snapshot y se escribió.
    Applied,
    /// Este tweak ya tenía sus respaldos vivos: no se hace nada.
    AlreadyApplied,
    /// El sistema ya estaba como queríamos: ni snapshot ni escritura.
    AlreadyInDesiredState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum GpuVendor {
    #[serde(alias = "nvidia")]
    Nvidia,
    #[serde(alias = "amd")]
    Amd,
    #[serde(alias = "intel")]
    Intel,
}

/// Requisitos de hardware/SO: `None` = indiferente.
/// `hardware.rs` decide si un tweak se muestra y se ejecuta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Requirements {
    pub gpu_vendor: Option<GpuVendor>,
    pub hybrid_cpu: Option<bool>,
    pub multi_l3: Option<bool>,
    pub asymmetric_x3d: Option<bool>,
    pub min_windows_build: Option<u32>,
    /// `Some(true)` = solo sobremesa.
    pub desktop: Option<bool>,
}

impl Requirements {
    pub const NONE: Self = Self {
        gpu_vendor: None,
        hybrid_cpu: None,
        multi_l3: None,
        asymmetric_x3d: None,
        min_windows_build: None,
        desktop: None,
    };
}

/// Datos fijos de un tweak. Deben coincidir con `data/tweaks_catalog.json`.
#[derive(Debug, Clone, Copy)]
pub struct Meta {
    /// Estable para siempre: `<categoria>.<area>.<accion>`.
    pub id: &'static str,
    pub risk: RiskLevel,
    /// No toca nada de lo que dependen los anti-cheats conocidos.
    pub anticheat_safe: bool,
    pub requirements: Requirements,
    pub needs_reboot: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum TweakError {
    #[error(transparent)]
    Backup(BackupError),
    #[error("{tweak}: {source}")]
    Io {
        tweak: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("el destino ya pertenece al tweak `{0}`: restáuralo antes")]
    TargetOwnedBy(String),
    #[error("valor no válido: {0}")]
    InvalidValue(String),
    #[error("no aplicable en este equipo: {0}")]
    NotApplicable(String),
    #[error("{0}")]
    Blocked(String),
    #[error("requiere ejecutar KaelOS como administrador")]
    NeedsElevation,
    #[error("este ajuste avanzado exige confirmar sus riesgos en dos pasos")]
    NeedsConfirmation,
    #[error("no se pudo restaurar todo: {0}")]
    Restore(String),
    #[error("no existe el tweak `{0}`")]
    Unknown(String),
}

impl TweakError {
    /// `map_err(TweakError::io(self.id()))`
    pub fn io(tweak: &'static str) -> impl Fn(io::Error) -> TweakError {
        move |source| TweakError::Io { tweak, source }
    }
}

impl From<BackupError> for TweakError {
    fn from(e: BackupError) -> Self {
        match e {
            BackupError::TargetOwned { owner, .. } => TweakError::TargetOwnedBy(owner),
            e => TweakError::Backup(e),
        }
    }
}

/// Elevada con otra cuenta, `HKCU` es el del administrador y no el de quien usa
/// el equipo: esos cambios no se hacen.
pub(crate) fn account_block(sys: &dyn SystemApi, changes: &[Change]) -> Option<String> {
    if !changes.iter().any(|c| matches!(c.target, Target::Registry { hive: Hive::HKCU, .. })) {
        return None;
    }
    sys.foreign_session_user().map(|user| {
        format!(
            "La app se ejecuta con otra cuenta de administrador: este ajuste cambiaría su configuración y no la de {user}. Aplícalo desde una sesión iniciada con una cuenta administradora."
        )
    })
}

pub trait OptimizationTweak: Send + Sync {
    fn meta(&self) -> &Meta;

    /// Destinos y estado deseado en **este** equipo. Vacío = no aplicable.
    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError>;

    /// Motivo por el que ahora mismo no se puede escribir (aunque sea aplicable).
    fn blocked(&self, _sys: &dyn SystemApi) -> Result<Option<String>, TweakError> {
        Ok(None)
    }

    /// Opciones excluyentes entre sí (p. ej. proveedor DNS).
    fn group(&self) -> Option<&'static str> {
        None
    }

    fn id(&self) -> &'static str {
        self.meta().id
    }
    fn risk_level(&self) -> RiskLevel {
        self.meta().risk
    }
    fn anticheat_safe(&self) -> bool {
        self.meta().anticheat_safe
    }
    fn requirements(&self) -> Requirements {
        self.meta().requirements
    }
    fn needs_reboot(&self) -> bool {
        self.meta().needs_reboot
    }

    #[cfg(test)]
    fn is_applied(&self, sys: &dyn SystemApi) -> Result<bool, TweakError> {
        let changes = self.changes(sys)?;
        for c in &changes {
            if !c.is_satisfied(sys).map_err(TweakError::io(self.id()))? {
                return Ok(false);
            }
        }
        Ok(!changes.is_empty())
    }

    /// Flujo único: comprobar dueños → snapshot de todo (una transacción) →
    /// escribir en orden → si algo falla, restaurar en orden inverso.
    fn apply(&self, backup: &BackupEngine) -> Result<ApplyOutcome, TweakError> {
        let sys = backup.system();
        let changes = self.changes(sys)?;
        if changes.is_empty() {
            return Err(TweakError::NotApplicable("no hay ningún destino compatible".into()));
        }
        let mut pending = Vec::new();
        let mut owned = false;
        for change in changes {
            change.validate()?;
            match backup.active_snapshot(&change.target)? {
                // Nunca un segundo snapshot: capturaría el valor ya modificado.
                Some(s) if s.tweak_id == self.id() => owned = true,
                Some(s) => return Err(TweakError::TargetOwnedBy(s.tweak_id)),
                None => {
                    if !change.is_satisfied(sys).map_err(TweakError::io(self.id()))? {
                        pending.push(change);
                    }
                }
            }
        }
        if pending.is_empty() {
            return Ok(if owned { ApplyOutcome::AlreadyApplied } else { ApplyOutcome::AlreadyInDesiredState });
        }
        if let Some(reason) = account_block(sys, &pending) {
            return Err(TweakError::Blocked(reason));
        }
        if let Some(reason) = self.blocked(sys)? {
            return Err(TweakError::Blocked(reason));
        }
        let targets: Vec<Target> = pending.iter().map(|c| c.target.clone()).collect();
        // Regla de oro: todos los respaldos confirmados ANTES de la primera escritura.
        let snaps = backup.snapshot_many(self.id(), &targets)?;
        for change in &pending {
            if let Err(source) = change.write(sys) {
                let error = TweakError::Io { tweak: self.id(), source };
                backup.abort_many(&snaps, &error.to_string())?;
                return Err(error);
            }
        }
        for snap in &snaps {
            backup.mark_applied(snap)?;
        }
        Ok(ApplyOutcome::Applied)
    }

    /// Restaura lo que este tweak respaldó (aunque los destinos del equipo hayan
    /// cambiado desde entonces). Nunca toca lo que no cambió él.
    fn revert(&self, backup: &BackupEngine) -> Result<(), TweakError> {
        let summary = backup.restore_tweak(self.id())?;
        if let Some((id, message)) = summary.failed.first() {
            return Err(TweakError::Restore(format!("respaldo #{id}: {message}")));
        }
        if summary.restored.is_empty() {
            for change in self.changes(backup.system()).unwrap_or_default() {
                if let Some(s) = backup.active_snapshot(&change.target)? {
                    return Err(TweakError::TargetOwnedBy(s.tweak_id));
                }
            }
        }
        Ok(())
    }
}
