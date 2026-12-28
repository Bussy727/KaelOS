//! Sistema falso para tests: el Registro es real pero redirigido a
//! `HKCU\Software\KaelOSTest\<único>\{HKLM,HKCU}\…` (ahí vive también el
//! DNS, como en Windows); servicios, energía y dispositivos viven en memoria.

use super::process::ProcessEntry;
use super::*;
use crate::core::backup::tests::TestKey;
use crate::core::tweaks::power::{CORE_PARKING_MIN, CORE_PARKING_MIN_P};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use winreg::enums::*;
use winreg::RegKey;

pub(crate) const BALANCED: u128 = 0x381b4222_f694_41f0_9685_ff5bb260df2e;
pub(crate) const HIGH_PERFORMANCE: u128 = 0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c;
pub(crate) const CUSTOM: u128 = 0x1111_1111_1111_1111_1111_1111_1111_1111;
pub(crate) const ADAPTER: &str = "{AAAAAAAA-0000-0000-0000-000000000001}";
pub(crate) const GPU_ID: &str = r"PCI\VEN_1002&DEV_73FF&SUBSYS_0001\6&TEST&0&0009";
pub(crate) const USB_ID: &str = r"PCI\VEN_1022&DEV_43EE&SUBSYS_0002\4&TEST&0&0011";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Scheme {
    pub name: String,
    pub ac: BTreeMap<(u128, u128), u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Memory {
    pub services: BTreeMap<String, ServiceConfig>,
    pub schemes: BTreeMap<u128, Scheme>,
    pub active: u128,
    pub startup_task: Option<String>,
    /// `pid` → `(nombre, ruta, clase de prioridad)`.
    pub processes: BTreeMap<u32, (String, String, u32)>,
    /// Procesos que rechazan abrirse para cambiar prioridad (protegidos).
    pub protected: Vec<u32>,
}

pub(crate) struct FakeSystem {
    pub root: TestKey,
    pub memory: Mutex<Memory>,
    pub adapters: Vec<NetAdapter>,
    pub devices: Vec<PciDevice>,
    pub hags: Option<bool>,
    pub laptop: bool,
    pub hybrid: bool,
    /// Valor efectivo de los ajustes de energía que un plan no tiene escritos.
    pub inherited_ac: u32,
    /// Dueño de la sesión cuando la app se simula elevada con otra cuenta.
    pub session_user: Option<String>,
    /// Inyección de fallo: la escritura DNS de esta familia devuelve error.
    pub fail_dns_ipv6: Mutex<bool>,
    /// Aplicaciones desinstaladas con `remove_app`, en orden.
    pub removed_apps: Mutex<Vec<String>>,
    /// Cada aviso de `refresh_desktop` (`true` = también recarga el fondo).
    pub desktop_refreshes: Mutex<Vec<bool>>,
    /// Cuántas veces se «instaló» el fondo incluido en la app.
    pub bundled_wallpaper_installs: Mutex<u32>,
    /// Inyección de fallo: `remove_app` devuelve este error.
    pub fail_remove_app: Mutex<bool>,
    /// Como tras quitar una app para todos: el Registro la lista, pero Windows ya no la tiene.
    pub stale_packages: Mutex<bool>,
}

impl FakeSystem {
    /// Equipo de sobremesa sin nada optimizado, con el Registro vacío.
    pub fn new(name: &str) -> Self {
        let scheme = |name: &str| Scheme { name: name.into(), ac: BTreeMap::new() };
        // El plan del usuario ya tiene un aparcado explícito: escribirlo y
        // restaurarlo debe dejar el plan exactamente igual.
        let mut custom = scheme("Plan propio del usuario");
        for id in [CORE_PARKING_MIN, CORE_PARKING_MIN_P] {
            custom.ac.insert((id.subgroup, id.setting), 10);
        }
        let memory = Memory {
            services: ["bits", "diagtrack", "sysmain", "wsearch", "diagsvc", "diagnosticshub.standardcollector.service", "dcpsvc", "mapsbroker", "retaildemo", "dmwappushservice", "wersvc"]
                .map(|n| (n.to_string(), ServiceConfig { start_type: SERVICE_AUTO, delayed_auto: n == "wsearch", running: true }))
                .into(),
            schemes: BTreeMap::from([
                (BALANCED, scheme("Equilibrado")),
                (HIGH_PERFORMANCE, scheme("Alto rendimiento")),
                (CUSTOM, custom),
            ]),
            active: CUSTOM,
            startup_task: None,
            processes: BTreeMap::new(),
            protected: Vec::new(),
        };
        let root = TestKey::new(&format!("sistema_{name}"), true);
        for hive in ["HKLM", "HKCU"] {
            root.key().create_subkey(hive).unwrap();
        }
        Self {
            root,
            memory: Mutex::new(memory),
            adapters: vec![NetAdapter { guid: ADAPTER.into(), name: "Ethernet".into() }],
            devices: vec![
                PciDevice { instance_id: GPU_ID.into(), name: "GPU de prueba".into(), class: PciClass::Display, supports_msi: true },
                PciDevice { instance_id: USB_ID.into(), name: "xHCI de prueba".into(), class: PciClass::Usb, supports_msi: true },
            ],
            hags: Some(true),
            laptop: false,
            hybrid: false,
            inherited_ac: 10,
            session_user: None,
            fail_dns_ipv6: Mutex::new(false),
            removed_apps: Mutex::new(Vec::new()),
            desktop_refreshes: Mutex::new(Vec::new()),
            bundled_wallpaper_installs: Mutex::new(0),
            fail_remove_app: Mutex::new(false),
            stale_packages: Mutex::new(false),
        }
    }

    pub fn mem(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Clave física de una ruta lógica, creada si hace falta (para sembrar estado).
    pub fn seed_key(&self, hive: Hive, path: &str) -> RegKey {
        let (_, physical) = self.reg_location(hive, path);
        RegKey::predef(HKEY_CURRENT_USER).create_subkey(physical).unwrap().0
    }

    /// Volcado completo del Registro redirigido: `ruta|valor → (tipo, bytes)`.
    /// Las claves aparecen aunque estén vacías, para detectar restos.
    pub fn dump_registry(&self) -> BTreeMap<String, (u32, Vec<u8>)> {
        fn walk(key: &RegKey, path: String, out: &mut BTreeMap<String, (u32, Vec<u8>)>) {
            out.insert(format!("{path}\\"), (0, Vec::new()));
            for (name, value) in key.enum_values().map(Result::unwrap) {
                out.insert(format!("{path}|{name}"), (value.vtype as u32, value.bytes.into_owned()));
            }
            for sub in key.enum_keys().map(Result::unwrap) {
                let child = key.open_subkey_with_flags(&sub, KEY_READ).unwrap();
                walk(&child, format!("{path}\\{sub}"), out);
            }
        }
        let mut out = BTreeMap::new();
        for hive in ["HKLM", "HKCU"] {
            if let Ok(key) = self.root.key().open_subkey(hive) {
                walk(&key, hive.to_string(), &mut out);
            }
        }
        out
    }
}

impl SystemApi for FakeSystem {
    fn reg_location(&self, hive: Hive, path: &str) -> (Hive, String) {
        (Hive::HKCU, format!(r"{}\{}\{path}", self.root.path, hive.as_str()))
    }

    fn service_config(&self, name: &str) -> io::Result<Option<ServiceConfig>> {
        Ok(self.mem().services.get(&name.to_ascii_lowercase()).copied())
    }
    fn set_service_start(&self, name: &str, start_type: u32, delayed_auto: bool) -> io::Result<()> {
        let mut m = self.mem();
        let s = m.services.get_mut(&name.to_ascii_lowercase()).ok_or(io::ErrorKind::NotFound)?;
        s.start_type = start_type;
        s.delayed_auto = delayed_auto;
        Ok(())
    }
    fn stop_service(&self, name: &str) -> io::Result<()> {
        let mut m = self.mem();
        m.services.get_mut(&name.to_ascii_lowercase()).ok_or(io::ErrorKind::NotFound)?.running = false;
        Ok(())
    }
    fn start_service(&self, name: &str) -> io::Result<()> {
        let mut m = self.mem();
        let s = m.services.get_mut(&name.to_ascii_lowercase()).ok_or(io::ErrorKind::NotFound)?;
        if s.start_type == SERVICE_OFF {
            return Err(io::Error::other("servicio deshabilitado"));
        }
        s.running = true;
        Ok(())
    }

    fn active_power_scheme(&self) -> io::Result<u128> {
        Ok(self.mem().active)
    }
    fn power_scheme_exists(&self, scheme: u128) -> io::Result<bool> {
        Ok(self.mem().schemes.contains_key(&scheme))
    }
    fn create_power_scheme(&self, sources: &[u128], new: u128, name: &str) -> io::Result<()> {
        let mut m = self.mem();
        let mut copy = sources.iter().find_map(|s| m.schemes.get(s)).cloned().ok_or(io::ErrorKind::NotFound)?;
        copy.name = name.into();
        m.schemes.insert(new, copy);
        Ok(())
    }
    fn set_active_power_scheme(&self, scheme: u128) -> io::Result<()> {
        let mut m = self.mem();
        if !m.schemes.contains_key(&scheme) {
            return Err(io::ErrorKind::NotFound.into());
        }
        m.active = scheme;
        Ok(())
    }
    fn delete_power_scheme(&self, scheme: u128) -> io::Result<()> {
        let mut m = self.mem();
        if m.active == scheme {
            return Err(io::Error::other("no se puede borrar el plan activo"));
        }
        m.schemes.remove(&scheme).map(|_| ()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }
    fn read_ac_index(&self, scheme: u128, id: PowerSettingId) -> io::Result<u32> {
        let m = self.mem();
        let s = m.schemes.get(&scheme).ok_or(io::ErrorKind::NotFound)?;
        Ok(s.ac.get(&(id.subgroup, id.setting)).copied().unwrap_or(self.inherited_ac))
    }
    fn has_ac_override(&self, scheme: u128, id: PowerSettingId) -> io::Result<bool> {
        Ok(self.mem().schemes.get(&scheme).is_some_and(|s| s.ac.contains_key(&(id.subgroup, id.setting))))
    }
    fn write_ac_index(&self, scheme: u128, id: PowerSettingId, value: u32) -> io::Result<()> {
        let mut m = self.mem();
        let s = m.schemes.get_mut(&scheme).ok_or(io::ErrorKind::NotFound)?;
        s.ac.insert((id.subgroup, id.setting), value);
        Ok(())
    }

    fn network_adapters(&self) -> io::Result<Vec<NetAdapter>> {
        Ok(self.adapters.clone())
    }
    fn dns_servers(&self, guid: &str, ipv6: bool) -> io::Result<String> {
        let (_, physical) = self.reg_location(Hive::HKLM, &dns_interface_key(guid, ipv6));
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(physical);
        match key.and_then(|k| k.get_value::<String, _>(DNS_VALUE)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            other => other,
        }
    }
    fn set_dns_servers(&self, guid: &str, ipv6: bool, servers: &str) -> io::Result<()> {
        if ipv6 && *self.fail_dns_ipv6.lock().unwrap() {
            return Err(io::Error::other("fallo inyectado en DNS IPv6"));
        }
        // Como `SetInterfaceDnsSettings`: el valor se crea aunque la lista quede vacía.
        self.seed_key(Hive::HKLM, &dns_interface_key(guid, ipv6)).set_value(DNS_VALUE, &servers)
    }
    fn flush_dns(&self) -> io::Result<()> {
        Ok(())
    }

    fn startup_task(&self) -> io::Result<Option<String>> {
        Ok(self.mem().startup_task.clone())
    }
    fn own_startup_task(&self) -> io::Result<String> {
        Ok("<Task>propia</Task>".into())
    }
    fn set_startup_task(&self, xml: Option<&str>) -> io::Result<()> {
        self.mem().startup_task = xml.map(str::to_string);
        Ok(())
    }

    fn processes(&self) -> io::Result<Vec<ProcessEntry>> {
        Ok(self.mem().processes.iter().map(|(pid, p)| ProcessEntry { pid: *pid, name: p.0.clone() }).collect())
    }
    fn process_path(&self, pid: u32) -> Option<String> {
        self.mem().processes.get(&pid).map(|p| p.1.clone())
    }
    fn priority(&self, pid: u32) -> io::Result<u32> {
        let m = self.mem();
        if m.protected.contains(&pid) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        m.processes.get(&pid).map(|p| p.2).ok_or_else(|| io::ErrorKind::NotFound.into())
    }
    fn set_priority(&self, pid: u32, class: u32) -> io::Result<()> {
        let mut m = self.mem();
        m.processes.get_mut(&pid).ok_or(io::ErrorKind::NotFound)?.2 = class;
        Ok(())
    }

    fn pci_devices(&self) -> io::Result<Vec<PciDevice>> {
        Ok(self.devices.clone())
    }
    fn hags_supported(&self) -> Option<bool> {
        self.hags
    }
    fn is_laptop(&self) -> bool {
        self.laptop
    }
    fn foreign_session_user(&self) -> Option<String> {
        self.session_user.clone()
    }
    fn is_hybrid_cpu(&self) -> bool {
        self.hybrid
    }

    fn bundled_wallpaper_path(&self) -> io::Result<String> {
        Ok(r"C:\Fake\KaelOS\branding\kaelos_desktop_4k.png".to_string())
    }
    fn install_bundled_wallpaper(&self) -> io::Result<String> {
        *self.bundled_wallpaper_installs.lock().unwrap() += 1;
        self.bundled_wallpaper_path()
    }

    fn refresh_desktop(&self, wallpaper: bool) -> io::Result<()> {
        self.desktop_refreshes.lock().unwrap().push(wallpaper);
        Ok(())
    }
    /// Como Windows: el paquete desaparece de la lista de la cuenta.
    fn remove_app(&self, package: &str) -> io::Result<()> {
        if *self.fail_remove_app.lock().unwrap() {
            return Err(io::Error::other("Windows no pudo quitarla (prueba)"));
        }
        let (_, path) = self.reg_location(Hive::HKCU, crate::core::platform::PACKAGES_KEY);
        let packages = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(path, KEY_READ | KEY_WRITE)?;
        let found: Vec<String> = packages
            .enum_keys()
            .collect::<io::Result<Vec<_>>>()?
            .into_iter()
            .filter(|full| full.split_once('_').is_some_and(|(name, _)| name.eq_ignore_ascii_case(package)))
            .collect();
        if found.is_empty() || *self.stale_packages.lock().unwrap() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no instalada"));
        }
        for full in found {
            packages.delete_subkey_all(full)?;
        }
        self.removed_apps.lock().unwrap().push(package.to_string());
        Ok(())
    }
}
