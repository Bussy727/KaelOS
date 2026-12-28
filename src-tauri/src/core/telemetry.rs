//! Telemetría en vivo, de solo lectura y sin drivers propios.
//!
//! - CPU y discos: `sysinfo`. RAM: `GlobalMemoryStatusEx`.
//! - GPU de cualquier fabricante: contadores PDH `GPU Engine` / `GPU Adapter
//!   Memory` (los del Administrador de tareas) y temperatura por
//!   `D3DKMTQueryAdapterInfo(ADAPTERPERFDATA)` (WDDM 2.4+).
//! - Temperatura de CPU: Windows no la expone sin un driver de kernel (WinRing0
//!   está prohibido), así que no se muestra.

use crate::core::hardware::{detect_ram, GpuInfo};
use serde::Serialize;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use sysinfo::{Disks, System};
use windows::core::{w, PCWSTR};
use windows::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMT_ADAPTER_PERFDATA,
    D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, KMTQAITYPE_ADAPTERPERFDATA,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
};

/// Los discos cambian despacio: se releen cada N muestras.
const DISK_REFRESH_EVERY: u32 = 30;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSample {
    pub name: String,
    pub usage_percent: Option<f32>,
    pub temperature_c: Option<f32>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSample {
    pub mount: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub is_ssd: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetrySample {
    pub timestamp_ms: u64,
    /// `None` en la primera lectura: el uso se calcula entre dos muestras.
    pub cpu_percent: Option<f32>,
    pub per_logical_percent: Vec<f32>,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub gpus: Vec<GpuSample>,
    pub disks: Vec<DiskSample>,
    pub timer_resolution_ms: Option<f64>,
    pub uptime_secs: Option<u64>,
    /// Procesos en ejecución (instantánea ToolHelp: no abre ninguno).
    pub process_count: Option<usize>,
}

pub struct Sampler {
    /// `None` si `sysinfo` no pudo inicializarse: el resto de lecturas siguen.
    system: Option<System>,
    disks: Option<Disks>,
    counters: Option<GpuCounters>,
    gpus: Vec<GpuInfo>,
    samples: u32,
}

impl Sampler {
    pub fn new(gpus: Vec<GpuInfo>) -> Self {
        let mut system = System::new().ok();
        if let Some(s) = system.as_mut() {
            s.refresh_cpu_usage();
        }
        Self {
            system,
            disks: Disks::new_with_refreshed_list().ok(),
            counters: GpuCounters::open(),
            gpus,
            samples: 0,
        }
    }

    pub fn sample(&mut self) -> TelemetrySample {
        if let Some(s) = self.system.as_mut() {
            s.refresh_cpu_usage();
        }
        if self.samples > 0 && self.samples.is_multiple_of(DISK_REFRESH_EVERY) {
            if let Some(d) = self.disks.as_mut() {
                d.refresh(true);
            }
        }
        let first = self.samples == 0;
        self.samples = self.samples.wrapping_add(1);

        let ram = detect_ram();
        let readings = self.counters.as_mut().map(GpuCounters::collect).unwrap_or_default();
        let gpus = self
            .gpus
            .iter()
            .map(|g| {
                let key = luid_key(g.luid.0, g.luid.1);
                GpuSample {
                    name: g.name.clone(),
                    // Como la CPU: es un contador de tasa, la primera lectura no vale.
                    usage_percent: readings.usage.get(&key).copied().filter(|_| !first),
                    temperature_c: gpu_temperature(g.luid),
                    vram_used_bytes: readings.dedicated.get(&key).copied(),
                    vram_total_bytes: g.dedicated_vram_bytes,
                }
            })
            .collect();

        TelemetrySample {
            timestamp_ms: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64),
            cpu_percent: self.system.as_ref().filter(|_| !first).map(|s| s.global_cpu_usage().clamp(0.0, 100.0)),
            per_logical_percent: self
                .system
                .as_ref()
                .filter(|_| !first)
                .map(|s| s.cpus().iter().map(|c| c.usage().clamp(0.0, 100.0)).collect())
                .unwrap_or_default(),
            ram_used_bytes: ram.total_bytes.saturating_sub(ram.available_bytes),
            ram_total_bytes: ram.total_bytes,
            gpus,
            disks: self
                .disks
                .iter()
                .flat_map(|d| d.iter())
                .filter(|d| !d.is_removable() && d.total_space() > 0)
                .map(|d| DiskSample {
                    mount: d.mount_point().display().to_string(),
                    total_bytes: d.total_space(),
                    available_bytes: d.available_space(),
                    is_ssd: match d.kind() {
                        sysinfo::DiskKind::SSD => Some(true),
                        sysinfo::DiskKind::HDD => Some(false),
                        sysinfo::DiskKind::Unknown(_) => None,
                    },
                })
                .collect(),
            timer_resolution_ms: timer_resolution_ms(),
            process_count: crate::core::platform::process::snapshot().ok().map(|p| p.len()),
            uptime_secs: System::uptime().ok(),
        }
    }
}

// ───────────────────────────── Temporizador ─────────────────────────────

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryTimerResolution(minimum: *mut u32, maximum: *mut u32, current: *mut u32) -> i32;
}

/// Resolución actual del temporizador de Windows (unidades de 100 ns → ms).
pub fn timer_resolution_ms() -> Option<f64> {
    let (mut min, mut max, mut current) = (0u32, 0u32, 0u32);
    // SAFETY: escribe tres `u32`, vivos durante la llamada.
    let status = unsafe { NtQueryTimerResolution(&mut min, &mut max, &mut current) };
    (status >= 0 && current > 0).then(|| f64::from(current) / 10_000.0)
}

// ───────────────────────────── GPU ─────────────────────────────

/// Mismo formato que usan los nombres de instancia de PDH.
pub fn luid_key(high: i32, low: u32) -> String {
    format!("luid_0x{:08x}_0x{:08x}", high as u32, low)
}

fn instance_luid(instance: &str) -> Option<String> {
    let lower = instance.to_ascii_lowercase();
    let start = lower.find("luid_0x")?;
    // "luid_0x00000000_0x0000d1c5" = 26 caracteres.
    lower.get(start..start + 26).map(str::to_string)
}

/// Identifica un motor físico de una GPU, ignorando el proceso (`pid_…_`).
fn engine_key(instance: &str) -> Option<String> {
    let lower = instance.to_ascii_lowercase();
    let start = lower.find("luid_0x")?;
    let end = lower.find("_engtype").unwrap_or(lower.len());
    lower.get(start..end).map(str::to_string)
}

/// Igual que el Administrador de tareas: se suma cada motor entre procesos y el
/// uso de la GPU es el del motor más ocupado.
pub fn aggregate_gpu_usage<'a>(items: impl IntoIterator<Item = (&'a str, f64)>) -> HashMap<String, f32> {
    let mut engines: HashMap<String, f64> = HashMap::new();
    for (name, value) in items {
        if let Some(key) = engine_key(name) {
            *engines.entry(key).or_default() += value;
        }
    }
    let mut out: HashMap<String, f32> = HashMap::new();
    for (key, value) in engines {
        let Some(luid) = instance_luid(&key) else { continue };
        let slot = out.entry(luid).or_default();
        *slot = slot.max(value.clamp(0.0, 100.0) as f32);
    }
    out
}

#[derive(Default)]
struct GpuReadings {
    usage: HashMap<String, f32>,
    dedicated: HashMap<String, u64>,
}

struct GpuCounters {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
}

// SAFETY: los identificadores PDH no tienen afinidad de hilo y `Sampler` se usa siempre
// tras un `Mutex`.
unsafe impl Send for GpuCounters {}

impl GpuCounters {
    fn open() -> Option<Self> {
        // SAFETY: las rutas son `w!`, y la consulta y los contadores se escriben en variables vivas. Si algo falla,
        // `Drop` cierra la consulta.
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut counters = Self { query, engine: PDH_HCOUNTER::default(), memory: PDH_HCOUNTER::default() };
            // Rutas en inglés: funcionan en cualquier idioma de Windows.
            let engine = PdhAddEnglishCounterW(query, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut counters.engine);
            let memory = PdhAddEnglishCounterW(query, w!(r"\GPU Adapter Memory(*)\Dedicated Usage"), 0, &mut counters.memory);
            if engine != 0 || memory != 0 {
                return None; // `Drop` cierra la consulta.
            }
            let _ = PdhCollectQueryData(query);
            Some(counters)
        }
    }

    fn collect(&mut self) -> GpuReadings {
        // SAFETY: la consulta está abierta mientras exista `self`.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return GpuReadings::default();
        }
        let engines = read_array(self.engine);
        let memory = read_array(self.memory);
        let mut dedicated: HashMap<String, u64> = HashMap::new();
        for (name, value) in &memory {
            if let Some(luid) = instance_luid(name) {
                *dedicated.entry(luid).or_default() += value.max(0.0) as u64;
            }
        }
        GpuReadings { usage: aggregate_gpu_usage(engines.iter().map(|(n, v)| (n.as_str(), *v))), dedicated }
    }
}

impl Drop for GpuCounters {
    fn drop(&mut self) {
        // SAFETY: la consulta es nuestra y se cierra solo aquí; los contadores se van con ella.
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

fn read_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    // SAFETY: `items` apunta a `size` bytes de `buf`, alineados a 8. Si la llamada acierta, ahí hay `count`
    // elementos, y sus nombres están en el mismo `buf`, que vive hasta el final. Se pidió `DOUBLE`.
    unsafe {
        let (mut size, mut count) = (0u32, 0u32);
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None) != PDH_MORE_DATA {
            return Vec::new();
        }
        // El búfer contiene las estructuras seguidas de los nombres.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
            return Vec::new();
        }
        std::slice::from_raw_parts(items, count as usize)
            .iter()
            // CStatus 0 = dato válido, 1 = dato nuevo.
            .filter(|i| i.FmtValue.CStatus <= 1 && !i.szName.is_null())
            .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
            .collect()
    }
}

/// Décimas de grado → °C. 0 significa que el controlador no lo informa.
fn gpu_temperature(luid: (i32, u32)) -> Option<f32> {
    // SAFETY: `data` y su tamaño van juntos y viven durante la llamada; el adaptador se cierra una sola vez.
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { LowPart: luid.1, HighPart: luid.0 }, hAdapter: 0 };
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
            return None;
        }
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: &mut data as *mut _ as *mut _,
            PrivateDriverDataSize: std::mem::size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let ok = D3DKMTQueryAdapterInfo(&mut query).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        let celsius = data.Temperature as f32 / 10.0;
        (ok && celsius > 0.0 && celsius < 150.0).then_some(celsius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::hardware::detect_hardware;

    #[test]
    fn uso_gpu_suma_procesos_y_toma_el_motor_mas_ocupado() {
        let a = "pid_10_luid_0x00000000_0x0000D1C5_phys_0_eng_0_engtype_3D";
        let b = "pid_20_luid_0x00000000_0x0000D1C5_phys_0_eng_0_engtype_3D";
        let c = "pid_20_luid_0x00000000_0x0000D1C5_phys_0_eng_5_engtype_Copy";
        let usage = aggregate_gpu_usage([(a, 30.0), (b, 25.0), (c, 40.0)]);
        assert_eq!(usage.get(&luid_key(0, 0xD1C5)), Some(&55.0));
    }

    #[test]
    fn instancias_ajenas_se_ignoran() {
        assert!(aggregate_gpu_usage([("_Total", 99.0)]).is_empty());
        assert_eq!(instance_luid("luid_0x0"), None);
    }

    /// Dos lecturas reales: la segunda ya trae porcentajes en rango.
    #[test]
    fn muestreo_real_en_rango() {
        let mut sampler = Sampler::new(detect_hardware().gpus);
        let first = sampler.sample();
        assert!(first.cpu_percent.is_none());
        assert!(first.gpus.iter().all(|g| g.usage_percent.is_none()));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let s = sampler.sample();
        println!("{}", serde_json::to_string_pretty(&s).unwrap());
        assert!((0.0..=100.0).contains(&s.cpu_percent.unwrap()));
        assert!(s.ram_used_bytes > 0 && s.ram_used_bytes < s.ram_total_bytes);
        assert!(s.timer_resolution_ms.unwrap() > 0.0);
        assert!(s.gpus.iter().filter_map(|g| g.usage_percent).all(|u| (0.0..=100.0).contains(&u)));
    }
}
