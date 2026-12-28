//! Playbooks: una lista declarativa de cambios sobre un Windows.
//!
//! - `parse`: de JSON a un `Playbook` válido, o nada.
//! - `allowed`: las listas cerradas de lo que se puede nombrar.
//! - `preview`: valor actual frente a deseado en este equipo, sin escribir.
//!
//! - `run`: ejecución reversible (6.2). Revalida cada paso con la misma decisión
//!   de la vista previa y pasa todo por `BackupEngine`.
//!
//! Formato: `data/playbooks/README.md`.

pub mod allowed;
mod model;
mod parse;
mod preview;
pub mod run;

#[cfg(test)]
mod tests;

pub use model::Playbook;
pub use parse::{parse, FORMAT_VERSION, MAX_BYTES};
pub use preview::Context;

use std::sync::OnceLock;

#[derive(Debug, thiserror::Error)]
pub enum PlaybookError {
    #[error("el playbook supera los {} KB", MAX_BYTES / 1024)]
    TooLarge,
    #[error("no es un playbook válido: {0}")]
    Syntax(String),
    #[error("versión de formato {0} no admitida (esta app entiende la {FORMAT_VERSION})")]
    UnsupportedVersion(u64),
    #[error("playbook rechazado:\n- {}", .0.join("\n- "))]
    Invalid(Vec<String>),
}

const BUILTIN_JSON: [&str; 1] = [include_str!("../../../../data/playbooks/mega_optimizacion.json")];

/// El perfil Mega, comprobado por el validador.
pub fn builtins() -> &'static [Playbook] {
    static BUILTINS: OnceLock<Vec<Playbook>> = OnceLock::new();
    // Van embebidos y los tests los validan: un error aquí no llega a publicarse.
    BUILTINS.get_or_init(|| {
        BUILTIN_JSON.iter().map(|json| parse(json.as_bytes()).expect("playbook incluido no válido")).collect()
    })
}
