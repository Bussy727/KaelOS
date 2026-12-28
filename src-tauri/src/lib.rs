mod commands;
mod core;
mod shell;

use commands::AppState;
use crate::core::backup::BackupEngine;
use crate::core::booster::Booster;
use crate::core::{autostart, instance, logfile, platform, tray};
use tauri::{Manager, RunEvent};

/// Con qué intención se arrancó la app.
#[derive(Debug, Clone, Copy, Default)]
pub struct Launch {
    /// La tarea programada de inicio de sesión.
    pub autostart: bool,
    /// Sin ventana, directamente en la bandeja.
    pub minimized: bool,
}

impl Launch {
    pub fn from_args(args: &[String]) -> Self {
        let has = |flag: &str| args.iter().any(|a| a == flag);
        Self { autostart: has(platform::AUTOSTART_ARG), minimized: has("--minimized") }
    }
}

/// Una sola expansión: el frontend embebido no se duplica en el binario.
fn context() -> tauri::Context {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    start(Launch::from_args(&std::env::args().skip(1).collect::<Vec<_>>()));
}

fn start(launch: Launch) {
    // Antes que nada: dos instancias no deben tocar `backups.db` a la vez.
    let Some(instance) = instance::acquire() else {
        if !launch.autostart {
            instance::signal_existing();
        }
        return;
    };
    let app = tauri::Builder::default()
        .manage(AppState::init())
        .invoke_handler(tauri::generate_handler![
            commands::system_status,
            commands::backups_list,
            commands::backups_restore,
            commands::backups_restore_all,
            commands::restore_points_list,
            commands::create_restore_point,
            commands::environment_report,
            commands::optimization_score,
            commands::telemetry_sample,
            commands::tweaks_list,
            commands::benchmark_history,
            commands::benchmark_run,
            commands::benchmark_set_baseline,
            commands::tweaks_apply,
            commands::tweaks_revert,
            commands::dns_flush,
            commands::cleaner_scan,
            commands::cleaner_clean,
            commands::memory_purge,
            commands::timer_status,
            commands::timer_set,
            commands::booster_status,
            commands::booster_configure,
            commands::booster_set_game,
            commands::booster_add_game,
            commands::booster_remove_game,
            commands::booster_rescan,
            commands::settings_get,
            commands::settings_set,
            commands::theme_set,
            commands::motion_set,
            commands::logon_animation_set,
            commands::logon_animation_preview,
            commands::autostart_set,
            commands::recovery_adopt,
            commands::notice_take,
            commands::tools_open,
            commands::wallpapers_view,
            commands::wallpaper_apply,
            commands::wallpaper_pick,
            commands::wallpaper_restore,
        ])
        .setup(move |app| {
            let handle = app.handle();
            tray::build(handle)?;
            let settings = handle.state::<AppState>().settings.get();
            if launch.minimized || (launch.autostart && settings.start_minimized) {
                core::timer::set_background(true);
            } else {
                shell::create_main(handle)?;
            }
            // Marca de KaelOS: solo al iniciar sesión, si el usuario la activó y sin Modo Rendimiento.
            if launch.autostart && settings.logon_animation && !settings.reduce_motion && core::splash::windows_animations_enabled() {
                core::splash::play();
            }
            let shown = handle.clone();
            instance.on_show(move || shell::show_main(&shown));
            shell::start_daemon(handle);
            logfile::info("KaelOS Manager iniciado.");
            Ok(())
        })
        .build(context())
        .expect("error al iniciar KaelOS Manager");

    app.run(|handle, event| match event {
        // `code` vacío = se cerró la última ventana (no es «Salir»).
        RunEvent::ExitRequested { code: None, api, .. } => {
            // Solo el Game Booster necesita seguir vivo sin ventana.
            if handle.state::<AppState>().settings.get().booster.enabled {
                api.prevent_exit();
                core::timer::set_background(true);
            }
        }
        RunEvent::Exit => shell::shutdown(handle),
        _ => {}
    });
}

/// Modo `--restore-all` (lo usa el desinstalador NSIS): sin ventana, restaura
/// todos los cambios activos en orden inverso. Código de salida 0 = todo OK.
pub fn restore_all_cli() -> i32 {
    let Ok(dir) = BackupEngine::data_dir() else { return 2 };
    logfile::init(&dir);
    let engine = match BackupEngine::open_default() {
        Ok(e) => e,
        Err(e) => {
            logfile::info(&format!("--restore-all: {e}"));
            return 2;
        }
    };
    let _ = engine.recover_pending();
    match engine.restore_all() {
        Ok(s) if s.failed.is_empty() => {
            Booster::load(&dir).disown_all();
            logfile::info(&format!("--restore-all: {} cambios restaurados.", s.restored.len()));
            0
        }
        Ok(s) => {
            logfile::info(&format!("--restore-all: {} fallos.", s.failed.len()));
            1
        }
        Err(e) => {
            logfile::info(&format!("--restore-all: {e}"));
            1
        }
    }
}

/// Códigos de salida de `--firstboot` y `--tweak` (los scripts de `C:\\KaelOS_Tools` los traducen).
const EXIT_OK: i32 = 0;
const EXIT_ERROR: i32 = 1;
const EXIT_UNAVAILABLE: i32 = 2;
const EXIT_NEEDS_ADMIN: i32 = 3;
const EXIT_NOT_APPLICABLE: i32 = 4;
const EXIT_REJECTED: i32 = 5;

/// Modo `--firstboot` (KaelOS): aplica, para el usuario que acaba de entrar, el perfil Mega
/// incluido en la app. Las confirmaciones ya se dieron al aceptar el Playbook de AME Wizard.
pub fn firstboot_cli() -> i32 {
    let Ok(dir) = BackupEngine::data_dir() else { return EXIT_UNAVAILABLE };
    logfile::init(&dir);
    let fail = |code: i32, text: String| {
        logfile::info(&format!("--firstboot: {text}"));
        code
    };
    let Some(_instance) = instance::acquire() else { return fail(EXIT_UNAVAILABLE, "la app está abierta".into()) };
    let playbook = &core::playbook::builtins()[0];
    let engine = match BackupEngine::open_default() {
        Ok(e) => e,
        Err(e) => return fail(EXIT_UNAVAILABLE, e.to_string()),
    };
    let _ = engine.recover_pending();
    let hardware = core::hardware::detect_hardware();
    let ctx = core::playbook::Context { backup: &engine, hw: &hardware, elevated: core::system::is_elevated() };
    let options = core::playbook::run::Options { confirm_advanced: true, confirm_irreversible: true, fresh_install: true };
    match core::playbook::run::run(playbook, &ctx, &options, |_, _, _| {}) {
        Ok(report) => {
            for step in &report.steps {
                logfile::info(&format!("--firstboot: {:?} {} {}", step.outcome, step.title, step.detail.as_deref().unwrap_or("")));
            }
            EXIT_OK
        }
        Err(e) => fail(EXIT_ERROR, e.to_string()),
    }
}

/// Ajustes que se pueden tocar desde `C:\\KaelOS_Tools`: solo `Safe`/`Moderate`
/// compatibles con anti-cheat. Los avanzados solo desde la app, con doble confirmación.
pub fn cli_eligible(id: &str) -> bool {
    use crate::core::tweaks::{catalog, RiskLevel};
    catalog::entry(id).is_ok_and(|e| e.anticheat_safe && e.risk != RiskLevel::Advanced)
}

/// Modo `--tweak <apply|revert|status> <id>`: lo usan los scripts de `C:\\KaelOS_Tools`.
/// Mismo motor y respaldo que la ventana; `status` sale con 0 = aplicado y 4 = no aplicado.
pub fn tweak_cli(action: &str, id: &str) -> i32 {
    use crate::core::tweaks::{catalog, TweakError};
    if !cli_eligible(id) || !matches!(action, "apply" | "revert" | "status") {
        return EXIT_REJECTED;
    }
    let Ok(dir) = BackupEngine::data_dir() else { return EXIT_UNAVAILABLE };
    logfile::init(&dir);
    // Con la app abierta (también en la bandeja) no se toca `backups.db` a la vez.
    let Some(_instance) = instance::acquire() else { return EXIT_UNAVAILABLE };
    let engine = match BackupEngine::open_default() {
        Ok(e) => e,
        Err(_) => return EXIT_UNAVAILABLE,
    };
    let _ = engine.recover_pending();
    let result = match action {
        "status" => {
            return match engine.active_for_tweak(id) {
                Ok(rows) if !rows.is_empty() => EXIT_OK,
                Ok(_) => EXIT_NOT_APPLICABLE,
                Err(_) => EXIT_ERROR,
            }
        }
        "apply" => catalog::apply(id, &engine, &core::hardware::detect_hardware(), core::system::is_elevated()).map(|_| ()),
        _ => catalog::revert(id, &engine),
    };
    logfile::info(&format!("--tweak {action} {id}: {result:?}"));
    match result {
        Ok(()) => {
            Booster::load(&dir).disown(&[id]);
            EXIT_OK
        }
        Err(TweakError::NeedsElevation) => EXIT_NEEDS_ADMIN,
        Err(TweakError::NotApplicable(_) | TweakError::Blocked(_)) => EXIT_NOT_APPLICABLE,
        Err(_) => EXIT_ERROR,
    }
}

/// Modo `--remove-autostart` (desinstalador): la tarea no debe sobrevivir a la app.
pub fn remove_autostart_cli() -> i32 {
    match BackupEngine::open_default().map_err(|e| e.to_string()).and_then(|e| autostart::disable(&e)) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argumentos_de_arranque() {
        let parse = |a: &[&str]| Launch::from_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(parse(&["--autostart"]).autostart && !parse(&["--autostart"]).minimized);
        assert!(parse(&["--minimized"]).minimized);
        assert!(!parse(&[]).autostart);
    }

    #[test]
    fn la_cli_solo_acepta_ajustes_compatibles_y_no_avanzados() {
        use crate::core::tweaks::{catalog, RiskLevel};
        assert!(cli_eligible("system.gamemode.enable"));
        assert!(!cli_eligible("no.existe") && !cli_eligible("system.cpu.disable_mitigations"));
        for e in catalog::entries() {
            assert_eq!(cli_eligible(&e.id), e.anticheat_safe && e.risk != RiskLevel::Advanced, "{}", e.id);
        }
        assert_eq!(tweak_cli("format", "system.gamemode.enable"), EXIT_REJECTED);
    }
}
