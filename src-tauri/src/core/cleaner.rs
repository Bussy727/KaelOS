//! Limpiador seguro. Borrar archivos **no se puede revertir**, así que la
//! seguridad está en qué se permite tocar:
//!
//! - Lista cerrada de carpetas conocidas: el frontend solo envía ids.
//! - Nunca se sigue un punto de reanálisis (junction o enlace simbólico).
//! - Cada borrado se hace sobre un *handle* cuya ruta final se comprueba que
//!   sigue dentro de la carpeta autorizada. La app corre elevada y estas
//!   carpetas las puede modificar cualquier programa: borrar por ruta tras
//!   comprobarla dejaría una ventana para redirigir el borrado.
//! - En temporales y registros solo cae lo antiguo; lo que está en uso se omite.

use crate::core::platform::{memory, process};
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::c_void;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfo, GetFinalPathNameByHandleW, SetFileInformationByHandle, DELETE, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_NAME_NORMALIZED,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows::Win32::UI::Shell::{
    SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHQUERYRBINFO,
};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MONTH: Duration = Duration::from_secs(30 * 24 * 60 * 60);
pub const RECYCLE_BIN: &str = "system.recycle_bin";

/// Carpetas base del equipo. Los tests las apuntan a un directorio temporal.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    pub local: Option<PathBuf>,
    pub local_low: Option<PathBuf>,
    pub roaming: Option<PathBuf>,
    pub windows: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
    pub steam: Option<PathBuf>,
}

impl Roots {
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let steam = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey(r"Software\Valve\Steam")
            .and_then(|k| k.get_value::<String, _>("SteamPath"))
            .ok()
            .map(|p| PathBuf::from(p.replace('/', r"\")))
            .filter(|p| p.is_absolute());
        Self {
            local: var("LOCALAPPDATA"),
            local_low: var("USERPROFILE").map(|p| p.join(r"AppData\LocalLow")),
            roaming: var("APPDATA"),
            windows: var("SystemRoot"),
            program_data: var("ProgramData"),
            steam,
        }
    }
}

/// Carpeta autorizada: `base` (puede estar redirigida por el usuario) más una
/// parte fija que no admite puntos de reanálisis.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Folder {
    base: PathBuf,
    relative: PathBuf,
}

impl Folder {
    fn path(&self) -> PathBuf {
        self.base.join(&self.relative)
    }
}

fn folders(base: &Option<PathBuf>, relatives: &[&str]) -> Vec<Folder> {
    base.iter()
        .flat_map(|b| relatives.iter().map(move |r| Folder { base: b.clone(), relative: PathBuf::from(r) }))
        .collect()
}

/// `User Data\<perfil>\<caché>` de un navegador basado en Chromium.
fn chromium(roots: &Roots, user_data: &str) -> Vec<Folder> {
    let Some(local) = &roots.local else { return Vec::new() };
    let Ok(entries) = fs::read_dir(local.join(user_data)) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "Default" || name.starts_with("Profile ") {
            for cache in ["Cache", "Code Cache", "GPUCache"] {
                out.push(Folder { base: local.clone(), relative: [user_data, name.as_str(), cache].iter().collect() });
            }
        }
    }
    out
}

fn firefox(roots: &Roots) -> Vec<Folder> {
    const PROFILES: &str = r"Mozilla\Firefox\Profiles";
    let Some(local) = &roots.local else { return Vec::new() };
    let Ok(entries) = fs::read_dir(local.join(PROFILES)) else { return Vec::new() };
    entries
        .flatten()
        .map(|e| Folder { base: local.clone(), relative: Path::new(PROFILES).join(e.file_name()).join("cache2") })
        .collect()
}

/// `EpicGamesLauncher\Saved\webcache*`: el sufijo cambia con la versión del lanzador.
fn epic(roots: &Roots) -> Vec<Folder> {
    const SAVED: &str = r"EpicGamesLauncher\Saved";
    let Some(local) = &roots.local else { return Vec::new() };
    let Ok(entries) = fs::read_dir(local.join(SAVED)) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("webcache"))
        .map(|e| Folder { base: local.clone(), relative: Path::new(SAVED).join(e.file_name()) })
        .collect()
}

#[derive(Clone, Copy)]
struct Spec {
    id: &'static str,
    group: &'static str,
    name: &'static str,
    description: &'static str,
    warning: Option<&'static str>,
    default_on: bool,
    admin: bool,
    min_age: Duration,
    /// Si alguno está abierto no se limpia (se corrompería su caché).
    processes: &'static [&'static str],
    folders: fn(&Roots) -> Vec<Folder>,
}

const BASE: Spec = Spec {
    id: "",
    group: "",
    name: "",
    description: "",
    warning: None,
    default_on: true,
    admin: false,
    min_age: Duration::ZERO,
    processes: &[],
    folders: |_| Vec::new(),
};

const SHADER_WARNING: Option<&str> = Some("El primer arranque de cada juego puede tener tirones mientras se recompila.");
const BROWSER_NOTE: &str = "Solo la caché: no toca historial, cookies ni contraseñas.";

const SPECS: &[Spec] = &[
    Spec {
        id: "temp.user",
        group: "Temporales",
        name: "Temporales del usuario",
        description: "Archivos de %LOCALAPPDATA%\\Temp con más de 24 horas.",
        min_age: DAY,
        folders: |r| folders(&r.local, &["Temp"]),
        ..BASE
    },
    Spec {
        id: "temp.windows",
        group: "Temporales",
        name: "Temporales de Windows",
        description: "Archivos de C:\\Windows\\Temp con más de 24 horas.",
        admin: true,
        min_age: DAY,
        folders: |r| folders(&r.windows, &["Temp"]),
        ..BASE
    },
    Spec {
        id: "shaders.directx",
        group: "Cachés de shaders",
        name: "Caché de shaders de DirectX",
        description: "Windows la vuelve a generar cuando hace falta.",
        warning: SHADER_WARNING,
        folders: |r| folders(&r.local, &["D3DSCache"]),
        ..BASE
    },
    Spec {
        id: "shaders.nvidia",
        group: "Cachés de shaders",
        name: "Caché de shaders de NVIDIA",
        description: "DXCache y GLCache del controlador.",
        warning: SHADER_WARNING,
        folders: |r| {
            let mut out = folders(&r.local, &[r"NVIDIA\DXCache", r"NVIDIA\GLCache"]);
            out.extend(folders(&r.local_low, &[r"NVIDIA\PerDriverVersion\DXCache"]));
            out
        },
        ..BASE
    },
    Spec {
        id: "shaders.amd",
        group: "Cachés de shaders",
        name: "Caché de shaders de AMD",
        description: "Cachés DirectX, OpenGL y Vulkan del controlador.",
        warning: SHADER_WARNING,
        folders: |r| {
            let mut out = folders(&r.local, &[r"AMD\DxCache", r"AMD\DxcCache", r"AMD\GLCache", r"AMD\VkCache"]);
            out.extend(folders(&r.local_low, &[r"AMD\DxCache", r"AMD\DxcCache"]));
            out
        },
        ..BASE
    },
    Spec {
        id: "shaders.nvidia_system",
        group: "Cachés de shaders",
        name: "Caché de shaders de NVIDIA (sistema)",
        description: "NV_Cache de %ProgramData%\\NVIDIA Corporation, compartida por todos los usuarios.",
        warning: SHADER_WARNING,
        admin: true,
        folders: |r| folders(&r.program_data, &[r"NVIDIA Corporation\NV_Cache"]),
        ..BASE
    },
    Spec {
        id: "app.steam",
        group: "Aplicaciones",
        name: "Caché web de Steam",
        description: "Páginas e imágenes de la tienda. No toca juegos ni partidas.",
        processes: &["steam.exe"],
        folders: |r| {
            let mut out = folders(&r.local, &[r"Steam\htmlcache"]);
            out.extend(folders(&r.steam, &[r"appcache\httpcache"]));
            out
        },
        ..BASE
    },
    Spec {
        id: "app.discord",
        group: "Aplicaciones",
        name: "Caché de Discord",
        description: "Imágenes y código en caché. No cierra la sesión.",
        processes: &["discord.exe"],
        folders: |r| folders(&r.roaming, &[r"discord\Cache", r"discord\Code Cache", r"discord\GPUCache"]),
        ..BASE
    },
    Spec {
        id: "app.spotify",
        group: "Aplicaciones",
        name: "Caché de Spotify",
        description: "Música en caché (Data y Storage). No cierra la sesión.",
        warning: Some("Borra también las canciones descargadas para escuchar sin conexión."),
        default_on: false,
        processes: &["spotify.exe"],
        folders: |r| folders(&r.local, &[r"Spotify\Data", r"Spotify\Storage"]),
        ..BASE
    },
    Spec {
        id: "app.epic",
        group: "Aplicaciones",
        name: "Caché web de Epic Games",
        description: "Páginas e imágenes de la tienda. No toca juegos ni la sesión.",
        processes: &["epicgameslauncher.exe"],
        folders: epic,
        ..BASE
    },
    Spec {
        id: "app.riot",
        group: "Aplicaciones",
        name: "Caché web de Riot Client",
        description: "Solo HttpCache del cliente. Nunca toca Vanguard, los juegos ni la sesión.",
        processes: &["riotclientservices.exe", "riotclientux.exe", "riotclientuxrender.exe"],
        folders: |r| folders(&r.local, &[r"Riot Games\Riot Client\HttpCache"]),
        ..BASE
    },
    Spec {
        id: "browser.chrome",
        group: "Navegadores",
        name: "Caché de Google Chrome",
        description: BROWSER_NOTE,
        processes: &["chrome.exe"],
        folders: |r| chromium(r, r"Google\Chrome\User Data"),
        ..BASE
    },
    Spec {
        id: "browser.edge",
        group: "Navegadores",
        name: "Caché de Microsoft Edge",
        description: BROWSER_NOTE,
        processes: &["msedge.exe"],
        folders: |r| chromium(r, r"Microsoft\Edge\User Data"),
        ..BASE
    },
    Spec {
        id: "browser.brave",
        group: "Navegadores",
        name: "Caché de Brave",
        description: BROWSER_NOTE,
        processes: &["brave.exe"],
        folders: |r| chromium(r, r"BraveSoftware\Brave-Browser\User Data"),
        ..BASE
    },
    Spec {
        id: "browser.vivaldi",
        group: "Navegadores",
        name: "Caché de Vivaldi",
        description: BROWSER_NOTE,
        processes: &["vivaldi.exe"],
        folders: |r| chromium(r, r"Vivaldi\User Data"),
        ..BASE
    },
    Spec {
        id: "browser.firefox",
        group: "Navegadores",
        name: "Caché de Firefox",
        description: BROWSER_NOTE,
        processes: &["firefox.exe"],
        folders: firefox,
        ..BASE
    },
    Spec {
        id: "system.prefetch",
        group: "Temporales",
        name: "Prefetch antiguo",
        description: "Archivos de C:\\Windows\\Prefetch de programas que no se abren desde hace más de 30 días.",
        warning: Some("Windows lo vuelve a crear; el primer arranque de esos programas será algo más lento."),
        default_on: false,
        admin: true,
        min_age: MONTH,
        folders: |r| folders(&r.windows, &["Prefetch"]),
        ..BASE
    },
    Spec {
        id: "logs.crash_dumps",
        group: "Registros",
        name: "Volcados de fallos de aplicaciones",
        description: "Archivos de %LOCALAPPDATA%\\CrashDumps con más de 7 días.",
        warning: Some("Bórralos solo si no estás investigando un fallo."),
        default_on: false,
        min_age: WEEK,
        folders: |r| folders(&r.local, &["CrashDumps"]),
        ..BASE
    },
    Spec {
        id: "logs.windows",
        group: "Registros",
        name: "Registros e informes de errores de Windows",
        description: "Registros CBS e informes WER con más de 7 días.",
        warning: Some("Útiles para diagnosticar actualizaciones fallidas."),
        default_on: false,
        admin: true,
        min_age: WEEK,
        folders: |r| {
            let mut out = folders(&r.windows, &[r"Logs\CBS"]);
            out.extend(folders(&r.program_data, &[r"Microsoft\Windows\WER\ReportArchive", r"Microsoft\Windows\WER\ReportQueue"]));
            out
        },
        ..BASE
    },
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryView {
    pub id: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub warning: Option<&'static str>,
    pub default_selected: bool,
    pub bytes: u64,
    pub files: u64,
    pub blocked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanItem {
    pub id: &'static str,
    pub name: &'static str,
    pub deleted_bytes: u64,
    pub deleted_files: u64,
    /// En uso, sin permiso o rechazados por seguridad.
    pub skipped_files: u64,
    pub error: Option<String>,
}

impl CleanItem {
    fn new(id: &'static str, name: &'static str) -> Self {
        Self { id, name, deleted_bytes: 0, deleted_files: 0, skipped_files: 0, error: None }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanReport {
    pub items: Vec<CleanItem>,
    pub deleted_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReport {
    pub standby_before: u64,
    pub standby_after: u64,
}

pub fn purge_memory() -> Result<MemoryReport, String> {
    let (standby_before, standby_after) = memory::purge_standby_list().map_err(|e| e.to_string())?;
    Ok(MemoryReport { standby_before, standby_after })
}

/// Nombres (en minúsculas) de los procesos abiertos; `None` si no se pueden leer.
pub fn running_processes() -> Option<HashSet<String>> {
    let names: HashSet<String> =
        process::snapshot().ok()?.into_iter().map(|p| p.name.to_ascii_lowercase()).collect();
    (!names.is_empty()).then_some(names)
}

fn blocked(spec: &Spec, elevated: bool, running: Option<&HashSet<String>>) -> Option<String> {
    if spec.admin && !elevated {
        return Some("Requiere ejecutar la app como administrador.".into());
    }
    if spec.processes.is_empty() {
        return None;
    }
    // Ante la duda no se borra.
    let Some(running) = running else {
        return Some("No se pudo comprobar si el programa está abierto.".into());
    };
    spec.processes
        .iter()
        .find(|p| running.contains(**p))
        .map(|p| format!("Cierra {p} para poder limpiarla."))
}

fn is_reparse(meta: &Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

/// La carpeta existe y ni ella ni nada entre ella y `base` está redirigido.
fn is_plain_directory(folder: &Folder) -> bool {
    let mut current = folder.base.clone();
    for part in folder.relative.components() {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(m) if m.is_dir() && !is_reparse(&m) => {}
            _ => return false,
        }
    }
    true
}

/// Antigüedad según la fecha **más reciente** de creación o escritura: un
/// instalador recién extraído puede traer fechas de escritura de hace años.
fn is_old_enough(meta: &Metadata, min_age: Duration, now: SystemTime) -> bool {
    if min_age.is_zero() {
        return true;
    }
    let newest = [meta.modified().ok(), meta.created().ok()].into_iter().flatten().max();
    newest.and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age >= min_age)
}

struct Found {
    path: PathBuf,
    bytes: u64,
    is_dir: bool,
}

/// Archivos y subcarpetas elegibles, cada carpeta **después** de su contenido.
fn walk(root: &Path, min_age: Duration, now: SystemTime) -> Vec<Found> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            // En Windows `DirEntry::metadata` no sigue enlaces.
            let Ok(meta) = entry.metadata() else { continue };
            if is_reparse(&meta) {
                continue;
            }
            let eligible = is_old_enough(&meta, min_age, now);
            if meta.is_dir() {
                if eligible {
                    found.push(Found { path: entry.path(), bytes: 0, is_dir: true });
                }
                pending.push(entry.path());
            } else if eligible {
                found.push(Found { path: entry.path(), bytes: meta.len(), is_dir: false });
            }
        }
    }
    // Las rutas más profundas primero.
    found.sort_by_key(|f| std::cmp::Reverse(f.path.components().count()));
    found
}

fn open_entry(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
}

/// Ruta real del objeto abierto, en minúsculas.
fn final_path(file: &File) -> io::Result<String> {
    let mut buffer = vec![0u16; 32 * 1024];
    // SAFETY: `file` está abierto y `buffer` va con su tamaño.
    let len = unsafe { GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut buffer, FILE_NAME_NORMALIZED) };
    if len == 0 || len as usize >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16_lossy(&buffer[..len as usize]).to_lowercase())
}

#[cfg(test)]
fn check_delete_allowed(real_path: &str) {
    assert!(real_path.contains(r"\kaelostest-"), "un test intentó borrar fuera de su carpeta: {real_path}");
}

/// Borra `path` solo si el objeto realmente abierto sigue dentro de `root_real`.
fn delete_inside(root_real: &str, path: &Path) -> io::Result<()> {
    let file = open_entry(path, DELETE.0 | FILE_READ_ATTRIBUTES.0)?;
    let real = final_path(&file)?;
    let inside = real.strip_prefix(root_real).is_some_and(|rest| rest.starts_with('\\'));
    if !inside || is_reparse(&file.metadata()?) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "la ruta ya no está dentro de la carpeta autorizada"));
    }
    #[cfg(test)]
    check_delete_allowed(&real);
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: `file` está abierto; `info` y su tamaño van juntos y viven durante la llamada.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            &info as *const _ as *const c_void,
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(io::Error::other)
}

/// `(bytes, archivos)` de la Papelera de todas las unidades.
fn recycle_bin_size() -> Option<(u64, u64)> {
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: `info` lleva su `cbSize`; la ruta nula son todas las unidades.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.ok()?;
    let (size, items) = (info.i64Size, info.i64NumItems);
    Some((size.max(0) as u64, items.max(0) as u64))
}

fn empty_recycle_bin() -> CleanItem {
    if cfg!(test) {
        panic!("un test intentó vaciar la Papelera real");
    }
    let mut item = CleanItem::new(RECYCLE_BIN, "Papelera de reciclaje");
    match recycle_bin_size() {
        None => item.error = Some("No se pudo consultar la Papelera.".into()),
        Some((_, 0)) => {}
        Some((bytes, files)) => {
            let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
            // SAFETY: sin ventana, y la ruta nula son todas las unidades.
            match unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), flags) } {
                Ok(()) => (item.deleted_bytes, item.deleted_files) = (bytes, files),
                Err(e) => item.error = Some(e.message()),
            }
        }
    }
    item
}

fn recycle_bin_view() -> Option<CategoryView> {
    let (bytes, files) = recycle_bin_size()?;
    Some(CategoryView {
        id: RECYCLE_BIN,
        group: "Papelera",
        name: "Papelera de reciclaje",
        description: "Elimina definitivamente lo que tienes en la Papelera de todas las unidades.",
        warning: Some("Son archivos tuyos: después no se pueden recuperar."),
        default_selected: false,
        bytes,
        files,
        blocked_reason: None,
    })
}

fn scan_folders(roots: &Roots, elevated: bool, running: Option<&HashSet<String>>) -> Vec<CategoryView> {
    let now = SystemTime::now();
    let mut out = Vec::new();
    for spec in SPECS {
        let present: Vec<Folder> = (spec.folders)(roots).into_iter().filter(is_plain_directory).collect();
        if present.is_empty() {
            continue; // programa o controlador que este equipo no tiene
        }
        let (mut bytes, mut files) = (0u64, 0u64);
        for folder in &present {
            for found in walk(&folder.path(), spec.min_age, now).iter().filter(|f| !f.is_dir) {
                bytes += found.bytes;
                files += 1;
            }
        }
        out.push(CategoryView {
            id: spec.id,
            group: spec.group,
            name: spec.name,
            description: spec.description,
            warning: spec.warning,
            default_selected: spec.default_on,
            bytes,
            files,
            blocked_reason: blocked(spec, elevated, running),
        });
    }
    out
}

/// Cuánto se puede recuperar. Solo lectura. Sin elevar, las carpetas del
/// sistema pueden aparecer incompletas (y quedan bloqueadas).
pub fn scan(elevated: bool) -> Vec<CategoryView> {
    let mut out = scan_folders(&Roots::from_env(), elevated, running_processes().as_ref());
    out.extend(recycle_bin_view());
    out
}

fn clean_spec(spec: &Spec, roots: &Roots, elevated: bool, running: Option<&HashSet<String>>) -> CleanItem {
    let mut item = CleanItem::new(spec.id, spec.name);
    // Se vuelve a comprobar: el programa puede haberse abierto tras el escaneo.
    if let Some(reason) = blocked(spec, elevated, running) {
        item.error = Some(reason);
        return item;
    }
    let now = SystemTime::now();
    for folder in (spec.folders)(roots).into_iter().filter(is_plain_directory) {
        let root = folder.path();
        let root_real = match open_entry(&root, FILE_READ_ATTRIBUTES.0).and_then(|f| final_path(&f)) {
            Ok(p) => p.trim_end_matches('\\').to_string(),
            Err(e) => {
                item.error = Some(format!("{}: {e}", root.display()));
                continue;
            }
        };
        for found in walk(&root, spec.min_age, now) {
            match delete_inside(&root_real, &found.path) {
                Ok(()) if !found.is_dir => {
                    item.deleted_bytes += found.bytes;
                    item.deleted_files += 1;
                }
                // Una carpeta que no quedó vacía simplemente se conserva.
                Ok(()) => {}
                Err(_) if found.is_dir => {}
                Err(_) => item.skipped_files += 1,
            }
        }
    }
    item
}

/// Rechaza ids desconocidos **antes** de borrar nada.
fn resolve(ids: &[String]) -> Result<(Vec<&'static Spec>, bool), String> {
    let mut specs: Vec<&'static Spec> = Vec::new();
    let mut recycle = false;
    for id in ids {
        if id == RECYCLE_BIN {
            recycle = true;
        } else if let Some(spec) = SPECS.iter().find(|s| s.id == id) {
            if !specs.iter().any(|s| s.id == spec.id) {
                specs.push(spec);
            }
        } else {
            return Err(format!("categoría de limpieza desconocida: {id}"));
        }
    }
    Ok((specs, recycle))
}

/// Limpia las categorías elegidas. `progress(hechas, total, nombre)`.
pub fn clean(ids: &[String], elevated: bool, mut progress: impl FnMut(usize, usize, &str)) -> Result<CleanReport, String> {
    let (specs, recycle) = resolve(ids)?;
    let total = specs.len() + usize::from(recycle);
    let roots = Roots::from_env();
    let mut items = Vec::new();
    for spec in specs {
        progress(items.len(), total, spec.name);
        items.push(clean_spec(spec, &roots, elevated, running_processes().as_ref()));
    }
    if recycle {
        progress(items.len(), total, "Papelera de reciclaje");
        items.push(empty_recycle_bin());
    }
    let deleted_bytes = items.iter().map(|i| i.deleted_bytes).sum();
    Ok(CleanReport { items, deleted_bytes })
}

// ───────────────────────────── Tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Árbol temporal propio, borrado al terminar.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("KaelOSTest-{name}-{nanos}"));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn file(&self, relative: &str, bytes: usize) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![0u8; bytes]).unwrap();
            path
        }
        fn roots(&self) -> Roots {
            Roots {
                local: Some(self.0.join("local")),
                local_low: Some(self.0.join("low")),
                roaming: Some(self.0.join("roaming")),
                windows: Some(self.0.join("windows")),
                program_data: Some(self.0.join("programdata")),
                steam: Some(self.0.join("steam")),
            }
        }
        /// Junction (no requiere privilegios, a diferencia de un enlace simbólico).
        fn junction(&self, link: &str, target: &Path) {
            let link = self.0.join(link);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            let status = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(target).output().unwrap();
            assert!(status.status.success(), "{status:?}");
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            // `remove_dir_all` de std no atraviesa junctions.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn spec(id: &str) -> Spec {
        *SPECS.iter().find(|s| s.id == id).unwrap()
    }

    fn none() -> HashSet<String> {
        HashSet::new()
    }

    #[test]
    fn escanea_y_limpia_solo_su_carpeta() {
        let s = Sandbox::new("limpia");
        let a = s.file(r"local\D3DSCache\a.bin", 100);
        let b = s.file(r"local\D3DSCache\sub\deep\b.bin", 50);
        let outside = s.file(r"local\importante.txt", 10);

        let view = scan_folders(&s.roots(), false, Some(&none())).into_iter().find(|v| v.id == "shaders.directx").unwrap();
        assert_eq!((view.bytes, view.files), (150, 2));
        assert!(a.exists(), "escanear no borra");

        let item = clean_spec(&spec("shaders.directx"), &s.roots(), false, Some(&none()));
        assert_eq!((item.deleted_bytes, item.deleted_files, item.skipped_files), (150, 2, 0));
        assert!(!a.exists() && !b.exists());
        assert!(!s.0.join(r"local\D3DSCache\sub").exists(), "las subcarpetas vacías se retiran");
        assert!(s.0.join(r"local\D3DSCache").exists(), "la carpeta raíz se conserva");
        assert!(outside.exists());
    }

    #[test]
    fn nunca_atraviesa_una_junction() {
        let s = Sandbox::new("junction");
        let precious = s.file(r"documentos\tesis.docx", 10);
        s.file(r"local\D3DSCache\a.bin", 5);
        s.junction(r"local\D3DSCache\trampa", &s.0.join("documentos"));

        let item = clean_spec(&spec("shaders.directx"), &s.roots(), false, Some(&none()));
        assert_eq!(item.deleted_files, 1);
        assert!(precious.exists());
    }

    #[test]
    fn una_carpeta_redirigida_se_ignora() {
        let s = Sandbox::new("redirigida");
        let precious = s.file(r"documentos\DxCache\tesis.docx", 10);
        // `local\AMD` apunta a otra parte: ni se lista ni se limpia.
        s.junction(r"local\AMD", &s.0.join("documentos"));

        assert!(scan_folders(&s.roots(), false, Some(&none())).iter().all(|v| v.id != "shaders.amd"));
        assert_eq!(clean_spec(&spec("shaders.amd"), &s.roots(), false, Some(&none())).deleted_files, 0);
        assert!(precious.exists());
    }

    /// El caso que una comprobación por ruta no vería: la redirección aparece
    /// después de listar los archivos.
    #[test]
    fn el_borrado_comprueba_la_ruta_real_del_handle() {
        let s = Sandbox::new("handle");
        s.file(r"local\D3DSCache\sub\x.bin", 5);
        let precious = s.file(r"documentos\x.bin", 10);
        let root = s.0.join(r"local\D3DSCache");
        let root_real = final_path(&open_entry(&root, FILE_READ_ATTRIBUTES.0).unwrap()).unwrap();
        let listed = root.join(r"sub\x.bin");

        fs::remove_dir_all(root.join("sub")).unwrap();
        s.junction(r"local\D3DSCache\sub", &s.0.join("documentos"));

        let error = delete_inside(&root_real, &listed).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(precious.exists());
    }

    #[test]
    fn los_temporales_recientes_se_conservan() {
        let s = Sandbox::new("recientes");
        let fresh = s.file(r"local\Temp\instalador.tmp", 10);
        let item = clean_spec(&spec("temp.user"), &s.roots(), false, Some(&none()));
        assert_eq!(item.deleted_files, 0);
        assert!(fresh.exists());

        let meta = fs::metadata(&fresh).unwrap();
        assert!(is_old_enough(&meta, DAY, SystemTime::now() + DAY * 2));
        assert!(!is_old_enough(&meta, DAY, SystemTime::now()));
    }

    #[test]
    fn con_el_programa_abierto_o_sin_admin_no_se_borra() {
        let s = Sandbox::new("bloqueos");
        let cache = s.file(r"local\Google\Chrome\User Data\Default\Cache\c", 10);
        let cookies = s.file(r"local\Google\Chrome\User Data\Default\Network\Cookies", 10);
        let open = HashSet::from(["chrome.exe".to_string()]);

        assert!(clean_spec(&spec("browser.chrome"), &s.roots(), false, Some(&open)).error.is_some());
        assert!(cache.exists());
        assert_eq!(clean_spec(&spec("browser.chrome"), &s.roots(), false, Some(&none())).deleted_files, 1);
        assert!(!cache.exists() && cookies.exists());

        let windows = s.file(r"windows\Temp\w.tmp", 10);
        assert!(clean_spec(&spec("temp.windows"), &s.roots(), false, Some(&none())).error.is_some());
        assert!(windows.exists());
    }

    #[test]
    fn sin_lista_de_procesos_no_se_toca_ningun_navegador() {
        let s = Sandbox::new("sin_procesos");
        let cache = s.file(r"local\Google\Chrome\User Data\Default\Cache\c", 10);
        assert!(clean_spec(&spec("browser.chrome"), &s.roots(), false, None).error.is_some());
        assert!(cache.exists());
        assert!(running_processes().is_some_and(|p| !p.is_empty()));
    }

    #[test]
    fn ids_desconocidos_se_rechazan_sin_borrar() {
        assert!(resolve(&["temp.user".into(), r"C:\Windows".into()]).is_err());
        let (specs, recycle) = resolve(&["temp.user".into(), "temp.user".into(), RECYCLE_BIN.into()]).unwrap();
        assert!(specs.len() == 1 && recycle);
    }

    #[test]
    fn ids_unicos() {
        let ids: HashSet<_> = SPECS.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), SPECS.len());
    }

    /// Escaneo real de este equipo: solo lectura.
    #[test]
    fn escaneo_real_de_solo_lectura() {
        for v in scan(false) {
            println!("{:>12} bytes {:>7} archivos  {}  {:?}", v.bytes, v.files, v.id, v.blocked_reason);
        }
    }
}
