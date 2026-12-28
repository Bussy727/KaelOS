//! Benchmark rápido (10–15 s) para comparar el equipo antes y después de optimizar.
//! No cambia nada del sistema: solo calcula y escribe un archivo temporal que
//! Windows borra al cerrarlo (`FILE_FLAG_DELETE_ON_CLOSE`), incluso si la app muere.
//! Las cifras sirven para comparar el mismo equipo consigo mismo, no entre equipos.

use crate::core::backup::BackupEngine;
use crate::core::timer;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::hint::black_box;
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::Sleep;

const NO_BUFFERING: u32 = 0x2000_0000;
const WRITE_THROUGH: u32 = 0x8000_0000;
const DELETE_ON_CLOSE: u32 = 0x0400_0000;
const MIB: usize = 1024 * 1024;
const DISK_FILE: usize = 256 * MIB;
const BLOCK: usize = 4 * MIB;
const PAGE: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BenchResult {
    /// Segundos desde 1970 (UTC).
    pub when: u64,
    /// Millones de iteraciones por segundo en un núcleo.
    pub cpu_single: f64,
    /// Lo mismo en todos los hilos a la vez.
    pub cpu_multi: f64,
    pub threads: usize,
    pub memory_bandwidth_gbs: f64,
    pub memory_latency_ns: f64,
    /// Resolución del temporizador de Windows en ese momento.
    pub timer_resolution_ms: Option<f64>,
    /// Media de lo que tarda de verdad un `Sleep(1)` de Windows. Solo informa: no puntúa. Falta en
    /// resultados antiguos, que medían la espera de Rust (temporizador propio de alta resolución).
    #[serde(default)]
    pub win_sleep_avg_ms: Option<f64>,
    /// Desviación típica de esas esperas (jitter).
    #[serde(default)]
    pub win_sleep_jitter_ms: Option<f64>,
    pub disk_seq_read_mbs: Option<f64>,
    pub disk_seq_write_mbs: Option<f64>,
    pub disk_rand_read_iops: Option<f64>,
    pub disk_rand_write_iops: Option<f64>,
    /// Por qué no se midió el disco (espacio, permisos…).
    pub disk_error: Option<String>,
    /// Calculada al medir; falta en resultados antiguos.
    #[serde(default)]
    pub score: Option<BenchScore>,
}

/// Puntuación 0–100 de cada bloque y la total ponderada (60/40). Solo lo medido: la
/// puntuación de optimización no entra, porque aplicar ajustes subiría la nota sin ir más rápido.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BenchScore {
    pub total: f64,
    pub cpu: f64,
    pub disk: Option<f64>,
}

// Referencias del 100 %: un sobremesa de gama alta de 2026. Calibradas
// con un Ryzen 5 5500 (≈370 en un núcleo y ≈2 900 en 12 hilos, compilado con -O).
// shortcut: referencias fijas medidas en un solo equipo; recalibrar con más CPUs reales.
const REF_CPU_SINGLE: f64 = 550.0;
const REF_CPU_MULTI: f64 = 10_000.0;
const REF_DISK_SEQ_MBS: f64 = 3_500.0; // NVMe PCIe 3.0
const REF_DISK_RAND_IOPS: f64 = 20_000.0; // 4K aleatorio con una sola petición en cola

fn pct(value: f64, reference: f64) -> f64 {
    (value / reference * 100.0).clamp(0.0, 100.0)
}

/// Pura: lo que se ve en la pantalla. Un bloque sin datos no cuenta y su peso se reparte.
pub fn score(r: &BenchResult) -> BenchScore {
    // Los juegos dependen más del núcleo principal: 60/40.
    let cpu = 0.6 * pct(r.cpu_single, REF_CPU_SINGLE) + 0.4 * pct(r.cpu_multi, REF_CPU_MULTI);
    let disk = r.disk_seq_read_mbs.zip(r.disk_rand_read_iops).map(|(seq, rand)| {
        0.5 * pct(seq, REF_DISK_SEQ_MBS) + 0.5 * pct(rand, REF_DISK_RAND_IOPS)
    });
    let parts = [(Some(cpu), 60.0), (disk, 40.0)];
    let weight: f64 = parts.iter().filter(|(v, _)| v.is_some()).map(|(_, w)| w).sum();
    let total = parts.iter().filter_map(|(v, w)| v.map(|v| v * w)).sum::<f64>() / weight;
    let round = |v: f64| (v * 10.0).round() / 10.0;
    BenchScore { total: round(total), cpu: round(cpu), disk: disk.map(round) }
}

/// El último resultado y el anterior: «antes» y «después».
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchHistory {
    pub previous: Option<BenchResult>,
    pub latest: Option<BenchResult>,
    /// Línea base: la primera medición, o la que el usuario fije. La ganancia se mide contra ella.
    #[serde(default)]
    pub baseline: Option<BenchResult>,
}

/// Generador xorshift64*: rápido, sin dependencias y sin plegarse en tiempo de compilación.
fn xorshift(mut x: u64) -> u64 {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    x.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

/// Carga entera con ramas y multiplicaciones; devuelve millones de iteraciones por segundo.
fn cpu_work(duration: Duration, seed: u64) -> f64 {
    const BATCH: u64 = 1 << 20;
    let start = Instant::now();
    let (mut x, mut acc, mut batches) = (seed | 1, 0u64, 0u64);
    while start.elapsed() < duration {
        for _ in 0..BATCH {
            x = xorshift(x);
            acc = acc.wrapping_add(if x & 1 == 0 { x >> 7 } else { x.rotate_left(13) ^ acc });
        }
        batches += 1;
    }
    black_box(acc);
    (batches * BATCH) as f64 / start.elapsed().as_secs_f64() / 1e6
}

fn cpu_multi(duration: Duration, threads: usize) -> f64 {
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads).map(|i| s.spawn(move || cpu_work(duration, 0x9e37_79b9 + i as u64))).collect();
        handles.into_iter().map(|h| h.join().unwrap_or(0.0)).sum()
    })
}

/// Copia de 128 MiB (más que cualquier caché L3 actual) varias veces: GB/s de lectura + escritura.
fn memory_bandwidth() -> f64 {
    let size = 128 * MIB;
    let src = vec![1u8; size];
    let mut dst = vec![0u8; size];
    dst.copy_from_slice(&src); // calienta las páginas
    let rounds = 4;
    let start = Instant::now();
    for _ in 0..rounds {
        dst.copy_from_slice(black_box(&src));
    }
    black_box(&dst);
    (2 * size * rounds) as f64 / start.elapsed().as_secs_f64() / 1e9
}

/// Persecución de punteros por una permutación aleatoria (Sattolo: un solo ciclo):
/// cada salto depende del anterior, así que mide la latencia real de la RAM.
fn memory_latency() -> f64 {
    let n = 32 * MIB; // 32 M entradas de 4 bytes = 128 MiB, más que la L3 de un X3D
    let mut next: Vec<u32> = (0..n as u32).collect();
    let mut x = 0x1234_5678u64;
    for i in (1..n).rev() {
        x = xorshift(x);
        next.swap(i, (x % i as u64) as usize);
    }
    let hops = 4_000_000;
    let mut at = 0usize;
    let start = Instant::now();
    for _ in 0..hops {
        at = next[at] as usize;
    }
    black_box(at);
    start.elapsed().as_nanos() as f64 / hops as f64
}

/// Media y desviación típica (ms) de 100 esperas de 1 ms con el `Sleep` de Windows, que depende de
/// la resolución del temporizador. `std::thread::sleep` no: usa uno propio de alta resolución.
fn sleep_precision() -> (f64, f64) {
    let waits: Vec<f64> = (0..100)
        .map(|_| {
            let start = Instant::now();
            // SAFETY: sin punteros.
            unsafe { Sleep(1) };
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    let avg = waits.iter().sum::<f64>() / waits.len() as f64;
    let var = waits.iter().map(|w| (w - avg).powi(2)).sum::<f64>() / waits.len() as f64;
    (avg, var.sqrt())
}

/// Búfer alineado a página: lo exige `FILE_FLAG_NO_BUFFERING`.
fn aligned(len: usize) -> (Vec<u8>, usize) {
    let mut raw = vec![0u8; len + PAGE];
    let offset = raw.as_ptr().align_offset(PAGE);
    let mut x = 0xabcdu64;
    for chunk in raw.chunks_mut(8) {
        x = xorshift(x);
        chunk.copy_from_slice(&x.to_le_bytes()[..chunk.len()]);
    }
    (raw, offset)
}

#[derive(Debug, PartialEq)]
struct DiskResult {
    seq_write: f64,
    seq_read: f64,
    rand_read: f64,
    rand_write: f64,
}

/// Lectura y escritura secuencial (bloques de 4 MiB) y aleatoria (4 KiB, una a una)
/// sin la caché de Windows. El archivo se borra al cerrarlo.
fn disk(dir: &Path, random_time: Duration) -> io::Result<DiskResult> {
    let path = dir.join(format!("kael-bench-{}.tmp", std::process::id()));
    let file: File = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .custom_flags(NO_BUFFERING | WRITE_THROUGH | DELETE_ON_CLOSE)
        .open(&path)?;
    let (mut raw, off) = aligned(BLOCK);
    let buf = &mut raw[off..off + BLOCK];
    let mb = DISK_FILE as f64 / MIB as f64;

    let start = Instant::now();
    for i in 0..DISK_FILE / BLOCK {
        file.seek_write(buf, (i * BLOCK) as u64)?;
    }
    let seq_write = mb / start.elapsed().as_secs_f64();

    let start = Instant::now();
    for i in 0..DISK_FILE / BLOCK {
        file.seek_read(buf, (i * BLOCK) as u64)?;
    }
    let seq_read = mb / start.elapsed().as_secs_f64();

    let pages = (DISK_FILE / PAGE) as u64;
    let mut x = 0x5eedu64;
    let mut random = |write: bool, buf: &mut [u8]| -> io::Result<f64> {
        let (start, mut ops) = (Instant::now(), 0u64);
        while start.elapsed() < random_time {
            x = xorshift(x);
            let at = (x % pages) * PAGE as u64;
            if write {
                file.seek_write(&buf[..PAGE], at)?;
            } else {
                file.seek_read(&mut buf[..PAGE], at)?;
            }
            ops += 1;
        }
        Ok(ops as f64 / start.elapsed().as_secs_f64())
    };
    let rand_read = random(false, buf)?;
    let rand_write = random(true, buf)?;
    Ok(DiskResult { seq_write, seq_read, rand_read, rand_write })
}

fn disk_dir() -> PathBuf {
    std::env::temp_dir()
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Ejecuta todo. `progress(hecho, total, etapa)` antes de cada etapa.
pub fn run(mut progress: impl FnMut(usize, usize, &str)) -> BenchResult {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let total = 5;
    progress(0, total, "CPU: un núcleo");
    let cpu_single = cpu_work(Duration::from_secs(2), 0x9e37_79b9);
    progress(1, total, "CPU: todos los hilos");
    let cpu_multi = cpu_multi(Duration::from_secs(3), threads);
    progress(2, total, "Memoria");
    let memory_bandwidth_gbs = memory_bandwidth();
    let memory_latency_ns = memory_latency();
    progress(3, total, "Temporizador");
    let timer_resolution_ms = timer::status().current_ms;
    let (sleep_avg, sleep_jitter) = sleep_precision();
    progress(4, total, "Disco");
    let (disk, disk_error) = match disk(&disk_dir(), Duration::from_millis(1500)) {
        Ok(d) => (Some(d), None),
        Err(e) => (None, Some(format!("No se pudo medir el disco: {e}"))),
    };
    let mut result = BenchResult {
        when: now(),
        cpu_single,
        cpu_multi,
        threads,
        memory_bandwidth_gbs,
        memory_latency_ns,
        timer_resolution_ms,
        win_sleep_avg_ms: Some(sleep_avg),
        win_sleep_jitter_ms: Some(sleep_jitter),
        disk_seq_read_mbs: disk.as_ref().map(|d| d.seq_read),
        disk_seq_write_mbs: disk.as_ref().map(|d| d.seq_write),
        disk_rand_read_iops: disk.as_ref().map(|d| d.rand_read),
        disk_rand_write_iops: disk.as_ref().map(|d| d.rand_write),
        disk_error,
        score: None,
    };
    result.score = Some(score(&result));
    result
}

fn history_path() -> Option<PathBuf> {
    BackupEngine::data_dir().ok().map(|d| d.join("benchmark.json"))
}

pub fn history() -> BenchHistory {
    history_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| parse_history(&b)).unwrap_or_default()
}

/// Recalcula las puntuaciones guardadas: una medición con la fórmula anterior no sería comparable.
fn parse_history(bytes: &[u8]) -> Option<BenchHistory> {
    let mut h: BenchHistory = serde_json::from_slice(bytes).ok()?;
    for r in [&mut h.previous, &mut h.latest, &mut h.baseline].into_iter().flatten() {
        r.score = Some(score(r));
    }
    Some(h)
}

/// Guarda el nuevo resultado; el último pasa a ser el «antes». Escritura atómica.
pub fn record(result: BenchResult) -> io::Result<BenchHistory> {
    let path = history_path().ok_or_else(|| io::Error::other("falta %APPDATA%"))?;
    let old = history();
    let baseline = old.baseline.or_else(|| Some(result.clone()));
    save(&path, &BenchHistory { previous: old.latest, latest: Some(result), baseline })
}

/// El último resultado pasa a ser la línea base (p. ej. antes de optimizar un equipo ya medido).
pub fn set_baseline() -> io::Result<BenchHistory> {
    let path = history_path().ok_or_else(|| io::Error::other("falta %APPDATA%"))?;
    let old = history();
    let baseline = Some(old.latest.clone().ok_or_else(|| io::Error::other("todavía no hay ninguna medición"))?);
    save(&path, &BenchHistory { baseline, ..old })
}

fn save(path: &Path, new: &BenchHistory) -> io::Result<BenchHistory> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(new).map_err(io::Error::other)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(new.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_y_memoria_dan_cifras_positivas() {
        assert!(cpu_work(Duration::from_millis(50), 1) > 0.0);
        assert!(cpu_multi(Duration::from_millis(50), 2) > 0.0);
        assert!(memory_latency() > 0.0);
    }

    #[test]
    fn el_archivo_del_disco_se_borra_solo() {
        let dir = std::env::temp_dir().join(format!("kael-bench-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let r = disk(&dir, Duration::from_millis(50)).unwrap();
        assert!(r.seq_read > 0.0 && r.seq_write > 0.0 && r.rand_read > 0.0 && r.rand_write > 0.0);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "queda el archivo temporal");
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn el_historial_guarda_antes_y_despues() {
        let r = |n: f64| BenchResult { cpu_single: n, ..sample() };
        let h = BenchHistory { previous: Some(r(1.0)), latest: Some(r(2.0)), baseline: None };
        let back: BenchHistory = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(back.previous, Some(r(1.0)));
        assert_eq!(back.latest, Some(r(2.0)));
    }

    fn sample() -> BenchResult {
        BenchResult {
            when: 0,
            cpu_single: 0.0,
            cpu_multi: 0.0,
            threads: 1,
            memory_bandwidth_gbs: 0.0,
            memory_latency_ns: 0.0,
            timer_resolution_ms: None,
            win_sleep_avg_ms: None,
            win_sleep_jitter_ms: None,
            disk_seq_read_mbs: None,
            disk_seq_write_mbs: None,
            disk_rand_read_iops: None,
            disk_rand_write_iops: None,
            disk_error: None,
            score: None,
        }
    }

    #[test]
    fn la_puntuacion_pondera_y_reparte_lo_que_falta() {
        // Equipo de referencia: todo al 100 %.
        let top = BenchResult {
            cpu_single: 550.0,
            cpu_multi: 10_000.0,
            disk_seq_read_mbs: Some(3_500.0),
            disk_rand_read_iops: Some(20_000.0),
            ..sample()
        };
        assert_eq!(score(&top).total, 100.0);
        // El temporizador se enseña, pero no puntúa.
        assert_eq!(score(&BenchResult { win_sleep_avg_ms: Some(15.6), ..top.clone() }).total, 100.0);
        assert_eq!(score(&BenchResult { cpu_single: 0.0, cpu_multi: 0.0, ..top.clone() }).total, 40.0);
        // Sin disco, solo cuenta la CPU.
        let half = BenchResult { disk_seq_read_mbs: None, cpu_single: 275.0, cpu_multi: 5_000.0, ..top.clone() };
        let s = score(&half);
        assert_eq!((s.disk, s.cpu, s.total), (None, 50.0, 50.0));
        // Este PC de calibración queda hacia la mitad en CPU.
        let dev = score(&BenchResult { cpu_single: 370.0, cpu_multi: 2_900.0, ..top });
        assert!((50.0..55.0).contains(&dev.cpu), "{}", dev.cpu);
        // Un resultado antiguo sin puntuación se sigue leyendo.
        let old: BenchResult = serde_json::from_str(&serde_json::to_string(&sample()).unwrap().replace(",\"score\":null", "")).unwrap();
        assert_eq!(old.score, None);
        // Uno guardado con la fórmula anterior (incluía la puntuación de optimización) se recalcula.
        let mut v = serde_json::to_value(sample()).unwrap();
        v["osRatioPermille"] = 1000.into();
        v["sleep1msAvgMs"] = 1.45.into();
        v["score"] = serde_json::json!({ "total": 99.0, "timer": 0.0, "cpu": 0.0, "disk": null, "os": 100.0 });
        let h = parse_history(serde_json::json!({ "previous": null, "latest": v }).to_string().as_bytes()).unwrap();
        assert_eq!(h.latest.unwrap().score, Some(score(&sample())));
    }
}
