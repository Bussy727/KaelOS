//! Qué juegos hay instalados y cuáles están abiertos. Todo es de solo lectura:
//! manifiestos de Steam, Epic, Riot y Battle.net, y la lista de procesos con el
//! acceso mínimo (`platform/process.rs`). Los procesos anti-cheat ni se abren.

use crate::core::platform::{is_protected_service, SystemApi};
use crate::core::settings::CustomGame;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameSource {
    Steam,
    Epic,
    Riot,
    BattleNet,
    Custom,
}

/// Cómo reconocer el proceso de un juego (rutas en minúsculas, con `\`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Matcher {
    /// Cualquier ejecutable dentro de la carpeta que no sea un auxiliar.
    Folder(String),
    /// Solo ese ejecutable dentro de la carpeta.
    FolderExe(String, String),
    /// Exactamente esa ruta.
    Exe(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    /// Estable entre sesiones: `steam:730`, `custom:c:\...\juego.exe`.
    pub id: String,
    pub name: String,
    pub source: GameSource,
    pub matcher: Matcher,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub game_id: String,
    pub game_name: String,
    pub source: GameSource,
    pub pid: u32,
}

pub(crate) fn normalize(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Lanzadores, instaladores, informes de errores y piezas de anti-cheat que
/// viven en la carpeta del juego pero no son el juego.
fn is_helper(exe: &str) -> bool {
    // Arrancadores de BattlEye y Easy Anti-Cheat (`Juego_BE.exe`, `Juego_EAC_EOS.exe`).
    if exe.ends_with("_be.exe") || exe.contains("_eac") {
        return true;
    }
    [
        "crashhandler", "crashreport", "crashpad", "easyanticheat", "start_protected_game", "beservice", "battleye",
        "redist", "dxsetup", "setup", "unins", "installer", "launcher", "webhelper", "cefprocess", "touchup", "prereq",
    ]
    .iter()
    .any(|part| exe.contains(part))
}

impl Matcher {
    pub fn matches(&self, path: &str) -> bool {
        let path = normalize(path);
        let file = path.rsplit('\\').next().unwrap_or_default();
        let inside = |dir: &str| path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('\\'));
        match self {
            Matcher::Folder(dir) => inside(dir) && !is_helper(file),
            Matcher::FolderExe(dir, exe) => inside(dir) && file == exe,
            Matcher::Exe(full) => path == *full,
        }
    }
}

/// Una carpeta de juego no puede ser una raíz, Windows ni "Archivos de programa":
/// convertiría en "juego" medio sistema.
fn game_dir(dir: &str) -> Option<String> {
    let dir = normalize(dir);
    if dir.split('\\').filter(|p| !p.is_empty()).count() < 2 || dir.contains("\\..") {
        return None;
    }
    let broad = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "USERPROFILE", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .any(|v| normalize(&v) == dir);
    let windows = std::env::var("SystemRoot").is_ok_and(|w| dir.starts_with(&format!("{}\\", normalize(&w))));
    (!broad && !windows).then_some(dir)
}

fn folder_game(source: GameSource, id: String, name: &str, dir: &str) -> Option<Game> {
    Some(Game { id, name: name.to_string(), source, matcher: Matcher::Folder(game_dir(dir)?) })
}

// ───────────────────────────── Steam ─────────────────────────────

/// Pares `"clave" "valor"` de un fichero VDF/ACF.
fn vdf_pairs(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.lines().filter_map(|line| {
        let mut parts = line.split('"').skip(1).step_by(2);
        let (key, value) = (parts.next()?, parts.next()?);
        Some((key.to_ascii_lowercase(), value.replace(r"\\", r"\")))
    })
}

/// Herramientas que Steam instala como si fueran aplicaciones.
fn is_steam_tool(appid: &str, name: &str) -> bool {
    // Redistribuibles, Wallpaper Engine y SteamVR.
    if ["228980", "431960", "250820"].contains(&appid) {
        return true;
    }
    let name = name.to_ascii_lowercase();
    ["redistributable", "proton", "steam linux runtime", "dedicated server", " sdk", "soundtrack"]
        .iter()
        .any(|p| name.contains(p))
}

fn steam_manifest(text: &str, library: &Path) -> Option<Game> {
    let fields: HashMap<String, String> = vdf_pairs(text).collect();
    let (appid, name, folder) = (fields.get("appid")?, fields.get("name")?, fields.get("installdir")?);
    if is_steam_tool(appid, name) || folder.contains(['\\', '/']) || folder == ".." {
        return None;
    }
    let dir = library.join("steamapps").join("common").join(folder);
    folder_game(GameSource::Steam, format!("steam:{appid}"), name, &dir.display().to_string())
}

fn steam_games(root: &Path) -> Vec<Game> {
    let mut libraries = vec![root.to_path_buf()];
    if let Ok(text) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        libraries.extend(vdf_pairs(&text).filter(|(k, _)| k == "path").map(|(_, v)| PathBuf::from(v)));
    }
    let mut seen = HashSet::new();
    libraries.retain(|l| seen.insert(normalize(&l.display().to_string())));
    libraries
        .iter()
        .flat_map(|library| {
            std::fs::read_dir(library.join("steamapps"))
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok())
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                    name.starts_with("appmanifest_") && name.ends_with(".acf")
                })
                .filter_map(|e| steam_manifest(&std::fs::read_to_string(e.path()).ok()?, library))
                .collect::<Vec<_>>()
        })
        .collect()
}

// ───────────────────────────── Epic ──────────────────────────────

fn epic_manifest(bytes: &[u8]) -> Option<Game> {
    let json: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let text = |key: &str| json.get(key).and_then(|v| v.as_str());
    let is_game = json
        .get("AppCategories")
        .and_then(|v| v.as_array())
        .is_some_and(|c| c.iter().any(|v| v.as_str() == Some("games")));
    if !is_game {
        return None;
    }
    folder_game(GameSource::Epic, format!("epic:{}", text("AppName")?), text("DisplayName")?, text("InstallLocation")?)
}

fn epic_games(manifests: &Path) -> Vec<Game> {
    std::fs::read_dir(manifests)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("item")))
        .filter_map(|p| epic_manifest(&std::fs::read(p).ok()?))
        .collect()
}

// ───────────────────────────── Riot ──────────────────────────────

/// `(producto, nombre, ejecutable de la partida)`.
const RIOT: [(&str, &str, &str); 2] = [
    ("valorant.live", "VALORANT", "valorant-win64-shipping.exe"),
    ("league_of_legends.live", "League of Legends", "league of legends.exe"),
];

fn yaml_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let value = line.trim().strip_prefix(key)?.strip_prefix(':')?;
        Some(value.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty())
    })
}

fn riot_games(metadata: &Path) -> Vec<Game> {
    RIOT.iter()
        .filter_map(|(product, name, exe)| {
            let settings = metadata.join(product).join(format!("{product}.product_settings.yaml"));
            let dir = yaml_value(&std::fs::read_to_string(settings).ok()?, "product_install_full_path")?;
            Some(Game {
                id: format!("riot:{product}"),
                name: name.to_string(),
                source: GameSource::Riot,
                matcher: Matcher::FolderExe(game_dir(&dir)?, exe.to_string()),
            })
        })
        .collect()
}

// ─────────────────────────── Battle.net ──────────────────────────

fn battlenet_entry(name: &str, publisher: &str, location: &str) -> Option<Game> {
    if publisher != "Blizzard Entertainment" || name.eq_ignore_ascii_case("Battle.net") {
        return None;
    }
    folder_game(GameSource::BattleNet, format!("battlenet:{}", name.to_lowercase()), name, location)
}

fn battlenet_games() -> Vec<Game> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    [KEY_WOW64_64KEY, KEY_WOW64_32KEY]
        .into_iter()
        .filter_map(|view| {
            hklm.open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", KEY_READ | view).ok()
        })
        .flat_map(|uninstall| {
            uninstall
                .enum_keys()
                .filter_map(|k| {
                    let entry = uninstall.open_subkey_with_flags(k.ok()?, KEY_READ).ok()?;
                    let get = |n: &str| entry.get_value::<String, _>(n).ok();
                    battlenet_entry(&get("DisplayName")?, &get("Publisher")?, &get("InstallLocation")?)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

// ───────────────────────────── Biblioteca ────────────────────────

/// Juegos instalados según los lanzadores.
pub fn installed() -> Vec<Game> {
    let mut games = Vec::new();
    let steam = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(r"Software\Valve\Steam", KEY_READ)
        .and_then(|k| k.get_value::<String, _>("SteamPath"));
    if let Ok(root) = steam {
        games.extend(steam_games(Path::new(&root.replace('/', "\\"))));
    }
    if let Ok(data) = std::env::var("ProgramData") {
        let data = PathBuf::from(data);
        games.extend(epic_games(&data.join(r"Epic\EpicGamesLauncher\Data\Manifests")));
        games.extend(riot_games(&data.join(r"Riot Games\Metadata")));
    }
    games.extend(battlenet_games());
    dedupe(games)
}

fn dedupe(mut games: Vec<Game>) -> Vec<Game> {
    let mut seen = HashSet::new();
    games.retain(|g| seen.insert(g.id.clone()));
    games.sort_by_key(|g| g.name.to_lowercase());
    games
}

/// Valida un ejecutable añadido a mano.
pub fn custom_game(exe: &str) -> Result<CustomGame, String> {
    let path = Path::new(exe);
    let lower = normalize(exe);
    if !path.is_absolute() || !lower.ends_with(".exe") || !path.is_file() {
        return Err("elige un archivo .exe que exista".into());
    }
    let windows = std::env::var("SystemRoot").map(|w| normalize(&w)).unwrap_or_else(|_| r"c:\windows".into());
    if lower.starts_with(&format!("{windows}\\")) {
        return Err("los programas de Windows no se pueden añadir como juego".into());
    }
    if std::env::current_exe().is_ok_and(|own| normalize(&own.display().to_string()) == lower) {
        return Err("KaelOS no es un juego".into());
    }
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if is_protected_service(&name) {
        return Err("es un componente anti-cheat: no se vigila".into());
    }
    Ok(CustomGame { name, exe: exe.to_string() })
}

pub fn custom_id(exe: &str) -> String {
    format!("custom:{}", normalize(exe))
}

/// Instalados más los añadidos por el usuario.
pub fn library(installed: &[Game], custom: &[CustomGame]) -> Vec<Game> {
    let custom = custom.iter().map(|c| Game {
        id: custom_id(&c.exe),
        name: c.name.clone(),
        source: GameSource::Custom,
        matcher: Matcher::Exe(normalize(&c.exe)),
    });
    // Los añadidos a mano van primero: si coinciden con uno detectado, mandan.
    custom.chain(installed.iter().cloned()).collect()
}

/// Busca juegos abiertos. Recuerda la ruta de cada proceso para abrirlo una sola
/// vez en toda su vida.
#[derive(Default)]
pub struct Detector {
    paths: HashMap<(u32, String), Option<String>>,
}

impl Detector {
    pub fn running(&mut self, sys: &dyn SystemApi, games: &[Game], ignored: &[String]) -> std::io::Result<Vec<Running>> {
        let processes = sys.processes()?;
        let mut alive = HashMap::with_capacity(processes.len());
        let mut found = Vec::new();
        for process in processes {
            let stem = process.name.rsplit_once('.').map_or(process.name.as_str(), |(s, _)| s);
            if process.pid <= 4 || is_protected_service(stem) || stem.eq_ignore_ascii_case("vgtray") {
                continue;
            }
            let key = (process.pid, process.name.clone());
            let path = match self.paths.remove(&key) {
                Some(known) => known,
                None => sys.process_path(process.pid),
            };
            if let Some(path) = &path {
                let game = games.iter().find(|g| g.matcher.matches(path));
                if let Some(game) = game.filter(|g| !ignored.contains(&g.id)) {
                    found.push(Running {
                        game_id: game.id.clone(),
                        game_name: game.name.clone(),
                        source: game.source,
                        pid: process.pid,
                    });
                }
            }
            alive.insert(key, path);
        }
        // Lo que ya no está en la lista se olvida.
        self.paths = alive;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::platform::fake::FakeSystem;
    use crate::core::settings::tests::Scratch;

    #[test]
    fn steam_lee_bibliotecas_y_descarta_herramientas() {
        let dir = Scratch::new("steam");
        let second = dir.0.join("Otra Biblioteca");
        std::fs::create_dir_all(dir.0.join("steamapps")).unwrap();
        std::fs::create_dir_all(second.join("steamapps")).unwrap();
        let escaped = second.display().to_string().replace('\\', r"\\");
        std::fs::write(
            dir.0.join(r"steamapps\libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n \"0\"\n {{\n  \"path\"\t\t\"{escaped}\"\n }}\n}}"),
        )
        .unwrap();
        let acf = |id: &str, name: &str, folder: &str| {
            format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{folder}\"\n}}")
        };
        std::fs::write(second.join(r"steamapps\appmanifest_730.acf"), acf("730", "Counter-Strike 2", "CS2")).unwrap();
        std::fs::write(dir.0.join(r"steamapps\appmanifest_228980.acf"), acf("228980", "Steamworks", "SW")).unwrap();
        std::fs::write(dir.0.join(r"steamapps\appmanifest_9.acf"), acf("9", "Mal", r"..\\..")).unwrap();

        let games = steam_games(&dir.0);
        assert_eq!(games.len(), 1, "{games:?}");
        assert_eq!(games[0].id, "steam:730");
        let game = second.join(r"steamapps\common\CS2\game\cs2.exe").display().to_string();
        assert!(games[0].matcher.matches(&game));
    }

    #[test]
    fn los_auxiliares_y_las_carpetas_hermanas_no_cuentan() {
        let m = Matcher::Folder(r"d:\juegos\elden ring".into());
        assert!(m.matches(r"D:\Juegos\Elden Ring\Game\eldenring.exe"));
        for other in [
            r"D:\Juegos\Elden Ring\Game\start_protected_game.exe",
            r"D:\Juegos\Elden Ring\EasyAntiCheat\EasyAntiCheat_EOS_Setup.exe",
            r"D:\Juegos\Elden Ring\UnityCrashHandler64.exe",
            r"D:\Juegos\Elden Ring\RainbowSix_BE.exe",
            r"D:\Juegos\Elden Ring\FortniteClient-Win64-Shipping_EAC_EOS.exe",
            r"D:\Juegos\Elden Ring 2\game.exe",
        ] {
            assert!(!m.matches(other), "{other}");
        }
    }

    #[test]
    fn epic_riot_y_battlenet() {
        let epic = br#"{"AppName":"abc","DisplayName":"Juego","InstallLocation":"D:\\Epic\\Juego","AppCategories":["public","games"]}"#;
        assert_eq!(epic_manifest(epic).unwrap().id, "epic:abc");
        assert!(epic_manifest(br#"{"AppName":"ue","DisplayName":"Editor","InstallLocation":"D:\\Epic\\UE","AppCategories":["engines"]}"#).is_none());

        let dir = Scratch::new("riot");
        let product = dir.0.join("valorant.live");
        std::fs::create_dir_all(&product).unwrap();
        std::fs::write(
            product.join("valorant.live.product_settings.yaml"),
            "patching: {}\nproduct_install_full_path: \"C:/Riot Games/VALORANT/live\"\n",
        )
        .unwrap();
        let riot = riot_games(&dir.0);
        assert!(riot[0].matcher.matches(r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe"));
        assert!(!riot[0].matcher.matches(r"C:\Riot Games\VALORANT\live\VALORANT.exe"));

        assert!(battlenet_entry("Overwatch", "Blizzard Entertainment", r"C:\Games\Overwatch").is_some());
        assert!(battlenet_entry("Battle.net", "Blizzard Entertainment", r"C:\Games\Battle.net").is_none());
        assert!(battlenet_entry("Otro", "Nadie", r"C:\Games\Otro").is_none());
    }

    #[test]
    fn una_carpeta_demasiado_amplia_no_es_un_juego() {
        let program_files = std::env::var("ProgramFiles").unwrap();
        let system = format!(r"{}\System32", std::env::var("SystemRoot").unwrap());
        for dir in [r"C:\", "D:", program_files.as_str(), system.as_str()] {
            assert_eq!(game_dir(dir), None, "{dir}");
        }
    }

    #[test]
    fn ejecutables_anadidos_a_mano() {
        let dir = Scratch::new("custom");
        let exe = dir.0.join("MiJuego.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        assert_eq!(custom_game(&exe.display().to_string()).unwrap().name, "MiJuego");
        let anticheat = dir.0.join("EasyAntiCheat.exe");
        std::fs::write(&anticheat, b"MZ").unwrap();
        let windows = format!(r"{}\explorer.exe", std::env::var("SystemRoot").unwrap());
        for bad in [anticheat.display().to_string(), windows, "relativo.exe".into(), r"C:\no\existe.exe".into()] {
            assert!(custom_game(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn detecta_lo_abierto_y_respeta_los_ignorados() {
        let sys = FakeSystem::new("detector");
        sys.mem().processes.extend([
            (100, ("juego.exe".into(), r"D:\Juegos\Uno\juego.exe".into(), 0x20)),
            (200, ("vgc.exe".into(), r"D:\Juegos\Uno\vgc.exe".into(), 0x20)),
            (300, ("notepad.exe".into(), r"C:\Windows\notepad.exe".into(), 0x20)),
        ]);
        let games = vec![folder_game(GameSource::Steam, "steam:1".into(), "Uno", r"D:\Juegos\Uno").unwrap()];
        let mut detector = Detector::default();
        let found = detector.running(&sys, &games, &[]).unwrap();
        assert_eq!(found.iter().map(|r| r.pid).collect::<Vec<_>>(), [100]);
        assert!(detector.running(&sys, &games, &["steam:1".into()]).unwrap().is_empty());
        sys.mem().processes.remove(&100);
        assert!(detector.running(&sys, &games, &[]).unwrap().is_empty());
    }

    /// Lectura real del equipo (nada se escribe).
    #[test]
    fn biblioteca_real_sin_carpetas_peligrosas() {
        for g in installed() {
            println!("{:?} {} → {:?}", g.source, g.name, g.matcher);
        }
    }
}
