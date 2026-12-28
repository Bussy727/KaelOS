//! Destinos que KaelOS puede escribir: **lista cerrada**.
//!
//! `backups.db` vive en `%APPDATA%`, donde escribe cualquier programa sin privilegios, y la
//! app (elevada) restaura sus filas, algunas al arrancar. Sin esta lista, una fila falsa
//! escribiría donde quisiera en `HKLM`. El respaldo también la consulta: así no se aplica
//! nada que luego no se pudiera deshacer.
//!
//! Límite conocido: se comprueba el destino, no el valor guardado. Una fila falsa aún puede
//! cambiar un ajuste de esta lista (p. ej. el DNS), pero no ejecutar código ni salir de ella.

use crate::core::backup::{Hive, Target};
use crate::core::booster;
use crate::core::platform::parse_guid;
use crate::core::playbook::allowed;
use crate::core::tweaks::catalog::CATALOG_JSON;
use crate::core::tweaks::power;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Entry {
    targets: Vec<Declared>,
}

/// Destino tal como lo declara `data/tweaks_catalog.json`.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Declared {
    Registry { hive: Hive, path: String, value: String },
    Service { name: String },
    #[serde(other)]
    Other,
}

fn declared() -> &'static [Declared] {
    static ALL: OnceLock<Vec<Declared>> = OnceLock::new();
    ALL.get_or_init(|| {
        // Mismo JSON embebido que valida `catalog::entries()`.
        let entries: Vec<Entry> = serde_json::from_str(CATALOG_JSON).expect("data/tweaks_catalog.json no es válido");
        entries.into_iter().flat_map(|e| e.targets).collect()
    })
}

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const DESKTOP: &str = r"Control Panel\Desktop";
const OEM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation";
const GAMES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";
const SHELL: &str = r"Software\KaelOS\Shell";

/// Lo que no está en el catálogo ni en `allowed::REGISTRY`.
const EXTRA: [(Hive, &str, &str); 18] = [
    // Acciones del perfil: fondo, tema, datos OEM y nombre del equipo; y la galería.
    (Hive::HKCU, DESKTOP, "WallPaper"),
    (Hive::HKCU, DESKTOP, "WallpaperStyle"),
    (Hive::HKCU, DESKTOP, "TileWallpaper"),
    (Hive::HKCU, PERSONALIZE, "AppsUseLightTheme"),
    (Hive::HKCU, PERSONALIZE, "SystemUsesLightTheme"),
    (Hive::HKLM, OEM, "Manufacturer"),
    (Hive::HKLM, OEM, "Model"),
    (Hive::HKLM, OEM, "SupportHours"),
    (Hive::HKLM, OEM, "SupportPhone"),
    (Hive::HKLM, OEM, "SupportURL"),
    (Hive::HKLM, r"SYSTEM\CurrentControlSet\Control\ComputerName\ComputerName", "ComputerName"),
    (Hive::HKLM, r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters", "NV Hostname"),
    // Versiones anteriores: quien los aplicó tiene que poder deshacerlos.
    (Hive::HKLM, GAMES, "GPU Priority"),
    (Hive::HKLM, GAMES, "SFIO Priority"),
    (Hive::HKLM, GAMES, "Priority"),
    (Hive::HKCU, SHELL, "AltTab"),
    (Hive::HKCU, SHELL, "BlockWinKeyInGames"),
    (Hive::HKCU, r"Control Panel\Colors", "Background"),
];

/// Los tramos variables del catálogo y qué se admite en su lugar.
type Valid = fn(&str) -> bool;
const PLACEHOLDERS: [(&str, Valid); 3] = [
    ("{adaptador}", |s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())),
    ("{interfaz}", |s| parse_guid(s).is_some()),
    // `PCI\<dispositivo>\<instancia>`.
    ("{dispositivo}", |s| s.starts_with("pci\\") && s.split('\\').count() == 3),
];

fn path_matches(pattern: &str, path: &str) -> bool {
    let (pattern, path) = (pattern.to_ascii_lowercase(), path.to_ascii_lowercase());
    for (name, valid) in PLACEHOLDERS {
        if let Some((before, after)) = pattern.split_once(name) {
            return path.strip_prefix(before).and_then(|p| p.strip_suffix(after)).is_some_and(valid);
        }
    }
    pattern == path
}

fn registry(hive: Hive, path: &str, value: &str) -> bool {
    // La clave de pruebas de los tests, nunca en la app.
    if cfg!(test) && hive == Hive::HKCU && path.to_ascii_lowercase().starts_with(r"software\kaelostest\") {
        return true;
    }
    let same = |h: Hive, p: &str, v: &str| h == hive && v.eq_ignore_ascii_case(value) && path_matches(p, path);
    declared().iter().any(|d| matches!(d, Declared::Registry { hive, path, value } if same(*hive, path, value)))
        || allowed::registry(hive, path, value).is_some()
        || EXTRA.iter().any(|(h, p, v)| same(*h, p, v))
}

fn service(name: &str) -> bool {
    declared().iter().any(|d| matches!(d, Declared::Service { name: n } if n.eq_ignore_ascii_case(name)))
        || allowed::service(name).is_some()
        || booster::SERVICES.iter().any(|s| s.name.eq_ignore_ascii_case(name))
}

pub fn is_known(target: &Target) -> bool {
    match target {
        Target::Registry { hive, path, value } => registry(*hive, path, value),
        Target::Service { name } => service(name),
        Target::PowerSetting { id, .. } => [power::CORE_PARKING_MIN, power::CORE_PARKING_MIN_P].contains(id),
        // Al restaurar se puede borrar el plan `managed`: solo el nuestro o los que un perfil activa.
        Target::ActivePowerScheme { managed } => {
            [power::KAEL_PLAN_GUID, power::BALANCED, power::HIGH_PERFORMANCE].contains(managed)
        }
        Target::Dns { interface, .. } => parse_guid(interface).is_some(),
        // Solo hay una, y al restaurarla se registra la nuestra, no el XML guardado.
        Target::StartupTask => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::platform::PowerSettingId;
    use crate::core::tweaks::catalog::tests::factory;
    use crate::core::tweaks::catalog::HANDLERS;

    /// Si falla, un ajuste se negaría a aplicarse: declara su destino en el catálogo.
    #[test]
    fn todo_destino_de_los_ajustes_es_conocido() {
        let sys = factory("destinos_conocidos");
        for tweak in HANDLERS {
            for change in tweak.changes(sys.as_ref()).unwrap() {
                assert!(is_known(&change.target), "{}: {:?}", tweak.id(), change.target);
            }
        }
    }

    #[test]
    fn rechaza_destinos_ajenos() {
        let reg = |hive, path: &str, value: &str| Target::registry(hive, path, value);
        let guid = "{4d36e968-e325-11ce-bfc1-08002be10318}";
        let class = format!(r"SYSTEM\CurrentControlSet\Control\Class\{guid}");
        for target in [
            reg(Hive::HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", "x"),
            reg(Hive::HKLM, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\sethc.exe", "Debugger"),
            reg(Hive::HKLM, r"SYSTEM\CurrentControlSet\Services\DiagTrack", "ImagePath"),
            reg(Hive::HKCU, r"Software\Microsoft\Windows\CurrentVersion\Run", "Otro"),
            // Los tramos variables no dejan salir de su clave ni cambiar de valor.
            reg(Hive::HKLM, &format!(r"{class}\0000"), "UpperFilters"),
            reg(Hive::HKLM, &format!(r"{class}\0000\otra"), "EnableUlps"),
            reg(Hive::HKLM, r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\no-es-guid", "TCPNoDelay"),
            // La clave de pruebas de los tests solo vale en HKCU.
            reg(Hive::HKLM, r"Software\KaelOSTest\x", "V"),
            Target::Service { name: "vgc".into() },
            Target::Service { name: "WinDefend".into() },
            Target::PowerSetting { scheme: power::BALANCED, id: PowerSettingId { subgroup: 1, setting: 2 } },
            Target::ActivePowerScheme { managed: power::POWER_SAVER },
            Target::Dns { interface: r"{x}\..\otra".into(), ipv6: false },
        ] {
            assert!(!is_known(&target), "{target:?}");
        }
        assert!(is_known(&reg(Hive::HKLM, &format!(r"{class}\0000"), "EnableUlps")));
    }
}
