//! `settings.json` en `%APPDATA%\KaelOS`. Preferencias de la app, no
//! ajustes de Windows: no pasan por `backups.db`. Un fichero ilegible se aparta
//! (no se borra) y se arranca con los valores por defecto.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Al arrancar con Windows no se abre la ventana.
    pub start_minimized: bool,
    /// Un valor desconocido se lee como el tema de serie: nunca aparta el fichero.
    #[serde(deserialize_with = "theme_or_default")]
    pub theme: Theme,
    /// Modo Rendimiento: sin animaciones en la interfaz.
    pub reduce_motion: bool,
    /// Animación «KAELOS» al iniciar sesión. Apagada de serie.
    pub logon_animation: bool,
    pub booster: BoosterSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_minimized: true,
            theme: Theme::default(),
            reduce_motion: false,
            logon_animation: false,
            booster: BoosterSettings::default(),
        }
    }
}

/// Tema de la interfaz. Lista cerrada: el valor acaba en un script de la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    #[serde(rename = "tactical")]
    Tactical,
    #[serde(rename = "violet")]
    Violet,
    #[serde(rename = "crimson")]
    Crimson,
    #[serde(rename = "arctic")]
    Arctic,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Tactical => "tactical",
            Theme::Violet => "violet",
            Theme::Crimson => "crimson",
            Theme::Arctic => "arctic",
        }
    }
}

fn theme_or_default<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Theme, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(Theme::deserialize(value).unwrap_or_default())
}

/// Todo lo que puede cambiar el sistema viene apagado: lo activa el usuario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BoosterSettings {
    pub enabled: bool,
    /// Aplica los ajustes marcados `booster` del catálogo mientras hay un juego abierto.
    pub session_tweaks: bool,
    pub raise_priority: bool,
    pub purge_standby: bool,
    /// Nombres de servicio de la lista cerrada de `booster::SERVICES`.
    pub paused_services: Vec<String>,
    pub custom_games: Vec<CustomGame>,
    /// Ids de juegos detectados que el usuario ha desmarcado.
    pub ignored_games: Vec<String>,
}

impl Default for BoosterSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            session_tweaks: true,
            raise_priority: false,
            purge_standby: false,
            paused_services: Vec::new(),
            custom_games: Vec::new(),
            ignored_games: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomGame {
    pub name: String,
    /// Ruta completa del ejecutable, elegida con el diálogo nativo.
    pub exe: String,
}

pub struct SettingsStore {
    path: Option<PathBuf>,
    current: std::sync::Mutex<Settings>,
}

impl SettingsStore {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE_NAME);
        let current = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                let _ = std::fs::rename(&path, dir.join("settings.corrupt.json"));
                Settings::default()
            }),
            Err(_) => Settings::default(),
        };
        Self { path: Some(path), current: current.into() }
    }

    /// Sin carpeta de datos: valores por defecto que no se guardan.
    pub fn in_memory() -> Self {
        Self { path: None, current: Settings::default().into() }
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Cambia y guarda. Si no se puede guardar, tampoco cambia en memoria.
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> io::Result<Settings> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = current.clone();
        change(&mut next);
        if let Some(path) = &self.path {
            write_atomic(path, &serde_json::to_vec_pretty(&next)?)?;
        }
        *current = next.clone();
        Ok(next)
    }
}

/// Escribe en un temporal y renombra: nunca queda un fichero a medias.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("tmp");
    let mut file = std::fs::File::create(&temp)?;
    io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temp, path)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Carpeta temporal propia, borrada al terminar.
    pub(crate) struct Scratch(pub PathBuf);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("KaelOSTest-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn por_defecto_nada_cambia_el_sistema() {
        let b = Settings::default().booster;
        assert!(!b.enabled && !b.raise_priority && !b.purge_standby && b.paused_services.is_empty());
    }

    #[test]
    fn guarda_y_vuelve_a_leer() {
        let dir = Scratch::new("settings");
        SettingsStore::load(&dir.0).update(|s| s.booster.enabled = true).unwrap();
        assert!(SettingsStore::load(&dir.0).get().booster.enabled);
    }

    #[test]
    fn un_fichero_roto_se_aparta_sin_borrarlo() {
        let dir = Scratch::new("settings_roto");
        std::fs::write(dir.0.join(FILE_NAME), b"{ esto no es json").unwrap();
        assert_eq!(SettingsStore::load(&dir.0).get(), Settings::default());
        assert!(dir.0.join("settings.corrupt.json").exists());
    }

    #[test]
    fn campos_que_faltan_toman_el_valor_por_defecto() {
        let dir = Scratch::new("settings_parcial");
        std::fs::write(dir.0.join(FILE_NAME), br#"{"reduceMotion":true}"#).unwrap();
        let s = SettingsStore::load(&dir.0).get();
        assert!(s.reduce_motion && s.start_minimized && !s.booster.enabled);
    }

    #[test]
    fn modo_rendimiento_se_guarda() {
        let dir = Scratch::new("settings_movimiento");
        SettingsStore::load(&dir.0).update(|s| s.reduce_motion = true).unwrap();
        assert!(SettingsStore::load(&dir.0).get().reduce_motion);
    }

    #[test]
    fn tema_guardado_y_tema_desconocido() {
        let dir = Scratch::new("settings_tema");
        SettingsStore::load(&dir.0).update(|s| s.theme = Theme::Crimson).unwrap();
        assert_eq!(SettingsStore::load(&dir.0).get().theme, Theme::Crimson);

        // Ni un tema que no existe ni un ajuste retirado (`closeToTray`) apartan el fichero o pierden el resto.
        std::fs::write(dir.0.join(FILE_NAME), br#"{"theme":"<script>","closeToTray":true,"startMinimized":false}"#).unwrap();
        let s = SettingsStore::load(&dir.0).get();
        assert_eq!(s.theme, Theme::Tactical);
        assert!(!s.start_minimized);
        assert!(!dir.0.join("settings.corrupt.json").exists());
    }
}
