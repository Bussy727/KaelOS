//! Detección de hardware y entorno. **Todo es de solo lectura.**
//!
//! Cada bloque se separa en lectura (impura) y decisión (pura, testeable con
//! perfiles falsos de equipos que no tenemos delante).

use crate::core::tweaks::{GpuVendor, Requirements};
use crate::core::wmi;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, LUID};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GetSystemCpuSetInformation, GlobalMemoryStatusEx, RelationCache,
    CACHE_RELATIONSHIP, MEMORYSTATUSEX, OSVERSIONINFOW, SYSTEM_CPU_SET_INFORMATION,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::Win32::System::TpmBaseServices::{Tbsi_GetDeviceInfo, TPM_DEVICE_INFO};
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::RegKey;

const WINDOWS_11_FIRST_BUILD: u32 = 22_000;
/// Ningún CCD de Ryzen sin V-Cache supera 32 MiB de L3; a partir de 64 MiB es V-Cache.
const VCACHE_MIN_BYTES: u64 = 64 * 1024 * 1024;

// ───────────────────────────── Tipos ─────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub os: OsInfo,
    pub cpu: CpuTopology,
    /// TODAS las GPU físicas (un portátil híbrido tiene dos).
    pub gpus: Vec<GpuInfo>,
    pub ram: RamInfo,
    pub form_factor: FormFactor,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsInfo {
    pub name: String,
    pub display_version: String,
    pub build: u32,
    pub ubr: u32,
    pub is_win11: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CpuVendor {
    Intel,
    Amd,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInfo {
    /// En CPUs híbridas la clase más alta es el P-core; en el resto todas valen 0.
    pub efficiency_class: u8,
    pub logical_ids: Vec<u32>,
    pub l3_domain: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct L3Domain {
    pub size_bytes: u64,
    pub cores: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum X3dKind {
    None,
    /// Un único dominio L3 con V-Cache (7800X3D, 9800X3D): sin tweaks de topología.
    Uniform,
    /// Varios CCD y solo uno con V-Cache (7950X3D…): no forzar core parking al 100 %.
    #[serde(rename_all = "camelCase")]
    Asymmetric { vcache_domain: usize },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuTopology {
    pub vendor: CpuVendor,
    pub brand: String,
    pub hybrid: bool,
    pub logical: u32,
    pub cores: Vec<CoreInfo>,
    pub l3_domains: Vec<L3Domain>,
    pub x3d: X3dKind,
    pub processor_groups: u16,
}

impl CpuTopology {
    pub fn multi_l3(&self) -> bool {
        self.l3_domains.len() >= 2
    }

    pub fn asymmetric_x3d(&self) -> bool {
        matches!(self.x3d, X3dKind::Asymmetric { .. })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    pub vendor: Option<GpuVendor>,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_vram_bytes: u64,
    /// Identificador del adaptador en esta sesión (telemetría).
    #[serde(skip)]
    pub luid: (i32, u32),
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RamInfo {
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FormFactor {
    Desktop,
    Laptop,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TpmState {
    /// `None` = no se pudo consultar.
    pub present: Option<bool>,
    pub version: Option<&'static str>,
}

/// `None` = no se pudo leer. Nunca se presenta como "desactivado".
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityState {
    pub secure_boot: Option<bool>,
    pub tpm: TpmState,
    pub vbs_running: Option<bool>,
    pub hvci_running: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ServiceState {
    Missing,
    Stopped,
    Running,
    /// Existe pero no deja consultar su estado (o no se pudo abrir el SCM).
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceInfo {
    pub name: &'static str,
    pub state: ServiceState,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AntiCheat {
    pub id: &'static str,
    pub name: &'static str,
    /// `None`: no se pudo leer (nunca equivale a «no está»).
    pub installed: Option<bool>,
    pub running: bool,
    pub services: Vec<ServiceInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentReport {
    pub hardware: HardwareProfile,
    pub security: SecurityState,
    pub anticheats: Vec<AntiCheat>,
}

// ───────────────────────────── Gating ─────────────────────────────

impl HardwareProfile {
    /// Si no se cumple, el tweak ni se muestra ni se ejecuta.
    pub fn meets(&self, r: &Requirements) -> bool {
        r.gpu_vendor.is_none_or(|v| self.gpus.iter().any(|g| g.vendor == Some(v)))
            && r.hybrid_cpu.is_none_or(|h| self.cpu.hybrid == h)
            && r.multi_l3.is_none_or(|m| self.cpu.multi_l3() == m)
            && r.asymmetric_x3d.is_none_or(|a| self.cpu.asymmetric_x3d() == a)
            && r.min_windows_build.is_none_or(|b| self.os.build >= b)
            && r.desktop.is_none_or(|d| (self.form_factor == FormFactor::Desktop) == d)
    }
}

// ───────────────────────────── Entrada ─────────────────────────────

pub fn detect_hardware() -> HardwareProfile {
    HardwareProfile {
        os: detect_os(),
        cpu: detect_cpu(),
        gpus: detect_gpus(),
        ram: detect_ram(),
        form_factor: detect_form_factor(),
    }
}

// ───────────────────────────── Windows ─────────────────────────────

/// Firma que deja `Install-KaelOS.ps1` (`HKLM\SOFTWARE\KaelOS`).
pub const SIGNATURE_KEY: &str = r"SOFTWARE\KaelOS";

/// ¿Tiene este Windows KaelOS instalado? El valor conserva el nombre de cuando se instalaba con una ISO.
pub fn kaelos_installed() -> bool {
    hklm(SIGNATURE_KEY)
        .and_then(|k| k.get_value::<u32, _>("InstalledByIso").ok())
        == Some(1)
}

fn hklm(path: &str) -> Option<RegKey> {
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY).ok()
}

/// `ProductName` sigue diciendo "Windows 10" en Windows 11: manda el número de build.
pub fn windows_name(product_name: &str, build: u32) -> String {
    let fallback = if build >= WINDOWS_11_FIRST_BUILD { "Windows 11" } else { "Windows 10" };
    if product_name.is_empty() {
        fallback.to_string()
    } else if build >= WINDOWS_11_FIRST_BUILD {
        product_name.replacen("Windows 10", "Windows 11", 1)
    } else {
        product_name.to_string()
    }
}

fn detect_os() -> OsInfo {
    // RtlGetVersion no miente según el manifiesto (GetVersionEx sí).
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` lleva su tamaño y vive durante la llamada.
    let build = if unsafe { RtlGetVersion(&mut info) }.is_ok() { info.dwBuildNumber } else { 0 };
    let key = hklm(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let text = |name: &str| key.as_ref().and_then(|k| k.get_value::<String, _>(name).ok()).unwrap_or_default();
    OsInfo {
        name: windows_name(&text("ProductName"), build),
        display_version: text("DisplayVersion"),
        build,
        ubr: key.as_ref().and_then(|k| k.get_value::<u32, _>("UBR").ok()).unwrap_or(0),
        is_win11: build >= WINDOWS_11_FIRST_BUILD,
    }
}

// ───────────────────────────── CPU ─────────────────────────────

#[derive(Debug, Clone, Copy)]
pub struct RawCpuSet {
    pub group: u16,
    pub logical_index: u8,
    pub core_index: u8,
    pub llc_index: u8,
    pub efficiency_class: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct RawL3 {
    pub group: u16,
    pub mask: u64,
    pub size_bytes: u64,
}

/// Agrupa CPU sets en núcleos físicos y dominios L3, y clasifica X3D.
pub fn build_topology(vendor: CpuVendor, brand: String, hybrid: bool, sets: &[RawCpuSet], l3: &[RawL3]) -> CpuTopology {
    let mut domain_keys: Vec<(u16, u8)> = sets.iter().map(|s| (s.group, s.llc_index)).collect();
    domain_keys.sort_unstable();
    domain_keys.dedup();

    let mut cores: BTreeMap<(u16, u8), CoreInfo> = BTreeMap::new();
    for s in sets {
        let domain = domain_keys.binary_search(&(s.group, s.llc_index)).unwrap_or(0);
        cores
            .entry((s.group, s.core_index))
            .or_insert_with(|| CoreInfo { efficiency_class: s.efficiency_class, logical_ids: Vec::new(), l3_domain: domain })
            .logical_ids
            .push(u32::from(s.group) * 64 + u32::from(s.logical_index));
    }
    let cores: Vec<CoreInfo> = cores.into_values().collect();

    let l3_domains: Vec<L3Domain> = domain_keys
        .iter()
        .enumerate()
        .map(|(i, &(group, llc))| {
            let size_bytes = l3
                .iter()
                .find(|c| c.group == group && llc < 64 && c.mask & (1u64 << llc) != 0)
                .map_or(0, |c| c.size_bytes);
            L3Domain { size_bytes, cores: cores.iter().filter(|c| c.l3_domain == i).count() as u32 }
        })
        .collect();

    let mut groups: Vec<u16> = sets.iter().map(|s| s.group).collect();
    groups.sort_unstable();
    groups.dedup();

    CpuTopology {
        x3d: classify_x3d(vendor, &l3_domains),
        vendor,
        brand,
        hybrid,
        logical: sets.len() as u32,
        cores,
        l3_domains,
        processor_groups: groups.len() as u16,
    }
}

pub fn classify_x3d(vendor: CpuVendor, domains: &[L3Domain]) -> X3dKind {
    if vendor != CpuVendor::Amd {
        return X3dKind::None;
    }
    let Some((largest, d)) = domains.iter().enumerate().max_by_key(|(_, d)| d.size_bytes) else {
        return X3dKind::None;
    };
    // El umbral evita confundir APUs con L3 desiguales (Zen 5 + Zen 5c) con X3D.
    if d.size_bytes < VCACHE_MIN_BYTES {
        X3dKind::None
    } else if domains.iter().all(|o| o.size_bytes == d.size_bytes) {
        X3dKind::Uniform
    } else {
        X3dKind::Asymmetric { vcache_domain: largest }
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unused_unsafe)] // `__cpuid` dejó de ser `unsafe` en toolchains recientes.
pub(crate) fn cpuid_vendor_and_hybrid() -> (CpuVendor, bool) {
    use std::arch::x86_64::{__cpuid, __cpuid_count};
    // SAFETY: todo procesador de 64 bits tiene CPUID.
    let r0 = unsafe { __cpuid(0) };
    let mut raw = Vec::with_capacity(12);
    for reg in [r0.ebx, r0.edx, r0.ecx] {
        raw.extend_from_slice(&reg.to_le_bytes());
    }
    let vendor = match raw.as_slice() {
        b"GenuineIntel" => CpuVendor::Intel,
        b"AuthenticAMD" => CpuVendor::Amd,
        _ => CpuVendor::Other,
    };
    // CPUID.07H:EDX[15]. La generación no basta (hay Intel 12ª sin E-cores).
    // SAFETY: la hoja 7 existe: se acaba de comprobar en `r0.eax`.
    let hybrid = r0.eax >= 7 && (unsafe { __cpuid_count(7, 0) }.edx >> 15) & 1 == 1;
    (vendor, hybrid)
}

#[cfg(not(target_arch = "x86_64"))]
pub(crate) fn cpuid_vendor_and_hybrid() -> (CpuVendor, bool) {
    (CpuVendor::Other, false)
}

fn read_cpu_sets() -> Vec<RawCpuSet> {
    let mut len = 0u32;
    // SAFETY: sin búfer, solo escribe en `len` el tamaño que hace falta.
    unsafe {
        let _ = GetSystemCpuSetInformation(None, 0, &mut len, None, None);
    }
    if len == 0 {
        return Vec::new();
    }
    // Vec<u64> garantiza la alineación de las estructuras.
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    let base = buf.as_mut_ptr() as *mut u8;
    // SAFETY: `base` apunta a `len` bytes de `buf`, alineados a 8.
    let ok = unsafe {
        GetSystemCpuSetInformation(Some(base as *mut SYSTEM_CPU_SET_INFORMATION), len, &mut len, None, None)
    };
    if !ok.as_bool() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + std::mem::size_of::<SYSTEM_CPU_SET_INFORMATION>() <= len as usize {
        // SAFETY: el `while` asegura que la estructura entera cabe en lo que ha escrito Windows.
        let entry = unsafe { std::ptr::read_unaligned(base.add(offset) as *const SYSTEM_CPU_SET_INFORMATION) };
        if entry.Size == 0 {
            break;
        }
        // Type 0 = CpuSetInformation (el único definido).
        if entry.Type.0 == 0 {
            // SAFETY: `Type` 0 dice que la unión contiene `CpuSet`.
            let set = unsafe { entry.Anonymous.CpuSet };
            out.push(RawCpuSet {
                group: set.Group,
                logical_index: set.LogicalProcessorIndex,
                core_index: set.CoreIndex,
                llc_index: set.LastLevelCacheIndex,
                efficiency_class: set.EfficiencyClass,
            });
        }
        offset += entry.Size as usize;
    }
    out
}

fn read_l3_caches() -> Vec<RawL3> {
    let mut len = 0u32;
    // SAFETY: sin búfer, solo escribe en `len` el tamaño que hace falta.
    unsafe {
        let _ = GetLogicalProcessorInformationEx(RelationCache, None, &mut len);
    }
    if len == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    let base = buf.as_mut_ptr() as *mut u8;
    // SAFETY: `base` apunta a `len` bytes de `buf`, alineados a 8.
    let ok = unsafe {
        GetLogicalProcessorInformationEx(RelationCache, Some(base as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX), &mut len)
    };
    if ok.is_err() {
        return Vec::new();
    }
    // Cada registro: u32 Relationship, u32 Size, y la unión. Los registros miden
    // menos que la unión completa, así que se leen por desplazamiento.
    const HEADER: usize = 8;
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + HEADER <= len as usize {
        // SAFETY: el `while` asegura que la cabecera de 8 bytes cabe en lo que ha escrito Windows.
        let size = unsafe { std::ptr::read_unaligned(base.add(offset + 4) as *const u32) } as usize;
        if size == 0 || offset + size > len as usize {
            break;
        }
        if size >= HEADER + std::mem::size_of::<CACHE_RELATIONSHIP>() {
            // SAFETY: el registro cabe entero en el búfer y mide al menos lo que esta estructura.
            let cache = unsafe { std::ptr::read_unaligned(base.add(offset + HEADER) as *const CACHE_RELATIONSHIP) };
            if cache.Level == 3 {
                // SAFETY: las dos variantes de la unión empiezan por esta máscara, y cualquier valor es válido.
                let affinity = unsafe { cache.Anonymous.GroupMask };
                out.push(RawL3 { group: affinity.Group, mask: affinity.Mask as u64, size_bytes: u64::from(cache.CacheSize) });
            }
        }
        offset += size;
    }
    out
}

fn detect_cpu() -> CpuTopology {
    let (vendor, hybrid) = cpuid_vendor_and_hybrid();
    let brand = hklm(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
        .and_then(|k| k.get_value::<String, _>("ProcessorNameString").ok())
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|| "CPU desconocida".into());
    build_topology(vendor, brand, hybrid, &read_cpu_sets(), &read_l3_caches())
}

// ───────────────────────────── GPU ─────────────────────────────

pub fn gpu_vendor_from_id(vendor_id: u32) -> Option<GpuVendor> {
    match vendor_id {
        0x10DE => Some(GpuVendor::Nvidia),
        0x1002 => Some(GpuVendor::Amd),
        0x8086 => Some(GpuVendor::Intel),
        _ => None,
    }
}

pub(crate) fn detect_gpus() -> Vec<GpuInfo> {
    let mut out: Vec<GpuInfo> = Vec::new();
    // SAFETY: sin punteros; el tipo de la interfaz lo comprueba COM.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return out;
    };
    for index in 0.. {
        // Termina con DXGI_ERROR_NOT_FOUND.
        // SAFETY: `factory` es una interfaz COM viva.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else { break };
        // SAFETY: `adapter` es una interfaz COM viva.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        // Fuera el "Microsoft Basic Render Driver" y otros adaptadores por software.
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || desc.VendorId == 0x1414 {
            continue;
        }
        let LUID { LowPart, HighPart } = desc.AdapterLuid;
        if out.iter().any(|g| g.luid == (HighPart, LowPart)) {
            continue;
        }
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        out.push(GpuInfo {
            name: String::from_utf16_lossy(&desc.Description[..end]).trim().to_string(),
            vendor: gpu_vendor_from_id(desc.VendorId),
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            dedicated_vram_bytes: desc.DedicatedVideoMemory as u64,
            luid: (HighPart, LowPart),
        });
    }
    out
}

// ───────────────────────────── RAM y equipo ─────────────────────────────

pub fn detect_ram() -> RamInfo {
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` lleva su tamaño y vive durante la llamada.
    match unsafe { GlobalMemoryStatusEx(&mut status) } {
        Ok(()) => RamInfo { total_bytes: status.ullTotalPhys, available_bytes: status.ullAvailPhys },
        Err(_) => RamInfo { total_bytes: 0, available_bytes: 0 },
    }
}

/// `BatteryFlag == 128` → sin batería. Si no se sabe, se trata como portátil
/// (lo conservador: solo se tocarían índices de energía AC).
pub fn form_factor_from_battery(flag: Option<u8>) -> FormFactor {
    match flag {
        Some(128) => FormFactor::Desktop,
        _ => FormFactor::Laptop,
    }
}

pub(crate) fn detect_form_factor() -> FormFactor {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` vive durante la llamada.
    let flag = unsafe { GetSystemPowerStatus(&mut status) }.ok().map(|_| status.BatteryFlag);
    form_factor_from_battery(flag)
}

// ───────────────────────────── Seguridad ─────────────────────────────

pub fn security_state() -> SecurityState {
    // Ausente en equipos con BIOS heredada: se informa como desconocido.
    let secure_boot = hklm(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State")
        .and_then(|k| k.get_value::<u32, _>("UEFISecureBootEnabled").ok())
        .map(|v| v == 1);
    let (vbs_running, hvci_running) = match device_guard() {
        Some((status, services)) => (Some(status == 2), Some(services.contains(&2))),
        None => (None, None),
    };
    SecurityState { secure_boot, tpm: tpm_state(), vbs_running, hvci_running }
}

/// `(VirtualizationBasedSecurityStatus, SecurityServicesRunning)`.
fn device_guard() -> Option<(i64, Vec<u32>)> {
    wmi::query(
        r"ROOT\Microsoft\Windows\DeviceGuard",
        "SELECT VirtualizationBasedSecurityStatus, SecurityServicesRunning FROM Win32_DeviceGuard",
        |row| {
            Ok((
                wmi::get_i64(row, w!("VirtualizationBasedSecurityStatus"))?,
                wmi::get_u32_array(row, w!("SecurityServicesRunning"))?,
            ))
        },
    )
    .ok()?
    .into_iter()
    .next()
}

fn tpm_state() -> TpmState {
    const TBS_E_TPM_NOT_FOUND: u32 = 0x8028_400F;
    let mut info = TPM_DEVICE_INFO::default();
    // SAFETY: se pasa `info`, vivo durante la llamada, con su tamaño.
    let code = unsafe {
        Tbsi_GetDeviceInfo(std::mem::size_of::<TPM_DEVICE_INFO>() as u32, &mut info as *mut _ as *mut _)
    };
    match code {
        0 => TpmState {
            present: Some(true),
            version: match info.tpmVersion {
                1 => Some("1.2"),
                2 => Some("2.0"),
                _ => None,
            },
        },
        TBS_E_TPM_NOT_FOUND => TpmState { present: Some(false), version: None },
        _ => TpmState { present: None, version: None },
    }
}

// ───────────────────────────── Anti-cheats ─────────────────────────────

struct AntiCheatSpec {
    id: &'static str,
    name: &'static str,
    services: &'static [&'static str],
    /// Carpeta bajo `%ProgramFiles%`: Vanguard puede estar instalado sin `vgk` cargado.
    install_dir: Option<&'static str>,
}

/// Servicios y carpetas por los que se reconoce cada anti-cheat.
const ANTI_CHEATS: &[AntiCheatSpec] = &[
    AntiCheatSpec { id: "vanguard", name: "Riot Vanguard", services: &["vgc", "vgk"], install_dir: Some("Riot Vanguard") },
    AntiCheatSpec { id: "faceit", name: "FACEIT Anti-Cheat", services: &["FACEIT", "FACEITService"], install_dir: Some("FACEIT AC") },
    AntiCheatSpec { id: "eac", name: "Easy Anti-Cheat", services: &["EasyAntiCheat", "EasyAntiCheat_EOS"], install_dir: None },
    AntiCheatSpec { id: "battleye", name: "BattlEye", services: &["BEService", "BEDaisy"], install_dir: None },
    // Sin carpeta: las de EA y ACE se quedan en el disco después de desinstalarlos.
    AntiCheatSpec { id: "javelin", name: "EA Javelin", services: &["EAAntiCheatService"], install_dir: None },
    AntiCheatSpec { id: "ricochet", name: "Ricochet", services: &["atvi-randgrid_sr", "atvi-randgrid_msstore"], install_dir: None },
    AntiCheatSpec {
        id: "ace",
        name: "Anti-Cheat Expert (ACE)",
        services: &["AntiCheatExpert Service", "AntiCheatExpert Protection", "ACE-BASE", "ACE-GAME"],
        install_dir: None,
    },
];

struct ServiceManager(Option<SC_HANDLE>);

impl ServiceManager {
    fn open() -> Self {
        // Solo conectar: nunca se pide ningún permiso de escritura.
        // SAFETY: los nulos son el equipo local y la base de datos por defecto.
        Self(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }.ok())
    }

    fn state(&self, name: &str) -> ServiceState {
        let Some(manager) = self.0 else { return ServiceState::Unknown };
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` acaba en 0 y vive durante la llamada.
        match unsafe { OpenServiceW(manager, PCWSTR(wide.as_ptr()), SERVICE_QUERY_STATUS) } {
            Ok(service) => {
                let mut status = SERVICE_STATUS::default();
                // SAFETY: `service` está abierto y `status` vive durante la llamada.
                let state = match unsafe { QueryServiceStatus(service, &mut status) } {
                    Ok(()) if status.dwCurrentState == SERVICE_RUNNING => ServiceState::Running,
                    Ok(()) => ServiceState::Stopped,
                    Err(_) => ServiceState::Unknown,
                };
                // SAFETY: `service` es nuestro y no se usa más.
                let _ = unsafe { CloseServiceHandle(service) };
                state
            }
            Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => ServiceState::Missing,
            Err(_) => ServiceState::Unknown,
        }
    }
}

impl Drop for ServiceManager {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            // SAFETY: es nuestro y se cierra solo aquí.
            let _ = unsafe { CloseServiceHandle(handle) };
        }
    }
}

pub fn classify_anticheat(
    id: &'static str,
    name: &'static str,
    services: Vec<ServiceInfo>,
    dir_exists: bool,
) -> AntiCheat {
    let any = |states: &[ServiceState]| services.iter().any(|s| states.contains(&s.state));
    let installed = if dir_exists || any(&[ServiceState::Running, ServiceState::Stopped]) {
        Some(true)
    } else if any(&[ServiceState::Unknown]) {
        None
    } else {
        Some(false)
    };
    let running = services.iter().any(|s| s.state == ServiceState::Running);
    AntiCheat { id, name, installed, running, services }
}

pub fn detect_anticheats() -> Vec<AntiCheat> {
    let manager = ServiceManager::open();
    let program_files = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from);
    ANTI_CHEATS
        .iter()
        .map(|spec| {
            let services = spec.services.iter().map(|&n| ServiceInfo { name: n, state: manager.state(n) }).collect();
            let dir_exists = match (&program_files, spec.install_dir) {
                (Some(root), Some(dir)) => root.join(dir).is_dir(),
                _ => false,
            };
            classify_anticheat(spec.id, spec.name, services, dir_exists)
        })
        .collect()
}

// ───────────────────────────── Tests ─────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    /// Construye CPU sets: `clusters` = (núcleos, hilos por núcleo, clase, L3 en MiB).
    pub(crate) fn fake_cpu(vendor: CpuVendor, hybrid: bool, clusters: &[(u8, u8, u8, u64)]) -> CpuTopology {
        let (mut sets, mut l3) = (Vec::new(), Vec::new());
        let (mut logical, mut core) = (0u8, 0u8);
        for &(cores, threads, class, l3_mib) in clusters {
            let first = logical;
            let mut mask = 0u64;
            for _ in 0..cores {
                for _ in 0..threads {
                    sets.push(RawCpuSet { group: 0, logical_index: logical, core_index: core, llc_index: first, efficiency_class: class });
                    mask |= 1 << logical;
                    logical += 1;
                }
                core += 1;
            }
            l3.push(RawL3 { group: 0, mask, size_bytes: l3_mib * MIB });
        }
        build_topology(vendor, "CPU de prueba".into(), hybrid, &sets, &l3)
    }

    pub(crate) fn fake_profile(cpu: CpuTopology, vendors: &[u32], build: u32) -> HardwareProfile {
        HardwareProfile {
            os: OsInfo { name: windows_name("", build), display_version: String::new(), build, ubr: 0, is_win11: build >= 22000 },
            cpu,
            gpus: vendors
                .iter()
                .enumerate()
                .map(|(i, &id)| GpuInfo { name: format!("GPU {i}"), vendor: gpu_vendor_from_id(id), vendor_id: id, device_id: 0, dedicated_vram_bytes: 0, luid: (0, i as u32) })
                .collect(),
            ram: RamInfo { total_bytes: 16 * 1024 * MIB, available_bytes: 8 * 1024 * MIB },
            form_factor: FormFactor::Desktop,
        }
    }

    #[test]
    fn x3d_asimetrico_se_detecta_y_bloquea_core_parking() {
        let cpu = fake_cpu(CpuVendor::Amd, false, &[(8, 2, 0, 96), (8, 2, 0, 32)]);
        assert_eq!(cpu.x3d, X3dKind::Asymmetric { vcache_domain: 0 });
        assert!(cpu.multi_l3());
        let profile = fake_profile(cpu, &[0x10DE], 26100);
        let parking = Requirements { asymmetric_x3d: Some(false), ..Requirements::NONE };
        assert!(!profile.meets(&parking));
    }

    #[test]
    fn x3d_uniforme_y_ryzen_normal() {
        let x3d = fake_cpu(CpuVendor::Amd, false, &[(8, 2, 0, 96)]);
        assert_eq!(x3d.x3d, X3dKind::Uniform);
        let r5500 = fake_cpu(CpuVendor::Amd, false, &[(6, 2, 0, 16)]);
        assert_eq!(r5500.x3d, X3dKind::None);
        assert_eq!((r5500.cores.len(), r5500.logical), (6, 12));
        assert!(!r5500.multi_l3());
    }

    /// Zen 5 + Zen 5c: L3 desiguales pero pequeñas, no es V-Cache.
    #[test]
    fn apu_con_l3_desiguales_no_es_x3d() {
        let strix = fake_cpu(CpuVendor::Amd, false, &[(4, 2, 0, 16), (8, 2, 0, 8)]);
        assert_eq!(strix.x3d, X3dKind::None);
        assert!(strix.multi_l3());
    }

    #[test]
    fn intel_hibrido_agrupa_p_y_e_cores() {
        let cpu = fake_cpu(CpuVendor::Intel, true, &[(6, 2, 1, 20), (4, 1, 0, 20)]);
        assert_eq!(cpu.cores.iter().filter(|c| c.efficiency_class == 1).count(), 6);
        assert_eq!(cpu.logical, 16);
        assert_eq!(cpu.x3d, X3dKind::None);
        let profile = fake_profile(cpu, &[0x8086, 0x10DE], 19045);
        assert!(profile.meets(&Requirements { hybrid_cpu: Some(true), ..Requirements::NONE }));
    }

    #[test]
    fn gating_por_gpu_y_build() {
        let cpu = fake_cpu(CpuVendor::Amd, false, &[(6, 2, 0, 16)]);
        let profile = fake_profile(cpu, &[0x1002], 19045);
        let nvidia = Requirements { gpu_vendor: Some(GpuVendor::Nvidia), ..Requirements::NONE };
        let amd = Requirements { gpu_vendor: Some(GpuVendor::Amd), ..Requirements::NONE };
        let win11 = Requirements { min_windows_build: Some(22000), ..Requirements::NONE };
        assert!(!profile.meets(&nvidia));
        assert!(profile.meets(&amd));
        assert!(!profile.meets(&win11));
        assert!(profile.meets(&Requirements::NONE));
    }

    #[test]
    fn nombre_de_windows_11_corregido() {
        assert_eq!(windows_name("Windows 10 Pro", 26200), "Windows 11 Pro");
        assert_eq!(windows_name("Windows 10 Pro", 19045), "Windows 10 Pro");
        assert_eq!(windows_name("", 26200), "Windows 11");
    }

    #[test]
    fn sin_dato_de_bateria_es_conservador() {
        assert_eq!(form_factor_from_battery(Some(128)), FormFactor::Desktop);
        assert_eq!(form_factor_from_battery(Some(1)), FormFactor::Laptop);
        assert_eq!(form_factor_from_battery(None), FormFactor::Laptop);
    }

    #[test]
    fn anticheat_instalado_sin_driver_cargado() {
        let services = vec![ServiceInfo { name: "vgk", state: ServiceState::Missing }];
        let ac = classify_anticheat("vanguard", "Riot Vanguard", services, true);
        assert!(ac.installed == Some(true) && !ac.running);
        let state = |state| classify_anticheat("vanguard", "Riot Vanguard", vec![ServiceInfo { name: "vgk", state }], false).installed;
        assert_eq!(state(ServiceState::Unknown), None, "no poder leerlo no es que no esté");
        assert_eq!(state(ServiceState::Missing), Some(false));
        assert_eq!(state(ServiceState::Stopped), Some(true));
    }

    /// Lo que se detecta es justo lo que ningún ajuste ni el Game Booster puede tocar.
    #[test]
    fn todo_anticheat_detectado_esta_protegido() {
        for name in ANTI_CHEATS.iter().flat_map(|a| a.services) {
            assert!(crate::core::platform::is_protected_service(name), "{name}");
        }
    }

    #[test]
    fn servicio_inexistente_se_distingue() {
        assert_eq!(ServiceManager::open().state("KaelServicioQueNoExiste"), ServiceState::Missing);
    }

    /// Detección real del equipo donde corren los tests: invariantes, no valores.
    #[test]
    fn deteccion_real_coherente() {
        let hw = detect_hardware();
        println!("{}", serde_json::to_string_pretty(&hw).unwrap());
        println!("{:?}", security_state());
        for ac in detect_anticheats() {
            println!("{} instalado={:?} activo={} {:?}", ac.name, ac.installed, ac.running, ac.services);
        }
        assert!(hw.os.build >= 10240);
        assert!(!hw.cpu.cores.is_empty());
        assert_eq!(hw.cpu.cores.iter().map(|c| c.logical_ids.len()).sum::<usize>(), hw.cpu.logical as usize);
        assert!(!hw.cpu.l3_domains.is_empty());
        assert!(hw.ram.total_bytes > hw.ram.available_bytes);
    }
}
