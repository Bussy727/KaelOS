//! Todo lo que un playbook puede nombrar, además de los tweaks del catálogo.
//! Son listas **cerradas**: un playbook elige entradas de estas tablas y nunca
//! aporta rutas de Registro, nombres de servicio ni paquetes propios.
//!
//! La lista de Registro va por **valor exacto**, no por clave: una clave inocente
//! puede contener valores que ejecutan programas (p. ej. `SCRNSAVE.EXE` en
//! `Control Panel\Desktop`). Aquí nunca entra arranque automático, `Image File
//! Execution Options`, definición de servicios ni directivas de seguridad, y
//! tampoco un valor que ya gestione un tweak (esquivaría su riesgo y su veredicto
//! anti-cheat). Los tests lo comprueban.

use crate::core::backup::Hive;
use crate::core::tweaks::change::DesiredValue;
use crate::core::tweaks::power::{BALANCED, HIGH_PERFORMANCE};
use serde::Deserialize;

/// Datos admitidos para un valor: siempre una enumeración.
#[derive(Debug, Clone, Copy)]
pub enum Accepts {
    Dword(&'static [u32]),
    Text(&'static [&'static str]),
}

#[derive(Debug)]
pub struct RegistrySetting {
    pub hive: Hive,
    pub path: &'static str,
    pub value: &'static str,
    pub label: &'static str,
    pub accepts: Accepts,
    pub min_build: Option<u32>,
}

impl RegistrySetting {
    pub fn dword(&self, n: u32) -> Option<DesiredValue> {
        match self.accepts {
            Accepts::Dword(list) => list.contains(&n).then_some(DesiredValue::Dword(n)),
            Accepts::Text(_) => None,
        }
    }

    /// Devuelve la cadena **de la tabla**, no la recibida.
    pub fn text(&self, s: &str) -> Option<DesiredValue> {
        match self.accepts {
            Accepts::Text(list) => list.iter().find(|a| **a == s).map(|a| DesiredValue::Sz(a)),
            Accepts::Dword(_) => None,
        }
    }
}

const fn user(path: &'static str, value: &'static str, label: &'static str, accepts: Accepts) -> RegistrySetting {
    RegistrySetting { hive: Hive::HKCU, path, value, label, accepts, min_build: None }
}

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const SWITCH: Accepts = Accepts::Dword(&[0, 1]);
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";

/// Menú contextual clásico: basta con que exista esta clave con su valor por defecto vacío.
/// Vive en `UsrClass.dat`.
pub const CLASSIC_MENU: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";

const fn machine(path: &'static str, value: &'static str, label: &'static str, accepts: Accepts) -> RegistrySetting {
    RegistrySetting { hive: Hive::HKLM, path, value, label, accepts, min_build: None }
}

const RESERVE_MANAGER: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\ReserveManager";
const OFF: Accepts = Accepts::Dword(&[0]);
const ON: Accepts = Accepts::Dword(&[1]);

pub static REGISTRY: [RegistrySetting; 15] = [
    // Solo impide que Windows cifre más adelante: no descifra nada y el cifrado hecho a mano sigue disponible.
    machine(r"SYSTEM\CurrentControlSet\Control\BitLocker", "PreventDeviceEncryption", "Sin cifrado automático del dispositivo", ON),
    machine(r"SOFTWARE\Policies\Microsoft\Windows\CloudContent", "DisableWindowsConsumerFeatures", "Sin apps patrocinadas", ON),
    // Almacenamiento reservado (~7 GB): se decide al instalar, así que solo vale en la imagen o antes de actualizar.
    machine(RESERVE_MANAGER, "ShippedWithReserves", "Sin almacenamiento reservado de Windows (~7 GB)", OFF),
    machine(RESERVE_MANAGER, "PassedPolicy", "Almacenamiento reservado: política de reserva", OFF),
    // Sin `TaskbarDa`: UCPD (driver de Windows) bloquea escribirlo (error 5).
    // El botón de Widgets lo quita la directiva `AllowNewsAndInterests` del ajuste de Copilot y widgets.
    user(CONTENT, "ContentDeliveryAllowed", "Contenido promocionado de Windows", OFF),
    user(CONTENT, "OemPreInstalledAppsEnabled", "Apps preinstaladas del fabricante", OFF),
    user(CONTENT, "PreInstalledAppsEnabled", "Apps preinstaladas de Windows", OFF),
    machine(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Communications", "ConfigureChatAutoInstall", "Windows no reinstala Teams", OFF),
    machine(r"SOFTWARE\Microsoft\PolicyManager\current\device\Start", "ConfigureStartPins", "Menú Inicio sin anclajes", Accepts::Text(&[r#"{"pinnedList":[]}"#])),
    user(ADVANCED, "Hidden", "Archivos ocultos (1 mostrar, 2 ocultar)", Accepts::Dword(&[1, 2])),
    user(ADVANCED, "ShowSecondsInSystemClock", "Segundos en el reloj de la barra de tareas", SWITCH),
    RegistrySetting {
        hive: Hive::HKCU,
        path: ADVANCED,
        value: "TaskbarAl",
        label: "Alineación de la barra de tareas (0 izquierda, 1 centro)",
        accepts: SWITCH,
        min_build: Some(22_000),
    },
    user(ADVANCED, "Start_TrackDocs", "Recordar documentos recientes en Inicio", SWITCH),
    user(ADVANCED, "Start_TrackProgs", "Recordar las apps más usadas en Inicio", SWITCH),
    RegistrySetting {
        hive: Hive::HKLM,
        path: r"SYSTEM\CurrentControlSet\Control\FileSystem",
        value: "LongPathsEnabled",
        label: "Rutas de archivo largas",
        accepts: SWITCH,
        min_build: Some(14_393),
    },
];

/// El Registro no distingue mayúsculas. No se normaliza nada más: una ruta con
/// barras de sobra o con `..` sencillamente no está en la lista.
pub fn registry(hive: Hive, path: &str, value: &str) -> Option<&'static RegistrySetting> {
    REGISTRY
        .iter()
        .find(|s| s.hive == hive && s.path.eq_ignore_ascii_case(path) && s.value.eq_ignore_ascii_case(value))
}

#[derive(Debug)]
pub struct ServiceChoice {
    pub name: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
}

/// Servicios no críticos **sin tweak propio**. DiagTrack, SysMain y el indexador
/// solo entran como acción `tweak`, con su riesgo y su confirmación.
pub static SERVICES: [ServiceChoice; 2] = [
    ServiceChoice { name: "Fax", label: "Fax", detail: "Deja de poder enviarse o recibirse fax." },
    ServiceChoice { name: "WMPNetworkSvc", label: "Uso compartido multimedia en red", detail: "Otros dispositivos dejan de ver tu biblioteca multimedia." },
];

pub fn service(name: &str) -> Option<&'static ServiceChoice> {
    SERVICES.iter().find(|s| s.name.eq_ignore_ascii_case(name))
}

#[derive(Debug)]
pub struct AppChoice {
    /// Nombre del paquete, sin versión ni editor.
    pub package: &'static str,
    pub label: &'static str,
}

const fn app(package: &'static str, label: &'static str) -> AppChoice {
    AppChoice { package, label }
}

/// Aplicaciones de serie que se pueden quitar sin afectar a Windows. Fuera
/// quedan la tienda, Seguridad de Windows, el resto de componentes de juegos y las
/// bibliotecas de las que dependen otros programas.
pub static APPS: [AppChoice; 27] = [
    app("Microsoft.549981C3F5F10", "Cortana"),
    app("Microsoft.Copilot", "Copilot"),
    app("Microsoft.XboxGamingOverlay", "Barra de juego de Xbox"),
    app("MicrosoftWindows.Client.WebExperience", "Widgets"),
    app("Microsoft.BingNews", "Noticias"),
    app("Microsoft.BingWeather", "El Tiempo"),
    app("Microsoft.GetHelp", "Obtener ayuda"),
    app("Microsoft.Getstarted", "Recomendaciones"),
    app("Microsoft.MicrosoftSolitaireCollection", "Solitario"),
    app("Microsoft.WindowsFeedbackHub", "Centro de opiniones"),
    app("Microsoft.WindowsMaps", "Mapas"),
    app("Microsoft.ZuneVideo", "Películas y TV"),
    app("Microsoft.People", "Contactos"),
    app("Microsoft.MicrosoftOfficeHub", "Acceso a la ofimática en línea"),
    app("Clipchamp.Clipchamp", "Editor de vídeo incluido"),
    app("Microsoft.Todos", "Tareas pendientes"),
    app("Microsoft.PowerAutomateDesktop", "Automatización de escritorio"),
    app("MSTeams", "Microsoft Teams"),
    app("MicrosoftTeams", "Chat de Teams (versión antigua)"),
    app("Microsoft.OutlookForWindows", "Outlook nuevo"),
    app("microsoft.windowscommunicationsapps", "Correo y Calendario"),
    app("Microsoft.MicrosoftStickyNotes", "Notas rápidas"),
    app("Microsoft.WindowsSoundRecorder", "Grabadora de sonidos"),
    app("Microsoft.WindowsCamera", "Cámara"),
    app("Microsoft.ZuneMusic", "Reproductor multimedia"),
    app("Microsoft.XboxApp", "Complemento de la consola Xbox"),
    app("Microsoft.OneDriveSync", "Sincronización de OneDrive"),
];

pub fn app_package(package: &str) -> Option<&'static AppChoice> {
    APPS.iter().find(|a| a.package == package)
}

/// Planes integrados de Windows que se pueden **activar** (nunca se modifican).
/// El plan propio de la app entra como acción `tweak`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanChoice {
    Balanced,
    HighPerformance,
}

impl PlanChoice {
    pub fn guid(self) -> u128 {
        match self {
            PlanChoice::Balanced => BALANCED,
            PlanChoice::HighPerformance => HIGH_PERFORMANCE,
        }
    }
}
