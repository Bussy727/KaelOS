//! Un cambio = destino respaldable + estado deseado. Aquí se concentra toda la
//! lectura ("¿ya está así?") y escritura de los tweaks.

use crate::core::backup::{
    dns_label, dns_list, format_reg_value, scheme_label, service_label, utf16_bytes, utf16_text, Hive, Target,
};
use crate::core::platform::{self, SystemApi, SERVICE_OFF};
use crate::core::tweaks::power::PlanSpec;
use crate::core::tweaks::TweakError;
use std::borrow::Cow;
use std::io;
use std::net::IpAddr;
use winreg::enums::*;
use winreg::RegValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesiredValue {
    Dword(u32),
    Sz(&'static str),
    /// Cumple cualquier número menor o igual, guardado como `REG_SZ` (tiempos de espera): no "empeora" un
    /// equipo más agresivo.
    SzAtMost(u32),
    /// `REG_BINARY` exacto (p. ej. la paleta del color de énfasis).
    Binary(&'static [u8]),
    /// Número en `REG_SZ` con esos bits apagados: conserva los demás. `absent` es lo que se escribe si no existe.
    SzClearBits { bits: u32, absent: &'static str },
}

impl DesiredValue {
    pub(crate) fn to_raw(self) -> RegValue<'static> {
        let (bytes, vtype) = match self {
            DesiredValue::Dword(n) => (n.to_le_bytes().to_vec(), REG_DWORD),
            DesiredValue::Sz(s) => (utf16_bytes(s), REG_SZ),
            DesiredValue::SzAtMost(n) => (utf16_bytes(&n.to_string()), REG_SZ),
            DesiredValue::Binary(b) => (b.to_vec(), REG_BINARY),
            DesiredValue::SzClearBits { absent, .. } => (utf16_bytes(absent), REG_SZ),
        };
        RegValue { bytes: Cow::Owned(bytes), vtype }
    }

    /// Lo que hay que escribir sobre `current`.
    fn raw_over(self, current: Option<&RegValue<'_>>) -> RegValue<'static> {
        if let (DesiredValue::SzClearBits { bits, .. }, Some(raw)) = (self, current) {
            if let (REG_SZ, Ok(n)) = (raw.vtype.clone(), utf16_text(&raw.bytes).trim().parse::<u32>()) {
                return RegValue { bytes: Cow::Owned(utf16_bytes(&(n & !bits).to_string())), vtype: REG_SZ };
            }
        }
        self.to_raw()
    }

    /// Compara tipo y contenido: un `REG_SZ "1"` NO equivale a `REG_DWORD 1`.
    pub(crate) fn is_met_by(self, raw: &RegValue<'_>) -> bool {
        let want = self.to_raw();
        if raw.vtype != want.vtype {
            return false;
        }
        match self {
            DesiredValue::Dword(_) | DesiredValue::Binary(_) => raw.bytes == want.bytes,
            // Algunos programas guardan REG_SZ sin terminador.
            DesiredValue::Sz(s) => utf16_text(&raw.bytes) == s,
            DesiredValue::SzClearBits { bits, .. } => utf16_text(&raw.bytes).trim().parse::<u32>().is_ok_and(|n| n & bits == 0),
            DesiredValue::SzAtMost(max) => utf16_text(&raw.bytes).trim().parse::<u32>().is_ok_and(|n| n <= max),
        }
    }

    fn label(self) -> String {
        match self {
            DesiredValue::SzAtMost(n) => format!("REG_SZ \"{n}\" o menos"),
            DesiredValue::SzClearBits { bits, .. } => format!("REG_SZ sin el bit {bits:#x}"),
            other => {
                let raw = other.to_raw();
                format_reg_value(raw.vtype as u32, &raw.bytes)
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Desired {
    /// `absent_ok`: sin el valor, Windows ya se comporta como queremos.
    Value { value: DesiredValue, absent_ok: bool },
    ServiceDisabled,
    PowerIndex(u32),
    PowerPlan(&'static PlanSpec),
    /// Solo cambia el plan activo a uno que ya existe (p. ej. de Windows): no
    /// escribe ningún ajuste dentro de él.
    ActivePlan(u128),
    /// Lista vacía = DNS automático.
    Dns(&'static [&'static str]),
}

#[derive(Debug, Clone)]
pub struct Change {
    pub target: Target,
    pub desired: Desired,
}

fn mismatch(change: &Change) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("estado deseado incompatible con {:?}", change.target))
}

pub(crate) fn read_value(sys: &dyn SystemApi, hive: Hive, path: &str, value: &str) -> io::Result<Option<RegValue<'static>>> {
    let (hive, path) = sys.reg_location(hive, path);
    let read = hive
        .root()
        .open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)
        .and_then(|key| key.get_raw_value(value).map(|v| RegValue { bytes: Cow::Owned(v.bytes.into_owned()), vtype: v.vtype }));
    match read {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Change {
    pub fn registry(hive: Hive, path: &str, name: &str, value: DesiredValue, absent_ok: bool) -> Self {
        Change { target: Target::registry(hive, path, name), desired: Desired::Value { value, absent_ok } }
    }

    /// Comprobaciones previas al snapshot.
    pub fn validate(&self) -> Result<(), TweakError> {
        if let (Target::Dns { ipv6, .. }, Desired::Dns(servers)) = (&self.target, self.desired) {
            for s in servers {
                if !s.parse::<IpAddr>().is_ok_and(|ip| ip.is_ipv6() == *ipv6) {
                    return Err(TweakError::InvalidValue(format!("servidor DNS `{s}`")));
                }
            }
        }
        if let Desired::PowerIndex(v) = self.desired {
            if v > 100 {
                return Err(TweakError::InvalidValue(format!("índice de energía {v}")));
            }
        }
        Ok(())
    }

    pub fn is_satisfied(&self, sys: &dyn SystemApi) -> io::Result<bool> {
        Ok(match (&self.target, self.desired) {
            (Target::Registry { hive, path, value: name }, Desired::Value { value, absent_ok }) => {
                read_value(sys, *hive, path, name)?.map_or(absent_ok, |raw| value.is_met_by(&raw))
            }
            (Target::Service { name }, Desired::ServiceDisabled) => {
                sys.service_config(name)?.is_some_and(|c| c.start_type == SERVICE_OFF && !c.running)
            }
            (Target::PowerSetting { scheme, id }, Desired::PowerIndex(v)) => sys.read_ac_index(*scheme, *id)? == v,
            (Target::ActivePowerScheme { .. }, Desired::PowerPlan(plan)) => sys.active_power_scheme()? == plan.guid,
            (Target::ActivePowerScheme { .. }, Desired::ActivePlan(guid)) => sys.active_power_scheme()? == guid,
            (Target::Dns { interface, ipv6 }, Desired::Dns(servers)) => {
                dns_list(&sys.dns_servers(interface, *ipv6)?) == dns_list(&servers.join(","))
            }
            _ => return Err(mismatch(self)),
        })
    }

    /// Solo se llama con el snapshot ya hecho: desde `OptimizationTweak::apply` y
    /// desde la ejecución de playbooks.
    pub(crate) fn write(&self, sys: &dyn SystemApi) -> io::Result<()> {
        match (&self.target, self.desired) {
            (Target::Registry { hive, path, value: name }, Desired::Value { value, .. }) => {
                let raw = value.raw_over(read_value(sys, *hive, path, name)?.as_ref());
                let (hive, path) = sys.reg_location(*hive, path);
                platform::check_registry_write(hive, &path);
                // Si la clave es nueva, el snapshot ya anotó desde dónde borrarla.
                let (key, _) = hive.root().create_subkey_with_flags(path, KEY_SET_VALUE | KEY_WOW64_64KEY)?;
                key.set_raw_value(name, &raw)
            }
            (Target::Service { name }, Desired::ServiceDisabled) => {
                sys.set_service_start(name, SERVICE_OFF, false)?;
                sys.stop_service(name)
            }
            (Target::PowerSetting { scheme, id }, Desired::PowerIndex(v)) => sys.write_ac_index(*scheme, *id, v),
            (Target::ActivePowerScheme { .. }, Desired::PowerPlan(plan)) => plan.activate(sys),
            (Target::ActivePowerScheme { .. }, Desired::ActivePlan(guid)) => sys.set_active_power_scheme(guid),
            (Target::Dns { interface, ipv6 }, Desired::Dns(servers)) => {
                sys.set_dns_servers(interface, *ipv6, &servers.join(","))
            }
            _ => Err(mismatch(self)),
        }
    }

    /// Valor actual, para enseñar en la UI qué va a cambiar.
    pub fn current_label(&self, sys: &dyn SystemApi) -> io::Result<String> {
        Ok(match &self.target {
            Target::Registry { hive, path, value } => read_value(sys, *hive, path, value)?
                .map_or_else(|| "(no existe)".into(), |v| format_reg_value(v.vtype as u32, &v.bytes)),
            Target::Service { name } => {
                sys.service_config(name)?.map_or_else(|| "No instalado".into(), |c| service_label(&c))
            }
            Target::PowerSetting { scheme, id } => format!("Índice AC {}", sys.read_ac_index(*scheme, *id)?),
            Target::ActivePowerScheme { .. } => scheme_label(sys.active_power_scheme()?),
            Target::Dns { interface, ipv6 } => dns_label(&sys.dns_servers(interface, *ipv6)?),
            Target::StartupTask => sys.startup_task()?.map_or_else(|| "No registrada".into(), |_| "Registrada".into()),
        })
    }

    pub fn desired_label(&self) -> String {
        match self.desired {
            Desired::Value { value, .. } => value.label(),
            Desired::ServiceDisabled => "Deshabilitado, detenido".into(),
            Desired::PowerIndex(v) => format!("Índice AC {v}"),
            Desired::PowerPlan(plan) => plan.name.into(),
            Desired::ActivePlan(guid) => scheme_label(guid),
            Desired::Dns(servers) => dns_label(&servers.join(",")),
        }
    }
}
