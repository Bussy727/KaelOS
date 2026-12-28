//! Resolución del temporizador pedida por **nuestro propio proceso**. No escribe
//! nada persistente: Windows retira la petición en cuanto la app se cierra, así
//! que no necesita respaldo. Para que alcance a otros procesos en Windows 11
//! hace falta además el tweak `system.timer.global_requests`.

use serde::Serialize;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::Win32::System::Threading::{
    GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE,
};
use std::sync::atomic::{AtomicBool, Ordering};

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryTimerResolution(coarsest: *mut u32, finest: *mut u32, current: *mut u32) -> i32;
    fn NtSetTimerResolution(desired: u32, set: u8, current: *mut u32) -> i32;
}

/// Valor pedido mientras la retención está activa (unidades de 100 ns).
static HELD: Mutex<Option<u32>> = Mutex::new(None);
/// La app está en la bandeja, sin ventana.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerStatus {
    pub held: bool,
    pub current_ms: Option<f64>,
    pub finest_ms: Option<f64>,
}

/// `(la más fina admitida, la actual)`.
fn query() -> Option<(u32, u32)> {
    let (mut coarsest, mut finest, mut current) = (0u32, 0u32, 0u32);
    // SAFETY: escribe tres `u32`, vivos durante la llamada.
    let status = unsafe { NtQueryTimerResolution(&mut coarsest, &mut finest, &mut current) };
    (status >= 0 && finest > 0).then_some((finest, current))
}

fn to_ms(units: u32) -> f64 {
    f64::from(units) / 10_000.0
}

pub fn status() -> TimerStatus {
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    let read = query();
    TimerStatus { held, current_ms: read.map(|r| to_ms(r.1)), finest_ms: read.map(|r| to_ms(r.0)) }
}

/// Declara de una vez cómo debe tratar Windows a nuestro proceso:
/// - con el temporizador retenido, que no ignore la petición al minimizar
///   (Windows 11; en Windows 10 la llamada falla y no importa);
/// - en la bandeja, EcoQoS: el demonio no compite con el juego.
fn declare_qos(holding_timer: bool) {
    let eco = if BACKGROUND.load(Ordering::Relaxed) { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 };
    let timer = if holding_timer { PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION } else { 0 };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: eco | timer,
        StateMask: eco,
    };
    // SAFETY: `state` y su tamaño van juntos, y `state` vive durante la llamada.
    let _ = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &state as *const _ as *const c_void,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
}

/// Entra o sale del modo de bajo consumo del propio proceso.
pub fn set_background(background: bool) {
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    BACKGROUND.store(background, Ordering::Relaxed);
    declare_qos(held.is_some());
}

/// Activa o retira la petición de la resolución más fina que admita el equipo.
pub fn hold(enable: bool) -> Result<TimerStatus, String> {
    {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let mut current = 0u32;
        match (enable, *held) {
            (true, None) => {
                let finest = query().ok_or("no se pudo leer el temporizador")?.0;
                declare_qos(true);
                // SAFETY: `current` vive durante la llamada.
                if unsafe { NtSetTimerResolution(finest, 1, &mut current) } < 0 {
                    declare_qos(false);
                    return Err("Windows rechazó la resolución pedida".into());
                }
                *held = Some(finest);
            }
            (false, Some(requested)) => {
                // SAFETY: `current` vive durante la llamada.
                if unsafe { NtSetTimerResolution(requested, 0, &mut current) } < 0 {
                    return Err("no se pudo retirar la petición".into());
                }
                declare_qos(false);
                *held = None;
            }
            _ => {}
        }
    }
    Ok(status())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solo afecta al proceso de test y se retira antes de terminar.
    #[test]
    fn pedir_y_retirar_la_resolucion_propia() {
        let finest = status().finest_ms.unwrap();
        let on = hold(true).unwrap();
        assert!(on.held && on.current_ms.unwrap() <= finest + 0.6, "{on:?}");
        assert!(hold(true).unwrap().held, "idempotente");
        assert!(!hold(false).unwrap().held);
        assert!(!hold(false).unwrap().held);
    }
}
