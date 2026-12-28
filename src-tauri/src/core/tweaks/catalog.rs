//! Registro de todos los tweaks: une los handlers de Rust con los textos de
//! `data/tweaks_catalog.json` y aplica el filtrado por hardware:
//! lo que no corresponde a este equipo ni se muestra ni se ejecuta.

use crate::core::backup::{describe_target, BackupEngine, Hive, Target};
use crate::core::hardware::HardwareProfile;
use crate::core::platform::SystemApi;
use crate::core::tweaks::{
    account_block,
    gpu_msi, input, network, power, registry, services, ApplyOutcome, Change, OptimizationTweak, Requirements, RiskLevel,
    TweakError,
};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub static HANDLERS: [&dyn OptimizationTweak; 61] = [
    // Sistema y latencia
    &registry::GAME_MODE,
    &gpu_msi::HAGS,
    &registry::MMCSS_GAMES,
    &registry::SYSTEM_RESPONSIVENESS,
    &registry::GAME_CAPTURE,
    &registry::MENU_DELAY,
    &registry::SHUTDOWN_TIMEOUTS,
    &services::DIAGTRACK,
    // Energía y CPU
    &power::KAEL_COMPETITIVE,
    &power::CORE_PARKING,
    // Red
    &network::THROTTLING,
    &network::NAGLE,
    &network::DNS_AUTOMATIC,
    &network::DNS_CLOUDFLARE,
    &network::DNS_GOOGLE,
    // GPU
    &gpu_msi::MSI_DISPLAY,
    &gpu_msi::MSI_USB,
    &gpu_msi::NVIDIA_MAX_PERFORMANCE,
    &gpu_msi::AMD_ULPS,
    // Almacenamiento, energía, periféricos, privacidad y red
    &registry::STORAGE_TRIM,
    &registry::NTFS_LAST_ACCESS,
    &registry::FAST_STARTUP,
    &registry::POWER_THROTTLING,
    &input::MOUSE_ACCELERATION,
    &input::STICKY_KEYS_SHORTCUT,
    &registry::ADVERTISING_ID,
    &registry::CONTENT_SUGGESTIONS,
    &registry::SEARCH_WEB_SUGGESTIONS,
    &registry::DELIVERY_OPTIMIZATION,
    // Directivas, segundo plano, Game Bar y diagnóstico
    &registry::TELEMETRY_POLICY,
    &registry::SEARCH_CLOUD_AND_CDP,
    &registry::APPS_BACKGROUND,
    &registry::GAME_BAR,
    &registry::BROWSERS_BACKGROUND,
    &registry::LOCATION_OFF,
    &input::ACCESSIBILITY_HOTKEYS,
    &services::DIAGNOSTICS,
    // Menú clásico, Explorador e interfaz
    &registry::CLASSIC_CONTEXT_MENU,
    &registry::EXPLORER_BASICS,
    &registry::EXPLORER_CLEAN_HOME,
    &registry::SEARCH_BING_OFF,
    &registry::ACCENT_KAEL,
    &registry::KAEL_SHELL,
    &registry::SHELL_DOCK,
    &registry::START_CLEAN,
    &registry::WALLPAPER_4K,
    &registry::TASKBAR_MINIMAL,
    &registry::VISUAL_EFFECTS_LEAN,
    &registry::WINDOWS_AI_AND_FEEDS,
    &registry::BLOAT_REINSTALL_BLOCK,
    &registry::HIBERNATION_OFF,
    &services::LEGACY,
    &services::ERROR_REPORTING,
    // Latencia e Input (ratón y teclado)
    &input::MOUSE_SPEED_1TO1,
    &input::KEYBOARD_REPEAT,
    &input::MOUSE_QUEUE,
    &input::KEYBOARD_QUEUE,
    // Advanced (nunca en perfiles)
    &registry::CPU_MITIGATIONS,
    &registry::TIMER_GLOBAL,
    &services::SYSMAIN,
    &services::SEARCH_INDEXER,
];

pub(crate) const CATALOG_JSON: &str = include_str!("../../../../data/tweaks_catalog.json");

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogRequirements {
    #[serde(flatten)]
    #[cfg_attr(not(test), allow(dead_code))] // Un test comprueba que coincide con el código.
    pub hardware: Requirements,
    pub admin: bool,
}

/// Una entrada del catálogo.
#[derive(Debug, Clone, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub risk: RiskLevel,
    pub anticheat_safe: bool,
    pub anticheat_notes: String,
    pub requires: CatalogRequirements,
    #[cfg_attr(not(test), allow(dead_code))] // Un test comprueba que coincide con el código.
    pub needs_reboot: bool,
    pub description: String,
    pub expected_impact: String,
    pub warnings: Vec<String>,
    /// Se aplica durante las partidas del Game Booster (solo `Safe` y compatible).
    pub booster: bool,
}

pub fn entries() -> &'static [CatalogEntry] {
    static ENTRIES: OnceLock<Vec<CatalogEntry>> = OnceLock::new();
    // El JSON va embebido y los tests lo validan: un error aquí no llega a publicarse.
    ENTRIES.get_or_init(|| serde_json::from_str(CATALOG_JSON).expect("data/tweaks_catalog.json no es válido"))
}

pub fn handler(id: &str) -> Result<&'static dyn OptimizationTweak, TweakError> {
    HANDLERS.iter().copied().find(|t| t.id() == id).ok_or_else(|| TweakError::Unknown(id.to_string()))
}

pub(crate) fn entry(id: &str) -> Result<&'static CatalogEntry, TweakError> {
    entries().iter().find(|e| e.id == id).ok_or_else(|| TweakError::Unknown(id.to_string()))
}

/// Todo lo que no sea `HKCU` exige privilegios de administrador.
pub(crate) fn requires_admin(changes: &[Change]) -> bool {
    changes.iter().any(|c| !matches!(c.target, Target::Registry { hive: Hive::HKCU, .. }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TweakState {
    /// Aplicado por KaelOS.
    Applied,
    /// El sistema ya estaba así; no hay nada que restaurar.
    Native,
    Available,
    /// Hay respaldo nuestro, pero algo cambió el valor después.
    Modified,
    /// No se pudo leer.
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeView {
    pub location: String,
    pub name: String,
    pub current: String,
    pub desired: String,
    pub satisfied: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TweakView {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub risk: RiskLevel,
    pub anticheat_safe: bool,
    pub anticheat_notes: &'static str,
    pub description: &'static str,
    pub expected_impact: &'static str,
    pub warnings: &'static [String],
    pub booster: bool,
    pub needs_reboot: bool,
    pub requires_admin: bool,
    pub group: Option<&'static str>,
    pub state: TweakState,
    /// Hay respaldos vivos: se puede restaurar.
    pub has_backup: bool,
    pub blocked_reason: Option<String>,
    pub error: Option<String>,
    pub changes: Vec<ChangeView>,
}

pub(crate) fn change_view(sys: &dyn SystemApi, change: &Change) -> Result<ChangeView, std::io::Error> {
    let (mut location, name) = describe_target(&change.target);
    // El nombre del adaptador dice más que su GUID.
    if let Target::Dns { interface, .. } = &change.target {
        if let Some(a) = sys.network_adapters()?.into_iter().find(|a| a.guid == *interface) {
            location = format!("Adaptador {}", a.name);
        }
    }
    Ok(ChangeView {
        location,
        name,
        current: change.current_label(sys)?,
        desired: change.desired_label(),
        satisfied: change.is_satisfied(sys)?,
    })
}

fn view(tweak: &'static dyn OptimizationTweak, backup: &BackupEngine, hw: &HardwareProfile) -> Result<Option<TweakView>, TweakError> {
    let sys = backup.system();
    let info = entry(tweak.id())?;
    let has_backup = !backup.active_for_tweak(tweak.id())?.is_empty();
    let supported = hw.meets(&tweak.requirements());
    // Con respaldo vivo se sigue mostrando (aunque cambie el hardware) para poder restaurar.
    if !supported && !has_backup {
        return Ok(None);
    }

    let read = tweak.changes(sys).and_then(|changes| {
        let views = changes
            .iter()
            .map(|c| change_view(sys, c))
            .collect::<Result<Vec<_>, _>>()
            .map_err(TweakError::io(tweak.id()))?;
        Ok((changes, views))
    });
    let (changes, views, error) = match read {
        Ok((changes, views)) => (changes, views, None),
        Err(e) => (Vec::new(), Vec::new(), Some(e.to_string())),
    };
    if error.is_none() && views.is_empty() && !has_backup {
        return Ok(None); // no hay a qué aplicarlo en este equipo
    }

    let satisfied = !views.is_empty() && views.iter().all(|v| v.satisfied);
    let state = match (error.is_some(), satisfied, has_backup) {
        (true, ..) => TweakState::Unknown,
        (_, true, true) => TweakState::Applied,
        (_, true, false) => TweakState::Native,
        (_, false, true) => TweakState::Modified,
        (_, false, false) => TweakState::Available,
    };
    let blocked_reason = if state == TweakState::Available {
        if supported {
            match account_block(sys, &changes) {
                Some(reason) => Some(reason),
                None => tweak.blocked(sys)?,
            }
        } else {
            Some("Este equipo ya no cumple los requisitos.".into())
        }
    } else {
        None
    };
    Ok(Some(TweakView {
        id: tweak.id(),
        name: &info.name,
        category: &info.category,
        risk: tweak.risk_level(),
        anticheat_safe: tweak.anticheat_safe(),
        anticheat_notes: &info.anticheat_notes,
        description: &info.description,
        expected_impact: &info.expected_impact,
        warnings: &info.warnings,
        booster: info.booster,
        needs_reboot: tweak.needs_reboot(),
        requires_admin: info.requires.admin || requires_admin(&changes),
        group: tweak.group(),
        state,
        has_backup,
        blocked_reason,
        error,
        changes: views,
    }))
}

/// Tweaks visibles en este equipo, con su estado real.
pub fn list(backup: &BackupEngine, hw: &HardwareProfile) -> Result<Vec<TweakView>, TweakError> {
    let mut out = Vec::new();
    for tweak in HANDLERS {
        if let Some(v) = view(tweak, backup, hw)? {
            out.push(v);
        }
    }
    Ok(out)
}

/// Punto de entrada para aplicar: revalida hardware y privilegios (nunca se fía
/// de la UI) y sustituye la opción activa de los grupos excluyentes. Los tweaks
/// `Advanced` se rechazan: solo entran por `apply_confirmed`.
pub fn apply(id: &str, backup: &BackupEngine, hw: &HardwareProfile, elevated: bool) -> Result<ApplyOutcome, TweakError> {
    if handler(id)?.risk_level() == RiskLevel::Advanced {
        return Err(TweakError::NeedsConfirmation);
    }
    apply_confirmed(id, backup, hw, elevated)
}

/// Igual que `apply`, tras la doble confirmación del usuario. Los perfiles nunca
/// la usan.
pub fn apply_confirmed(
    id: &str,
    backup: &BackupEngine,
    hw: &HardwareProfile,
    elevated: bool,
) -> Result<ApplyOutcome, TweakError> {
    let tweak = handler(id)?;
    if !hw.meets(&tweak.requirements()) {
        return Err(TweakError::NotApplicable("el hardware o la versión de Windows no cumplen los requisitos".into()));
    }
    let changes = tweak.changes(backup.system())?;
    if changes.is_empty() {
        return Err(TweakError::NotApplicable("no hay ningún destino compatible".into()));
    }
    if !elevated && (entry(id)?.requires.admin || requires_admin(&changes)) {
        return Err(TweakError::NeedsElevation);
    }
    if let Some(group) = tweak.group() {
        // La opción anterior se deshace primero: vuelve el original del usuario.
        for other in HANDLERS.iter().filter(|o| o.id() != id && o.group() == Some(group)) {
            if !backup.active_for_tweak(other.id())?.is_empty() {
                other.revert(backup)?;
            }
        }
    }
    tweak.apply(backup)
}

pub fn revert(id: &str, backup: &BackupEngine) -> Result<(), TweakError> {
    handler(id)?.revert(backup)
}

// ───────────────────────────── Tests ─────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::backup::{utf16_text, SnapshotStatus};
    use crate::core::hardware::tests::{fake_cpu, fake_profile};
    use crate::core::hardware::{detect_hardware, CpuVendor, FormFactor};
    use crate::core::platform::fake::*;
    use crate::core::platform::{dns_interface_key, is_protected_service, DNS_VALUE, SERVICE_AUTO, SERVICE_OFF};
    use crate::core::tweaks::change::read_value;
    use crate::core::tweaks::power::{KAEL_PLAN_GUID, CORE_PARKING_MIN, CORE_PARKING_MIN_P};
    use std::sync::Arc;
    use winreg::types::ToRegValue;

    const KAEL: &str = "power.plan.kael_competitive";
    const PARKING: &str = "power.cpu.core_parking";

    fn ryzen_amd() -> HardwareProfile {
        fake_profile(fake_cpu(CpuVendor::Amd, false, &[(6, 2, 0, 16)]), &[0x1002], 26200)
    }

    pub(crate) fn engine(sys: &Arc<FakeSystem>) -> BackupEngine {
        BackupEngine::open_in_memory_with(sys.clone()).unwrap()
    }

    fn put<T: ToRegValue>(sys: &FakeSystem, hive: Hive, path: &str, name: &str, value: T) {
        sys.seed_key(hive, path).set_value(name, &value).unwrap();
    }

    /// Un Windows "de fábrica": nada optimizado y con valores previos reales.
    pub(crate) fn factory(name: &str) -> Arc<FakeSystem> {
        use Hive::{HKCU, HKLM};
        let sys = FakeSystem::new(name);
        let profile = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
        let games = &format!(r"{profile}\Tasks\Games");
        let desktop = r"Control Panel\Desktop";
        let class = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        put(&sys, HKCU, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 0u32);
        put(&sys, HKCU, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "HistoricalCaptureEnabled", 1u32);
        put(&sys, HKCU, desktop, "MenuShowDelay", "400");
        put(&sys, HKCU, desktop, "WaitToKillAppTimeout", "20000");
        put(&sys, HKCU, desktop, "HungAppTimeout", "5000");
        put(&sys, HKLM, r"SYSTEM\CurrentControlSet\Control", "WaitToKillServiceTimeout", "5000");
        put(&sys, HKLM, profile, "NetworkThrottlingIndex", 10u32);
        put(&sys, HKLM, profile, "SystemResponsiveness", 20u32);
        put(&sys, HKLM, games, "Scheduling Category", "Medium");
        put(&sys, HKLM, games, "SFIO Priority", "Normal");
        put(&sys, HKLM, games, "Priority", 2u32);
        put(&sys, HKLM, games, "GPU Priority", 8u32);
        put(&sys, HKLM, r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", 1u32);
        put(&sys, HKLM, &format!(r"{class}\0000"), "MatchingDeviceId", r"PCI\VEN_1002&DEV_73FF");
        put(&sys, HKLM, &format!(r"{class}\0000"), "EnableUlps", 1u32);
        put(&sys, HKLM, &format!(r"{class}\0000"), "EnableUlps_NA", "1");
        put(&sys, HKLM, &format!(r"{class}\0001"), "MatchingDeviceId", r"PCI\VEN_10DE&DEV_2504");
        for id in [GPU_ID, USB_ID] {
            sys.seed_key(HKLM, &format!(r"SYSTEM\CurrentControlSet\Enum\{id}\Device Parameters"));
        }
        // Valores de serie de Windows.
        let fs = r"SYSTEM\CurrentControlSet\Control\FileSystem";
        let cdm = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
        put(&sys, HKLM, fs, "DisableDeleteNotification", 1u32); // alguien apagó TRIM
        put(&sys, HKLM, fs, "NtfsDisableLastAccessUpdate", 0x8000_0002u32);
        put(&sys, HKLM, r"SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 1u32);
        put(&sys, HKCU, r"Control Panel\Mouse", "MouseSpeed", "1");
        put(&sys, HKCU, r"Control Panel\Mouse", "MouseThreshold1", "6");
        put(&sys, HKCU, r"Control Panel\Mouse", "MouseThreshold2", "10");
        put(&sys, HKCU, r"Control Panel\Accessibility\StickyKeys", "Flags", "510");
        for (path, flags) in [("Keyboard Response", "126"), ("ToggleKeys", "62"), ("HighContrast", "126"), ("MouseKeys", "62")] {
            put(&sys, HKCU, &format!(r"Control Panel\Accessibility\{path}"), "Flags", flags);
        }
        put(&sys, HKCU, r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 1u32);
        for value in ["SilentInstalledAppsEnabled", "SystemPaneSuggestionsEnabled", "SoftLandingEnabled"] {
            put(&sys, HKCU, cdm, value, 1u32);
        }
        // IPv4 con DNS propio; IPv6 con clave pero sin `NameServer`.
        put(&sys, HKLM, &dns_interface_key(ADAPTER, false), DNS_VALUE, "192.168.1.1");
        put(&sys, HKLM, &dns_interface_key(ADAPTER, true), "Dhcpv6DUID", 1u32);
        Arc::new(sys)
    }

    /// apply → verify → revert → verify_original sobre el sistema falso, primero
    /// con valores previos y luego con el Registro vacío.
    fn roundtrip(id: &str) {
        let tweak = handler(id).unwrap();

        let sys = factory(&id.replace('.', "_"));
        let backup = engine(&sys);
        let before = (sys.dump_registry(), sys.mem().clone());
        assert!(!tweak.is_applied(sys.as_ref()).unwrap(), "{id}: el estado de fábrica no debía cumplirlo");

        assert_eq!(tweak.apply(&backup).unwrap(), ApplyOutcome::Applied, "{id}");
        assert!(tweak.is_applied(sys.as_ref()).unwrap(), "{id}: tras aplicar debe verificarse");
        let snaps = backup.active_for_tweak(id).unwrap();
        assert!(!snaps.is_empty() && snaps.iter().all(|s| s.status == SnapshotStatus::Applied), "{id}");
        assert_ne!((sys.dump_registry(), sys.mem().clone()), before, "{id}: algo tenía que cambiar");
        assert_eq!(tweak.apply(&backup).unwrap(), ApplyOutcome::AlreadyApplied, "{id}");
        assert_eq!(backup.history(100).unwrap().len(), snaps.len(), "{id}: sin snapshots nuevos");

        tweak.revert(&backup).unwrap();
        assert_eq!((sys.dump_registry(), sys.mem().clone()), before, "{id}: revert debe dejarlo idéntico");
        assert!(backup.active_for_tweak(id).unwrap().is_empty());

        // Sin ningún valor previo: lo que se cree debe desaparecer.
        let sys = Arc::new(FakeSystem::new(&format!("vacio_{}", id.replace('.', "_"))));
        let backup = engine(&sys);
        let before = (sys.dump_registry(), sys.mem().clone());
        match tweak.apply(&backup) {
            Ok(ApplyOutcome::Applied) => tweak.revert(&backup).unwrap(),
            Ok(ApplyOutcome::AlreadyInDesiredState) | Err(TweakError::NotApplicable(_)) => {}
            other => panic!("{id} sobre Registro vacío: {other:?}"),
        }
        assert_eq!((sys.dump_registry(), sys.mem().clone()), before, "{id}: no deben quedar restos");
    }

    macro_rules! roundtrips {
        ($($name:ident => $id:literal),* $(,)?) => {
            $(#[test] fn $name() { roundtrip($id) })*
            const ROUNDTRIP_IDS: &[&str] = &[$($id),*];
        };
    }

    roundtrips! {
        roundtrip_system_gamemode_enable => "system.gamemode.enable",
        roundtrip_gpu_scheduling_hags => "gpu.scheduling.hags",
        roundtrip_system_mmcss_games_priority => "system.mmcss.games_priority",
        roundtrip_system_mmcss_responsiveness => "system.mmcss.responsiveness",
        roundtrip_system_gamedvr_disable_capture => "system.gamedvr.disable_capture",
        roundtrip_system_ui_menu_delay => "system.ui.menu_delay",
        roundtrip_system_shutdown_app_timeouts => "system.shutdown.app_timeouts",
        roundtrip_privacy_telemetry_diagtrack => "privacy.telemetry.diagtrack",
        roundtrip_power_plan_kael_competitive => "power.plan.kael_competitive",
        roundtrip_power_cpu_core_parking => "power.cpu.core_parking",
        roundtrip_network_throttling_disable => "network.throttling.disable",
        roundtrip_network_tcp_nagle => "network.tcp.nagle",
        roundtrip_network_dns_automatic => "network.dns.automatic",
        roundtrip_network_dns_cloudflare => "network.dns.cloudflare",
        roundtrip_network_dns_google => "network.dns.google",
        roundtrip_gpu_msi_display => "gpu.msi.display",
        roundtrip_gpu_msi_usb => "gpu.msi.usb",
        roundtrip_gpu_nvidia_max_performance => "gpu.nvidia.max_performance",
        roundtrip_gpu_amd_disable_ulps => "gpu.amd.disable_ulps",
        roundtrip_system_cpu_disable_mitigations => "system.cpu.disable_mitigations",
        roundtrip_system_timer_global_requests => "system.timer.global_requests",
        roundtrip_services_memory_disable_sysmain => "services.memory.disable_sysmain",
        roundtrip_services_search_disable_indexer => "services.search.disable_indexer",
        roundtrip_storage_trim_ensure => "storage.trim.ensure",
        roundtrip_storage_ntfs_last_access => "storage.ntfs.last_access",
        roundtrip_power_boot_fast_startup => "power.boot.fast_startup",
        roundtrip_power_throttling_disable => "power.throttling.disable",
        roundtrip_input_mouse_acceleration => "input.mouse.acceleration",
        roundtrip_input_sticky_keys_shortcut => "input.sticky_keys.shortcut",
        roundtrip_privacy_advertising_id_disable => "privacy.advertising_id.disable",
        roundtrip_privacy_content_delivery_suggestions => "privacy.content_delivery.suggestions",
        roundtrip_privacy_search_web_suggestions => "privacy.search.web_suggestions",
        roundtrip_network_delivery_optimization_peering => "network.delivery_optimization.peering",
        roundtrip_privacy_telemetry_policy => "privacy.telemetry.policy",
        roundtrip_ui_context_menu_classic => "ui.context_menu.classic",
        roundtrip_ui_explorer_basics => "ui.explorer.basics",
        roundtrip_ui_taskbar_minimal => "ui.taskbar.minimal",
        roundtrip_ui_visual_effects_lean => "ui.visual_effects.lean",
        roundtrip_privacy_windows_ai_and_feeds => "privacy.windows.ai_and_feeds",
        roundtrip_privacy_bloat_reinstall_block => "privacy.bloat.reinstall_block",
        roundtrip_power_hibernation_disable => "power.hibernation.disable",
        roundtrip_services_legacy_disable => "services.legacy.disable",
        roundtrip_privacy_search_cloud_and_cdp => "privacy.search.cloud_and_cdp",
        roundtrip_system_apps_background_policy => "system.apps.background_policy",
        roundtrip_system_gamedvr_disable_gamebar => "system.gamedvr.disable_gamebar",
        roundtrip_system_browsers_background_off => "system.browsers.background_off",
        roundtrip_privacy_location_disable => "privacy.location.disable",
        roundtrip_input_accessibility_hotkeys => "input.accessibility.hotkeys",
        roundtrip_services_diagnostics_disable => "services.diagnostics.disable",
        roundtrip_input_mouse_speed_1to1 => "input.mouse.speed_1to1",
        roundtrip_input_keyboard_repeat => "input.keyboard.repeat",
        roundtrip_input_mouse_queue_size => "input.mouse.queue_size",
        roundtrip_input_keyboard_queue_size => "input.keyboard.queue_size",
        roundtrip_services_error_reporting_disable => "services.error_reporting.disable",
        roundtrip_ui_explorer_clean_home => "ui.explorer.clean_home",
        roundtrip_privacy_search_bing_off => "privacy.search.bing_off",
        roundtrip_ui_accent_kael_violet => "ui.accent.kael_violet",
        roundtrip_ui_shell_kael_shell => "ui.shell.kael_shell",
        roundtrip_ui_shell_dock => "ui.shell.dock",
        roundtrip_ui_start_clean => "ui.start.clean",
        roundtrip_ui_wallpaper_kaelos_4k => "ui.wallpaper.kaelos_4k",
    }

    /// Compatibles y en el Game Booster, salvo el atajo de Teclas especiales (siempre manual) y
    /// Power Throttling, que no es `safe`.
    #[test]
    fn compatibles_y_en_el_booster() {
        // `FUERA_DEL_BOOSTER` y `PERIFERICOS` tienen su propio test.
        let ids = ROUNDTRIP_IDS.iter().copied().filter(|id| {
            !FUERA_DEL_BOOSTER.contains(id)
                && !PERIFERICOS.contains(id)
                && *id != "privacy.search.bing_off" // también fuera del booster
                && (["storage.", "input.", "power.boot.", "power.throttling.", "privacy.advertising", "privacy.content", "privacy.search"]
                    .iter()
                    .any(|p| id.starts_with(p))
                    || *id == "network.delivery_optimization.peering")
        });
        let mut n = 0;
        for id in ids {
            n += 1;
            assert!(handler(id).unwrap().anticheat_safe(), "{id}");
            // Durante la partida: todos menos el atajo (accesibilidad) y Power Throttling (`Moderate`).
            let booster = entry(id).unwrap().booster;
            assert_eq!(booster, !matches!(id, "input.sticky_keys.shortcut" | "power.throttling.disable"), "{id}");
        }
        assert_eq!(n, 10);
    }

    /// Solo Registro y servicios de diagnóstico: compatibles, pero fuera del Game Booster (el perfil
    /// Mega sí los incluye).
    const FUERA_DEL_BOOSTER: [&str; 8] = [
        "privacy.telemetry.policy",
        "privacy.search.cloud_and_cdp",
        "system.apps.background_policy",
        "system.gamedvr.disable_gamebar",
        "system.browsers.background_off",
        "privacy.location.disable",
        "input.accessibility.hotkeys",
        "services.diagnostics.disable",
    ];

    /// Ratón y teclado (categoría «Latencia e Input»): compatibles y fuera del Game Booster;
    /// las colas de los drivers de clase son `Moderate` y piden reinicio.
    const PERIFERICOS: [&str; 4] =
        ["input.mouse.speed_1to1", "input.keyboard.repeat", "input.mouse.queue_size", "input.keyboard.queue_size"];

    #[test]
    fn raton_y_teclado_compatibles_y_fuera_del_booster() {
        for id in PERIFERICOS {
            assert!(ROUNDTRIP_IDS.contains(&id), "{id}");
            assert!(handler(id).unwrap().anticheat_safe(), "{id}");
            assert!(!entry(id).unwrap().booster, "{id}");
            assert_eq!(entry(id).unwrap().category, "input", "{id}");
        }
        assert_eq!(handler("input.mouse.queue_size").unwrap().risk_level(), RiskLevel::Moderate);
    }

    #[test]
    fn directivas_y_diagnostico_fuera_del_booster() {
        for id in FUERA_DEL_BOOSTER {
            assert!(ROUNDTRIP_IDS.contains(&id), "{id}");
            assert!(handler(id).unwrap().anticheat_safe(), "{id}");
            assert!(!entry(id).unwrap().booster, "{id}");
            assert_ne!(handler(id).unwrap().risk_level(), RiskLevel::Advanced, "{id}");
        }
    }

    #[test]
    fn atajos_de_accesibilidad_personalizados_no_se_pisan() {
        let sys = factory("atajos_personalizados");
        put(&sys, Hive::HKCU, r"Control Panel\Accessibility\ToggleKeys", "Flags", "63"); // activadas por el usuario
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let view = list(&backup, &hw).unwrap().into_iter().find(|v| v.id == "input.accessibility.hotkeys").unwrap();
        assert!(view.blocked_reason.is_some());
        assert!(matches!(apply("input.accessibility.hotkeys", &backup, &hw, true), Err(TweakError::Blocked(_))));
        assert!(backup.history(10).unwrap().is_empty(), "bloquear no deja respaldo");
    }

    #[test]
    fn los_atajos_conservan_los_demas_bits() {
        let sys = factory("atajos_bits");
        // Valores que no son los de serie que conocíamos, con las funciones apagadas.
        for (key, flags) in [("MouseKeys", "190"), ("HighContrast", "4222")] {
            put(&sys, Hive::HKCU, &format!(r"Control Panel\Accessibility\{key}"), "Flags", flags);
        }
        let backup = engine(&sys);
        assert_eq!(apply("input.accessibility.hotkeys", &backup, &ryzen_amd(), true).unwrap(), ApplyOutcome::Applied);
        let flags = |key: &str| {
            let raw = read_value(sys.as_ref(), Hive::HKCU, &format!(r"Control Panel\Accessibility\{key}"), "Flags").unwrap().unwrap();
            utf16_text(&raw.bytes)
        };
        assert_eq!((flags("MouseKeys").as_str(), flags("HighContrast").as_str(), flags("ToggleKeys").as_str()), ("186", "4218", "58"));
        revert("input.accessibility.hotkeys", &backup).unwrap();
        assert_eq!((flags("MouseKeys").as_str(), flags("HighContrast").as_str()), ("190", "4222"));
    }

    #[test]
    fn teclas_especiales_personalizadas_no_se_pisan() {
        let sys = factory("teclas_personalizadas");
        put(&sys, Hive::HKCU, r"Control Panel\Accessibility\StickyKeys", "Flags", "511"); // activadas por el usuario
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let view = list(&backup, &hw).unwrap().into_iter().find(|v| v.id == "input.sticky_keys.shortcut").unwrap();
        assert!(view.blocked_reason.is_some());
        assert!(matches!(apply("input.sticky_keys.shortcut", &backup, &hw, true), Err(TweakError::Blocked(_))));
        assert!(backup.history(10).unwrap().is_empty(), "bloquear no deja respaldo");
    }

    #[test]
    fn power_throttling_solo_en_sobremesa() {
        let sys = factory("throttling_portatil");
        let backup = engine(&sys);
        let mut laptop = ryzen_amd();
        laptop.form_factor = FormFactor::Laptop;
        let visible = |hw: &HardwareProfile| list(&backup, hw).unwrap().iter().any(|v| v.id == "power.throttling.disable");
        assert!(visible(&ryzen_amd()));
        assert!(!visible(&laptop));
        assert!(matches!(apply("power.throttling.disable", &backup, &laptop, true), Err(TweakError::NotApplicable(_))));
    }

    #[test]
    fn advanced_exige_confirmacion_y_queda_fuera_de_los_perfiles() {
        let sys = factory("advanced");
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let advanced: Vec<_> = HANDLERS.iter().filter(|t| t.risk_level() == RiskLevel::Advanced).collect();
        assert_eq!(advanced.len(), 4);
        for t in &advanced {
            assert!(!t.anticheat_safe(), "{}", t.id());
            assert!(matches!(apply(t.id(), &backup, &hw, true), Err(TweakError::NeedsConfirmation)), "{}", t.id());
            assert!(!entry(t.id()).unwrap().booster && !entry(t.id()).unwrap().warnings.is_empty());
        }
        assert!(backup.history(10).unwrap().is_empty());
        for t in &advanced {
            assert!(matches!(apply_confirmed(t.id(), &backup, &hw, false), Err(TweakError::NeedsElevation)));
            assert_eq!(apply_confirmed(t.id(), &backup, &hw, true).unwrap(), ApplyOutcome::Applied, "{}", t.id());
        }
    }

    #[test]
    fn todo_tweak_tiene_entrada_y_test_de_ida_y_vuelta() {
        let mut ids: Vec<&str> = HANDLERS.iter().map(|t| t.id()).collect();
        let mut catalog: Vec<&str> = entries().iter().map(|e| e.id.as_str()).collect();
        let mut tested = ROUNDTRIP_IDS.to_vec();
        ids.sort_unstable();
        catalog.sort_unstable();
        tested.sort_unstable();
        assert_eq!(ids, catalog);
        assert_eq!(ids, tested);
    }

    #[test]
    fn el_catalogo_coincide_con_el_codigo() {
        for e in entries() {
            let t = handler(&e.id).unwrap();
            assert_eq!(e.risk, t.risk_level(), "{}", e.id);
            assert_eq!(e.anticheat_safe, t.anticheat_safe(), "{}", e.id);
            assert_eq!(e.needs_reboot, t.needs_reboot(), "{}", e.id);
            assert_eq!(e.requires.hardware, t.requirements(), "{}", e.id);
            let sys = factory(&format!("catalogo_{}", e.id.replace('.', "_")));
            let changes = t.changes(sys.as_ref()).unwrap();
            assert_eq!(e.requires.admin, requires_admin(&changes), "{}: admin", e.id);
        }
    }

    #[test]
    fn reglas_del_game_booster() {
        for e in entries().iter().filter(|e| e.booster) {
            assert!(e.anticheat_safe && e.risk == RiskLevel::Safe, "{}", e.id);
        }
    }

    #[test]
    fn ningun_tweak_toca_servicios_anticheat() {
        let sys = factory("sin_anticheats");
        for t in HANDLERS {
            for c in t.changes(sys.as_ref()).unwrap() {
                if let Target::Service { name } = &c.target {
                    assert!(!is_protected_service(name), "{}", t.id());
                }
            }
        }
    }

    #[test]
    fn el_hardware_decide_que_se_muestra_y_se_ejecuta() {
        let sys = factory("gating");
        let backup = engine(&sys);
        let ids = |hw: &HardwareProfile| list(&backup, hw).unwrap().iter().map(|v| v.id).collect::<Vec<_>>();

        let amd = ids(&ryzen_amd());
        assert!(amd.contains(&"gpu.amd.disable_ulps") && !amd.contains(&"gpu.nvidia.max_performance"));

        let x3d = fake_profile(fake_cpu(CpuVendor::Amd, false, &[(8, 2, 0, 96), (8, 2, 0, 32)]), &[0x10DE], 26200);
        let visible = ids(&x3d);
        assert!(!visible.contains(&KAEL) && !visible.contains(&PARKING), "X3D asimétrico");
        assert!(visible.contains(&"gpu.nvidia.max_performance"));
        assert!(matches!(apply(PARKING, &backup, &x3d, true), Err(TweakError::NotApplicable(_))));

        let mut laptop = x3d.clone();
        laptop.form_factor = FormFactor::Laptop;
        assert!(!ids(&laptop).contains(&"gpu.nvidia.max_performance"));

        let old = fake_profile(fake_cpu(CpuVendor::Amd, false, &[(6, 2, 0, 16)]), &[0x1002], 18363);
        assert!(!ids(&old).iter().any(|i| i.starts_with("network.dns") || *i == "gpu.scheduling.hags"));
        assert!(backup.history(10).unwrap().is_empty(), "listar y rechazar no escriben nada");
    }

    #[test]
    fn sin_destinos_no_se_ofrece() {
        let mut sys = FakeSystem::new("sin_destinos");
        sys.mem().services.clear();
        sys.hags = Some(false);
        sys.devices.iter_mut().for_each(|d| d.supports_msi = false);
        sys.adapters.clear();
        let backup = engine(&Arc::new(sys));
        let visible: Vec<_> = list(&backup, &ryzen_amd()).unwrap().iter().map(|v| v.id).collect();
        for hidden in ["privacy.telemetry.diagtrack", "gpu.scheduling.hags", "gpu.msi.display", "network.tcp.nagle", "network.dns.google"] {
            assert!(!visible.contains(&hidden), "{hidden}");
        }
    }

    #[test]
    fn sin_elevacion_no_se_toca_nada_del_sistema() {
        let sys = factory("sin_admin");
        let backup = engine(&sys);
        let hw = ryzen_amd();
        assert!(matches!(apply("system.mmcss.games_priority", &backup, &hw, false), Err(TweakError::NeedsElevation)));
        assert!(matches!(apply("privacy.telemetry.diagtrack", &backup, &hw, false), Err(TweakError::NeedsElevation)));
        assert!(backup.history(10).unwrap().is_empty());
        // Lo que vive en HKCU no la necesita.
        assert_eq!(apply("system.ui.menu_delay", &backup, &hw, false).unwrap(), ApplyOutcome::Applied);
    }

    #[test]
    fn cambiar_de_dns_conserva_el_original_del_usuario() {
        let sys = factory("dns_grupo");
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let before = sys.dump_registry();
        apply("network.dns.cloudflare", &backup, &hw, true).unwrap();
        apply("network.dns.google", &backup, &hw, true).unwrap();
        assert!(backup.active_for_tweak("network.dns.cloudflare").unwrap().is_empty());
        assert_eq!(sys.dns_servers(ADAPTER, false).unwrap(), "8.8.8.8,8.8.4.4");
        apply("network.dns.automatic", &backup, &hw, true).unwrap();
        assert_eq!(sys.dns_servers(ADAPTER, false).unwrap(), "");
        revert("network.dns.automatic", &backup).unwrap();
        assert_eq!(sys.dump_registry(), before, "vuelve a 192.168.1.1, no a una opción intermedia");
    }

    #[test]
    fn fallo_parcial_de_dns_restaura_todo() {
        let sys = factory("dns_fallo");
        let backup = engine(&sys);
        let before = sys.dump_registry();
        *sys.fail_dns_ipv6.lock().unwrap() = true;
        assert!(apply("network.dns.cloudflare", &backup, &ryzen_amd(), true).is_err());
        assert_eq!(sys.dump_registry(), before);
        assert!(backup.history(10).unwrap().iter().all(|s| s.status == SnapshotStatus::Failed));
    }

    #[test]
    fn plan_kael_parte_de_equilibrado_en_portatil() {
        let mut sys = FakeSystem::new("plan_portatil");
        sys.laptop = true;
        sys.hybrid = true;
        let sys = Arc::new(sys);
        let backup = engine(&sys);
        apply(KAEL, &backup, &ryzen_amd(), true).unwrap();
        let mem = sys.mem();
        assert_eq!(mem.active, KAEL_PLAN_GUID);
        let plan = &mem.schemes[&KAEL_PLAN_GUID];
        assert_eq!(plan.name, "Kael Ultimate Performance");
        assert_eq!(plan.ac.len(), 4, "con P-cores se escribe también CPMINCORES1");
        assert_eq!(mem.schemes[&BALANCED].ac.len(), 0, "los planes de Windows no se modifican");
    }

    #[test]
    fn revertir_el_plan_cierra_los_respaldos_de_sus_ajustes() {
        let sys = factory("plan_huerfanos");
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let before = sys.mem().clone();
        apply(KAEL, &backup, &hw, true).unwrap();
        // Algo reactiva el aparcado dentro de nuestro plan y el usuario lo corrige.
        sys.write_ac_index(KAEL_PLAN_GUID, CORE_PARKING_MIN, 10).unwrap();
        apply(PARKING, &backup, &hw, true).unwrap();

        revert(KAEL, &backup).unwrap();
        assert!(backup.active_for_tweak(PARKING).unwrap().is_empty(), "su plan ya no existe");
        assert_eq!(*sys.mem(), before);
    }

    #[test]
    fn restaurar_todo_con_plan_y_ajustes() {
        let sys = factory("restaurar_todo");
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let before = (sys.dump_registry(), sys.mem().clone());
        for id in [PARKING, KAEL, "privacy.telemetry.diagtrack", "network.tcp.nagle", "network.dns.google"] {
            assert_eq!(apply(id, &backup, &hw, true).unwrap(), ApplyOutcome::Applied, "{id}");
        }
        let summary = backup.restore_all().unwrap();
        assert!(summary.failed.is_empty(), "{:?}", summary.failed);
        assert_eq!((sys.dump_registry(), sys.mem().clone()), before);
    }

    /// Windows no permite borrar un ajuste escrito en un plan: si el usuario lo
    /// hereda, escribirlo dejaría un resto imposible de restaurar.
    #[test]
    fn core_parking_heredado_se_bloquea_sin_escribir() {
        let sys = factory("parking_heredado");
        sys.mem().schemes.get_mut(&CUSTOM).unwrap().ac.clear();
        let backup = engine(&sys);
        let before = sys.mem().clone();
        let result = apply(PARKING, &backup, &ryzen_amd(), true);
        assert!(matches!(result, Err(TweakError::Blocked(_))), "{result:?}");
        assert_eq!(*sys.mem(), before);
        assert!(backup.history(10).unwrap().is_empty());
    }

    #[test]
    fn core_parking_hibrido_con_un_ajuste_heredado_no_escribe_ninguno() {
        let mut sys = FakeSystem::new("parking_hibrido");
        sys.hybrid = true;
        let p_cores = (CORE_PARKING_MIN_P.subgroup, CORE_PARKING_MIN_P.setting);
        sys.mem().schemes.get_mut(&CUSTOM).unwrap().ac.remove(&p_cores);
        let sys = Arc::new(sys);
        let backup = engine(&sys);
        let before = sys.mem().clone();
        let result = apply(PARKING, &backup, &ryzen_amd(), true);
        assert!(matches!(result, Err(TweakError::Blocked(_))), "{result:?}");
        assert_eq!(*sys.mem(), before);
    }

    #[test]
    fn core_parking_heredado_al_100_no_necesita_escribir() {
        let mut sys = FakeSystem::new("parking_heredado_100");
        sys.inherited_ac = 100;
        sys.mem().schemes.get_mut(&CUSTOM).unwrap().ac.clear();
        let sys = Arc::new(sys);
        let backup = engine(&sys);
        let outcome = apply(PARKING, &backup, &ryzen_amd(), true).unwrap();
        assert_eq!(outcome, ApplyOutcome::AlreadyInDesiredState);
    }

    #[test]
    fn con_otra_cuenta_no_se_tocan_los_ajustes_de_usuario() {
        let mut sys = factory("otra_cuenta");
        Arc::get_mut(&mut sys).unwrap().session_user = Some(r"PC\Jugador".into());
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let before = sys.dump_registry();
        let result = apply("system.gamemode.enable", &backup, &hw, true);
        assert!(matches!(result, Err(TweakError::Blocked(_))), "{result:?}");
        assert_eq!(sys.dump_registry(), before);
        assert!(backup.history(10).unwrap().is_empty());
        let views = list(&backup, &hw).unwrap();
        let reason = |id: &str| views.iter().find(|v| v.id == id).unwrap().blocked_reason.clone();
        assert!(reason("system.gamemode.enable").unwrap().contains("Jugador"));
        // Lo que es del equipo sigue disponible.
        assert_eq!(reason("network.throttling.disable"), None);
        assert_eq!(apply("network.throttling.disable", &backup, &hw, true).unwrap(), ApplyOutcome::Applied);
    }

    #[test]
    fn plan_propio_previo_no_se_borra() {
        let sys = factory("plan_previo");
        sys.create_power_scheme(&[BALANCED], KAEL_PLAN_GUID, "Kael Ultimate Performance").unwrap();
        let backup = engine(&sys);
        apply(KAEL, &backup, &ryzen_amd(), true).unwrap();
        revert(KAEL, &backup).unwrap();
        assert_eq!(sys.mem().active, CUSTOM);
        assert!(sys.power_scheme_exists(KAEL_PLAN_GUID).unwrap());
    }

    #[test]
    fn core_parking_no_modifica_planes_de_windows() {
        let sys = factory("parking_integrado");
        sys.set_active_power_scheme(BALANCED).unwrap();
        let backup = engine(&sys);
        assert!(matches!(apply(PARKING, &backup, &ryzen_amd(), true), Err(TweakError::Blocked(_))));
        assert!(backup.history(10).unwrap().is_empty());
        let v = list(&backup, &ryzen_amd()).unwrap().into_iter().find(|v| v.id == PARKING).unwrap();
        assert!(v.blocked_reason.is_some());
    }

    #[test]
    fn core_parking_se_restaura_aunque_cambie_el_plan_activo() {
        let sys = factory("parking_cambio");
        let backup = engine(&sys);
        apply(PARKING, &backup, &ryzen_amd(), true).unwrap();
        sys.set_active_power_scheme(HIGH_PERFORMANCE).unwrap();
        revert(PARKING, &backup).unwrap();
        assert!(sys.mem().schemes[&CUSTOM].ac.values().all(|&v| v == 10), "se restaura el plan que se tocó");
    }

    #[test]
    fn servicio_interrumpido_se_recupera_al_arrancar() {
        let sys = factory("servicio_pendiente");
        let backup = engine(&sys);
        backup.snapshot_before_apply("privacy.telemetry.diagtrack", &Target::Service { name: "DiagTrack".into() }).unwrap();
        sys.set_service_start("DiagTrack", SERVICE_OFF, false).unwrap();
        sys.stop_service("DiagTrack").unwrap();
        assert_eq!(backup.recover_pending().unwrap().len(), 1);
        let config = sys.service_config("DiagTrack").unwrap().unwrap();
        assert!(config.running && config.start_type == SERVICE_AUTO);
    }

    #[test]
    fn la_vista_distingue_aplicado_nativo_y_modificado() {
        let sys = factory("estados");
        let backup = engine(&sys);
        let hw = ryzen_amd();
        let state = |id: &str| list(&backup, &hw).unwrap().into_iter().find(|v| v.id == id).unwrap().state;
        let id = "network.throttling.disable";
        let profile = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";

        assert_eq!(state(id), TweakState::Available);
        apply(id, &backup, &hw, true).unwrap();
        assert_eq!(state(id), TweakState::Applied);
        put(&sys, Hive::HKLM, profile, "NetworkThrottlingIndex", 10u32);
        assert_eq!(state(id), TweakState::Modified);
        revert(id, &backup).unwrap();
        put(&sys, Hive::HKLM, profile, "NetworkThrottlingIndex", u32::MAX);
        assert_eq!(state(id), TweakState::Native);
    }

    /// Lectura real de este equipo: la guardia de `WindowsSystem` haría fallar
    /// el test ante cualquier intento de escritura.
    #[test]
    fn listado_real_de_este_equipo_es_de_solo_lectura() {
        let backup = BackupEngine::open_in_memory().unwrap();
        let views = list(&backup, &detect_hardware()).unwrap();
        for v in &views {
            println!("{:?} {}", v.state, v.id);
            for c in &v.changes {
                println!("    {} | {} : {} -> {}", c.location, c.name, c.current, c.desired);
            }
            if let Some(reason) = v.blocked_reason.as_ref().or(v.error.as_ref()) {
                println!("    ! {reason}");
            }
        }
        assert!(!views.is_empty());
        assert!(views.iter().all(|v| v.state != TweakState::Unknown), "todo se puede leer sin elevar");
    }
}
