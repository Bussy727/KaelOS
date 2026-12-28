//! Comandos IPC. El frontend nunca envía rutas de Registro: solo ids.

use crate::core::backup::{BackupEngine, Recovery, RestorePointRecord, RestoreSummary, SnapshotView};
use crate::core::booster::{Booster, SessionView, ServiceOption, SERVICES};
use crate::core::cleaner::{self, CategoryView, CleanReport, MemoryReport};
use crate::core::gallery::{self, GalleryView};
use crate::core::timer::{self, TimerStatus};
use crate::core::hardware::{self, EnvironmentReport, HardwareProfile};
use crate::core::restore_point::{self, RestorePointResult, Stage};
use crate::core::score::{self, ScoreReport};
use crate::core::settings::{BoosterSettings, SettingsStore, Theme};
use crate::core::watcher::{self, Game, GameSource, Running};
use crate::core::{autostart, dialog, logfile};
use crate::shell;
use crate::core::system::is_elevated;
use crate::core::telemetry::{Sampler, TelemetrySample};
use crate::core::tweaks::catalog::{self, TweakView};
use crate::core::tweaks::ApplyOutcome;
use serde::Serialize;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub backup: Result<BackupEngine, String>,
    /// Filas `pending` resueltas al arrancar (aviso en la UI).
    pub recovered: usize,
    /// El hardware no cambia durante la sesión: se detecta una sola vez.
    hardware: OnceLock<HardwareProfile>,
    /// Se crea en la primera muestra (sin Dashboard abierto no cuesta nada).
    sampler: Mutex<Option<Sampler>>,
    /// Aplicar y restaurar nunca se solapan: el flujo comprobar → respaldar →
    /// escribir tiene que ver un sistema que nadie más está cambiando.
    writes: Mutex<()>,
    pub settings: SettingsStore,
    booster: Mutex<Booster>,
    /// Juegos instalados y cuándo se leyeron.
    installed: Mutex<Option<(Instant, Vec<Game>)>>,
    /// Juegos abiertos según la última revisión del booster.
    running: Mutex<Vec<Running>>,
    /// Último aviso producido sin la ventana delante.
    notice: Mutex<Option<String>>,
    wake: (Mutex<bool>, Condvar),
}

const LIBRARY_AGE: Duration = Duration::from_secs(300);

pub(crate) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl AppState {
    pub fn init() -> Self {
        let (settings, booster) = match BackupEngine::data_dir() {
            Ok(dir) => {
                logfile::init(&dir);
                (SettingsStore::load(&dir), Booster::load(&dir))
            }
            Err(_) => (SettingsStore::in_memory(), Booster::in_memory()),
        };
        let (backup, recovered) = match BackupEngine::open_default() {
            Ok(engine) => {
                let recovered = engine.recover_pending().map(|v| v.len()).unwrap_or(0);
                (Ok(engine), recovered)
            }
            Err(e) => (Err(e.to_string()), 0),
        };
        Self {
            backup,
            recovered,
            hardware: OnceLock::new(),
            sampler: Mutex::new(None),
            writes: Mutex::new(()),
            settings,
            booster: Mutex::new(booster),
            installed: Mutex::new(None),
            running: Mutex::new(Vec::new()),
            notice: Mutex::new(None),
            wake: (Mutex::new(false), Condvar::new()),
        }
    }

    /// Orden de candados: primero `exclusive`, después este.
    pub(crate) fn lock_booster(&self) -> MutexGuard<'_, Booster> {
        locked(&self.booster)
    }

    pub(crate) fn installed_games(&self) -> Vec<Game> {
        let mut cache = locked(&self.installed);
        match cache.as_ref() {
            Some((read, games)) if read.elapsed() < LIBRARY_AGE => games.clone(),
            _ => {
                let games = watcher::installed();
                *cache = Some((Instant::now(), games.clone()));
                games
            }
        }
    }

    /// Devuelve `true` si cambió respecto a la revisión anterior.
    pub(crate) fn set_running(&self, running: Vec<Running>) -> bool {
        let mut current = locked(&self.running);
        let changed = *current != running;
        *current = running;
        changed
    }

    pub(crate) fn set_notice(&self, text: String) {
        *locked(&self.notice) = Some(text);
    }

    /// Duerme hasta que pase `limit` o alguien llame a `wake`.
    pub(crate) fn sleep(&self, limit: Duration) {
        let (flag, signal) = &self.wake;
        let guard = locked(flag);
        let (mut guard, _) = signal.wait_timeout_while(guard, limit, |woken| !*woken).unwrap_or_else(|e| e.into_inner());
        *guard = false;
    }

    pub(crate) fn wake(&self) {
        *locked(&self.wake.0) = true;
        self.wake.1.notify_all();
    }

    pub(crate) fn hardware(&self) -> &HardwareProfile {
        self.hardware.get_or_init(hardware::detect_hardware)
    }

    pub(crate) fn engine(&self) -> Result<&BackupEngine, String> {
        self.backup.as_ref().map_err(|e| format!("Motor de respaldos no disponible: {e}"))
    }

    fn lock_writes(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ejecuta una operación que modifica el sistema, de una en una.
    pub(crate) fn exclusive<T>(&self, job: impl FnOnce(&BackupEngine) -> Result<T, String>) -> Result<T, String> {
        let engine = self.engine()?;
        let _guard = self.lock_writes();
        job(engine)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    elevated: bool,
    db_path: Option<String>,
    db_error: Option<String>,
    recovered: usize,
    /// `backups.db` dañada: se trabaja sobre una copia.
    recovery: Option<Recovery>,
    app_version: &'static str,
    /// Quien tiene la sesión, si la app se elevó con otra cuenta.
    foreign_session: Option<String>,
    /// Windows con KaelOS instalado (`HKLM\SOFTWARE\KaelOS`).
    kaelos: bool,
}

#[tauri::command]
pub async fn system_status(state: State<'_, AppState>) -> Result<SystemStatus, String> {
    Ok(SystemStatus {
        elevated: is_elevated(),
        db_path: state.backup.as_ref().ok().and_then(|e| e.db_path()).map(|p| p.display().to_string()),
        db_error: state.backup.as_ref().err().cloned(),
        recovered: state.recovered,
        recovery: state.backup.as_ref().ok().and_then(|e| e.recovery()),
        app_version: env!("CARGO_PKG_VERSION"),
        foreign_session: state.backup.as_ref().ok().and_then(|e| e.system().foreign_session_user()),
        // `KAELOS_DEV=1`: probar el panel completo en el PC de desarrollo, fuera de KaelOS.
        kaelos: crate::core::hardware::kaelos_installed() || std::env::var("KAELOS_DEV").is_ok_and(|v| v == "1"),
    })
}

#[tauri::command]
pub async fn backups_list(state: State<'_, AppState>) -> Result<Vec<SnapshotView>, String> {
    let rows = state.engine()?.history(1000).map_err(|e| e.to_string())?;
    Ok(rows.iter().map(SnapshotView::from).collect())
}

#[tauri::command]
pub async fn backups_restore(app: AppHandle, id: i64) -> Result<(), String> {
    blocking(app, move |state| {
        state.exclusive(|engine| {
            engine.restore_by_id(id).map_err(|e| e.to_string())?;
            let snapshot = engine.get(id).map_err(|e| e.to_string())?;
            state.lock_booster().disown(&[&snapshot.tweak_id]);
            if snapshot.target_key.to_lowercase().contains(r"control panel\desktop") {
                // Si era el fondo, que se vea ya y no al volver a iniciar sesión.
                let _ = engine.system().refresh_desktop(true);
            }
            Ok(())
        })
    })
    .await?
}

#[tauri::command]
pub async fn backups_restore_all(app: AppHandle) -> Result<RestoreSummary, String> {
    blocking(app, |state| {
        state.exclusive(|engine| {
            let summary = engine.restore_all().map_err(|e| e.to_string())?;
            state.lock_booster().disown_all();
            let _ = engine.system().refresh_desktop(true);
            Ok(summary)
        })
    })
    .await?
}

/// Último resultado del benchmark y el anterior.
#[tauri::command]
pub async fn benchmark_history() -> Result<crate::core::benchmark::BenchHistory, String> {
    Ok(crate::core::benchmark::history())
}

/// Ejecuta el benchmark (10–15 s), emite `benchmark-progress` y guarda el resultado.
/// No cambia nada del sistema. Uno a la vez.
#[tauri::command]
pub async fn benchmark_run(app: AppHandle) -> Result<crate::core::benchmark::BenchHistory, String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("El benchmark ya está en marcha.".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let result = crate::core::benchmark::run(|done, total, name| {
            let _ = app.emit("benchmark-progress", StepEvent { done, total, name });
        });
        let saved = crate::core::benchmark::record(result).map_err(|e| format!("no se pudo guardar el resultado: {e}"));
        crate::core::platform::memory::trim_own_working_set();
        saved
    })
    .await;
    RUNNING.store(false, Ordering::SeqCst);
    result.map_err(|e| e.to_string())?
}

/// Fija el último resultado como línea base del «antes».
#[tauri::command]
pub async fn benchmark_set_baseline() -> Result<crate::core::benchmark::BenchHistory, String> {
    crate::core::benchmark::set_baseline().map_err(|e| e.to_string())
}


/// Tweaks aplicables a este equipo con su estado real (solo lectura).
#[tauri::command]
pub async fn tweaks_list(app: AppHandle) -> Result<Vec<TweakView>, String> {
    blocking(app, |state| {
        let hw = state.hardware();
        state.exclusive(|engine| catalog::list(engine, hw).map_err(|e| e.to_string()))
    })
    .await?
}

/// `confirmed_advanced` solo lo envía el diálogo de doble confirmación.
#[tauri::command]
pub async fn tweaks_apply(app: AppHandle, id: String, confirmed_advanced: Option<bool>) -> Result<ApplyOutcome, String> {
    blocking(app, move |state| {
        let hw = state.hardware();
        let apply = if confirmed_advanced == Some(true) { catalog::apply_confirmed } else { catalog::apply };
        state.exclusive(|engine| {
            let outcome = apply(&id, engine, hw, is_elevated()).map_err(|e| e.to_string())?;
            state.lock_booster().disown(&[&id]);
            Ok(outcome)
        })
    })
    .await?
}

#[derive(Clone, Serialize)]
struct StepEvent<'a> {
    done: usize,
    total: usize,
    name: &'a str,
}

/// Cuánto se puede recuperar (solo lectura).
#[tauri::command]
pub async fn cleaner_scan(app: AppHandle) -> Result<Vec<CategoryView>, String> {
    blocking(app, |_| cleaner::scan(is_elevated())).await
}

/// Borra las categorías elegidas (ids de una lista cerrada) y emite
/// `cleaner-progress`. No es reversible: la UI pide confirmación antes.
#[tauri::command]
pub async fn cleaner_clean(app: AppHandle, ids: Vec<String>) -> Result<CleanReport, String> {
    let events = app.clone();
    blocking(app, move |state| {
        let _guard = state.lock_writes();
        cleaner::clean(&ids, is_elevated(), |done, total, name| {
            let _ = events.emit("cleaner-progress", StepEvent { done, total, name });
        })
    })
    .await?
}

/// Purga la Standby List: caché que Windows vuelve a llenar, sin ajustes que respaldar.
#[tauri::command]
pub async fn memory_purge(app: AppHandle) -> Result<MemoryReport, String> {
    blocking(app, |_| cleaner::purge_memory()).await?
}

#[tauri::command]
pub async fn timer_status() -> Result<TimerStatus, String> {
    Ok(timer::status())
}

/// Retiene la resolución más fina mientras la app esté abierta. Activarla es una
/// función `Advanced`: exige la confirmación de la UI.
#[tauri::command]
pub async fn timer_set(hold: bool, confirmed: bool) -> Result<TimerStatus, String> {
    if hold && !confirmed {
        return Err("activar el temporizador exige confirmar sus riesgos".into());
    }
    timer::hold(hold)
}

#[tauri::command]
pub async fn tweaks_revert(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |state| {
        state.exclusive(|engine| {
            catalog::revert(&id, engine).map_err(|e| e.to_string())?;
            state.lock_booster().disown(&[&id]);
            Ok(())
        })
    })
    .await?
}

/// Vacía la caché de resolución: no cambia ningún ajuste, no necesita respaldo.
#[tauri::command]
pub async fn dns_flush(app: AppHandle) -> Result<(), String> {
    blocking(app, |state| state.engine()?.system().flush_dns().map_err(|e| e.to_string())).await?
}

#[tauri::command]
pub async fn restore_points_list(state: State<'_, AppState>) -> Result<Vec<RestorePointRecord>, String> {
    state.engine()?.restore_points(20).map_err(|e| e.to_string())
}

#[derive(Clone, Serialize)]
struct ProgressEvent<'a> {
    stage: Stage,
    message: &'a str,
}

/// Crea un punto de restauración en un hilo de trabajo y emite
/// `restore-point-progress` con cada etapa.
#[tauri::command]
pub async fn create_restore_point(app: AppHandle) -> Result<RestorePointResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let engine = state.engine()?;
        let result = restore_point::create(|stage, message| {
            let _ = app.emit("restore-point-progress", ProgressEvent { stage, message });
        });
        engine
            .record_restore_point(result.method, result.outcome.as_str(), result.sequence, &result.message)
            .map_err(|e| e.to_string())?;
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Ejecuta en un hilo de trabajo: las lecturas de WMI, PDH y SCM bloquean.
async fn blocking<T: Send + 'static>(
    app: AppHandle,
    job: impl FnOnce(&AppState) -> T + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || job(&app.state::<AppState>()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn environment_report(app: AppHandle) -> Result<EnvironmentReport, String> {
    blocking(app, |state| EnvironmentReport {
        hardware: state.hardware().clone(),
        security: hardware::security_state(),
        anticheats: hardware::detect_anticheats(),
    })
    .await
}

#[tauri::command]
pub async fn optimization_score(app: AppHandle) -> Result<ScoreReport, String> {
    blocking(app, |state| score::evaluate(&score::read_snapshot(), state.hardware())).await
}

#[tauri::command]
pub async fn telemetry_sample(app: AppHandle) -> Result<TelemetrySample, String> {
    blocking(app, |state| {
        let gpus = state.hardware().gpus.clone();
        // Un pánico anterior no debe dejar la telemetría muerta.
        let mut slot = state.sampler.lock().unwrap_or_else(|e| e.into_inner());
        slot.get_or_insert_with(|| Sampler::new(gpus)).sample()
    })
    .await
}

// ───────────────────── Game Booster y ajustes ─────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameView {
    id: String,
    name: String,
    source: GameSource,
    enabled: bool,
    running: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoosterView {
    settings: BoosterSettings,
    session: Option<SessionView>,
    games: Vec<GameView>,
    services: &'static [ServiceOption],
}

fn booster_view(state: &AppState) -> BoosterView {
    let settings = state.settings.get().booster;
    let running = locked(&state.running).clone();
    let games = watcher::library(&state.installed_games(), &settings.custom_games)
        .into_iter()
        .map(|g| GameView {
            enabled: !settings.ignored_games.contains(&g.id),
            running: running.iter().any(|r| r.game_id == g.id),
            id: g.id,
            name: g.name,
            source: g.source,
        })
        .collect();
    let mut session = state.lock_booster().view();
    if let Some(session) = session.as_mut() {
        // La interfaz muestra nombres, no identificadores.
        for tweak in &mut session.tweaks {
            if let Some(entry) = catalog::entries().iter().find(|e| e.id == *tweak) {
                *tweak = entry.name.clone();
            }
        }
    }
    BoosterView { settings, session, games, services: &SERVICES }
}

#[tauri::command]
pub async fn booster_status(app: AppHandle) -> Result<BoosterView, String> {
    blocking(app, booster_view).await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoosterConfig {
    enabled: bool,
    session_tweaks: bool,
    raise_priority: bool,
    purge_standby: bool,
    paused_services: Vec<String>,
}

#[tauri::command]
pub async fn booster_configure(app: AppHandle, config: BoosterConfig) -> Result<(), String> {
    if let Some(unknown) = config.paused_services.iter().find(|n| !SERVICES.iter().any(|s| s.name == n.as_str())) {
        return Err(format!("servicio no permitido: {unknown}"));
    }
    app.state::<AppState>()
        .settings
        .update(|s| {
            let b = &mut s.booster;
            b.enabled = config.enabled;
            b.session_tweaks = config.session_tweaks;
            b.raise_priority = config.raise_priority;
            b.purge_standby = config.purge_standby;
            b.paused_services = config.paused_services;
        })
        .map_err(|e| e.to_string())?;
    shell::booster_changed(&app);
    Ok(())
}

#[tauri::command]
pub async fn booster_set_game(app: AppHandle, id: String, enabled: bool) -> Result<(), String> {
    app.state::<AppState>()
        .settings
        .update(|s| {
            s.booster.ignored_games.retain(|g| *g != id);
            if !enabled {
                s.booster.ignored_games.push(id);
            }
        })
        .map_err(|e| e.to_string())?;
    shell::booster_changed(&app);
    Ok(())
}

/// Ventana principal como dueña de un diálogo nativo (0 = ninguna).
pub(crate) fn dialog_owner(app: &AppHandle) -> isize {
    app.get_webview_window(shell::MAIN_WINDOW)
        .and_then(|w| w.hwnd().ok())
        .map_or(0, |h| h.0 as isize)
}

/// Abre el diálogo de Windows; `false` si el usuario cancela.
#[tauri::command]
pub async fn booster_add_game(app: AppHandle) -> Result<bool, String> {
    let owner = dialog_owner(&app);
    let picked = tauri::async_runtime::spawn_blocking(move || dialog::pick_executable(owner))
        .await
        .map_err(|e| e.to_string())?;
    let Some(exe) = picked else { return Ok(false) };
    let game = watcher::custom_game(&exe)?;
    app.state::<AppState>()
        .settings
        .update(|s| {
            let id = watcher::custom_id(&game.exe);
            s.booster.custom_games.retain(|g| watcher::custom_id(&g.exe) != id);
            s.booster.ignored_games.retain(|g| *g != id);
            s.booster.custom_games.push(game);
        })
        .map_err(|e| e.to_string())?;
    shell::booster_changed(&app);
    Ok(true)
}

#[tauri::command]
pub async fn booster_remove_game(app: AppHandle, id: String) -> Result<(), String> {
    app.state::<AppState>()
        .settings
        .update(|s| {
            s.booster.custom_games.retain(|g| watcher::custom_id(&g.exe) != id);
            s.booster.ignored_games.retain(|g| *g != id);
        })
        .map_err(|e| e.to_string())?;
    shell::booster_changed(&app);
    Ok(())
}

/// Vuelve a leer las bibliotecas de los lanzadores.
#[tauri::command]
pub async fn booster_rescan(app: AppHandle) -> Result<BoosterView, String> {
    blocking(app, |state| {
        *locked(&state.installed) = None;
        booster_view(state)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    start_minimized: bool,
    theme: Theme,
    reduce_motion: bool,
    logon_animation: bool,
    autostart: bool,
    /// Por qué no se puede activar el inicio con Windows.
    autostart_blocked: Option<String>,
    data_dir: Option<String>,
    log: Vec<String>,
    app_version: &'static str,
}

fn current_exe() -> Result<String, String> {
    std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn settings_get(app: AppHandle) -> Result<SettingsView, String> {
    blocking(app, |state| {
        let settings = state.settings.get();
        let autostart = state.engine().and_then(autostart::is_enabled);
        let blocked = match (&autostart, current_exe()) {
            (Err(e), _) => Some(e.clone()),
            (_, Err(e)) => Some(e),
            (_, Ok(exe)) => autostart::eligibility(&exe, is_elevated())
                .err()
                .or_else(|| state.engine().ok().and_then(|e| autostart::account_reason(e.system()))),
        };
        SettingsView {
            start_minimized: settings.start_minimized,
            theme: settings.theme,
            reduce_motion: settings.reduce_motion,
            logon_animation: settings.logon_animation,
            autostart: autostart.unwrap_or(false),
            autostart_blocked: blocked,
            data_dir: BackupEngine::data_dir().ok().map(|d| d.display().to_string()),
            log: logfile::tail(40),
            app_version: env!("CARGO_PKG_VERSION"),
        }
    })
    .await
}

#[tauri::command]
pub async fn settings_set(app: AppHandle, start_minimized: bool) -> Result<(), String> {
    app.state::<AppState>()
        .settings
        .update(|s| s.start_minimized = start_minimized)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Solo una preferencia visual: no toca el sistema ni `backups.db`.
#[tauri::command]
pub async fn theme_set(app: AppHandle, theme: Theme) -> Result<(), String> {
    app.state::<AppState>().settings.update(|s| s.theme = theme).map(|_| ()).map_err(|e| e.to_string())
}

/// Modo Rendimiento (sin animaciones). Solo una preferencia visual.
#[tauri::command]
pub async fn motion_set(app: AppHandle, reduce: bool) -> Result<(), String> {
    app.state::<AppState>().settings.update(|s| s.reduce_motion = reduce).map(|_| ()).map_err(|e| e.to_string())
}

/// Animación «KAELOS» al iniciar sesión: una preferencia visual (no toca el sistema).
#[tauri::command]
pub async fn logon_animation_set(app: AppHandle, enabled: bool) -> Result<(), String> {
    app.state::<AppState>().settings.update(|s| s.logon_animation = enabled).map(|_| ()).map_err(|e| e.to_string())
}

/// Reproduce la animación una vez para verla. Respeta el Modo Rendimiento y los
/// «Efectos de animación» de Windows, igual que al iniciar sesión.
#[tauri::command]
pub async fn logon_animation_preview(app: AppHandle) -> Result<(), String> {
    if app.state::<AppState>().settings.get().reduce_motion {
        return Err("El Modo Rendimiento está activo: no hay animaciones".into());
    }
    if !crate::core::splash::windows_animations_enabled() {
        return Err("Windows tiene desactivados los efectos de animación (Accesibilidad › Efectos visuales)".into());
    }
    crate::core::splash::play();
    Ok(())
}

/// Registra o quita la tarea programada, con respaldo previo.
#[tauri::command]
pub async fn autostart_set(app: AppHandle, enabled: bool) -> Result<(), String> {
    blocking(app, move |state| {
        let exe = current_exe()?;
        state.exclusive(|engine| {
            if enabled {
                autostart::enable(engine, &exe, is_elevated())
            } else {
                autostart::disable(engine)
            }
        })
    })
    .await?
}

/// El usuario acepta la copia de `backups.db`; devuelve dónde quedó la dañada.
#[tauri::command]
pub async fn recovery_adopt(app: AppHandle) -> Result<Option<String>, String> {
    blocking(app, |state| {
        state.exclusive(|engine| {
            engine.adopt_recovery().map(|p| p.map(|p| p.display().to_string())).map_err(|e| e.to_string())
        })
    })
    .await?
}

#[tauri::command]
pub async fn notice_take(state: State<'_, AppState>) -> Result<Option<String>, String> {
    Ok(locked(&state.notice).take())
}

/// Fondos de KaelOS: cuáles están instalados y cuál está puesto (solo lectura).
#[tauri::command]
pub async fn wallpapers_view(app: AppHandle) -> Result<GalleryView, String> {
    blocking(app, |state| gallery::view(state.engine()?, &gallery::default_dir().map_err(|e| e.to_string())?)).await?
}

/// Pone un fondo de la lista cerrada.
#[tauri::command]
pub async fn wallpaper_apply(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |state| {
        let dir = gallery::default_dir().map_err(|e| e.to_string())?;
        state.exclusive(|engine| gallery::apply(engine, &dir, &id))
    })
    .await?
}

/// El usuario elige una imagen suya en el diálogo de Windows. Devuelve su nombre, o `None` si cancela.
#[tauri::command]
pub async fn wallpaper_pick(app: AppHandle) -> Result<Option<String>, String> {
    let owner = dialog_owner(&app);
    let picked = tauri::async_runtime::spawn_blocking(move || dialog::pick_image(owner)).await.map_err(|e| e.to_string())?;
    let Some(path) = picked.map(std::path::PathBuf::from) else { return Ok(None) };
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    blocking(app, move |state| state.exclusive(|engine| gallery::apply_own(engine, &path))).await??;
    Ok(Some(name))
}

/// Vuelve al fondo de antes de KaelOS.
#[tauri::command]
pub async fn wallpaper_restore(app: AppHandle) -> Result<(), String> {
    blocking(app, |state| state.exclusive(gallery::restore)).await?
}

/// Carpeta de scripts que instala el Playbook de KaelOS.
pub const TOOLS_DIR: &str = r"C:\KaelOS_Tools";

/// Abre `C:\KaelOS_Tools` en el Explorador. Ruta fija: el frontend no envía ninguna.
#[tauri::command]
pub fn tools_open() -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if !std::path::Path::new(TOOLS_DIR).is_dir() {
        return Err("No existe C:\\KaelOS_Tools: la instala el Playbook de KaelOS.".into());
    }
    // SAFETY: cadenas válidas durante la llamada; sin ventana propietaria.
    let result = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(TOOLS_DIR), None, None, SW_SHOWNORMAL) };
    // Windows devuelve un valor mayor que 32 si pudo abrirla.
    if result.0 as isize > 32 { Ok(()) } else { Err("Windows no pudo abrir la carpeta.".into()) }
}
