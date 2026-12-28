//! Lo que mantiene viva la app: la ventana (que se destruye al ir a la bandeja),
//! el hilo del Game Booster y las acciones rápidas de la bandeja.

use crate::commands::AppState;
use crate::core::booster::{Context, Event};
use crate::core::system::is_elevated;
use crate::core::watcher::{self, Detector};
use crate::core::{cleaner, logfile, timer, tray};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};

pub const MAIN_WINDOW: &str = "main";
const POLL: Duration = Duration::from_secs(5);
/// Con el booster apagado el hilo solo despierta si cambian los ajustes.
const IDLE: Duration = Duration::from_secs(3600);

/// Crea la ventana principal. En Windows, construirla dentro de un manejador de
/// eventos bloquea: fuera de `setup`, usar [`show_main`].
pub fn create_main(app: &AppHandle) -> tauri::Result<()> {
    timer::set_background(false);
    let config = app.config().app.windows.iter().find(|w| w.label == MAIN_WINDOW).cloned();
    if let Some(config) = config {
        // Tema y movimiento llegan antes que el primer pintado (sin esperar al IPC).
        // Son valores cerrados: nada del fichero se copia tal cual al script.
        let settings = app.state::<AppState>().settings.get();
        let theme = settings.theme.as_str();
        let reduce = settings.reduce_motion;
        WebviewWindowBuilder::from_config(app, &config)?
            .initialization_script(format!(
                "window.__KAEL_THEME__ = \"{theme}\"; window.__KAEL_REDUCE_MOTION__ = {reduce};"
            ))
            .build()?;
    }
    Ok(())
}

/// Dos avisos seguidos (doble clic en la bandeja, abrir la app dos veces) creaban
/// dos ventanas con la misma etiqueta: Tauri perdía el rastro de una y ya no se
/// podía reabrir. Se crean de una en una.
static OPENING: Mutex<()> = Mutex::new(());

/// `false` si no hay ventana que traer al frente.
fn focus_main(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else { return false };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    true
}

pub fn show_main(app: &AppHandle) {
    if focus_main(app) {
        return;
    }
    let app = app.clone();
    // El candado solo lo esperan estos hilos: construir la ventana necesita libre
    // el hilo principal.
    std::thread::spawn(move || {
        let _opening = OPENING.lock().unwrap_or_else(|p| p.into_inner());
        if focus_main(&app) {
            return;
        }
        if let Err(e) = create_main(&app) {
            logfile::info(&format!("No se pudo abrir la ventana: {e}"));
        }
    });
}

/// Registra algo ocurrido sin intervención de la ventana y lo muestra en la
/// bandeja y, si está abierta, en la interfaz.
pub fn notify(app: &AppHandle, text: String) {
    logfile::info(&text);
    app.state::<AppState>().set_notice(text.clone());
    tray::set_tooltip(app, &text);
    let _ = app.emit("app-notice", text);
}

pub fn booster_changed(app: &AppHandle) {
    let state = app.state::<AppState>();
    tray::set_booster_checked(app, state.settings.get().booster.enabled);
    state.wake();
    let _ = app.emit("booster-changed", ());
}

pub fn set_booster_enabled(app: &AppHandle, enabled: bool) {
    if let Err(e) = app.state::<AppState>().settings.update(|s| s.booster.enabled = enabled) {
        notify(app, format!("No se pudo guardar el ajuste: {e}"));
    }
    booster_changed(app);
}

pub fn start_daemon(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        recover_session(&app);
        let state = app.state::<AppState>();
        let mut detector = Detector::default();
        loop {
            let busy = state.settings.get().booster.enabled || state.lock_booster().view().is_some();
            if busy {
                poll(&app, &mut detector);
                state.sleep(POLL);
            } else {
                if state.set_running(Vec::new()) {
                    let _ = app.emit("booster-changed", ());
                }
                state.sleep(IDLE);
            }
        }
    });
}

/// Una sesión que quedó a medias (cierre inesperado, apagado) se deshace al arrancar.
fn recover_session(app: &AppHandle) {
    let state = app.state::<AppState>();
    let report = state.exclusive(|engine| {
        let mut booster = state.lock_booster();
        Ok(booster.has_leftovers().then(|| booster.end(engine)))
    });
    if let Ok(Some(report)) = report {
        let mut text = format!("Game Booster: se deshizo una sesión anterior ({} cambios).", report.restored);
        if !report.failed.is_empty() {
            text.push_str(&format!(" Pendientes: {}.", report.failed.join("; ")));
        }
        notify(app, text);
    }
}

fn poll(app: &AppHandle, detector: &mut Detector) {
    let state = app.state::<AppState>();
    let Ok(engine) = state.engine() else { return };
    let config = state.settings.get().booster;
    let games = watcher::library(&state.installed_games(), &config.custom_games);
    let running = match detector.running(engine.system(), &games, &config.ignored_games) {
        Ok(running) => running,
        Err(e) => {
            logfile::info(&format!("No se pudo leer la lista de procesos: {e}"));
            return;
        }
    };
    let changed = state.set_running(running.clone());
    // Sin juegos ni sesión no hay nada que decidir (ni hardware que detectar).
    let event = if running.is_empty() && state.lock_booster().view().is_none() {
        None
    } else {
        let hw = state.hardware();
        state
            .exclusive(|engine| {
                // Los ajustes se releen con el candado: pudieron cambiar mientras tanto.
                let settings = state.settings.get().booster;
                let context = Context { backup: engine, hw, elevated: is_elevated(), settings: &settings };
                Ok(state.lock_booster().tick(&running, &context))
            })
            .unwrap_or(None)
    };
    match event {
        Some(Event::Started { games, tweaks, services, purge }) => {
            if let Some(view) = state.lock_booster().view() {
                view.notes.iter().for_each(|n| logfile::info(&format!("Game Booster: {n}")));
            }
            if purge {
                if let Err(e) = cleaner::purge_memory() {
                    logfile::info(&format!("No se pudo vaciar la lista en espera: {e}"));
                }
            }
            notify(app, format!("Game Booster: {} · {tweaks} ajustes y {services} servicios.", games.join(", ")));
        }
        Some(Event::Ended(report)) => {
            let mut text = format!("Game Booster: partida terminada, {} cambios deshechos.", report.restored);
            if !report.failed.is_empty() {
                text.push_str(&format!(" No se pudo: {}.", report.failed.join("; ")));
            }
            notify(app, text);
        }
        None if !changed => return,
        None => {}
    }
    let _ = app.emit("booster-changed", ());
}

/// Al salir de la app no queda nada de la partida puesto.
pub fn shutdown(app: &AppHandle) {
    let state = app.state::<AppState>();
    let _ = state.exclusive(|engine| {
        let mut booster = state.lock_booster();
        if booster.view().is_some() {
            let report = booster.end(engine);
            logfile::info(&format!("Salida: sesión deshecha ({} cambios, {} fallos).", report.restored, report.failed.len()));
        }
        Ok(())
    });
}

// ───────────────────────── Acciones de la bandeja ─────────────────────────

fn in_background(app: &AppHandle, job: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || job(&app));
}

pub fn quick_purge(app: &AppHandle) {
    in_background(app, |app| {
        let text = match cleaner::purge_memory() {
            Ok(r) => format!(
                "Memoria en espera: {} MB → {} MB.",
                r.standby_before / (1024 * 1024),
                r.standby_after / (1024 * 1024)
            ),
            Err(e) => format!("No se pudo liberar memoria: {e}"),
        };
        notify(app, text);
    });
}

/// Restauración de emergencia: apaga el booster y devuelve todo al original.
pub fn emergency_restore(app: &AppHandle) {
    set_booster_enabled(app, false);
    in_background(app, |app| {
        let state = app.state::<AppState>();
        let summary = state.exclusive(|engine| {
            let summary = engine.restore_all().map_err(|e| e.to_string())?;
            state.lock_booster().disown_all();
            Ok(summary)
        });
        let text = match summary {
            Ok(s) if s.failed.is_empty() => format!("Restauración completa: {} cambios deshechos.", s.restored.len()),
            Ok(s) => format!("Restaurados: {}; no se pudieron: {}.", s.restored.len(), s.failed.len()),
            Err(e) => format!("No se pudo restaurar: {e}"),
        };
        notify(app, text);
        let _ = app.emit("system-changed", ());
        show_main(app);
    });
}
