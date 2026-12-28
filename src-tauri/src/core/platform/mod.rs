//! Única frontera con los efectos de Windows (Registro, servicios, energía, red,
//! dispositivos). El motor de respaldo y los tweaks solo hablan con `SystemApi`:
//! la app usa `WindowsSystem` y los tests un sistema falso cuyo Registro vive en
//! `HKCU\Software\KaelOSTest`.
//!
//! En compilaciones de test, cualquier escritura real provoca `panic`
//! (`forbid_in_tests` / `check_registry_write`): los tests no pueden modificar
//! ajustes del equipo ni por descuido.

mod account;
mod desktop;
mod devices;
pub mod memory;
mod network;
mod power;
mod services;
mod tasks;
pub mod process;

#[cfg(test)]
pub(crate) mod fake;

use crate::core::backup::Hive;
use serde::{Deserialize, Serialize};
use std::io;

pub use services::is_protected_service;

pub use tasks::{startup_task_xml, AUTOSTART_ARG, STARTUP_TASK};

/// Valores de `SERVICE_START_TYPE`.
pub const SERVICE_AUTO: u32 = 2;
pub const SERVICE_OFF: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceConfig {
    pub start_type: u32,
    pub delayed_auto: bool,
    pub running: bool,
}

/// Subgrupo + ajuste de un plan de energía.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerSettingId {
    pub subgroup: u128,
    pub setting: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetAdapter {
    /// `{GUID}` de la interfaz, tal como aparece bajo `Tcpip\Parameters\Interfaces`.
    pub guid: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PciClass {
    Display,
    Usb,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PciDevice {
    /// `PCI\VEN_xxxx&DEV_xxxx...\instancia`.
    pub instance_id: String,
    pub name: String,
    pub class: PciClass,
    /// `DEVPKEY_PciDevice_InterruptSupport` declara MSI o MSI-X.
    pub supports_msi: bool,
}

pub trait SystemApi: Send + Sync {
    /// Ubicación física de una ruta lógica del Registro (identidad en producción).
    fn reg_location(&self, hive: Hive, path: &str) -> (Hive, String) {
        (hive, path.to_string())
    }

    // Servicios -------------------------------------------------------------
    /// `None` = el servicio no está instalado.
    fn service_config(&self, name: &str) -> io::Result<Option<ServiceConfig>>;
    fn set_service_start(&self, name: &str, start_type: u32, delayed_auto: bool) -> io::Result<()>;
    fn stop_service(&self, name: &str) -> io::Result<()>;
    fn start_service(&self, name: &str) -> io::Result<()>;

    // Energía (solo índices AC) ---------------------------------------------
    fn active_power_scheme(&self) -> io::Result<u128>;
    fn power_scheme_exists(&self, scheme: u128) -> io::Result<bool>;
    /// Duplica el primer esquema de `sources` que exista como `new`, con nombre propio.
    fn create_power_scheme(&self, sources: &[u128], new: u128, name: &str) -> io::Result<()>;
    fn set_active_power_scheme(&self, scheme: u128) -> io::Result<()>;
    fn delete_power_scheme(&self, scheme: u128) -> io::Result<()>;
    fn read_ac_index(&self, scheme: u128, id: PowerSettingId) -> io::Result<u32>;
    /// `true` si el plan tiene escrito su propio índice AC; `false` si lo hereda.
    fn has_ac_override(&self, scheme: u128, id: PowerSettingId) -> io::Result<bool>;
    fn write_ac_index(&self, scheme: u128, id: PowerSettingId, value: u32) -> io::Result<()>;

    // Red -------------------------------------------------------------------
    /// Adaptadores físicos conectados (sin VPN ni virtuales).
    fn network_adapters(&self) -> io::Result<Vec<NetAdapter>>;
    /// Servidores DNS estáticos de la interfaz; cadena vacía = automático (DHCP).
    fn dns_servers(&self, guid: &str, ipv6: bool) -> io::Result<String>;
    fn set_dns_servers(&self, guid: &str, ipv6: bool, servers: &str) -> io::Result<()>;
    fn flush_dns(&self) -> io::Result<()>;

    // Inicio con Windows ------------------------------------------------------
    /// XML de nuestra tarea programada; `None` = no está registrada.
    fn startup_task(&self) -> io::Result<Option<String>>;
    /// XML de la tarea que registraría esta instalación de la app.
    fn own_startup_task(&self) -> io::Result<String>;
    /// Registra (o sustituye) la tarea; `None` la elimina.
    fn set_startup_task(&self, xml: Option<&str>) -> io::Result<()>;

    // Procesos ----------------------------------------------------------------
    /// Procesos en ejecución (solo nombre e id: no se abre ningún handle).
    fn processes(&self) -> io::Result<Vec<process::ProcessEntry>>;
    /// Ruta del ejecutable; `None` si Windows no deja consultarla.
    fn process_path(&self, pid: u32) -> Option<String>;
    /// Clase de prioridad actual.
    fn priority(&self, pid: u32) -> io::Result<u32>;
    fn set_priority(&self, pid: u32, class: u32) -> io::Result<()>;

    // Dispositivos y equipo ---------------------------------------------------
    fn pci_devices(&self) -> io::Result<Vec<PciDevice>>;
    /// `None` = no se pudo consultar al controlador.
    fn hags_supported(&self) -> Option<bool>;
    fn is_laptop(&self) -> bool;
    fn is_hybrid_cpu(&self) -> bool;
    /// Quien tiene la sesión, si la app se elevó con otra cuenta.
    fn foreign_session_user(&self) -> Option<String>;

    // Escritorio y aplicaciones (playbooks) -------------------------------------
    /// Avisa a Windows de un cambio de tema y, con `wallpaper`, recarga el fondo y
    /// su color desde el Registro. No cambia ningún ajuste por sí mismo.
    fn refresh_desktop(&self, wallpaper: bool) -> io::Result<()>;
    /// Desinstala una aplicación de la cuenta actual (nombre de paquete).
    /// **Irreversible desde la app**: no hay respaldo posible.
    fn remove_app(&self, package: &str) -> io::Result<()>;
    /// Ruta donde quedará el fondo incluido en la app. No escribe nada (la vista previa la usa).
    fn bundled_wallpaper_path(&self) -> io::Result<String>;
    /// Escribe el fondo incluido en esa ruta (idempotente) y la devuelve.
    fn install_bundled_wallpaper(&self) -> io::Result<String>;
}

/// El sistema real.
pub struct WindowsSystem;

impl SystemApi for WindowsSystem {
    fn service_config(&self, name: &str) -> io::Result<Option<ServiceConfig>> {
        services::config(name)
    }
    fn set_service_start(&self, name: &str, start_type: u32, delayed_auto: bool) -> io::Result<()> {
        forbid_in_tests();
        services::set_start(name, start_type, delayed_auto)
    }
    fn stop_service(&self, name: &str) -> io::Result<()> {
        forbid_in_tests();
        services::stop(name)
    }
    fn start_service(&self, name: &str) -> io::Result<()> {
        forbid_in_tests();
        services::start(name)
    }

    fn active_power_scheme(&self) -> io::Result<u128> {
        power::active()
    }
    fn power_scheme_exists(&self, scheme: u128) -> io::Result<bool> {
        power::exists(scheme)
    }
    fn create_power_scheme(&self, sources: &[u128], new: u128, name: &str) -> io::Result<()> {
        forbid_in_tests();
        power::create(sources, new, name)
    }
    fn set_active_power_scheme(&self, scheme: u128) -> io::Result<()> {
        forbid_in_tests();
        power::set_active(scheme)
    }
    fn delete_power_scheme(&self, scheme: u128) -> io::Result<()> {
        forbid_in_tests();
        power::delete(scheme)
    }
    fn read_ac_index(&self, scheme: u128, id: PowerSettingId) -> io::Result<u32> {
        power::read_ac(scheme, id)
    }
    fn has_ac_override(&self, scheme: u128, id: PowerSettingId) -> io::Result<bool> {
        power::has_ac_override(scheme, id)
    }
    fn write_ac_index(&self, scheme: u128, id: PowerSettingId, value: u32) -> io::Result<()> {
        forbid_in_tests();
        power::write_ac(scheme, id, value)
    }

    fn network_adapters(&self) -> io::Result<Vec<NetAdapter>> {
        network::adapters()
    }
    fn dns_servers(&self, guid: &str, ipv6: bool) -> io::Result<String> {
        network::dns_servers(guid, ipv6)
    }
    fn set_dns_servers(&self, guid: &str, ipv6: bool, servers: &str) -> io::Result<()> {
        forbid_in_tests();
        network::set_dns_servers(guid, ipv6, servers)
    }
    fn flush_dns(&self) -> io::Result<()> {
        forbid_in_tests();
        network::flush_dns()
    }

    fn startup_task(&self) -> io::Result<Option<String>> {
        tasks::read()
    }
    fn own_startup_task(&self) -> io::Result<String> {
        let exe = std::env::current_exe()?.display().to_string();
        crate::core::autostart::eligibility(&exe, true).map_err(io::Error::other)?;
        startup_task_xml(&exe)
    }
    fn set_startup_task(&self, xml: Option<&str>) -> io::Result<()> {
        forbid_in_tests();
        tasks::write(xml)
    }

    fn processes(&self) -> io::Result<Vec<process::ProcessEntry>> {
        process::snapshot()
    }
    fn process_path(&self, pid: u32) -> Option<String> {
        process::image_path(pid)
    }
    fn priority(&self, pid: u32) -> io::Result<u32> {
        process::priority(pid)
    }
    fn set_priority(&self, pid: u32, class: u32) -> io::Result<()> {
        forbid_in_tests();
        process::set_priority(pid, class)
    }

    fn pci_devices(&self) -> io::Result<Vec<PciDevice>> {
        devices::pci_devices()
    }
    fn hags_supported(&self) -> Option<bool> {
        devices::hags_supported()
    }
    fn is_laptop(&self) -> bool {
        crate::core::hardware::detect_form_factor() == crate::core::hardware::FormFactor::Laptop
    }
    fn is_hybrid_cpu(&self) -> bool {
        crate::core::hardware::cpuid_vendor_and_hybrid().1
    }
    fn foreign_session_user(&self) -> Option<String> {
        account::foreign_session_user()
    }

    fn refresh_desktop(&self, wallpaper: bool) -> io::Result<()> {
        forbid_in_tests();
        desktop::refresh(wallpaper)
    }
    fn remove_app(&self, package: &str) -> io::Result<()> {
        forbid_in_tests();
        desktop::remove_app(package)
    }
    fn bundled_wallpaper_path(&self) -> io::Result<String> {
        let dir = crate::core::backup::BackupEngine::data_dir().map_err(io::Error::other)?;
        Ok(crate::core::branding::wallpaper_target(&dir).to_string_lossy().into_owned())
    }
    fn install_bundled_wallpaper(&self) -> io::Result<String> {
        forbid_in_tests();
        let dir = crate::core::backup::BackupEngine::data_dir().map_err(io::Error::other)?;
        crate::core::branding::install_wallpaper(&dir).map(|p| p.to_string_lossy().into_owned())
    }
}

/// Paquetes registrados para la cuenta actual (una subclave por paquete, bajo
/// `HKCU`): la vista previa los lee para saber si una app está instalada.
pub(crate) const PACKAGES_KEY: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

#[inline]
fn forbid_in_tests() {
    if cfg!(test) {
        panic!("un test intentó modificar el sistema real a través de WindowsSystem");
    }
}

/// Toda escritura en el Registro pasa por aquí con su ruta **física**. En tests
/// solo se admite `HKCU\Software\KaelOSTest`.
#[inline]
pub(crate) fn check_registry_write(hive: Hive, path: &str) {
    if cfg!(test) {
        let allowed = hive == Hive::HKCU && path.to_ascii_lowercase().starts_with(r"software\kaelostest\");
        assert!(allowed, "un test intentó escribir fuera de la clave de pruebas: {}\\{path}", hive.as_str());
    }
}

/// Valor del Registro con los servidores DNS estáticos de una interfaz.
pub(crate) const DNS_VALUE: &str = "NameServer";

/// Clave (bajo `HKLM`) de la configuración IP de una interfaz.
pub(crate) fn dns_interface_key(guid: &str, ipv6: bool) -> String {
    let stack = if ipv6 { "Tcpip6" } else { "Tcpip" };
    format!(r"SYSTEM\CurrentControlSet\Services\{stack}\Parameters\Interfaces\{guid}")
}

/// `{e9a42b02-d5df-448d-aa00-03f14749eb61}` en minúsculas y sin llaves.
pub fn format_guid(guid: u128) -> String {
    let h = format!("{guid:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

pub fn parse_guid(text: &str) -> Option<u128> {
    let hex: String = text.chars().filter(|c| !matches!(c, '-' | '{' | '}')).collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_ida_y_vuelta() {
        let g = 0xe9a42b02_d5df_448d_aa00_03f14749eb61;
        assert_eq!(format_guid(g), "e9a42b02-d5df-448d-aa00-03f14749eb61");
        assert_eq!(parse_guid("{E9A42B02-D5DF-448D-AA00-03F14749EB61}"), Some(g));
        assert_eq!(parse_guid("nada"), None);
    }

    #[test]
    #[should_panic(expected = "fuera de la clave de pruebas")]
    fn los_tests_no_pueden_escribir_en_hklm() {
        check_registry_write(Hive::HKLM, r"SOFTWARE\Microsoft");
    }

    #[test]
    #[should_panic(expected = "modificar el sistema real")]
    fn los_tests_no_pueden_tocar_servicios_reales() {
        let _ = WindowsSystem.stop_service("DiagTrack");
    }

    /// Lecturas reales del equipo (nada se escribe): comprueban las llamadas Win32.
    #[test]
    fn lecturas_reales_coherentes() {
        let sys = WindowsSystem;
        let active = sys.active_power_scheme().unwrap();
        assert!(sys.power_scheme_exists(active).unwrap());
        assert!(!sys.power_scheme_exists(0x1234_5678).unwrap());
        let parking = PowerSettingId {
            subgroup: 0x54533251_82be_4824_96c1_47b60b740d00,
            setting: 0x0cc5b647_c1df_4637_891a_dec35c318583,
        };
        let index = sys.read_ac_index(active, parking).unwrap();
        println!("plan {} · CPMINCORES AC = {index}", format_guid(active));
        assert!(index <= 100);
        println!("CPMINCORES escrito en el plan = {}", sys.has_ac_override(active, parking).unwrap());
        assert!(!sys.has_ac_override(0x1234_5678, parking).unwrap());
        // Con cualquier ajuste que algún plan sí tenga escrito, debe reconocerlo.
        if let Some((scheme, id)) = power::first_ac_override() {
            println!("ajuste escrito de muestra: plan {} · {}", format_guid(scheme), format_guid(id.setting));
            assert!(sys.has_ac_override(scheme, id).unwrap(), "{} {id:?}", format_guid(scheme));
        }

        let diag = sys.service_config("DiagTrack").unwrap();
        println!("DiagTrack = {diag:?}");
        assert_eq!(sys.service_config("KaelServicioQueNoExiste").unwrap(), None);

        for a in sys.network_adapters().unwrap() {
            println!(
                "adaptador {} {} DNS4='{}' DNS6='{}'",
                a.guid,
                a.name,
                sys.dns_servers(&a.guid, false).unwrap(),
                sys.dns_servers(&a.guid, true).unwrap()
            );
            assert!(parse_guid(&a.guid).is_some());
        }
        for d in sys.pci_devices().unwrap() {
            println!("pci {:?} msi={} {} {}", d.class, d.supports_msi, d.name, d.instance_id);
            assert!(d.instance_id.starts_with(r"PCI\"));
        }
        println!("HAGS soportado = {:?}", sys.hags_supported());
        println!("tarea de inicio registrada = {}", sys.startup_task().unwrap().is_some());

        // Nuestro propio proceso: aparece en la lista y su ruta se puede leer.
        let me = std::process::id();
        assert!(sys.processes().unwrap().iter().any(|p| p.pid == me));
        let path = sys.process_path(me).unwrap().to_lowercase();
        assert!(path.ends_with(".exe"), "{path}");
        assert!(sys.priority(me).unwrap() != 0);
    }
}
