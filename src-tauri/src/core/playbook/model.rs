//! Un playbook **ya validado**. Fuera de `core::playbook` no se puede construir:
//! solo existe como resultado de `parse()`, así que ni la vista previa ni la
//! futura ejecución pueden recibir datos sin comprobar.
//!
//! Los pasos apuntan a las tablas del código (`&'static`). Lo único que viene del
//! fichero son textos de presentación, los datos OEM y el nombre del equipo, todos
//! con formato comprobado.

use crate::core::playbook::allowed::{AppChoice, PlanChoice, RegistrySetting, ServiceChoice};
use crate::core::tweaks::change::DesiredValue;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Dark,
    Light,
}

/// Valores de `OEMInformation` que se pueden rellenar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OemField {
    Manufacturer,
    Model,
    SupportHours,
    SupportPhone,
    SupportUrl,
}

impl OemField {
    pub fn value_name(self) -> &'static str {
        match self {
            OemField::Manufacturer => "Manufacturer",
            OemField::Model => "Model",
            OemField::SupportHours => "SupportHours",
            OemField::SupportPhone => "SupportPhone",
            OemField::SupportUrl => "SupportURL",
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum Step {
    Tweak(&'static str),
    Registry { setting: &'static RegistrySetting, value: DesiredValue },
    DisableService(&'static ServiceChoice),
    PowerPlan(PlanChoice),
    RemoveApp(&'static AppChoice),
    Theme { apps: Option<Mode>, system: Option<Mode>, transparency: Option<bool> },
    /// El fondo de KaelOS que lleva la propia app: nunca una ruta.
    Wallpaper,
    OemInfo(Vec<(OemField, String)>),
    ComputerName(String),
}

#[derive(Debug, Clone)]
pub struct Playbook {
    pub(super) info: Info,
    pub(super) steps: Vec<Step>,
}

impl Playbook {
    pub fn info(&self) -> &Info {
        &self.info
    }
}
