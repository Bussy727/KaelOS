//! Puntuación de optimización (0–100) a partir de comprobaciones de solo lectura.
//!
//! `read_snapshot()` lee el sistema; `evaluate()` es pura. Lo que no se puede
//! leer queda como "sin datos" y no suma ni resta: la nota solo habla de lo que
//! se ha comprobado de verdad.

use crate::core::hardware::HardwareProfile;
use serde::Serialize;
use std::io;
use windows::core::GUID;
use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL};
use windows::Win32::System::Power::{PowerGetActiveScheme, PowerReadFriendlyName};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::types::FromRegValue;
use winreg::{RegKey, HKEY};

const BALANCED: u128 = 0x381b4222_f694_41f0_9685_ff5bb260df2e;
const HIGH_PERFORMANCE: u128 = 0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c;
const ULTIMATE: u128 = 0xe9a42b02_d5df_448d_aa00_03f14749eb61;
const POWER_SAVER: u128 = 0xa1841308_3541_4fab_bc81_f71556f20b4a;
const HAGS_MIN_BUILD: u32 = 19041;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Reading<T> {
    Value(T),
    /// El valor no existe: Windows usa su comportamiento por defecto.
    Missing,
    #[default]
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerScheme {
    pub guid: u128,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct SystemSnapshot {
    pub auto_game_mode: Reading<u32>,
    pub hags_mode: Reading<u32>,
    pub power_scheme: Option<PowerScheme>,
    pub network_throttling: Reading<u32>,
    pub system_responsiveness: Reading<u32>,
    pub diagtrack_start: Reading<u32>,
    pub menu_show_delay: Reading<String>,
    pub historical_capture: Reading<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Pass,
    Fail,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreCheck {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub weight: u32,
    pub state: CheckState,
    pub current: String,
    pub recommended: &'static str,
    /// Tweak del catálogo que lleva el equipo al valor recomendado.
    pub tweak_id: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreReport {
    /// `None` si no se pudo comprobar nada.
    pub score: Option<u8>,
    /// La misma puntuación en milésimas (875 = 87,5 %), para mostrar un decimal.
    pub ratio_permille: Option<u16>,
    pub passed: usize,
    pub failed: usize,
    pub unknown: usize,
    pub checks: Vec<ScoreCheck>,
}

// ───────────────────────────── Lectura ─────────────────────────────

fn read<T: FromRegValue>(hive: HKEY, path: &str, name: &str) -> Reading<T> {
    let result = RegKey::predef(hive)
        .open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)
        .and_then(|k| k.get_value::<T, _>(name));
    match result {
        Ok(v) => Reading::Value(v),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Reading::Missing,
        Err(_) => Reading::Unreadable,
    }
}

fn active_power_scheme() -> Option<PowerScheme> {
    // SAFETY: Windows reserva el GUID: se copia y se libera una vez, con `LocalFree`. `buf` va con su tamaño en
    // `size`.
    unsafe {
        let mut ptr: *mut GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(None, &mut ptr) != ERROR_SUCCESS || ptr.is_null() {
            return None;
        }
        let guid = *ptr;
        let _ = LocalFree(Some(HLOCAL(ptr as *mut _)));
        let mut buf = vec![0u8; 512];
        let mut size = buf.len() as u32;
        let name = if PowerReadFriendlyName(None, Some(&guid), None, None, Some(buf.as_mut_ptr()), &mut size) == ERROR_SUCCESS {
            let wide: Vec<u16> = buf[..size as usize]
                .as_chunks::<2>().0.iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&c| c != 0)
                .collect();
            String::from_utf16_lossy(&wide)
        } else {
            String::new()
        };
        Some(PowerScheme { guid: guid.to_u128(), name })
    }
}

pub fn read_snapshot() -> SystemSnapshot {
    const PROFILE: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
    SystemSnapshot {
        auto_game_mode: read(HKEY_CURRENT_USER, r"Software\Microsoft\GameBar", "AutoGameModeEnabled"),
        hags_mode: read(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode"),
        power_scheme: active_power_scheme(),
        network_throttling: read(HKEY_LOCAL_MACHINE, PROFILE, "NetworkThrottlingIndex"),
        system_responsiveness: read(HKEY_LOCAL_MACHINE, PROFILE, "SystemResponsiveness"),
        diagtrack_start: read(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Services\DiagTrack", "Start"),
        menu_show_delay: read(HKEY_CURRENT_USER, r"Control Panel\Desktop", "MenuShowDelay"),
        historical_capture: read(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "HistoricalCaptureEnabled"),
    }
}

// ───────────────────────────── Evaluación ─────────────────────────────

/// Qué tweak corrige cada comprobación. En X3D de dos CCD lo recomendado es el
/// plan Equilibrado, que ningún tweak impone.
fn tweak_for(check: &str, asymmetric_x3d: bool) -> Option<&'static str> {
    Some(match check {
        "system.gamemode" => "system.gamemode.enable",
        "gpu.hags" => "gpu.scheduling.hags",
        "power.plan" if !asymmetric_x3d => "power.plan.kael_competitive",
        "network.throttling" => "network.throttling.disable",
        "system.responsiveness" => "system.mmcss.responsiveness",
        "system.telemetry" => "privacy.telemetry.diagtrack",
        "ui.menu_delay" => "system.ui.menu_delay",
        "gaming.background_recording" => "system.gamedvr.disable_capture",
        _ => return None,
    })
}

/// `missing` describe qué hace Windows cuando el valor no existe.
fn judge<T>(reading: &Reading<T>, missing: (CheckState, &str), value: impl Fn(&T) -> (CheckState, String)) -> (CheckState, String) {
    match reading {
        Reading::Value(v) => value(v),
        Reading::Missing => (missing.0, missing.1.to_string()),
        Reading::Unreadable => (CheckState::Unknown, "No se pudo leer".into()),
    }
}

fn pass_if(ok: bool) -> CheckState {
    if ok {
        CheckState::Pass
    } else {
        CheckState::Fail
    }
}

fn on_off(on: bool) -> String {
    if on { "Activado" } else { "Desactivado" }.into()
}

/// Un plan personalizado que no reconocemos (OEM, Atlas, de otro optimizador)
/// queda "sin datos": su nombre no dice si rinde bien o mal.
fn judge_power(scheme: Option<&PowerScheme>, asymmetric_x3d: bool) -> (CheckState, String) {
    let Some(s) = scheme else {
        return (CheckState::Unknown, "No se pudo leer".into());
    };
    let lower = s.name.to_lowercase();
    let named = |names: &[&str]| names.iter().any(|n| lower.contains(n));
    let balanced = s.guid == BALANCED || named(&["balanced", "equilibrado"]);
    let performance = s.guid == HIGH_PERFORMANCE
        || s.guid == ULTIMATE
        || named(&["ultimate", "máximo rendimiento", "rendimiento máximo", "kael"]);
    let saver = s.guid == POWER_SAVER;
    // En X3D de dos CCD, AMD aparca el CCD sin V-Cache con el plan Equilibrado.
    let (good, bad) = if asymmetric_x3d {
        (balanced, performance || saver)
    } else {
        (performance, balanced || saver)
    };
    let name = if s.name.is_empty() { "Plan sin nombre" } else { &s.name };
    if good {
        (CheckState::Pass, name.to_string())
    } else if bad {
        (CheckState::Fail, name.to_string())
    } else {
        (CheckState::Unknown, format!("{name} (plan personalizado, no evaluado)"))
    }
}

pub fn evaluate(s: &SystemSnapshot, hw: &HardwareProfile) -> ScoreReport {
    use CheckState::{Fail, Pass, Unknown};
    let mut checks = Vec::new();
    let x3d = hw.cpu.asymmetric_x3d();
    let mut add = |id, category, title, weight, (state, current): (CheckState, String), recommended| {
        let tweak_id = tweak_for(id, x3d);
        checks.push(ScoreCheck { id, category, title, weight, state, current, recommended, tweak_id });
    };

    add("system.gamemode", "Sistema", "Modo de juego", 15,
        judge(&s.auto_game_mode, (Pass, "Activado (por defecto)"), |&v| (pass_if(v != 0), on_off(v != 0))),
        "Activado");

    if hw.os.build >= HAGS_MIN_BUILD {
        add("gpu.hags", "GPU", "Programación de GPU acelerada por hardware", 15,
            judge(&s.hags_mode, (Unknown, "Sin configurar o no compatible"), |&v| match v {
                2 => (Pass, on_off(true)),
                1 => (Fail, on_off(false)),
                other => (Unknown, format!("Valor {other}")),
            }),
            "Activado");
    }

    add("power.plan", "Energía", "Plan de energía", 20,
        judge_power(s.power_scheme.as_ref(), x3d),
        if x3d { "Equilibrado (recomendado por AMD en X3D de dos CCD)" } else { "Alto o máximo rendimiento" });

    add("network.throttling", "Red", "Limitación de red multimedia", 10,
        judge(&s.network_throttling, (Fail, "Activa (por defecto)"), |&v| {
            (pass_if(v == u32::MAX), if v == u32::MAX { "Desactivada".into() } else { format!("Índice {v}") })
        }),
        "Desactivada");

    add("system.responsiveness", "Sistema", "CPU reservada para tareas en segundo plano", 5,
        judge(&s.system_responsiveness, (Fail, "20 % (por defecto)"), |&v| (pass_if(v <= 10), format!("{v} %"))),
        "10 % o menos");

    add("system.telemetry", "Privacidad", "Servicio de telemetría (DiagTrack)", 10,
        judge(&s.diagtrack_start, (Pass, "No instalado"), |&v| match v {
            4 => (Pass, "Deshabilitado".into()),
            2 => (Fail, "Inicio automático".into()),
            3 => (Fail, "Inicio manual".into()),
            other => (Unknown, format!("Tipo de inicio {other}")),
        }),
        "Deshabilitado");

    add("ui.menu_delay", "Interfaz", "Retardo de apertura de menús", 5,
        judge(&s.menu_show_delay, (Fail, "400 ms (por defecto)"), |v| match v.trim().parse::<u32>() {
            Ok(ms) => (pass_if(ms <= 100), format!("{ms} ms")),
            Err(_) => (Unknown, format!("Valor no numérico: {v}")),
        }),
        "100 ms o menos");

    add("gaming.background_recording", "Juegos", "Grabación en segundo plano de Xbox Game Bar", 10,
        judge(&s.historical_capture, (Pass, "Desactivada (por defecto)"), |&v| (pass_if(v == 0), on_off(v != 0))),
        "Desactivada");

    summarize(checks)
}

fn summarize(checks: Vec<ScoreCheck>) -> ScoreReport {
    let count = |state| checks.iter().filter(|c| c.state == state).count();
    let weight = |state| checks.iter().filter(|c| c.state == state).map(|c| c.weight).sum::<u32>();
    let passed_weight = weight(CheckState::Pass);
    let evaluated = passed_weight + weight(CheckState::Fail);
    ScoreReport {
        score: (evaluated > 0).then(|| ((passed_weight * 100 + evaluated / 2) / evaluated) as u8),
        ratio_permille: (evaluated > 0).then(|| ((passed_weight * 1000 + evaluated / 2) / evaluated) as u16),
        passed: count(CheckState::Pass),
        failed: count(CheckState::Fail),
        unknown: count(CheckState::Unknown),
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::hardware::tests::{fake_cpu, fake_profile};
    use crate::core::hardware::{detect_hardware, CpuVendor};

    fn ryzen() -> HardwareProfile {
        fake_profile(fake_cpu(CpuVendor::Amd, false, &[(6, 2, 0, 16)]), &[0x1002], 26200)
    }

    fn optimized() -> SystemSnapshot {
        use Reading::Value;
        SystemSnapshot {
            auto_game_mode: Value(1),
            hags_mode: Value(2),
            power_scheme: Some(PowerScheme { guid: HIGH_PERFORMANCE, name: "Alto rendimiento".into() }),
            network_throttling: Value(u32::MAX),
            system_responsiveness: Value(10),
            diagtrack_start: Value(4),
            menu_show_delay: Value("20".into()),
            historical_capture: Value(0),
        }
    }

    fn state(r: &ScoreReport, id: &str) -> CheckState {
        r.checks.iter().find(|c| c.id == id).unwrap().state
    }

    #[test]
    fn equipo_optimizado_saca_100() {
        let r = evaluate(&optimized(), &ryzen());
        assert_eq!(r.score, Some(100));
        assert_eq!(r.ratio_permille, Some(1000));
    }

    #[test]
    fn ratio_con_un_decimal() {
        let check = |weight, state| ScoreCheck {
            id: "x", category: "x", title: "x", weight, state,
            current: String::new(), recommended: "x", tweak_id: None,
        };
        // 7 de 8 puntos evaluados; los que no se pudieron leer no cuentan.
        let r = summarize(vec![check(7, CheckState::Pass), check(1, CheckState::Fail), check(5, CheckState::Unknown)]);
        assert_eq!((r.score, r.ratio_permille), (Some(88), Some(875)));
        assert_eq!(summarize(vec![check(5, CheckState::Unknown)]).ratio_permille, None);
    }

    #[test]
    fn windows_de_fabrica() {
        let s = SystemSnapshot {
            auto_game_mode: Reading::Missing,
            hags_mode: Reading::Missing,
            power_scheme: Some(PowerScheme { guid: BALANCED, name: "Equilibrado".into() }),
            network_throttling: Reading::Value(10),
            system_responsiveness: Reading::Value(20),
            diagtrack_start: Reading::Value(2),
            menu_show_delay: Reading::Value("400".into()),
            historical_capture: Reading::Missing,
        };
        let r = evaluate(&s, &ryzen());
        // Pasan Game Mode (15) y grabación (10) de 75 puntos evaluables.
        assert_eq!(r.score, Some(33));
        assert_eq!(r.unknown, 1);
    }

    #[test]
    fn sin_datos_no_hay_nota_inventada() {
        let r = evaluate(&SystemSnapshot::default(), &ryzen());
        assert_eq!(r.score, None);
        assert_eq!((r.passed, r.failed), (0, 0));
    }

    #[test]
    fn x3d_asimetrico_prefiere_equilibrado() {
        let hw = fake_profile(fake_cpu(CpuVendor::Amd, false, &[(8, 2, 0, 96), (8, 2, 0, 32)]), &[0x10DE], 26200);
        let mut s = optimized();
        assert_eq!(state(&evaluate(&s, &hw), "power.plan"), CheckState::Fail);
        s.power_scheme = Some(PowerScheme { guid: BALANCED, name: "Equilibrado".into() });
        assert_eq!(state(&evaluate(&s, &hw), "power.plan"), CheckState::Pass);
        assert_eq!(state(&evaluate(&s, &ryzen()), "power.plan"), CheckState::Fail);
    }

    #[test]
    fn plan_duplicado_se_reconoce_por_nombre() {
        let mut s = optimized();
        s.power_scheme = Some(PowerScheme { guid: 1, name: "Máximo rendimiento".into() });
        assert_eq!(state(&evaluate(&s, &ryzen()), "power.plan"), CheckState::Pass);
    }

    #[test]
    fn plan_personalizado_no_suma_ni_resta() {
        let mut s = optimized();
        s.power_scheme = Some(PowerScheme { guid: 2, name: "Atlas Power Scheme".into() });
        let r = evaluate(&s, &ryzen());
        assert_eq!(state(&r, "power.plan"), CheckState::Unknown);
        assert_eq!(r.score, Some(100));
        assert_eq!(r.unknown, 1);
    }

    #[test]
    fn cada_comprobacion_enlaza_con_un_tweak_existente() {
        let r = evaluate(&optimized(), &ryzen());
        for c in &r.checks {
            let id = c.tweak_id.unwrap_or_else(|| panic!("{} sin tweak", c.id));
            assert!(crate::core::tweaks::catalog::handler(id).is_ok(), "{id}");
        }
        let x3d = fake_profile(fake_cpu(CpuVendor::Amd, false, &[(8, 2, 0, 96), (8, 2, 0, 32)]), &[0x10DE], 26200);
        let r = evaluate(&optimized(), &x3d);
        assert_eq!(r.checks.iter().find(|c| c.id == "power.plan").unwrap().tweak_id, None);
    }

    #[test]
    fn lectura_real_produce_informe() {
        let report = evaluate(&read_snapshot(), &detect_hardware());
        for c in &report.checks {
            println!("{:?} {} = {}", c.state, c.id, c.current);
        }
        println!("score = {:?}", report.score);
        assert!(report.score.is_some_and(|s| s <= 100));
    }
}
