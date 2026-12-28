//! GPU e interrupciones: HAGS, modo MSI (solo GPU y controladores USB, nunca
//! almacenamiento) y ajustes de controlador específicos de fabricante.

use crate::core::backup::Hive;
use crate::core::platform::{PciClass, SystemApi};
use crate::core::tweaks::registry::DesiredValue;
use crate::core::tweaks::{Change, GpuVendor, Meta, OptimizationTweak, Requirements, RiskLevel, TweakError};
use std::io;
use winreg::enums::{KEY_READ, KEY_WOW64_64KEY};

const GRAPHICS_DRIVERS: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const DISPLAY_CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
const HAGS_MIN_BUILD: u32 = 19041;

const fn meta(id: &'static str, requirements: Requirements) -> Meta {
    Meta { id, risk: RiskLevel::Moderate, anticheat_safe: true, requirements, needs_reboot: true }
}

/// Programación de GPU acelerada por hardware.
pub struct HagsTweak {
    pub meta: Meta,
}

impl OptimizationTweak for HagsTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        // Solo se oculta si el controlador responde que no lo soporta.
        if sys.hags_supported() == Some(false) {
            return Ok(Vec::new());
        }
        Ok(vec![Change::registry(Hive::HKLM, GRAPHICS_DRIVERS, "HwSchMode", DesiredValue::Dword(2), false)])
    }
}

pub const HAGS: HagsTweak = HagsTweak {
    meta: meta("gpu.scheduling.hags", Requirements { min_windows_build: Some(HAGS_MIN_BUILD), ..Requirements::NONE }),
};

/// Interrupciones por mensaje en los dispositivos de una clase que las declaran.
pub struct MsiTweak {
    pub meta: Meta,
    pub class: PciClass,
}

impl OptimizationTweak for MsiTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        Ok(sys
            .pci_devices()
            .map_err(TweakError::io(self.meta.id))?
            .iter()
            .filter(|d| d.class == self.class && d.supports_msi)
            .map(|d| {
                let path = format!(
                    r"SYSTEM\CurrentControlSet\Enum\{}\Device Parameters\Interrupt Management\MessageSignaledInterruptProperties",
                    d.instance_id
                );
                Change::registry(Hive::HKLM, &path, "MSISupported", DesiredValue::Dword(1), false)
            })
            .collect())
    }
}

pub const MSI_DISPLAY: MsiTweak = MsiTweak { meta: meta("gpu.msi.display", Requirements::NONE), class: PciClass::Display };
pub const MSI_USB: MsiTweak = MsiTweak { meta: meta("gpu.msi.usb", Requirements::NONE), class: PciClass::Usb };

/// Claves `...\Class\{display}\000N` cuyo controlador es del fabricante dado.
fn display_adapter_keys(sys: &dyn SystemApi, vendor: &str) -> io::Result<Vec<String>> {
    let (hive, path) = sys.reg_location(Hive::HKLM, DISPLAY_CLASS);
    let class = match hive.root().open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for name in class.enum_keys() {
        let name = name?;
        // Solo `0000`, `0001`…: `Properties` deniega el acceso.
        if name.len() != 4 || !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let id = class
            .open_subkey_with_flags(&name, KEY_READ | KEY_WOW64_64KEY)
            .and_then(|k| k.get_value::<String, _>("MatchingDeviceId"));
        if id.is_ok_and(|id| id.to_ascii_lowercase().contains(vendor)) {
            out.push(format!(r"{DISPLAY_CLASS}\{name}"));
        }
    }
    out.sort();
    Ok(out)
}

#[derive(Debug, Clone, Copy)]
pub struct DriverWrite {
    pub value: &'static str,
    pub desired: DesiredValue,
    /// Solo se cambia en controladores que ya tienen el valor.
    pub only_if_present: bool,
}

/// Valores en la clave de cada adaptador de un fabricante.
pub struct DisplayDriverTweak {
    pub meta: Meta,
    pub vendor_match: &'static str,
    pub writes: &'static [DriverWrite],
}

impl OptimizationTweak for DisplayDriverTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        let err = TweakError::io(self.meta.id);
        let mut out = Vec::new();
        for path in display_adapter_keys(sys, self.vendor_match).map_err(&err)? {
            let (hive, physical) = sys.reg_location(Hive::HKLM, &path);
            let key = hive.root().open_subkey_with_flags(physical, KEY_READ | KEY_WOW64_64KEY).map_err(&err)?;
            for w in self.writes {
                if w.only_if_present && key.get_raw_value(w.value).is_err() {
                    continue;
                }
                out.push(Change::registry(Hive::HKLM, &path, w.value, w.desired, false));
            }
        }
        Ok(out)
    }
}

const fn driver(value: &'static str, desired: DesiredValue) -> DriverWrite {
    DriverWrite { value, desired, only_if_present: false }
}

/// PowerMizer en "máximo rendimiento". Solo sobremesa: en portátil gastaría batería.
pub const NVIDIA_MAX_PERFORMANCE: DisplayDriverTweak = DisplayDriverTweak {
    meta: meta(
        "gpu.nvidia.max_performance",
        Requirements { gpu_vendor: Some(GpuVendor::Nvidia), desktop: Some(true), ..Requirements::NONE },
    ),
    vendor_match: "ven_10de",
    writes: &[
        driver("PowerMizerEnable", DesiredValue::Dword(1)),
        driver("PowerMizerLevel", DesiredValue::Dword(1)),
        driver("PowerMizerLevelAC", DesiredValue::Dword(1)),
        driver("PerfLevelSrc", DesiredValue::Dword(0x2222)),
    ],
};

/// ULPS (Ultra Low Power State) de AMD.
pub const AMD_ULPS: DisplayDriverTweak = DisplayDriverTweak {
    meta: meta("gpu.amd.disable_ulps", Requirements { gpu_vendor: Some(GpuVendor::Amd), ..Requirements::NONE }),
    vendor_match: "ven_1002",
    writes: &[
        driver("EnableUlps", DesiredValue::Dword(0)),
        DriverWrite { value: "EnableUlps_NA", desired: DesiredValue::Sz("0"), only_if_present: true },
    ],
};
