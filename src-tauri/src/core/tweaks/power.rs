//! Energía y CPU. Reglas: nunca modificar
//! los planes integrados de Windows, solo índices AC, y nada de forzar el core
//! parking en Ryzen X3D de dos CCD.

use crate::core::backup::Target;
use crate::core::platform::{PowerSettingId, SystemApi};
use crate::core::tweaks::{Change, Desired, Meta, OptimizationTweak, Requirements, RiskLevel, TweakError};
use std::io;

pub const BALANCED: u128 = 0x381b4222_f694_41f0_9685_ff5bb260df2e;
pub const HIGH_PERFORMANCE: u128 = 0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c;
pub const ULTIMATE: u128 = 0xe9a42b02_d5df_448d_aa00_03f14749eb61;
pub const POWER_SAVER: u128 = 0xa1841308_3541_4fab_bc81_f71556f20b4a;
const BUILT_IN: [u128; 4] = [BALANCED, HIGH_PERFORMANCE, ULTIMATE, POWER_SAVER];

/// GUID fijo de nuestro plan: cambiarlo dejaría sin reconocer los planes ya creados.
pub const KAEL_PLAN_GUID: u128 = 0x42555353_595f_4f50_544d_2d504c414e31;

const SUB_PROCESSOR: u128 = 0x54533251_82be_4824_96c1_47b60b740d00;
const SUB_USB: u128 = 0x2a737441_1930_4402_8d77_b2bebba308a3;
const SUB_PCIE: u128 = 0x501a4d13_42af_4429_9fd1_a8218c268e20;

/// `CPMINCORES`: % mínimo de núcleos sin aparcar (clase de eficiencia 0).
pub const CORE_PARKING_MIN: PowerSettingId =
    PowerSettingId { subgroup: SUB_PROCESSOR, setting: 0x0cc5b647_c1df_4637_891a_dec35c318583 };
/// `CPMINCORES1`: lo mismo para la clase 1 (P-cores en CPUs híbridas).
pub const CORE_PARKING_MIN_P: PowerSettingId =
    PowerSettingId { subgroup: SUB_PROCESSOR, setting: 0x0cc5b647_c1df_4637_891a_dec35c318584 };
const USB_SELECTIVE_SUSPEND: PowerSettingId =
    PowerSettingId { subgroup: SUB_USB, setting: 0x48e6b7a6_50f5_4782_a5d4_53bb8f07e226 };
const SUB_DISK: u128 = 0x0012ee47_9041_4b5d_9b77_535fba8b1442;
/// Milisegundos de reposo antes de que el NVMe baje de estado de energía (máximo del ajuste: 60 s).
const NVME_PRIMARY_IDLE: PowerSettingId =
    PowerSettingId { subgroup: SUB_DISK, setting: 0xd639518a_e56d_4345_8af2_b9f32fb26109 };
const NVME_SECONDARY_IDLE: PowerSettingId =
    PowerSettingId { subgroup: SUB_DISK, setting: 0xd3d55efd_c1ff_424e_9dc3_441be7833010 };
const NVME_IDLE_MAX_MS: u32 = 60_000;
const PCIE_LINK_STATE: PowerSettingId =
    PowerSettingId { subgroup: SUB_PCIE, setting: 0xee12f906_d277_404b_b6da_e5fa1a576df5 };

fn core_parking_settings(sys: &dyn SystemApi) -> Vec<PowerSettingId> {
    let mut out = vec![CORE_PARKING_MIN];
    if sys.is_hybrid_cpu() {
        out.push(CORE_PARKING_MIN_P);
    }
    out
}

/// Un plan propio: copia de uno de Windows con ajustes AC encima.
#[derive(Debug)]
pub struct PlanSpec {
    pub guid: u128,
    pub name: &'static str,
}

pub const KAEL_PLAN: PlanSpec = PlanSpec { guid: KAEL_PLAN_GUID, name: "Kael Ultimate Performance" };

impl PlanSpec {
    /// En portátil se parte de Equilibrado: así los valores de batería (DC)
    /// siguen siendo los de siempre y solo cambian los de enchufado (AC).
    fn sources(sys: &dyn SystemApi) -> &'static [u128] {
        if sys.is_laptop() {
            &[BALANCED]
        } else {
            &[ULTIMATE, HIGH_PERFORMANCE, BALANCED]
        }
    }

    fn settings(sys: &dyn SystemApi) -> Vec<(PowerSettingId, u32)> {
        let mut out: Vec<_> = core_parking_settings(sys).into_iter().map(|id| (id, 100)).collect();
        out.push((USB_SELECTIVE_SUSPEND, 0));
        out.push((PCIE_LINK_STATE, 0));
        out
    }

    /// Crea (si falta), configura y activa el plan. Si algo falla, la
    /// restauración del snapshot reactiva el plan anterior y borra la copia.
    pub(super) fn activate(&self, sys: &dyn SystemApi) -> io::Result<()> {
        if !sys.power_scheme_exists(self.guid)? {
            sys.create_power_scheme(Self::sources(sys), self.guid, self.name)?;
        }
        for (id, value) in Self::settings(sys) {
            sys.write_ac_index(self.guid, id, value)?;
        }
        // shortcut: ajustes ocultos que no existen en todas las compilaciones; si Windows no los
        // conoce se omiten sin fallar. Solo sobremesa (en portátil gastarían batería).
        if !sys.is_laptop() {
            for id in [NVME_PRIMARY_IDLE, NVME_SECONDARY_IDLE] {
                let _ = sys.write_ac_index(self.guid, id, NVME_IDLE_MAX_MS);
            }
        }
        sys.set_active_power_scheme(self.guid)
    }
}

const fn meta(id: &'static str) -> Meta {
    Meta {
        id,
        risk: RiskLevel::Moderate,
        anticheat_safe: true,
        requirements: Requirements { asymmetric_x3d: Some(false), ..Requirements::NONE },
        needs_reboot: false,
    }
}

pub struct PowerPlanTweak {
    pub meta: Meta,
    pub plan: &'static PlanSpec,
}

impl OptimizationTweak for PowerPlanTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, _sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        Ok(vec![Change {
            target: Target::ActivePowerScheme { managed: self.plan.guid },
            desired: Desired::PowerPlan(self.plan),
        }])
    }
}

/// Core parking mínimo al 100 % en el plan **activo**, si es propio del usuario
/// o nuestro.
pub struct CoreParkingTweak {
    pub meta: Meta,
}

impl OptimizationTweak for CoreParkingTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        let scheme = sys.active_power_scheme().map_err(TweakError::io(self.meta.id))?;
        Ok(core_parking_settings(sys)
            .into_iter()
            .map(|id| Change { target: Target::PowerSetting { scheme, id }, desired: Desired::PowerIndex(100) })
            .collect())
    }

    fn blocked(&self, sys: &dyn SystemApi) -> Result<Option<String>, TweakError> {
        let scheme = sys.active_power_scheme().map_err(TweakError::io(self.meta.id))?;
        if BUILT_IN.contains(&scheme) {
            return Ok(Some(
                "El plan activo es uno integrado de Windows y no se modifica. Activa antes el plan Kael Ultimate Performance \
                 o uno propio."
                    .to_string(),
            ));
        }
        // Escribir un ajuste heredado crea un valor que Windows no deja borrar.
        for id in core_parking_settings(sys) {
            if sys.read_ac_index(scheme, id).map_err(TweakError::io(self.meta.id))? != 100
                && !sys.has_ac_override(scheme, id).map_err(TweakError::io(self.meta.id))?
            {
                return Ok(Some(
                    "El plan activo hereda este ajuste y Windows no permite volver a dejarlo así, de modo que no se \
                     podría restaurar. Activa el plan Kael Ultimate Performance, que ya lo incluye."
                        .to_string(),
                ));
            }
        }
        Ok(None)
    }
}

pub const KAEL_COMPETITIVE: PowerPlanTweak = PowerPlanTweak { meta: meta("power.plan.kael_competitive"), plan: &KAEL_PLAN };

pub const CORE_PARKING: CoreParkingTweak = CoreParkingTweak { meta: meta("power.cpu.core_parking") };
