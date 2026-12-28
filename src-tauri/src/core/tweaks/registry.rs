//! Tweaks de valores de Registro, guiados por datos, y los de Sistema y
//! Latencia como instancias `const` de `RegistryTweak`.

use crate::core::backup::Hive;
use crate::core::platform::SystemApi;
use crate::core::tweaks::{Change, Meta, OptimizationTweak, Requirements, RiskLevel, TweakError};

pub use crate::core::tweaks::change::DesiredValue;

#[derive(Debug, Clone, Copy)]
pub struct RegWrite {
    pub hive: Hive,
    pub path: &'static str,
    pub value: &'static str,
    pub desired: DesiredValue,
    /// Sin el valor, Windows ya se comporta como queremos.
    pub absent_ok: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct RegistryTweak {
    pub meta: Meta,
    pub writes: &'static [RegWrite],
}

impl OptimizationTweak for RegistryTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, _sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        Ok(self
            .writes
            .iter()
            .map(|w| Change::registry(w.hive, w.path, w.value, w.desired, w.absent_ok))
            .collect())
    }
}

pub(crate) const fn write(hive: Hive, path: &'static str, value: &'static str, desired: DesiredValue) -> RegWrite {
    RegWrite { hive, path, value, desired, absent_ok: false }
}

const fn write_unless_absent(hive: Hive, path: &'static str, value: &'static str, desired: DesiredValue) -> RegWrite {
    RegWrite { hive, path, value, desired, absent_ok: true }
}

const fn meta(id: &'static str, risk: RiskLevel, needs_reboot: bool) -> Meta {
    Meta { id, risk, anticheat_safe: true, requirements: Requirements::NONE, needs_reboot }
}

/// Con requisitos de hardware o versión. Compatible con anti-cheats.
pub(crate) const fn meta_with(id: &'static str, risk: RiskLevel, needs_reboot: bool, requirements: Requirements) -> Meta {
    Meta { id, risk, anticheat_safe: true, requirements, needs_reboot }
}

// ───────────────────────────── Sistema y latencia ─────────────────────────────

const SYSTEM_PROFILE: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const GAMES_TASK: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
const DESKTOP: &str = r"Control Panel\Desktop";

pub const GAME_MODE: RegistryTweak = RegistryTweak {
    meta: meta("system.gamemode.enable", RiskLevel::Safe, false),
    writes: &[write_unless_absent(Hive::HKCU, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", DesiredValue::Dword(1))],
};

pub const GAME_CAPTURE: RegistryTweak = RegistryTweak {
    meta: meta("system.gamedvr.disable_capture", RiskLevel::Safe, false),
    writes: &[write_unless_absent(
        Hive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
        "HistoricalCaptureEnabled",
        DesiredValue::Dword(0),
    )],
};

pub const MMCSS_GAMES: RegistryTweak = RegistryTweak {
    meta: meta("system.mmcss.games_priority", RiskLevel::Safe, true),
    // Microsoft documenta que `GPU Priority` y `SFIO Priority` no se usan y que con «High» `Priority` cuenta siempre como 2.
    writes: &[write(Hive::HKLM, GAMES_TASK, "Scheduling Category", DesiredValue::Sz("High"))],
};

/// Windows trata cualquier valor menor que 10 como 20: 10 es el mínimo útil.
pub const SYSTEM_RESPONSIVENESS: RegistryTweak = RegistryTweak {
    meta: meta("system.mmcss.responsiveness", RiskLevel::Safe, true),
    writes: &[write(Hive::HKLM, SYSTEM_PROFILE, "SystemResponsiveness", DesiredValue::Dword(10))],
};

pub const MENU_DELAY: RegistryTweak = RegistryTweak {
    meta: meta("system.ui.menu_delay", RiskLevel::Safe, true),
    writes: &[write(Hive::HKCU, DESKTOP, "MenuShowDelay", DesiredValue::SzAtMost(50))],
};

pub const SHUTDOWN_TIMEOUTS: RegistryTweak = RegistryTweak {
    meta: meta("system.shutdown.app_timeouts", RiskLevel::Moderate, true),
    writes: &[
        write(Hive::HKCU, DESKTOP, "WaitToKillAppTimeout", DesiredValue::SzAtMost(5000)),
        write(Hive::HKCU, DESKTOP, "HungAppTimeout", DesiredValue::SzAtMost(3000)),
        write(Hive::HKLM, r"SYSTEM\CurrentControlSet\Control", "WaitToKillServiceTimeout", DesiredValue::SzAtMost(4000)),
    ],
};

// ───────────── Almacenamiento ─────────────

const FILE_SYSTEM: &str = r"SYSTEM\CurrentControlSet\Control\FileSystem";

/// TRIM ya está activo de serie: solo corrige un equipo donde alguien lo apagó.
pub const STORAGE_TRIM: RegistryTweak = RegistryTweak {
    meta: meta_with("storage.trim.ensure", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[write_unless_absent(Hive::HKLM, FILE_SYSTEM, "DisableDeleteNotification", DesiredValue::Dword(0))],
};

/// `0x80000001`: gestionado por el usuario, sin actualizar la hora de último acceso.
pub const NTFS_LAST_ACCESS: RegistryTweak = RegistryTweak {
    meta: meta_with("storage.ntfs.last_access", RiskLevel::Safe, true, Requirements::NONE),
    writes: &[write(Hive::HKLM, FILE_SYSTEM, "NtfsDisableLastAccessUpdate", DesiredValue::Dword(0x8000_0001))],
};

// ───────────── Energía: arranque y EcoQoS ─────────────

/// Apagado completo en lugar de hibernación híbrida. No borra `hiberfil.sys`.
pub const FAST_STARTUP: RegistryTweak = RegistryTweak {
    meta: meta_with("power.boot.fast_startup", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[write(
        Hive::HKLM,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
        "HiberbootEnabled",
        DesiredValue::Dword(0),
    )],
};

/// Sin EcoQoS para procesos en segundo plano. Solo sobremesa: en portátil gasta batería.
pub const POWER_THROTTLING: RegistryTweak = RegistryTweak {
    meta: meta_with(
        "power.throttling.disable",
        RiskLevel::Moderate,
        true,
        Requirements { desktop: Some(true), ..Requirements::NONE },
    ),
    writes: &[write(
        Hive::HKLM,
        r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling",
        "PowerThrottlingOff",
        DesiredValue::Dword(1),
    )],
};

// ───────────── Privacidad y red ─────────────

const CONTENT_DELIVERY: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";

pub const ADVERTISING_ID: RegistryTweak = RegistryTweak {
    meta: meta_with("privacy.advertising_id.disable", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[write(
        Hive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
        "Enabled",
        DesiredValue::Dword(0),
    )],
};

pub const CONTENT_SUGGESTIONS: RegistryTweak = RegistryTweak {
    meta: meta_with("privacy.content_delivery.suggestions", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[
        write(Hive::HKCU, CONTENT_DELIVERY, "SilentInstalledAppsEnabled", DesiredValue::Dword(0)),
        write(Hive::HKCU, CONTENT_DELIVERY, "SystemPaneSuggestionsEnabled", DesiredValue::Dword(0)),
        write(Hive::HKCU, CONTENT_DELIVERY, "SoftLandingEnabled", DesiredValue::Dword(0)),
    ],
};

/// Directiva de usuario (Windows 10 2004+): Configuración mostrará que la administra la organización.
pub const SEARCH_WEB_SUGGESTIONS: RegistryTweak = RegistryTweak {
    meta: meta_with(
        "privacy.search.web_suggestions",
        RiskLevel::Safe,
        false,
        Requirements { min_windows_build: Some(19041), ..Requirements::NONE },
    ),
    writes: &[write(
        Hive::HKCU,
        r"Software\Policies\Microsoft\Windows\Explorer",
        "DisableSearchBoxSuggestions",
        DesiredValue::Dword(1),
    )],
};

/// Modo 0: las actualizaciones llegan solo por HTTP desde Microsoft, sin compartir con otros equipos.
pub const DELIVERY_OPTIMIZATION: RegistryTweak = RegistryTweak {
    meta: meta_with("network.delivery_optimization.peering", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[write(
        Hive::HKLM,
        r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
        "DODownloadMode",
        DesiredValue::Dword(0),
    )],
};

// ───────────── Directivas, segundo plano y Game Bar ─────────────
// Todo son valores documentados de directivas de Windows o de preferencias del
// usuario. Ninguno toca servicios, drivers ni procesos de juegos. Los valores que
// ya escribe una acción de playbook (`playbook::allowed::REGISTRY`) no se repiten
// aquí: un destino solo puede tener un dueño. Solo Registro y servicios de
// diagnóstico, sin relación con los anti-cheats.

const DATA_COLLECTION: &str = r"SOFTWARE\Policies\Microsoft\Windows\DataCollection";

/// Sin avisos de opinión ni descargas de configuración de telemetría y con el
/// registro de diagnóstico limitado. El nivel (`AllowTelemetry`) lo fija `privacy.windows.ai_and_feeds`.
pub const TELEMETRY_POLICY: RegistryTweak = RegistryTweak {
    meta: meta_with("privacy.telemetry.policy", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[
        write(Hive::HKLM, DATA_COLLECTION, "DoNotShowFeedbackNotifications", DesiredValue::Dword(1)),
        write(Hive::HKLM, DATA_COLLECTION, "LimitDiagnosticLogCollection", DesiredValue::Dword(1)),
        write(Hive::HKLM, DATA_COLLECTION, "DisableOneSettingsDownloads", DesiredValue::Dword(1)),
    ],
};

/// Búsqueda de Windows sin la nube ni la web, y sin «continuar en otro equipo».
pub const SEARCH_CLOUD_AND_CDP: RegistryTweak = RegistryTweak {
    meta: meta_with("privacy.search.cloud_and_cdp", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\Windows Search", "AllowCloudSearch", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\Windows Search", "ConnectedSearchUseWeb", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\System", "EnableCdp", DesiredValue::Dword(0)),
    ],
};

/// Directiva «Permitir que las aplicaciones se ejecuten en segundo plano» y
/// «activar con la voz»: 2 = forzar denegar. Las apps de la Tienda dejan de
/// recibir avisos con la ventana cerrada, por eso es `Moderate`.
pub const APPS_BACKGROUND: RegistryTweak = RegistryTweak {
    meta: meta_with("system.apps.background_policy", RiskLevel::Moderate, true, Requirements::NONE),
    writes: &[
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", DesiredValue::Dword(2)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsActivateWithVoice", DesiredValue::Dword(2)),
    ],
};

/// Game Bar y grabación fuera del juego: la directiva, la captura de la app y los
/// avisos de bienvenida y del mando. Complementa a `system.gamedvr.disable_capture`
/// (otro valor). `Moderate`: Win+G deja de abrir la Game Bar.
pub const GAME_BAR: RegistryTweak = RegistryTweak {
    meta: meta_with("system.gamedvr.disable_gamebar", RiskLevel::Moderate, false, Requirements::NONE),
    writes: &[
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\GameDVR", "AllowGameDVR", DesiredValue::Dword(0)),
        write(Hive::HKCU, r"System\GameConfigStore", "GameDVR_Enabled", DesiredValue::Dword(0)),
        write(Hive::HKCU, r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", DesiredValue::Dword(0)),
        write(Hive::HKCU, r"Software\Microsoft\GameBar", "UseNexusForGameBarEnabled", DesiredValue::Dword(0)),
        write(Hive::HKCU, r"Software\Microsoft\GameBar", "ShowStartupPanel", DesiredValue::Dword(0)),
    ],
};

/// Directivas de navegador: sin proceso residente al cerrar, sin precarga al
/// iniciar sesión y sin envío de métricas. No se tocan la aceleración por
/// hardware (empeora la fluidez) ni `BackgroundModeEnabled` de Edge, que ya
/// escribe el playbook. Los navegadores mostrarán «administrado por tu organización».
pub const BROWSERS_BACKGROUND: RegistryTweak = RegistryTweak {
    meta: meta_with("system.browsers.background_off", RiskLevel::Moderate, false, Requirements::NONE),
    writes: &[
        write(Hive::HKLM, r"SOFTWARE\Policies\Google\Chrome", "BackgroundModeEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Google\Chrome", "StartupBoostEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Google\Chrome", "MetricsReportingEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\BraveSoftware\Brave", "BackgroundModeEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\BraveSoftware\Brave", "MetricsReportingEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Vivaldi", "BackgroundModeEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Edge", "MetricsReportingEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Edge", "PersonalizationReportingEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Mozilla\Firefox", "DisableTelemetry", DesiredValue::Dword(1)),
    ],
};

/// Directiva «Desactivar la ubicación» y los sensores. `Moderate`: la zona
/// horaria automática, Mapas y «Encontrar mi dispositivo» dejan de funcionar.
pub const LOCATION_OFF: RegistryTweak = RegistryTweak {
    meta: meta_with("privacy.location.disable", RiskLevel::Moderate, false, Requirements::NONE),
    writes: &[
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors", "DisableLocation", DesiredValue::Dword(1)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors", "DisableWindowsLocationProvider", DesiredValue::Dword(1)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors", "DisableSensors", DesiredValue::Dword(1)),
    ],
};

// ───────────── Menú clásico, Explorador e interfaz ─────────────
// Ajustes con respaldo que el primer inicio aplica al usuario real.

const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

/// Menú contextual clásico: basta con la clave con su valor por defecto vacío.
pub const CLASSIC_CONTEXT_MENU: RegistryTweak = RegistryTweak {
    meta: meta_with("ui.context_menu.classic", RiskLevel::Safe, true, Requirements { min_windows_build: Some(22_000), ..Requirements::NONE }),
    writes: &[write(Hive::HKCU, crate::core::playbook::allowed::CLASSIC_MENU, "", DesiredValue::Sz(""))],
};

/// Extensiones visibles y el Explorador abre en «Este equipo».
pub const EXPLORER_BASICS: RegistryTweak = RegistryTweak {
    meta: meta("ui.explorer.basics", RiskLevel::Safe, false),
    writes: &[
        write(Hive::HKCU, ADVANCED, "HideFileExt", DesiredValue::Dword(0)),
        write(Hive::HKCU, ADVANCED, "LaunchTo", DesiredValue::Dword(1)),
    ],
};

/// Inicio del Explorador sin archivos recientes ni carpetas frecuentes.
pub const EXPLORER_CLEAN_HOME: RegistryTweak = RegistryTweak {
    meta: meta("ui.explorer.clean_home", RiskLevel::Safe, false),
    writes: &[
        write(Hive::HKCU, EXPLORER, "ShowRecent", DesiredValue::Dword(0)),
        write(Hive::HKCU, EXPLORER, "ShowFrequent", DesiredValue::Dword(0)),
    ],
};

/// Búsqueda del menú Inicio sin resultados de Bing.
pub const SEARCH_BING_OFF: RegistryTweak = RegistryTweak {
    meta: meta("privacy.search.bing_off", RiskLevel::Safe, false),
    writes: &[write(Hive::HKCU, r"Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", DesiredValue::Dword(0))],
};

/// Paleta de 8 tonos de `#8B5CF6` (R, G, B, 0), del más claro al más oscuro; el 4.º es el acento.
const KAEL_ACCENT_PALETTE: [u8; 32] = [
    0xEB, 0xE3, 0xFD, 0x00, 0xC9, 0xB3, 0xFB, 0x00, 0xAA, 0x87, 0xF8, 0x00, 0x8B, 0x5C, 0xF6, 0x00, //
    0x62, 0x22, 0xF3, 0x00, 0x46, 0x0B, 0xCC, 0x00, 0x36, 0x09, 0x9C, 0x00, 0x2C, 0x07, 0x7F, 0x00,
];
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";

/// Color de énfasis de Windows en el morado de KaelOS (`#8B5CF6`) y sin tomarlo del fondo.
/// `AccentColorMenu`/`StartColorMenu`/`AccentColor` van en ABGR; `ColorizationColor` en ARGB.
pub const ACCENT_KAEL: RegistryTweak = RegistryTweak {
    meta: meta("ui.accent.kael_violet", RiskLevel::Safe, true),
    writes: &[
        write(Hive::HKCU, r"Control Panel\Desktop", "AutoColorization", DesiredValue::Dword(0)),
        write(Hive::HKCU, ACCENT, "AccentPalette", DesiredValue::Binary(&KAEL_ACCENT_PALETTE)),
        write(Hive::HKCU, ACCENT, "AccentColorMenu", DesiredValue::Dword(0xFFF6_5C8B)),
        write(Hive::HKCU, ACCENT, "StartColorMenu", DesiredValue::Dword(0xFFF3_2262)),
        write(Hive::HKCU, r"Software\Microsoft\Windows\DWM", "AccentColor", DesiredValue::Dword(0xFFF6_5C8B)),
        write(Hive::HKCU, r"Software\Microsoft\Windows\DWM", "ColorizationColor", DesiredValue::Dword(0xC48B_5CF6)),
    ],
};

/// Shell de KaelOS (`kael_shell.exe`: barra superior, centro de control y, con `SHELL_DOCK`, dock)
/// al iniciar sesión. El shell corre sin elevar, así que la clave `Run` de HKCU le sirve; y vigila
/// esta entrada: al quitarla se cierra solo.
pub const KAEL_SHELL: RegistryTweak = RegistryTweak {
    meta: meta_with("ui.shell.kael_shell", RiskLevel::Moderate, true, Requirements { min_windows_build: Some(22_000), ..Requirements::NONE }),
    writes: &[write(
        Hive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        "KaelShell",
        DesiredValue::Sz(r#""C:\Program Files\KaelOS\kael_shell.exe""#),
    )],
};

/// Dock de `kael_shell.exe` en lugar de la barra de tareas de Windows. El shell vigila esta clave:
/// lo abre al ponerlo y, al quitarlo, lo cierra y devuelve la barra de Windows al momento.
pub const SHELL_DOCK: RegistryTweak = RegistryTweak {
    meta: meta_with("ui.shell.dock", RiskLevel::Moderate, false, Requirements { min_windows_build: Some(22_000), ..Requirements::NONE }),
    writes: &[write(Hive::HKCU, r"Software\KaelOS\Shell", "Dock", DesiredValue::Dword(1))],
};

/// Inicio nativo con el tema de KaelOS: transparencia, acento morado en Inicio y la barra, sin
/// la sección «Recomendado» (directiva) ni avisos de la cuenta. Los anclajes los fija el Playbook.
pub const START_CLEAN: RegistryTweak = RegistryTweak {
    meta: meta_with("ui.start.clean", RiskLevel::Safe, true, Requirements { min_windows_build: Some(22_000), ..Requirements::NONE }),
    writes: &[
        write(Hive::HKCU, PERSONALIZE, "EnableTransparency", DesiredValue::Dword(1)),
        write(Hive::HKCU, PERSONALIZE, "ColorPrevalence", DesiredValue::Dword(1)),
        write(Hive::HKCU, ADVANCED, "Start_AccountNotifications", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\Explorer", "HideRecommendedSection", DesiredValue::Dword(1)),
    ],
};

const LOCK_CSP: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\PersonalizationCSP";
const LOCK_4K: &str = r"C:\Program Files\KaelOS\wallpapers\kaelos_lockscreen_4k.png";

/// Fondos 4K sin pixelar: Windows recomprime el fondo a JPEG al 85 % de serie
/// (`JPEGImportQuality`); al 100 el PNG 4K de KaelOS se ve nítido. Y la pantalla de bloqueo
/// con el PNG 4K que el Playbook deja en `Program Files\KaelOS\wallpapers`.
pub const WALLPAPER_4K: RegistryTweak = RegistryTweak {
    meta: meta("ui.wallpaper.kaelos_4k", RiskLevel::Safe, false),
    writes: &[
        write(Hive::HKCU, DESKTOP, "JPEGImportQuality", DesiredValue::Dword(100)),
        write(Hive::HKLM, LOCK_CSP, "LockScreenImagePath", DesiredValue::Sz(LOCK_4K)),
        write(Hive::HKLM, LOCK_CSP, "LockScreenImageUrl", DesiredValue::Sz(LOCK_4K)),
        write(Hive::HKLM, LOCK_CSP, "LockScreenImageStatus", DesiredValue::Dword(1)),
    ],
};

/// Barra de tareas sin Copilot, Vista de tareas, Chat ni búsqueda, e Inicio sin recomendaciones.
pub const TASKBAR_MINIMAL: RegistryTweak = RegistryTweak {
    meta: meta_with("ui.taskbar.minimal", RiskLevel::Safe, false, Requirements { min_windows_build: Some(22_000), ..Requirements::NONE }),
    writes: &[
        write(Hive::HKCU, ADVANCED, "ShowCopilotButton", DesiredValue::Dword(0)),
        write(Hive::HKCU, ADVANCED, "ShowTaskViewButton", DesiredValue::Dword(0)),
        write(Hive::HKCU, ADVANCED, "TaskbarMn", DesiredValue::Dword(0)),
        write(Hive::HKCU, ADVANCED, "Start_IrisRecommendations", DesiredValue::Dword(0)),
        write(Hive::HKCU, r"Software\Microsoft\Windows\CurrentVersion\Search", "SearchboxTaskbarMode", DesiredValue::Dword(0)),
    ],
};

/// Efectos visuales ligeros: sin animaciones de la barra ni al minimizar,
/// conservando ClearType y las miniaturas.
pub const VISUAL_EFFECTS_LEAN: RegistryTweak = RegistryTweak {
    meta: meta("ui.visual_effects.lean", RiskLevel::Safe, true),
    writes: &[
        write(Hive::HKCU, r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects", "VisualFXSetting", DesiredValue::Dword(3)),
        write(Hive::HKCU, ADVANCED, "TaskbarAnimations", DesiredValue::Dword(0)),
        write(Hive::HKCU, ADVANCED, "IconsOnly", DesiredValue::Dword(0)),
        write(Hive::HKCU, r"Control Panel\Desktop\WindowMetrics", "MinAnimate", DesiredValue::Sz("0")),
        write(Hive::HKCU, r"Control Panel\Desktop", "FontSmoothing", DesiredValue::Sz("2")),
    ],
};

/// Telemetría al mínimo, sin historial de actividad, Copilot, widgets, Cortana
/// ni experiencias personalizadas.
pub const WINDOWS_AI_AND_FEEDS: RegistryTweak = RegistryTweak {
    meta: meta("privacy.windows.ai_and_feeds", RiskLevel::Safe, false),
    writes: &[
        write(Hive::HKLM, DATA_COLLECTION, "AllowTelemetry", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\System", "EnableActivityFeed", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", DesiredValue::Dword(1)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\Windows Search", "AllowCortana", DesiredValue::Dword(0)),
        write(Hive::HKCU, r"Software\Microsoft\Windows\CurrentVersion\Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", DesiredValue::Dword(0)),
    ],
};

/// Windows Update no reinstala Edge, Edge no se queda en segundo plano y OneDrive
/// no sincroniza. `Moderate`: quien use OneDrive pierde la sincronización.
pub const BLOAT_REINSTALL_BLOCK: RegistryTweak = RegistryTweak {
    meta: meta("privacy.bloat.reinstall_block", RiskLevel::Moderate, false),
    writes: &[
        write(Hive::HKLM, r"SOFTWARE\Microsoft\EdgeUpdate", "DoNotUpdateToEdgeWithChromium", DesiredValue::Dword(1)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled", DesiredValue::Dword(0)),
        write(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows\OneDrive", "DisableFileSyncNGSC", DesiredValue::Dword(1)),
    ],
};

/// Hibernación apagada: Windows borra `hiberfil.sys` al reiniciar. Solo sobremesa
/// (un portátil la usa con batería crítica); también apaga el inicio rápido.
pub const HIBERNATION_OFF: RegistryTweak = RegistryTweak {
    meta: meta_with("power.hibernation.disable", RiskLevel::Safe, true, Requirements { desktop: Some(true), ..Requirements::NONE }),
    writes: &[write(Hive::HKLM, r"SYSTEM\CurrentControlSet\Control\Power", "HibernateEnabled", DesiredValue::Dword(0))],
};

// ───────────────────────────── Advanced ─────────────────────────────

const MEMORY_MANAGEMENT: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";

/// Nunca en perfiles y solo con doble confirmación.
const fn advanced(id: &'static str, requirements: Requirements) -> Meta {
    Meta { id, risk: RiskLevel::Advanced, anticheat_safe: false, requirements, needs_reboot: true }
}

/// Valores documentados por Microsoft (KB4073119) para desactivar las
/// mitigaciones de Spectre v2 y Meltdown.
pub const CPU_MITIGATIONS: RegistryTweak = RegistryTweak {
    meta: advanced("system.cpu.disable_mitigations", Requirements::NONE),
    writes: &[
        write(Hive::HKLM, MEMORY_MANAGEMENT, "FeatureSettingsOverride", DesiredValue::Dword(3)),
        write(Hive::HKLM, MEMORY_MANAGEMENT, "FeatureSettingsOverrideMask", DesiredValue::Dword(3)),
    ],
};

/// Windows 11: las peticiones de resolución del temporizador vuelven a valer
/// para todo el sistema.
pub const TIMER_GLOBAL: RegistryTweak = RegistryTweak {
    meta: advanced("system.timer.global_requests", Requirements { min_windows_build: Some(22000), ..Requirements::NONE }),
    writes: &[write(
        Hive::HKLM,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel",
        "GlobalTimerResolutionRequests",
        DesiredValue::Dword(1),
    )],
};

// ───────────────────────────── Tests ─────────────────────────────

/// Tests de ida y vuelta sobre el flujo genérico del
/// trait. Solo `HKCU\Software\KaelOSTest`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backup::tests::TestKey;
    use crate::core::backup::{BackupEngine, SnapshotStatus};
    use crate::core::platform::WindowsSystem;
    use crate::core::tweaks::ApplyOutcome;
    use winreg::enums::*;

    const PROBE: &str = "Probe";

    fn tweak(k: &TestKey, desired: DesiredValue) -> RegistryTweak {
        let path: &'static str = Box::leak(k.path.clone().into_boxed_str());
        let writes = Box::leak(Box::new([write(Hive::HKCU, path, PROBE, desired)]));
        RegistryTweak { meta: meta("test.registry.probe", RiskLevel::Safe, false), writes }
    }

    fn applied(t: &RegistryTweak) -> bool {
        t.is_applied(&WindowsSystem).unwrap()
    }

    #[test]
    fn roundtrip_valor_existente() {
        let k = TestKey::new("existente", true);
        k.key().set_value(PROBE, &7u32).unwrap();
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Dword(1));

        assert!(!applied(&t));
        assert_eq!(t.apply(&backup).unwrap(), ApplyOutcome::Applied);
        assert!(applied(&t));
        t.revert(&backup).unwrap();

        assert_eq!(k.key().get_raw_value(PROBE).unwrap().vtype, REG_DWORD);
        assert_eq!(k.key().get_value::<u32, _>(PROBE).unwrap(), 7);
        assert!(backup.active_snapshot(&k.target(PROBE)).unwrap().is_none());
        assert_eq!(backup.history(10).unwrap()[0].status, SnapshotStatus::Reverted);
    }

    #[test]
    fn roundtrip_valor_inexistente() {
        let k = TestKey::new("sin_valor", true);
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Dword(1));

        t.apply(&backup).unwrap();
        assert!(applied(&t));
        t.revert(&backup).unwrap();

        assert!(k.key().get_raw_value(PROBE).is_err(), "el valor debía eliminarse");
        assert!(k.exists(), "la clave ya existía: no debe borrarse");
    }

    #[test]
    fn roundtrip_clave_inexistente() {
        let k = TestKey::new("sin_clave", false);
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Dword(1));

        t.apply(&backup).unwrap();
        assert!(k.exists());
        t.revert(&backup).unwrap();

        assert!(!k.exists(), "la clave la creamos nosotros: debe desaparecer");
    }

    #[test]
    fn apply_idempotente() {
        let k = TestKey::new("idempotente", true);
        k.key().set_value(PROBE, &7u32).unwrap();
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Dword(1));

        assert_eq!(t.apply(&backup).unwrap(), ApplyOutcome::Applied);
        assert_eq!(t.apply(&backup).unwrap(), ApplyOutcome::AlreadyApplied);
        assert_eq!(backup.history(10).unwrap().len(), 1, "un solo snapshot");
        t.revert(&backup).unwrap();

        assert_eq!(k.key().get_value::<u32, _>(PROBE).unwrap(), 7, "vuelve al original, no al intermedio");
    }

    #[test]
    fn tipo_original_preservado() {
        let k = TestKey::new("tipo", true);
        k.key().set_value(PROBE, &"1").unwrap(); // REG_SZ
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Dword(1));

        assert!(!applied(&t), "REG_SZ \"1\" no equivale a REG_DWORD 1");
        t.apply(&backup).unwrap();
        assert_eq!(k.key().get_raw_value(PROBE).unwrap().vtype, REG_DWORD);
        t.revert(&backup).unwrap();

        assert_eq!(k.key().get_raw_value(PROBE).unwrap().vtype, REG_SZ);
        assert_eq!(k.key().get_value::<String, _>(PROBE).unwrap(), "1");
    }

    #[test]
    fn revert_sin_apply_no_toca_nada() {
        let k = TestKey::new("sin_apply", true);
        k.key().set_value(PROBE, &7u32).unwrap();
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Dword(1));

        t.revert(&backup).unwrap();
        assert_eq!(k.key().get_value::<u32, _>(PROBE).unwrap(), 7);
    }

    #[test]
    fn ya_en_estado_deseado() {
        let k = TestKey::new("ya_deseado", true);
        k.key().set_value(PROBE, &1u32).unwrap();
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Dword(1));

        assert_eq!(t.apply(&backup).unwrap(), ApplyOutcome::AlreadyInDesiredState);
        assert!(backup.active_snapshot(&k.target(PROBE)).unwrap().is_none());
    }

    #[test]
    fn otro_tweak_no_puede_pisar_el_destino() {
        let k = TestKey::new("pisar", true);
        let backup = BackupEngine::open_in_memory().unwrap();
        let a = tweak(&k, DesiredValue::Dword(1));
        let mut b = tweak(&k, DesiredValue::Dword(2));
        b.meta.id = "test.registry.otro";

        a.apply(&backup).unwrap();
        assert!(matches!(b.apply(&backup), Err(TweakError::TargetOwnedBy(o)) if o == a.id()));
        assert!(matches!(b.revert(&backup), Err(TweakError::TargetOwnedBy(_))));
        assert_eq!(k.key().get_value::<u32, _>(PROBE).unwrap(), 1);
    }

    #[test]
    fn roundtrip_reg_sz() {
        let k = TestKey::new("sz", true);
        k.key().set_value(PROBE, &"antes").unwrap();
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::Sz("después"));

        t.apply(&backup).unwrap();
        assert_eq!(k.key().get_value::<String, _>(PROBE).unwrap(), "después");
        assert!(applied(&t));
        t.revert(&backup).unwrap();
        assert_eq!(k.key().get_value::<String, _>(PROBE).unwrap(), "antes");
    }

    /// Un equipo ya más agresivo que nuestro objetivo no se "empeora".
    #[test]
    fn limites_maximos_no_suben_valores() {
        let k = TestKey::new("maximo", true);
        k.key().set_value(PROBE, &"2000").unwrap();
        let backup = BackupEngine::open_in_memory().unwrap();
        let t = tweak(&k, DesiredValue::SzAtMost(5000));
        assert_eq!(t.apply(&backup).unwrap(), ApplyOutcome::AlreadyInDesiredState);
        assert_eq!(k.key().get_value::<String, _>(PROBE).unwrap(), "2000");

        k.key().set_value(PROBE, &"20000").unwrap();
        assert_eq!(t.apply(&backup).unwrap(), ApplyOutcome::Applied);
        assert_eq!(k.key().get_value::<String, _>(PROBE).unwrap(), "5000");
        t.revert(&backup).unwrap();
        assert_eq!(k.key().get_value::<String, _>(PROBE).unwrap(), "20000");
    }
}
