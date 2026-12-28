//! Motor de Seguridad Atómica ("Zero-Brick Engine").
//!
//! Antes de que cualquier tweak escriba en el sistema, `snapshot_before_apply()`
//! guarda en `%APPDATA%\KaelOS\backups.db` el estado exacto del destino
//! (tipo `REG_*` y bytes crudos, si la clave/valor existían y qué claves habría
//! que crear). La restauración vive solo aquí: los tweaks nunca "adivinan" el
//! valor por defecto de Windows, se escribe lo que había.

use crate::core::known_targets::is_known;
use crate::core::logfile;
use crate::core::platform::{self, format_guid, parse_guid, PowerSettingId, ServiceConfig, SystemApi, WindowsSystem};
use rusqlite::{params, Connection, ErrorCode, Row};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use winreg::enums::*;
use winreg::{RegKey, RegValue};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const ARCHIVES_KEPT: usize = 5;
const SCHEMA_VERSION: i64 = 4;
const DB_NAME: &str = "backups.db";
/// Copia al día: se reescribe tras cada cambio de `backups.db`.
const MIRROR_NAME: &str = "backups.latest.db";
const MIRROR_TMP: &str = "backups.latest.tmp";

/// Códigos propios de `value_type` para destinos que no son valores de Registro.
const TYPE_SERVICE: u32 = 0x1001;
const TYPE_SCHEME: u32 = 0x1002;
const TYPE_TASK: u32 = 0x1003;

// ---------------------------------------------------------------------------
// Tipos públicos
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::upper_case_acronyms)] // Se llaman así en Windows.
pub enum Hive {
    HKLM,
    HKCU,
}

impl Hive {
    pub fn as_str(self) -> &'static str {
        match self {
            Hive::HKLM => "HKLM",
            Hive::HKCU => "HKCU",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "HKLM" => Some(Hive::HKLM),
            "HKCU" => Some(Hive::HKCU),
            _ => None,
        }
    }

    pub fn root(self) -> RegKey {
        match self {
            Hive::HKLM => RegKey::predef(HKEY_LOCAL_MACHINE),
            Hive::HKCU => RegKey::predef(HKEY_CURRENT_USER),
        }
    }
}

/// Destino que un tweak va a modificar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Registry { hive: Hive, path: String, value: String },
    /// Tipo de inicio (y estado) de un servicio.
    Service { name: String },
    /// Índice AC de un ajuste dentro de un plan de energía concreto.
    PowerSetting { scheme: u128, id: PowerSettingId },
    /// Plan de energía activo. `managed` es el plan propio que el tweak puede
    /// crear: si no existía antes, la restauración lo borra.
    ActivePowerScheme { managed: u128 },
    /// Servidores DNS estáticos de una interfaz (vacío = automático).
    Dns { interface: String, ipv6: bool },
    /// Tarea programada de inicio con Windows de la propia app (XML completo).
    StartupTask,
}

impl Target {
    pub fn registry(hive: Hive, path: &str, value: &str) -> Self {
        Target::Registry { hive, path: normalize_path(path), value: value.to_string() }
    }

    fn kind(&self) -> &'static str {
        match self {
            Target::Registry { .. } => "registry",
            Target::Service { .. } => "service",
            Target::PowerSetting { .. } => "power_setting",
            Target::ActivePowerScheme { .. } => "power_scheme",
            Target::Dns { .. } => "dns",
            Target::StartupTask => "startup_task",
        }
    }

    /// Clave canónica, p. ej. `reg:HKLM\ruta\en\minusculas|nombrevalor`.
    /// El Registro no distingue mayúsculas en rutas ni en nombres de valor.
    pub fn canonical_key(&self) -> String {
        match self {
            Target::Registry { hive, path, value } => format!(
                "reg:{}\\{}|{}",
                hive.as_str(),
                normalize_path(path).to_lowercase(),
                value.to_lowercase()
            ),
            Target::Service { name } => format!("svc:{}", name.to_lowercase()),
            Target::PowerSetting { scheme, id } => format!(
                "pwr:{}|{}|{}|ac",
                format_guid(*scheme),
                format_guid(id.subgroup),
                format_guid(id.setting)
            ),
            // Solo puede haber un "plan activo" respaldado a la vez.
            Target::ActivePowerScheme { .. } => "pwrscheme:active".to_string(),
            Target::Dns { interface, ipv6 } => {
                format!("dns:{}|{}", interface.to_lowercase(), ip_family(*ipv6))
            }
            Target::StartupTask => "task:autostart".to_string(),
        }
    }

    /// Columnas `(hive, path, value_name)` de la tabla `snapshots`.
    fn columns(&self) -> (Option<&'static str>, String, Option<String>) {
        match self {
            Target::Registry { hive, path, value } => (Some(hive.as_str()), path.clone(), Some(value.clone())),
            Target::Service { name } => (None, name.clone(), None),
            Target::PowerSetting { scheme, id } => (
                None,
                format_guid(*scheme),
                Some(format!("{}|{}", format_guid(id.subgroup), format_guid(id.setting))),
            ),
            Target::ActivePowerScheme { managed } => (None, format_guid(*managed), None),
            Target::Dns { interface, ipv6 } => (None, interface.clone(), Some(ip_family(*ipv6).to_string())),
            Target::StartupTask => (None, platform::STARTUP_TASK.to_string(), None),
        }
    }

    fn from_columns(kind: &str, hive: Option<String>, path: Option<String>, value: Option<String>) -> Option<Self> {
        let path = path?;
        Some(match kind {
            "registry" => Target::Registry { hive: Hive::parse(&hive?)?, path, value: value? },
            "service" => Target::Service { name: path },
            "power_setting" => {
                let value = value?;
                let (subgroup, setting) = value.split_once('|')?;
                Target::PowerSetting {
                    scheme: parse_guid(&path)?,
                    id: PowerSettingId { subgroup: parse_guid(subgroup)?, setting: parse_guid(setting)? },
                }
            }
            "power_scheme" => Target::ActivePowerScheme { managed: parse_guid(&path)? },
            "dns" => Target::Dns { interface: path, ipv6: value? == "ipv6" },
            "startup_task" => Target::StartupTask,
            _ => return None,
        })
    }
}

/// Nuestras copias en `dir`, de la más antigua a la más reciente.
fn archives(dir: &Path) -> Result<Vec<PathBuf>, BackupError> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(BackupError::io(format!("listar {}", dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_archive_name))
        .collect();
    // El nombre lleva la fecha: orden alfabético = orden cronológico.
    found.sort();
    Ok(found)
}

/// Copias utilizables en `dir`, la preferida primero: la copia al día y después
/// las fechadas, de la más reciente a la más antigua.
fn copies(dir: &Path) -> Result<Vec<PathBuf>, BackupError> {
    let mirror = dir.join(MIRROR_NAME);
    let mut found: Vec<PathBuf> = mirror.is_file().then_some(mirror).into_iter().collect();
    found.extend(archives(dir)?.into_iter().rev());
    Ok(found)
}

/// SQLite trata un fichero ausente o vacío como una base nueva y válida.
fn is_lost(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(m) => m.len() == 0,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Sustituye la copia al día por el contenido actual. Se escribe aparte, se
/// vuelca a disco y se renombra: nunca queda una copia a medias.
fn write_mirror(conn: &Connection, dir: &Path) -> Result<(), BackupError> {
    let tmp = dir.join(MIRROR_TMP);
    let mirror = dir.join(MIRROR_NAME);
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(BackupError::io(format!("preparar {}", tmp.display()))(e));
        }
        _ => {}
    }
    conn.execute("VACUUM INTO ?1", params![tmp.display().to_string()])?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&tmp)
        .and_then(|file| file.sync_all())
        .map_err(BackupError::io("volcar la copia a disco"))?;
    // Un WAL de la copia anterior corrompería la nueva.
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(with_suffix(&mirror, suffix));
    }
    std::fs::rename(&tmp, &mirror).map_err(BackupError::io(format!("sustituir {}", mirror.display())))
}

fn date_stamp(conn: &Connection) -> Result<String, BackupError> {
    let stamp: String = conn.query_row("SELECT strftime('%Y%m%d-%H%M%f', 'now')", [], |r| r.get(0))?;
    Ok(stamp.replace('.', ""))
}

/// `backups.db` + `-wal` → `<ruta>-wal`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// El fichero está dañado (no simplemente ocupado o sin permisos).
fn is_corruption(error: &BackupError) -> bool {
    match error {
        BackupError::Corrupt(_) => true,
        BackupError::Sqlite(rusqlite::Error::SqliteFailure(f, _)) => {
            matches!(f.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
        }
        _ => false,
    }
}

/// `backups.db` dañada: se trabaja sobre la última copia válida, sin aplicar
/// nada, hasta que el usuario la adopte.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub copy: String,
    pub reason: String,
}

/// `backups.AAAAMMDD-HHMMSSmmm.db`: solo nuestras copias, nunca `backups.db`.
fn is_archive_name(name: &str) -> bool {
    name.strip_prefix("backups.")
        .and_then(|rest| rest.strip_suffix(".db"))
        .is_some_and(|stamp| stamp.len() >= 15 && stamp.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
}

fn ip_family(ipv6: bool) -> &'static str {
    if ipv6 {
        "ipv6"
    } else {
        "ipv4"
    }
}

fn normalize_path(path: &str) -> String {
    path.split('\\').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\\")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotStatus {
    Pending,
    Applied,
    Failed,
    Reverted,
}

impl SnapshotStatus {
    fn as_str(self) -> &'static str {
        match self {
            SnapshotStatus::Pending => "pending",
            SnapshotStatus::Applied => "applied",
            SnapshotStatus::Failed => "failed",
            SnapshotStatus::Reverted => "reverted",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => SnapshotStatus::Pending,
            "applied" => SnapshotStatus::Applied,
            "failed" => SnapshotStatus::Failed,
            "reverted" => SnapshotStatus::Reverted,
            _ => return None,
        })
    }
}

/// Fila de `snapshots`: estado original de un destino antes de aplicar un tweak.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub id: i64,
    pub tweak_id: String,
    pub target: Target,
    pub target_key: String,
    pub key_existed: bool,
    pub created_key_root: Option<String>,
    pub value_existed: bool,
    pub value_type: Option<u32>,
    pub original_data: Option<Vec<u8>>,
    pub applied_type: Option<u32>,
    pub applied_data: Option<Vec<u8>>,
    pub status: SnapshotStatus,
    pub error: Option<String>,
    pub app_version: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Intento de punto de restauración de Windows (historial para la UI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePointRecord {
    pub id: i64,
    pub created_at: String,
    pub method: String,
    pub outcome: String,
    pub sequence: Option<i64>,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("base de datos de respaldos: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: io::Error,
    },
    #[error("el destino {target} ya pertenece al tweak `{owner}`")]
    TargetOwned { target: String, owner: String },
    #[error("no se encontró la variable de entorno APPDATA")]
    NoAppData,
    #[error("backups.db no supera PRAGMA integrity_check: {0}")]
    Corrupt(String),
    #[error("no existe el respaldo #{0}")]
    NotFound(i64),
    #[error("el respaldo #{id} está en estado `{status}` y no se puede restaurar")]
    NotRestorable { id: i64, status: &'static str },
    #[error("tipo de Registro desconocido en el respaldo: {0}")]
    UnknownRegType(u32),
    #[error("fila de respaldo inválida: {0}")]
    InvalidRow(String),
    #[error("{0} no es un destino de KaelOS: ni se escribe ni se restaura")]
    UnknownTarget(String),
    #[error("backups.db no se puede usar: se trabaja sobre una copia y no se aplica nada hasta que la revises")]
    RecoveryMode,
    #[error("falta backups.db o está vacía")]
    Lost,
    #[error("backups.db no está en modo de recuperación")]
    NotInRecovery,
}

impl BackupError {
    fn io(context: impl Into<String>) -> impl FnOnce(io::Error) -> BackupError {
        let context = context.into();
        move |source| BackupError::Io { context, source }
    }
}

/// Resultado de `restore_all()` para la UI y el modo `--restore-all`.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSummary {
    pub restored: Vec<i64>,
    pub failed: Vec<(i64, String)>,
}

// ---------------------------------------------------------------------------
// Estado de un destino
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct TargetState {
    /// Registro: si la clave existía. Plan activo: si el plan propio ya existía.
    key_existed: bool,
    /// Primer ancestro que no existía (solo Registro con `key_existed == false`).
    created_key_root: Option<String>,
    /// `(tipo, bytes)` si el valor existía.
    value: Option<(u32, Vec<u8>)>,
}

impl TargetState {
    fn present(value: (u32, Vec<u8>)) -> Self {
        Self { key_existed: true, created_key_root: None, value: Some(value) }
    }
}

fn is_not_found(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

pub(crate) fn utf16_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect()
}

pub(crate) fn utf16_text(bytes: &[u8]) -> String {
    let w: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&w).trim_end_matches('\0').to_string()
}

/// Lista de servidores DNS normalizada: Windows admite comas o espacios.
pub(crate) fn dns_list(servers: &str) -> Vec<String> {
    servers.split([',', ' ', ';']).filter(|s| !s.is_empty()).map(str::to_lowercase).collect()
}

fn missing_service(name: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("el servicio `{name}` no existe"))
}

fn read_reg_state(sys: &dyn SystemApi, hive: Hive, path: &str, value: &str) -> io::Result<TargetState> {
    let (physical_hive, physical) = sys.reg_location(hive, path);
    match physical_hive.root().open_subkey_with_flags(&physical, KEY_READ | KEY_WOW64_64KEY) {
        Ok(key) => {
            let value = match key.get_raw_value(value) {
                Ok(RegValue { bytes, vtype }) => Some((vtype as u32, bytes.into_owned())),
                Err(e) if is_not_found(&e) => None,
                Err(e) => return Err(e),
            };
            Ok(TargetState { key_existed: true, created_key_root: None, value })
        }
        Err(e) if is_not_found(&e) => Ok(TargetState {
            key_existed: false,
            created_key_root: Some(first_missing_ancestor(sys, hive, path)?),
            value: None,
        }),
        Err(e) => Err(e),
    }
}

/// Devuelve la ruta (lógica) del primer ancestro de `path` que no existe.
fn first_missing_ancestor(sys: &dyn SystemApi, hive: Hive, path: &str) -> io::Result<String> {
    let parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
    for i in 0..parts.len() {
        let prefix = parts[..=i].join("\\");
        let (physical_hive, physical) = sys.reg_location(hive, &prefix);
        match physical_hive.root().open_subkey_with_flags(&physical, KEY_READ | KEY_WOW64_64KEY) {
            Ok(_) => continue,
            Err(e) if is_not_found(&e) => return Ok(prefix),
            Err(e) => return Err(e),
        }
    }
    Ok(normalize_path(path))
}

/// Estado del valor `NameServer`: una lista vacía y un valor ausente significan
/// lo mismo para Windows, pero hay que devolver exactamente lo que había.
fn read_dns_state(sys: &dyn SystemApi, interface: &str, ipv6: bool) -> io::Result<TargetState> {
    read_reg_state(sys, Hive::HKLM, &platform::dns_interface_key(interface, ipv6), platform::DNS_VALUE)
}

fn read_state(sys: &dyn SystemApi, target: &Target) -> io::Result<TargetState> {
    Ok(match target {
        Target::Registry { hive, path, value } => read_reg_state(sys, *hive, path, value)?,
        Target::Service { name } => {
            let config = sys.service_config(name)?.ok_or_else(|| missing_service(name))?;
            TargetState::present((TYPE_SERVICE, serde_json::to_vec(&config)?))
        }
        Target::PowerSetting { scheme, id } => {
            let index = sys.read_ac_index(*scheme, *id)?;
            TargetState::present((REG_DWORD as u32, index.to_le_bytes().to_vec()))
        }
        Target::ActivePowerScheme { managed } => TargetState {
            key_existed: sys.power_scheme_exists(*managed)?,
            created_key_root: None,
            value: Some((TYPE_SCHEME, sys.active_power_scheme()?.to_be_bytes().to_vec())),
        },
        Target::Dns { interface, ipv6 } => read_dns_state(sys, interface, *ipv6)?,
        Target::StartupTask => TargetState {
            key_existed: true,
            created_key_root: None,
            value: sys.startup_task()?.map(|xml| (TYPE_TASK, xml.into_bytes())),
        },
    })
}

fn original_bytes(snap: &Snapshot) -> Result<&[u8], BackupError> {
    snap.original_data
        .as_deref()
        .ok_or_else(|| BackupError::InvalidRow(format!("respaldo #{} sin datos originales", snap.id)))
}

fn original_service(snap: &Snapshot) -> Result<ServiceConfig, BackupError> {
    serde_json::from_slice(original_bytes(snap)?).map_err(|e| BackupError::InvalidRow(e.to_string()))
}

fn original_index(snap: &Snapshot) -> Result<u32, BackupError> {
    <[u8; 4]>::try_from(original_bytes(snap)?)
        .map(u32::from_le_bytes)
        .map_err(|_| BackupError::InvalidRow(format!("índice de energía #{}", snap.id)))
}

fn original_scheme(snap: &Snapshot) -> Result<u128, BackupError> {
    <[u8; 16]>::try_from(original_bytes(snap)?)
        .map(u128::from_be_bytes)
        .map_err(|_| BackupError::InvalidRow(format!("plan de energía #{}", snap.id)))
}

/// XML de la tarea tal como estaba; `None` = no existía.
fn original_task(snap: &Snapshot) -> Result<Option<String>, BackupError> {
    if !snap.value_existed {
        return Ok(None);
    }
    String::from_utf8(original_bytes(snap)?.to_vec()).map(Some).map_err(|e| BackupError::InvalidRow(e.to_string()))
}

/// `true` si el destino ya está como antes de aplicar el tweak.
fn matches_original(sys: &dyn SystemApi, snap: &Snapshot) -> Result<bool, BackupError> {
    let ctx = || format!("leer {}", snap.target_key);
    Ok(match &snap.target {
        Target::Registry { hive, path, value } => {
            let now = read_reg_state(sys, *hive, path, value).map_err(BackupError::io(ctx()))?;
            let original = match (snap.value_existed, snap.value_type) {
                (true, Some(t)) => Some((t, snap.original_data.clone().unwrap_or_default())),
                _ => None,
            };
            now.value == original && (snap.key_existed || !now.key_existed)
        }
        Target::Service { name } => match sys.service_config(name).map_err(BackupError::io(ctx()))? {
            // Desinstalado: no queda nada que restaurar.
            None => true,
            Some(now) => {
                let was = original_service(snap)?;
                now.start_type == was.start_type
                    && now.delayed_auto == was.delayed_auto
                    && (!was.running || now.running)
            }
        },
        Target::PowerSetting { scheme, id } => {
            // Si el plan ya no existe, su ajuste tampoco.
            !sys.power_scheme_exists(*scheme).map_err(BackupError::io(ctx()))?
                || sys.read_ac_index(*scheme, *id).map_err(BackupError::io(ctx()))? == original_index(snap)?
        }
        Target::ActivePowerScheme { managed } => {
            sys.active_power_scheme().map_err(BackupError::io(ctx()))? == original_scheme(snap)?
                && (snap.key_existed || !sys.power_scheme_exists(*managed).map_err(BackupError::io(ctx()))?)
        }
        Target::Dns { interface, ipv6 } => {
            let now = read_dns_state(sys, interface, *ipv6).map_err(BackupError::io(ctx()))?;
            // Se comparan los servidores, no los bytes: Windows admite varios separadores.
            let servers = |bytes: Option<&[u8]>| dns_list(&utf16_text(bytes.unwrap_or_default()));
            now.value.is_some() == snap.value_existed
                && servers(now.value.as_ref().map(|v| v.1.as_slice())) == servers(snap.original_data.as_deref())
                && (snap.key_existed || !now.key_existed)
        }
        Target::StartupTask => sys.startup_task().map_err(BackupError::io(ctx()))? == original_task(snap)?,
    })
}

/// Borra un valor que no existía antes del tweak y las claves que se crearon
/// para él, solo si quedan vacías.
fn remove_added_value(sys: &dyn SystemApi, snap: &Snapshot, hive: Hive, path: &str, value: &str) -> io::Result<()> {
    let (physical_hive, physical) = sys.reg_location(hive, path);
    platform::check_registry_write(physical_hive, &physical);
    match physical_hive.root().open_subkey_with_flags(&physical, KEY_SET_VALUE | KEY_WOW64_64KEY) {
        Ok(key) => match key.delete_value(value) {
            Err(e) if !is_not_found(&e) => return Err(e),
            _ => {}
        },
        Err(e) if is_not_found(&e) => {}
        Err(e) => return Err(e),
    }
    if let (false, Some(created_root)) = (snap.key_existed, &snap.created_key_root) {
        let (_, physical_root) = sys.reg_location(hive, created_root);
        prune_created_keys(physical_hive, &physical, &physical_root)?;
    }
    Ok(())
}

/// Escribe en el sistema el estado original guardado en el snapshot. Toda restauración pasa
/// por aquí: una fila que apunte fuera de lo que KaelOS gestiona no se ejecuta.
fn write_original(sys: &dyn SystemApi, snap: &Snapshot) -> Result<(), BackupError> {
    if !is_known(&snap.target) {
        return Err(BackupError::UnknownTarget(snap.target.canonical_key()));
    }
    let ctx = || format!("restaurar {}", snap.target_key);
    match &snap.target {
        Target::Registry { hive, path, value } => {
            let (physical_hive, physical) = sys.reg_location(*hive, path);
            platform::check_registry_write(physical_hive, &physical);
            let root = physical_hive.root();
            if snap.value_existed {
                let t = snap.value_type.unwrap_or(REG_NONE as u32);
                let vtype = reg_type_from_u32(t).ok_or(BackupError::UnknownRegType(t))?;
                let bytes = snap.original_data.clone().unwrap_or_default();
                let (key, _) = root
                    .create_subkey_with_flags(&physical, KEY_SET_VALUE | KEY_WOW64_64KEY)
                    .map_err(BackupError::io(ctx()))?;
                key.set_raw_value(value, &RegValue { bytes: Cow::Owned(bytes), vtype })
                    .map_err(BackupError::io(ctx()))?;
            } else {
                remove_added_value(sys, snap, *hive, path, value).map_err(BackupError::io(ctx()))?;
            }
        }
        Target::Service { name } => {
            let was = original_service(snap)?;
            sys.set_service_start(name, was.start_type, was.delayed_auto).map_err(BackupError::io(ctx()))?;
            if was.running {
                sys.start_service(name).map_err(BackupError::io(ctx()))?;
            }
        }
        Target::PowerSetting { scheme, id } => {
            sys.write_ac_index(*scheme, *id, original_index(snap)?).map_err(BackupError::io(ctx()))?;
        }
        Target::ActivePowerScheme { managed } => {
            let original = original_scheme(snap)?;
            sys.set_active_power_scheme(original).map_err(BackupError::io(ctx()))?;
            if !snap.key_existed
                && original != *managed
                && sys.power_scheme_exists(*managed).map_err(BackupError::io(ctx()))?
            {
                sys.delete_power_scheme(*managed).map_err(BackupError::io(ctx()))?;
            }
        }
        Target::Dns { interface, ipv6 } => {
            // Primero la API, que reconfigura la red en caliente. Crea `NameServer`
            // aunque la lista quede vacía: si antes no estaba, se borra después.
            let servers = utf16_text(snap.original_data.as_deref().unwrap_or_default());
            sys.set_dns_servers(interface, *ipv6, &servers).map_err(BackupError::io(ctx()))?;
            if !snap.value_existed {
                let path = platform::dns_interface_key(interface, *ipv6);
                remove_added_value(sys, snap, Hive::HKLM, &path, platform::DNS_VALUE).map_err(BackupError::io(ctx()))?;
            }
        }
        Target::StartupTask => {
            // Se registra nuestra tarea, nunca el XML guardado: se ejecutaría elevado en cada inicio.
            let own = snap.value_existed.then(|| sys.own_startup_task()).transpose().map_err(BackupError::io(ctx()))?;
            sys.set_startup_task(own.as_deref()).map_err(BackupError::io(ctx()))?;
        }
    }
    Ok(())
}

/// Restaura solo si hace falta: así abortar una escritura que no llegó a
/// producirse (p. ej. acceso denegado) no vuelve a fallar ni deja filas vivas.
fn ensure_original(sys: &dyn SystemApi, snap: &Snapshot) -> Result<(), BackupError> {
    if matches_original(sys, snap)? {
        Ok(())
    } else {
        write_original(sys, snap)
    }
}

pub(crate) fn reg_type_from_u32(t: u32) -> Option<RegType> {
    Some(match t {
        0 => REG_NONE,
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        4 => REG_DWORD,
        5 => REG_DWORD_BIG_ENDIAN,
        6 => REG_LINK,
        7 => REG_MULTI_SZ,
        8 => REG_RESOURCE_LIST,
        9 => REG_FULL_RESOURCE_DESCRIPTOR,
        10 => REG_RESOURCE_REQUIREMENTS_LIST,
        11 => REG_QWORD,
        _ => return None,
    })
}

/// Borra, desde la clave más profunda hasta `created_root`, las claves que
/// creamos nosotros **solo si quedaron vacías**. Si otro programa escribió
/// dentro, se detiene y no borra nada más.
fn prune_created_keys(hive: Hive, path: &str, created_root: &str) -> io::Result<()> {
    let root = hive.root();
    let created_root = normalize_path(created_root);
    let mut current = normalize_path(path);
    while current.len() >= created_root.len() && !current.is_empty() {
        match root.open_subkey_with_flags(&current, KEY_READ | KEY_WOW64_64KEY) {
            Ok(key) => {
                let info = key.query_info()?;
                if info.sub_keys != 0 || info.values != 0 {
                    return Ok(()); // no está vacía: no es solo nuestra
                }
                drop(key);
                let (parent, name) = match current.rsplit_once('\\') {
                    Some((p, n)) => (Some(p.to_string()), n.to_string()),
                    None => (None, current.clone()),
                };
                let parent_key = match &parent {
                    Some(p) => root.open_subkey_with_flags(p, KEY_READ | KEY_WOW64_64KEY)?,
                    None => hive.root(),
                };
                match parent_key.delete_subkey_with_flags(&name, KEY_WOW64_64KEY) {
                    Ok(()) => {}
                    Err(e) if is_not_found(&e) => {}
                    Err(e) => return Err(e),
                }
            }
            Err(e) if is_not_found(&e) => {} // ya no existe: seguir subiendo
            Err(e) => return Err(e),
        }
        if current.eq_ignore_ascii_case(&created_root) {
            break;
        }
        match current.rsplit_once('\\') {
            Some((p, _)) => current = p.to_string(),
            None => break,
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// BackupEngine
// ---------------------------------------------------------------------------

pub struct BackupEngine {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
    sys: Arc<dyn SystemApi>,
    recovery: Mutex<Option<Recovery>>,
}

const SNAPSHOT_COLUMNS: &str = "id, tweak_id, target_kind, target_key, hive, path, value_name, \
     key_existed, created_key_root, value_existed, value_type, original_data, \
     applied_type, applied_data, status, error, app_version, created_at, updated_at";

/// `%APPDATA%`; en los tests, una carpeta temporal: un test no puede tocar el historial real del
/// equipo de desarrollo.
fn app_data() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join("KaelOSTest-appdata"));
    }
    std::env::var_os("APPDATA").map(PathBuf::from)
}

impl BackupEngine {
    /// `%APPDATA%\KaelOS`. No se usa `app_data_dir()` de Tauri: depende
    /// del `identifier` y no coincidiría con la ruta fijada por el proyecto.
    pub fn data_dir() -> Result<PathBuf, BackupError> {
        Ok(app_data().ok_or(BackupError::NoAppData)?.join("KaelOS"))
    }

    pub fn open_default() -> Result<Self, BackupError> {
        let dir = Self::data_dir()?;
        std::fs::create_dir_all(&dir).map_err(BackupError::io(format!("crear {}", dir.display())))?;
        Self::open_resilient(&dir)
    }

    /// Abre `dir\backups.db`; si está dañada, vacía o ha desaparecido habiendo
    /// copias, la mejor copia válida en modo recuperación. La base no se toca.
    pub fn open_resilient(dir: &Path) -> Result<Self, BackupError> {
        let main = dir.join(DB_NAME);
        let copies = copies(dir)?;
        let error = if is_lost(&main) && !copies.is_empty() {
            BackupError::Lost
        } else {
            match Self::open_path(&main) {
                Ok(engine) => {
                    engine.sync_mirror();
                    return Ok(engine);
                }
                Err(e) if is_corruption(&e) => e,
                Err(e) => return Err(e),
            }
        };
        for copy in copies {
            if let Ok(mut engine) = Self::open_path(&copy) {
                engine.path = Some(main);
                *engine.recovery_state() =
                    Some(Recovery { copy: copy.display().to_string(), reason: error.to_string() });
                return Ok(engine);
            }
        }
        Err(error)
    }

    pub fn open_path(path: &Path) -> Result<Self, BackupError> {
        let conn = Connection::open(path)?;
        let engine = Self {
            conn: Mutex::new(conn),
            path: Some(path.to_path_buf()),
            sys: Arc::new(WindowsSystem),
            recovery: Mutex::new(None),
        };
        engine.init(true)?;
        Ok(engine)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, BackupError> {
        Self::open_in_memory_with(Arc::new(WindowsSystem))
    }

    /// Motor en memoria sobre un sistema concreto (los tests usan uno falso).
    #[cfg(test)]
    pub fn open_in_memory_with(sys: Arc<dyn SystemApi>) -> Result<Self, BackupError> {
        let engine =
            Self { conn: Mutex::new(Connection::open_in_memory()?), path: None, sys, recovery: Mutex::new(None) };
        engine.init(false)?;
        Ok(engine)
    }

    /// El sistema sobre el que se respalda y restaura. Los tweaks leen y escriben
    /// a través de él: respaldo y escritura nunca miran sitios distintos.
    pub fn system(&self) -> &dyn SystemApi {
        self.sys.as_ref()
    }

    pub fn db_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn recovery_state(&self) -> MutexGuard<'_, Option<Recovery>> {
        self.recovery.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `Some` si `backups.db` está dañada y se trabaja sobre una copia.
    pub fn recovery(&self) -> Option<Recovery> {
        self.recovery_state().clone()
    }

    /// En recuperación solo se puede restaurar: ningún respaldo nuevo.
    fn ensure_writable(&self) -> Result<(), BackupError> {
        match *self.recovery_state() {
            Some(_) => Err(BackupError::RecoveryMode),
            None => Ok(()),
        }
    }

    /// Deja la copia al día. En recuperación se trabaja ya sobre una copia y en
    /// memoria no hay nada que copiar.
    fn refresh_mirror(&self) -> Result<(), BackupError> {
        if self.recovery_state().is_some() {
            return Ok(());
        }
        match self.path.as_deref().and_then(Path::parent) {
            Some(dir) => write_mirror(&self.conn(), dir),
            None => Ok(()),
        }
    }

    /// Para cambios que ya han ocurrido: un fallo se registra, no los deshace.
    fn sync_mirror(&self) {
        if let Err(e) = self.refresh_mirror() {
            logfile::info(&format!("No se pudo actualizar la copia de backups.db: {e}"));
        }
    }

    /// Antes de escribir en el sistema el original tiene que estar también en la
    /// copia: si no se puede, los respaldos se descartan y no se aplica nada.
    fn mirror_or_discard(&self, snaps: &[Snapshot]) -> Result<(), BackupError> {
        let Err(error) = self.refresh_mirror() else { return Ok(()) };
        for snap in snaps {
            self.set_status(snap.id, SnapshotStatus::Failed, Some(&error.to_string()))?;
        }
        Err(error)
    }

    /// El usuario acepta la copia: la base inservible se aparta (nunca se borra)
    /// y la copia pasa a ser `backups.db`. Devuelve dónde quedó, si había algo.
    pub fn adopt_recovery(&self) -> Result<Option<PathBuf>, BackupError> {
        let mut conn = self.conn();
        if self.recovery_state().is_none() {
            return Err(BackupError::NotInRecovery);
        }
        let main = self.path.clone().ok_or(BackupError::NotInRecovery)?;
        let aside = main.with_file_name(format!("backups.corrupt-{}.db", date_stamp(&conn)?));
        // La base y su WAL se apartan juntos: un WAL ajeno corrompería la nueva.
        let moved: Vec<&str> = ["", "-wal", "-shm"].into_iter().filter(|s| with_suffix(&main, s).exists()).collect();
        for suffix in &moved {
            std::fs::rename(with_suffix(&main, suffix), with_suffix(&aside, suffix))
                .map_err(BackupError::io("apartar la base dañada"))?;
        }
        let fresh = conn
            .execute("VACUUM INTO ?1", params![main.display().to_string()])
            .and_then(|_| Connection::open(&main))
            .and_then(|fresh| {
                fresh.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0))?;
                fresh.execute_batch("PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")?;
                Ok(fresh)
            });
        match fresh {
            Ok(fresh) => {
                *conn = fresh;
                *self.recovery_state() = None;
                drop(conn);
                self.sync_mirror();
                Ok((!moved.is_empty()).then_some(aside))
            }
            Err(e) => {
                let _ = std::fs::remove_file(&main);
                for suffix in &moved {
                    let _ = std::fs::rename(with_suffix(&aside, suffix), with_suffix(&main, suffix));
                }
                Err(e.into())
            }
        }
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        // Un pánico con el candado tomado no deja la conexión inconsistente
        // (SQLite hace rollback de la transacción abierta): recuperamos el guard.
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn init(&self, on_disk: bool) -> Result<(), BackupError> {
        let conn = self.conn();
        if on_disk {
            let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
            let check: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            if check != "ok" {
                return Err(BackupError::Corrupt(check));
            }
        }
        conn.execute_batch("PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")?;

        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 1 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS snapshots (
                   id                INTEGER PRIMARY KEY AUTOINCREMENT,
                   tweak_id          TEXT    NOT NULL,
                   target_kind       TEXT    NOT NULL CHECK (target_kind IN ('registry','service','power_setting','power_scheme')),
                   target_key        TEXT    NOT NULL,
                   hive              TEXT,
                   path              TEXT,
                   value_name        TEXT,
                   key_existed       INTEGER NOT NULL DEFAULT 1,
                   created_key_root  TEXT,
                   value_existed     INTEGER NOT NULL,
                   value_type        INTEGER,
                   original_data     BLOB,
                   status            TEXT    NOT NULL CHECK (status IN ('pending','applied','failed','reverted')),
                   error             TEXT,
                   app_version       TEXT    NOT NULL,
                   created_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   updated_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
                 );
                 CREATE UNIQUE INDEX IF NOT EXISTS ux_snapshots_active_target
                   ON snapshots(target_key) WHERE status IN ('pending','applied');
                 CREATE INDEX IF NOT EXISTS ix_snapshots_tweak ON snapshots(tweak_id, status);
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
        }
        if version < 2 {
            // Migración 2: valor aplicado (para el historial de Backups.tsx) y
            // registro de puntos de restauración de Windows.
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE snapshots ADD COLUMN applied_type INTEGER;
                 ALTER TABLE snapshots ADD COLUMN applied_data BLOB;
                 CREATE TABLE IF NOT EXISTS restore_points (
                   id          INTEGER PRIMARY KEY AUTOINCREMENT,
                   created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   method      TEXT    NOT NULL,
                   outcome     TEXT    NOT NULL,
                   sequence    INTEGER,
                   message     TEXT    NOT NULL DEFAULT ''
                 );
                 PRAGMA user_version = 2;
                 COMMIT;",
            )?;
        }
        if version < 3 {
            // Migración 3: admite destinos `dns`. SQLite no permite cambiar un
            // CHECK, así que se reconstruye la tabla conservando las filas.
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE snapshots_v3 (
                   id                INTEGER PRIMARY KEY AUTOINCREMENT,
                   tweak_id          TEXT    NOT NULL,
                   target_kind       TEXT    NOT NULL CHECK (target_kind IN ('registry','service','power_setting','power_scheme','dns')),
                   target_key        TEXT    NOT NULL,
                   hive              TEXT,
                   path              TEXT,
                   value_name        TEXT,
                   key_existed       INTEGER NOT NULL DEFAULT 1,
                   created_key_root  TEXT,
                   value_existed     INTEGER NOT NULL,
                   value_type        INTEGER,
                   original_data     BLOB,
                   status            TEXT    NOT NULL CHECK (status IN ('pending','applied','failed','reverted')),
                   error             TEXT,
                   app_version       TEXT    NOT NULL,
                   created_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   updated_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   applied_type      INTEGER,
                   applied_data      BLOB
                 );
                 INSERT INTO snapshots_v3 (id, tweak_id, target_kind, target_key, hive, path, value_name, key_existed,
                     created_key_root, value_existed, value_type, original_data, status, error, app_version,
                     created_at, updated_at, applied_type, applied_data)
                 SELECT id, tweak_id, target_kind, target_key, hive, path, value_name, key_existed,
                     created_key_root, value_existed, value_type, original_data, status, error, app_version,
                     created_at, updated_at, applied_type, applied_data FROM snapshots;
                 DROP TABLE snapshots;
                 ALTER TABLE snapshots_v3 RENAME TO snapshots;
                 CREATE UNIQUE INDEX ux_snapshots_active_target
                   ON snapshots(target_key) WHERE status IN ('pending','applied');
                 CREATE INDEX ix_snapshots_tweak ON snapshots(tweak_id, status);
                 PRAGMA user_version = 3;
                 COMMIT;",
            )?;
        }
        if version < 4 {
            // Migración 4: admite el destino `startup_task` (inicio con Windows).
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE snapshots_v4 (
                   id                INTEGER PRIMARY KEY AUTOINCREMENT,
                   tweak_id          TEXT    NOT NULL,
                   target_kind       TEXT    NOT NULL CHECK (target_kind IN ('registry','service','power_setting','power_scheme','dns','startup_task')),
                   target_key        TEXT    NOT NULL,
                   hive              TEXT,
                   path              TEXT,
                   value_name        TEXT,
                   key_existed       INTEGER NOT NULL DEFAULT 1,
                   created_key_root  TEXT,
                   value_existed     INTEGER NOT NULL,
                   value_type        INTEGER,
                   original_data     BLOB,
                   status            TEXT    NOT NULL CHECK (status IN ('pending','applied','failed','reverted')),
                   error             TEXT,
                   app_version       TEXT    NOT NULL,
                   created_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   updated_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                   applied_type      INTEGER,
                   applied_data      BLOB
                 );
                 INSERT INTO snapshots_v4 (id, tweak_id, target_kind, target_key, hive, path, value_name, key_existed,
                     created_key_root, value_existed, value_type, original_data, status, error, app_version,
                     created_at, updated_at, applied_type, applied_data)
                 SELECT id, tweak_id, target_kind, target_key, hive, path, value_name, key_existed,
                     created_key_root, value_existed, value_type, original_data, status, error, app_version,
                     created_at, updated_at, applied_type, applied_data FROM snapshots;
                 DROP TABLE snapshots;
                 ALTER TABLE snapshots_v4 RENAME TO snapshots;
                 CREATE UNIQUE INDEX ux_snapshots_active_target
                   ON snapshots(target_key) WHERE status IN ('pending','applied');
                 CREATE INDEX ix_snapshots_tweak ON snapshots(tweak_id, status);
                 PRAGMA user_version = 4;
                 COMMIT;",
            )?;
        }
        debug_assert_eq!(
            conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?,
            SCHEMA_VERSION
        );
        Ok(())
    }

    fn row_to_snapshot(row: &Row<'_>) -> rusqlite::Result<Result<Snapshot, BackupError>> {
        let kind: String = row.get(2)?;
        let hive: Option<String> = row.get(4)?;
        let path: Option<String> = row.get(5)?;
        let value: Option<String> = row.get(6)?;
        let status: String = row.get(14)?;
        let Some(target) = Target::from_columns(&kind, hive, path, value) else {
            return Ok(Err(BackupError::InvalidRow(format!("destino `{kind}` incompleto"))));
        };
        let Some(status) = SnapshotStatus::parse(&status) else {
            return Ok(Err(BackupError::InvalidRow(format!("estado `{status}`"))));
        };
        Ok(Ok(Snapshot {
            id: row.get(0)?,
            tweak_id: row.get(1)?,
            target,
            target_key: row.get(3)?,
            key_existed: row.get(7)?,
            created_key_root: row.get(8)?,
            value_existed: row.get(9)?,
            value_type: row.get(10)?,
            original_data: row.get(11)?,
            applied_type: row.get(12)?,
            applied_data: row.get(13)?,
            status,
            error: row.get(15)?,
            app_version: row.get(16)?,
            created_at: row.get(17)?,
            updated_at: row.get(18)?,
        }))
    }

    fn query_snapshots(
        conn: &Connection,
        where_sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<Snapshot>, BackupError> {
        let sql = format!("SELECT {SNAPSHOT_COLUMNS} FROM snapshots {where_sql}");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params, Self::row_to_snapshot)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r??);
        }
        Ok(out)
    }

    /// Snapshot vivo (`pending` o `applied`) de un destino, si lo hay.
    pub fn active_snapshot(&self, target: &Target) -> Result<Option<Snapshot>, BackupError> {
        let conn = self.conn();
        Ok(Self::query_snapshots(
            &conn,
            "WHERE target_key = ?1 AND status IN ('pending','applied') LIMIT 1",
            params![target.canonical_key()],
        )?
        .pop())
    }

    pub fn get(&self, id: i64) -> Result<Snapshot, BackupError> {
        let conn = self.conn();
        Self::query_snapshots(&conn, "WHERE id = ?1", params![id])?
            .pop()
            .ok_or(BackupError::NotFound(id))
    }

    /// Historial completo, del más reciente al más antiguo.
    pub fn history(&self, limit: u32) -> Result<Vec<Snapshot>, BackupError> {
        let conn = self.conn();
        Self::query_snapshots(&conn, "ORDER BY id DESC LIMIT ?1", params![limit])
    }

    fn insert_snapshot(
        sys: &dyn SystemApi,
        conn: &Connection,
        tweak_id: &str,
        target: &Target,
    ) -> Result<Snapshot, BackupError> {
        let key = target.canonical_key();
        if !is_known(target) {
            return Err(BackupError::UnknownTarget(key));
        }
        let state = read_state(sys, target).map_err(BackupError::io(format!("leer {key}")))?;
        let (hive, path, value) = target.columns();
        let (value_type, data) = match &state.value {
            Some((t, d)) => (Some(*t), Some(d.clone())),
            None => (None, None),
        };
        let res = conn.execute(
            "INSERT INTO snapshots (tweak_id, target_kind, target_key, hive, path, value_name,
                 key_existed, created_key_root, value_existed, value_type, original_data,
                 status, app_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'pending', ?12)",
            params![
                tweak_id,
                target.kind(),
                key,
                hive,
                path,
                value,
                state.key_existed,
                state.created_key_root,
                state.value.is_some(),
                value_type,
                data,
                APP_VERSION,
            ],
        );
        match res {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == ErrorCode::ConstraintViolation => {
                let owner: String = conn.query_row(
                    "SELECT tweak_id FROM snapshots WHERE target_key = ?1 AND status IN ('pending','applied')",
                    params![key],
                    |r| r.get(0),
                )?;
                return Err(BackupError::TargetOwned { target: key, owner });
            }
            Err(e) => return Err(e.into()),
        }
        let id = conn.last_insert_rowid();
        Self::query_snapshots(conn, "WHERE id = ?1", params![id])?
            .pop()
            .ok_or(BackupError::NotFound(id))
    }

    /// Regla de oro: guarda el estado original con `status = 'pending'` y hace
    /// commit **antes** de que el tweak toque el sistema.
    pub fn snapshot_before_apply(&self, tweak_id: &str, target: &Target) -> Result<Snapshot, BackupError> {
        self.ensure_writable()?;
        let snap = Self::insert_snapshot(self.system(), &self.conn(), tweak_id, target)?;
        self.mirror_or_discard(std::slice::from_ref(&snap))?;
        Ok(snap)
    }

    /// Varios destinos en una sola transacción: o se respaldan todos o ninguno.
    pub fn snapshot_many(&self, tweak_id: &str, targets: &[Target]) -> Result<Vec<Snapshot>, BackupError> {
        self.ensure_writable()?;
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut out = Vec::with_capacity(targets.len());
        for t in targets {
            out.push(Self::insert_snapshot(self.system(), &tx, tweak_id, t)?);
        }
        tx.commit()?;
        drop(conn);
        self.mirror_or_discard(&out)?;
        Ok(out)
    }

    /// Marca el snapshot como aplicado y guarda el valor escrito (historial).
    pub fn mark_applied(&self, snap: &Snapshot) -> Result<(), BackupError> {
        let now = read_state(self.system(), &snap.target)
            .map_err(BackupError::io(format!("leer {}", snap.target_key)))?;
        let (t, d) = match now.value {
            Some((t, d)) => (Some(t), Some(d)),
            None => (None, None),
        };
        self.conn().execute(
            "UPDATE snapshots SET status = 'applied', applied_type = ?2, applied_data = ?3,
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = ?1 AND status = 'pending'",
            params![snap.id, t, d],
        )?;
        self.sync_mirror();
        Ok(())
    }

    fn set_status(&self, id: i64, status: SnapshotStatus, error: Option<&str>) -> Result<(), BackupError> {
        self.conn().execute(
            "UPDATE snapshots SET status = ?2, error = COALESCE(?3, error),
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = ?1",
            params![id, status.as_str(), error],
        )?;
        Ok(())
    }

    /// Si se acaba de borrar un plan propio, los respaldos de sus ajustes ya no
    /// tienen destino: se cierran como restaurados.
    fn close_orphaned_power_settings(&self, snap: &Snapshot) -> Result<(), BackupError> {
        if let Target::ActivePowerScheme { managed } = snap.target {
            if !snap.key_existed {
                self.conn().execute(
                    "UPDATE snapshots SET status = 'reverted', updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
                     WHERE target_kind = 'power_setting' AND path = ?1 AND status IN ('pending','applied')",
                    params![format_guid(managed)],
                )?;
            }
        }
        Ok(())
    }

    /// Restaura el valor original y marca el snapshot como `reverted`.
    pub fn restore(&self, snap: &Snapshot) -> Result<(), BackupError> {
        let current = self.get(snap.id)?;
        if !matches!(current.status, SnapshotStatus::Applied | SnapshotStatus::Pending) {
            return Err(BackupError::NotRestorable { id: snap.id, status: current.status.as_str() });
        }
        ensure_original(self.system(), &current)?;
        self.set_status(snap.id, SnapshotStatus::Reverted, None)?;
        self.close_orphaned_power_settings(&current)?;
        self.sync_mirror();
        Ok(())
    }

    pub fn restore_by_id(&self, id: i64) -> Result<(), BackupError> {
        let snap = self.get(id)?;
        self.restore(&snap)
    }

    /// Respaldos vivos de un tweak, del más reciente al más antiguo.
    pub fn active_for_tweak(&self, tweak_id: &str) -> Result<Vec<Snapshot>, BackupError> {
        let conn = self.conn();
        Self::query_snapshots(
            &conn,
            "WHERE tweak_id = ?1 AND status IN ('applied','pending') ORDER BY id DESC",
            params![tweak_id],
        )
    }

    /// Restaura los respaldos en el orden dado. Un fallo no detiene el resto.
    fn restore_each(&self, snaps: Vec<Snapshot>) -> RestoreSummary {
        let mut summary = RestoreSummary::default();
        for snap in snaps {
            // Restaurar un plan puede haber cerrado ya otras filas de la lista.
            let closed = matches!(self.get(snap.id), Ok(s) if s.status == SnapshotStatus::Reverted);
            match if closed { Ok(()) } else { self.restore(&snap) } {
                Ok(()) => summary.restored.push(snap.id),
                Err(e) => summary.failed.push((snap.id, e.to_string())),
            }
        }
        summary
    }

    /// Restaura todos los cambios activos en orden inverso de aplicación.
    /// Un fallo no detiene el resto: se informa en el resumen.
    pub fn restore_all(&self) -> Result<RestoreSummary, BackupError> {
        let active = {
            let conn = self.conn();
            Self::query_snapshots(&conn, "WHERE status IN ('applied','pending') ORDER BY id DESC", [])?
        };
        Ok(self.restore_each(active))
    }

    /// Restaura todo lo que cambió un tweak (su `revert`).
    pub fn restore_tweak(&self, tweak_id: &str) -> Result<RestoreSummary, BackupError> {
        Ok(self.restore_each(self.active_for_tweak(tweak_id)?))
    }

    /// La escritura del tweak falló: restaura y marca `failed`.
    pub fn abort(&self, snap: &Snapshot, err: &str) -> Result<(), BackupError> {
        ensure_original(self.system(), snap)?;
        self.set_status(snap.id, SnapshotStatus::Failed, Some(err))?;
        self.close_orphaned_power_settings(snap)?;
        self.sync_mirror();
        Ok(())
    }

    /// Aborta un tweak multi-destino restaurando en orden inverso.
    pub fn abort_many(&self, snaps: &[Snapshot], err: &str) -> Result<(), BackupError> {
        let mut first_err = None;
        for snap in snaps.iter().rev() {
            if let Err(e) = self.abort(snap, err) {
                first_err.get_or_insert(e);
            }
        }
        first_err.map_or(Ok(()), Err)
    }

    /// Al arrancar: resuelve filas `pending` que dejó un cierre o `panic`
    /// entre el snapshot y la escritura. Devuelve las filas resueltas; las que
    /// no se pueden restaurar (p. ej. sin elevación) siguen `pending`.
    pub fn recover_pending(&self) -> Result<Vec<Snapshot>, BackupError> {
        let pending = {
            let conn = self.conn();
            Self::query_snapshots(&conn, "WHERE status = 'pending' ORDER BY id DESC", [])?
        };
        let mut resolved = Vec::new();
        for snap in pending {
            let outcome = matches_original(self.system(), &snap).and_then(|untouched| {
                if untouched {
                    Ok("interrupted_before_write")
                } else {
                    write_original(self.system(), &snap).map(|()| "interrupted_after_write")
                }
            });
            if let Ok(reason) = outcome {
                self.set_status(snap.id, SnapshotStatus::Failed, Some(reason))?;
                self.close_orphaned_power_settings(&snap)?;
                resolved.push(snap);
            }
        }
        if !resolved.is_empty() {
            self.sync_mirror();
        }
        Ok(resolved)
    }

    // -- Copia de la propia base de datos -----------------------------------

    /// Copia consistente (`VACUUM INTO`) antes de un lote de cambios; conserva
    /// las 5 más recientes. `None` si el motor vive en memoria.
    pub fn archive(&self) -> Result<Option<PathBuf>, BackupError> {
        self.ensure_writable()?;
        let Some(dir) = self.path.as_deref().and_then(Path::parent) else { return Ok(None) };
        let conn = self.conn();
        let copy = dir.join(format!("backups.{}.db", date_stamp(&conn)?));
        conn.execute("VACUUM INTO ?1", params![copy.display().to_string()])?;
        for stale in archives(dir)?.iter().rev().skip(ARCHIVES_KEPT) {
            let _ = std::fs::remove_file(stale);
        }
        Ok(Some(copy))
    }

    // -- Puntos de restauración --------------------------------------------

    pub fn record_restore_point(
        &self,
        method: &str,
        outcome: &str,
        sequence: Option<i64>,
        message: &str,
    ) -> Result<RestorePointRecord, BackupError> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO restore_points (method, outcome, sequence, message) VALUES (?1, ?2, ?3, ?4)",
            params![method, outcome, sequence, message],
        )?;
        let id = conn.last_insert_rowid();
        Ok(conn.query_row(
            "SELECT id, created_at, method, outcome, sequence, message FROM restore_points WHERE id = ?1",
            params![id],
            Self::row_to_restore_point,
        )?)
    }

    fn row_to_restore_point(r: &Row<'_>) -> rusqlite::Result<RestorePointRecord> {
        Ok(RestorePointRecord {
            id: r.get(0)?,
            created_at: r.get(1)?,
            method: r.get(2)?,
            outcome: r.get(3)?,
            sequence: r.get(4)?,
            message: r.get(5)?,
        })
    }

    pub fn restore_points(&self, limit: u32) -> Result<Vec<RestorePointRecord>, BackupError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, created_at, method, outcome, sequence, message FROM restore_points
             ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], Self::row_to_restore_point)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// ¿Se registró en las últimas 24 h un punto de restauración creado, o que
    /// Windows omitió por haber ya uno reciente? Lo exigen las acciones que no se
    /// pueden deshacer desde la app.
    pub fn has_recent_restore_point(&self) -> Result<bool, BackupError> {
        let count: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM restore_points
             WHERE outcome IN ('created', 'skipped_recent')
               AND created_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-24 hours')",
            [],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }
}

// ---------------------------------------------------------------------------
// Presentación para la UI
// ---------------------------------------------------------------------------

/// Representación legible de un valor de Registro (`REG_DWORD 0x00000001 (1)`).
pub fn format_reg_value(vtype: u32, bytes: &[u8]) -> String {
    let utf16 = |b: &[u8]| -> String {
        let w: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&w)
    };
    match vtype {
        4 if bytes.len() == 4 => {
            let n = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            format!("REG_DWORD 0x{n:08X} ({n})")
        }
        11 if bytes.len() == 8 => {
            let mut a = [0u8; 8];
            a.copy_from_slice(bytes);
            let n = u64::from_le_bytes(a);
            format!("REG_QWORD 0x{n:016X} ({n})")
        }
        1 | 2 => {
            let name = if vtype == 1 { "REG_SZ" } else { "REG_EXPAND_SZ" };
            format!("{name} \"{}\"", utf16(bytes).trim_end_matches('\0'))
        }
        7 => {
            let s = utf16(bytes);
            let items: Vec<&str> = s.split('\0').filter(|x| !x.is_empty()).collect();
            format!("REG_MULTI_SZ [{}]", items.join(", "))
        }
        _ => {
            let name = match vtype {
                0 => "REG_NONE",
                3 => "REG_BINARY",
                4 => "REG_DWORD",
                11 => "REG_QWORD",
                _ => "REG_OTRO",
            };
            let hex: Vec<String> = bytes.iter().take(32).map(|b| format!("{b:02X}")).collect();
            let more = if bytes.len() > 32 { " …" } else { "" };
            format!("{name} [{}{}]", hex.join(" "), more)
        }
    }
}

const KNOWN_SCHEMES: [(u128, &str); 4] = [
    (0x381b4222_f694_41f0_9685_ff5bb260df2e, "Equilibrado"),
    (0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c, "Alto rendimiento"),
    (0xe9a42b02_d5df_448d_aa00_03f14749eb61, "Máximo rendimiento"),
    (0xa1841308_3541_4fab_bc81_f71556f20b4a, "Economizador"),
];

pub(crate) fn scheme_label(guid: u128) -> String {
    KNOWN_SCHEMES
        .iter()
        .find(|(g, _)| *g == guid)
        .map_or_else(|| format!("Plan {}", format_guid(guid)), |(_, name)| name.to_string())
}

pub(crate) fn service_label(config: &ServiceConfig) -> String {
    let start = match (config.start_type, config.delayed_auto) {
        (2, true) => "Automático (inicio retrasado)",
        (2, false) => "Automático",
        (3, _) => "Manual",
        (4, _) => "Deshabilitado",
        _ => "Otro tipo de inicio",
    };
    format!("{start}, {}", if config.running { "en ejecución" } else { "detenido" })
}

pub(crate) fn dns_label(servers: &str) -> String {
    let list = dns_list(servers);
    if list.is_empty() {
        "Automático (DHCP)".into()
    } else {
        list.join(", ")
    }
}

/// Texto legible de un estado respaldado o aplicado.
fn format_value(target: &Target, vtype: u32, bytes: &[u8]) -> String {
    let unreadable = || "(ilegible)".to_string();
    match target {
        Target::Registry { .. } => format_reg_value(vtype, bytes),
        Target::Service { .. } => serde_json::from_slice::<ServiceConfig>(bytes).map_or_else(|_| unreadable(), |c| service_label(&c)),
        Target::ActivePowerScheme { .. } => {
            <[u8; 16]>::try_from(bytes).map_or_else(|_| unreadable(), |b| scheme_label(u128::from_be_bytes(b)))
        }
        Target::PowerSetting { .. } => {
            <[u8; 4]>::try_from(bytes).map_or_else(|_| unreadable(), |b| format!("Índice AC {}", u32::from_le_bytes(b)))
        }
        Target::Dns { .. } => dns_label(&utf16_text(bytes)),
        Target::StartupTask => "Tarea registrada".into(),
    }
}

/// `(ubicación, nombre)` para mostrar un destino.
pub(crate) fn describe_target(target: &Target) -> (String, String) {
    match target {
        Target::Registry { hive, path, value } => (
            format!("{}\\{}", hive.as_str(), path),
            if value.is_empty() { "(Predeterminado)".into() } else { value.clone() },
        ),
        Target::Service { name } => (format!("Servicio {name}"), "Tipo de inicio".into()),
        Target::PowerSetting { scheme, id } => {
            (format!("Energía · {}", scheme_label(*scheme)), format!("Ajuste {}", format_guid(id.setting)))
        }
        Target::ActivePowerScheme { .. } => ("Opciones de energía".into(), "Plan activo".into()),
        Target::Dns { interface, ipv6 } => {
            (format!("Adaptador {interface}"), format!("DNS IPv{}", if *ipv6 { 6 } else { 4 }))
        }
        Target::StartupTask => ("Programador de tareas".into(), "Inicio con Windows".into()),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotView {
    pub id: i64,
    pub tweak_id: String,
    pub target_kind: &'static str,
    pub location: String,
    pub value_name: String,
    pub previous: String,
    pub applied: Option<String>,
    pub key_created: bool,
    pub status: SnapshotStatus,
    pub error: Option<String>,
    pub app_version: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&Snapshot> for SnapshotView {
    fn from(s: &Snapshot) -> Self {
        let previous = match (s.value_existed, s.value_type, &s.original_data) {
            (true, Some(t), d) => format_value(&s.target, t, d.as_deref().unwrap_or_default()),
            _ if matches!(s.target, Target::Dns { .. }) => dns_label(""),
            _ if !s.key_existed => "(no existía: clave nueva)".to_string(),
            _ => "(no existía)".to_string(),
        };
        let applied = match (s.applied_type, &s.applied_data) {
            (Some(t), d) => Some(format_value(&s.target, t, d.as_deref().unwrap_or_default())),
            _ => None,
        };
        let (location, value_name) = describe_target(&s.target);
        SnapshotView {
            id: s.id,
            tweak_id: s.tweak_id.clone(),
            target_kind: s.target.kind(),
            location,
            value_name,
            previous,
            applied,
            key_created: matches!(s.target, Target::Registry { .. }) && !s.key_existed,
            status: s.status,
            error: s.error.clone(),
            app_version: s.app_version.clone(),
            created_at: s.created_at.clone(),
            updated_at: s.updated_at.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Tests (solo HKCU\Software\KaelOSTest, nunca HKLM)
// ---------------------------------------------------------------------------
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::platform::fake::FakeSystem;

    #[test]
    fn los_tests_no_usan_la_carpeta_de_datos_real() {
        let real = std::env::var_os("APPDATA").expect("APPDATA");
        assert!(!BackupEngine::data_dir().unwrap().starts_with(real));
    }

    use crate::core::settings::tests::Scratch;

    pub(crate) const TEST_ROOT: &str = r"Software\KaelOSTest";

    /// Clave temporal única bajo `TEST_ROOT`, borrada al terminar (aunque el test falle).
    pub(crate) struct TestKey {
        pub path: String,
    }

    impl TestKey {
        pub fn new(name: &str, create: bool) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = format!(r"{TEST_ROOT}\{name}_{nanos}");
            if create {
                RegKey::predef(HKEY_CURRENT_USER).create_subkey(&path).unwrap();
            }
            Self { path }
        }
        pub fn key(&self) -> RegKey {
            RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey_with_flags(&self.path, KEY_ALL_ACCESS)
                .unwrap()
        }
        pub fn exists(&self) -> bool {
            RegKey::predef(HKEY_CURRENT_USER).open_subkey(&self.path).is_ok()
        }
        pub fn target(&self, value: &str) -> Target {
            Target::registry(Hive::HKCU, &self.path, value)
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.path);
        }
    }

    fn write_dword(k: &TestKey, name: &str, v: u32) {
        k.key().set_value(name, &v).unwrap();
    }

    #[test]
    fn canonical_key_ignora_mayusculas_y_barras() {
        let a = Target::registry(Hive::HKLM, r"\SYSTEM\CurrentControlSet\", "Start");
        let b = Target::registry(Hive::HKLM, r"system\currentcontrolset", "START");
        assert_eq!(a.canonical_key(), b.canonical_key());
        assert_eq!(a.canonical_key(), r"reg:HKLM\system\currentcontrolset|start");
    }

    #[test]
    fn un_destino_un_dueno() {
        let k = TestKey::new("dueno", true);
        let backup = BackupEngine::open_in_memory().unwrap();
        backup.snapshot_before_apply("tweak.a", &k.target("V")).unwrap();
        match backup.snapshot_before_apply("tweak.b", &k.target("v")) {
            Err(BackupError::TargetOwned { owner, .. }) => assert_eq!(owner, "tweak.a"),
            other => panic!("se esperaba TargetOwned, llegó {other:?}"),
        }
    }

    #[test]
    fn la_copia_previa_conserva_las_cinco_ultimas() {
        let dir = std::env::temp_dir().join(format!("KaelOSTest-copias-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ajena = dir.join("backups.manual.db");
        std::fs::write(&ajena, b"no es nuestra").unwrap();
        let k = TestKey::new("copias", true);
        let backup = BackupEngine::open_path(&dir.join("backups.db")).unwrap();
        backup.snapshot_before_apply("tweak.a", &k.target("V")).unwrap();

        let mut last = None;
        for _ in 0..7 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            last = backup.archive().unwrap();
        }
        let copies = std::fs::read_dir(&dir)
            .unwrap()
            .filter(|e| is_archive_name(&e.as_ref().unwrap().file_name().to_string_lossy()))
            .count();
        assert_eq!(copies, ARCHIVES_KEPT);
        assert!(ajena.exists() && dir.join("backups.db").exists());
        let copy = BackupEngine::open_path(&last.unwrap()).unwrap();
        assert_eq!(copy.history(10).unwrap().len(), 1, "la copia es legible y completa");

        drop((copy, backup));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(BackupEngine::open_in_memory().unwrap().archive().unwrap().is_none());
    }

    #[test]
    fn snapshot_many_es_atomico() {
        let k = TestKey::new("many_atomico", true);
        let backup = BackupEngine::open_in_memory().unwrap();
        backup.snapshot_before_apply("otro.tweak", &k.target("B")).unwrap();
        let res = backup.snapshot_many("multi", &[k.target("A"), k.target("B")]);
        assert!(matches!(res, Err(BackupError::TargetOwned { .. })));
        assert!(
            backup.active_snapshot(&k.target("A")).unwrap().is_none(),
            "la transacción debía deshacer también el snapshot de A"
        );
    }

    /// Un fallo parcial en un tweak multi-destino restaura todo.
    #[test]
    fn fallo_parcial_restaura_todo() {
        let k = TestKey::new("fallo_parcial", true);
        write_dword(&k, "A", 10);
        write_dword(&k, "B", 20);
        let backup = BackupEngine::open_in_memory().unwrap();
        let targets = [k.target("A"), k.target("B"), k.target("C")];
        let snaps = backup.snapshot_many("multi", &targets).unwrap();

        // Se escriben A y B; C "falla" (error inyectado).
        write_dword(&k, "A", 1);
        write_dword(&k, "B", 1);
        backup.abort_many(&snaps, "error inyectado en C").unwrap();

        assert_eq!(k.key().get_value::<u32, _>("A").unwrap(), 10);
        assert_eq!(k.key().get_value::<u32, _>("B").unwrap(), 20);
        assert!(k.key().get_raw_value("C").is_err());
        for s in &snaps {
            let s = backup.get(s.id).unwrap();
            assert_eq!(s.status, SnapshotStatus::Failed);
            assert_eq!(s.error.as_deref(), Some("error inyectado en C"));
        }
    }

    #[test]
    fn recover_pending_antes_de_escribir() {
        let k = TestKey::new("pending_antes", true);
        write_dword(&k, "V", 7);
        let backup = BackupEngine::open_in_memory().unwrap();
        let snap = backup.snapshot_before_apply("t", &k.target("V")).unwrap();

        let rec = backup.recover_pending().unwrap();
        assert_eq!(rec.len(), 1);
        let s = backup.get(snap.id).unwrap();
        assert_eq!(s.status, SnapshotStatus::Failed);
        assert_eq!(s.error.as_deref(), Some("interrupted_before_write"));
        assert_eq!(k.key().get_value::<u32, _>("V").unwrap(), 7);
    }

    #[test]
    fn recover_pending_despues_de_escribir() {
        let k = TestKey::new("pending_despues", true);
        write_dword(&k, "V", 7);
        let backup = BackupEngine::open_in_memory().unwrap();
        let snap = backup.snapshot_before_apply("t", &k.target("V")).unwrap();
        write_dword(&k, "V", 1); // simulamos que se escribió y la app murió

        backup.recover_pending().unwrap();
        let s = backup.get(snap.id).unwrap();
        assert_eq!(s.error.as_deref(), Some("interrupted_after_write"));
        assert_eq!(k.key().get_value::<u32, _>("V").unwrap(), 7);
    }

    #[test]
    fn recover_pending_clave_creada_sin_valor() {
        let parent = TestKey::new("pending_clave", true);
        let child = format!(r"{}\Nueva\Sub", parent.path);
        let target = Target::registry(Hive::HKCU, &child, "V");
        let backup = BackupEngine::open_in_memory().unwrap();
        backup.snapshot_before_apply("t", &target).unwrap();
        // La app creó la clave pero murió antes de escribir el valor.
        RegKey::predef(HKEY_CURRENT_USER).create_subkey(&child).unwrap();

        backup.recover_pending().unwrap();
        let nueva = format!(r"{}\Nueva", parent.path);
        assert!(RegKey::predef(HKEY_CURRENT_USER).open_subkey(&nueva).is_err());
        assert!(parent.exists());
    }

    #[test]
    fn no_borra_claves_con_contenido_ajeno() {
        let parent = TestKey::new("ajeno", true);
        let child = format!(r"{}\Nuestra", parent.path);
        let target = Target::registry(Hive::HKCU, &child, "V");
        let backup = BackupEngine::open_in_memory().unwrap();
        let snap = backup.snapshot_before_apply("t", &target).unwrap();
        assert!(!snap.key_existed);
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&child).unwrap();
        key.set_value("V", &1u32).unwrap();
        key.set_value("DeOtroPrograma", &5u32).unwrap();
        backup.mark_applied(&snap).unwrap();

        backup.restore(&snap).unwrap();
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(&child).expect("no debía borrarse");
        assert!(key.get_raw_value("V").is_err());
        assert_eq!(key.get_value::<u32, _>("DeOtroPrograma").unwrap(), 5);
    }

    #[test]
    fn restore_all_en_orden_inverso_y_no_dos_veces() {
        let k = TestKey::new("restore_all", true);
        write_dword(&k, "A", 1);
        write_dword(&k, "B", 2);
        let backup = BackupEngine::open_in_memory().unwrap();
        for (name, val) in [("A", 100u32), ("B", 200)] {
            let s = backup.snapshot_before_apply("t", &k.target(name)).unwrap();
            write_dword(&k, name, val);
            backup.mark_applied(&s).unwrap();
        }
        let summary = backup.restore_all().unwrap();
        assert_eq!(summary.restored.len(), 2);
        assert!(summary.restored[0] > summary.restored[1], "orden inverso");
        assert_eq!(k.key().get_value::<u32, _>("A").unwrap(), 1);
        assert_eq!(k.key().get_value::<u32, _>("B").unwrap(), 2);

        let id = summary.restored[0];
        assert!(matches!(backup.restore_by_id(id), Err(BackupError::NotRestorable { .. })));
    }

    /// Un `backups.db` de una versión anterior con filas de ajustes que ya no
    /// existen en el catálogo (WinLock y Alt+Tab propio) se abre, se lista y se restaura entero.
    /// Una fila escrita por otro programa en `backups.db` no llega al Registro ni a los servicios.
    #[test]
    fn una_fila_manipulada_no_se_ejecuta() {
        let sys = Arc::new(FakeSystem::new("fila_manipulada"));
        sys.mem().services.insert("vgc".into(), ServiceConfig { start_type: 2, delayed_auto: false, running: true });
        let before = (sys.dump_registry(), sys.mem().clone());
        let engine = BackupEngine::open_in_memory_with(sys.clone()).unwrap();
        for (status, kind, hive, path, value, data) in [
            ("pending", "registry", Some("HKLM"), r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", Some("x"), utf16_bytes("mal.exe")),
            ("applied", "registry", Some("HKLM"), r"SYSTEM\CurrentControlSet\Services\vgc", Some("ImagePath"), utf16_bytes("mal.exe")),
            ("applied", "service", None, "vgc", None, br#"{"start_type":4,"delayed_auto":false,"running":false}"#.to_vec()),
        ] {
            engine
                .conn()
                .execute(
                    "INSERT INTO snapshots (tweak_id, target_kind, target_key, hive, path, value_name, key_existed,
                         value_existed, value_type, original_data, status, app_version)
                     VALUES ('system.gamemode.enable', ?1, ?2, ?3, ?4, ?5, 1, 1, 1, ?6, ?7, 'x')",
                    params![kind, path, hive, path, value, data, status],
                )
                .unwrap();
        }
        assert!(engine.recover_pending().unwrap().is_empty());
        let summary = engine.restore_all().unwrap();
        assert!(summary.restored.is_empty(), "{summary:?}");
        assert_eq!((sys.dump_registry(), sys.mem().clone()), before);
        let target = Target::Service { name: "vgc".into() };
        assert!(matches!(engine.snapshot_before_apply("x", &target), Err(BackupError::UnknownTarget(_))));
    }

    #[test]
    fn filas_de_ajustes_retirados_siguen_restaurandose() {
        use crate::core::tweaks::catalog::HANDLERS;
        const GONE: [&str; 2] = ["ui.shell.winlock", "ui.shell.alttab"];
        assert!(HANDLERS.iter().all(|t| !GONE.contains(&t.id())), "siguen en el catálogo");

        let dir = Scratch::new("retirados");
        let db = dir.0.join(DB_NAME);
        let k = TestKey::new("retirados", true);
        write_dword(&k, "AltTab", 0); // existía antes; BlockWinKeyInGames no
        {
            let old = BackupEngine::open_path(&db).unwrap();
            for (id, name) in [(GONE[0], "BlockWinKeyInGames"), (GONE[1], "AltTab")] {
                let s = old.snapshot_before_apply(id, &k.target(name)).unwrap();
                write_dword(&k, name, 1);
                old.mark_applied(&s).unwrap();
            }
        }

        let engine = BackupEngine::open_path(&db).unwrap(); // la versión nueva lo reabre
        let ids: Vec<String> = engine.history(10).unwrap().into_iter().map(|s| s.tweak_id).collect();
        assert!(GONE.iter().all(|g| ids.iter().any(|i| i == g)), "historial: {ids:?}");
        assert_eq!(engine.restore_all().unwrap().restored.len(), 2);
        assert_eq!(k.key().get_value::<u32, _>("AltTab").unwrap(), 0);
        assert!(k.key().get_value::<u32, _>("BlockWinKeyInGames").is_err(), "no existía: se borra");
    }

    #[test]
    fn historial_muestra_valor_anterior_y_aplicado() {
        let k = TestKey::new("historial", true);
        write_dword(&k, "V", 7);
        let backup = BackupEngine::open_in_memory().unwrap();
        let s = backup.snapshot_before_apply("t", &k.target("V")).unwrap();
        write_dword(&k, "V", 1);
        backup.mark_applied(&s).unwrap();

        let view = SnapshotView::from(&backup.history(10).unwrap()[0]);
        assert_eq!(view.previous, "REG_DWORD 0x00000007 (7)");
        assert_eq!(view.applied.as_deref(), Some("REG_DWORD 0x00000001 (1)"));
        assert_eq!(view.status, SnapshotStatus::Applied);
    }

    #[test]
    fn base_en_disco_persiste_y_migra() {
        let dir = std::env::temp_dir().join(format!(
            "kael_backup_test_{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("backups.db");
        {
            let e = BackupEngine::open_path(&db).unwrap();
            e.record_restore_point("sr_api", "created", Some(42), "ok").unwrap();
        }
        let e = BackupEngine::open_path(&db).unwrap();
        let points = e.restore_points(10).unwrap();
        assert_eq!((points.len(), points[0].sequence), (1, Some(42)));
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migracion_desde_v2_conserva_el_historial() {
        let dir = std::env::temp_dir().join(format!(
            "kael_migracion_test_{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("backups.db");
        {
            // Base tal como la dejó la versión de esquema 2.
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE snapshots (
                   id INTEGER PRIMARY KEY AUTOINCREMENT, tweak_id TEXT NOT NULL,
                   target_kind TEXT NOT NULL CHECK (target_kind IN ('registry','service','power_setting','power_scheme')),
                   target_key TEXT NOT NULL, hive TEXT, path TEXT, value_name TEXT,
                   key_existed INTEGER NOT NULL DEFAULT 1, created_key_root TEXT, value_existed INTEGER NOT NULL,
                   value_type INTEGER, original_data BLOB,
                   status TEXT NOT NULL CHECK (status IN ('pending','applied','failed','reverted')),
                   error TEXT, app_version TEXT NOT NULL,
                   created_at TEXT NOT NULL DEFAULT 'a', updated_at TEXT NOT NULL DEFAULT 'a');
                 ALTER TABLE snapshots ADD COLUMN applied_type INTEGER;
                 ALTER TABLE snapshots ADD COLUMN applied_data BLOB;
                 CREATE TABLE restore_points (id INTEGER PRIMARY KEY AUTOINCREMENT, created_at TEXT NOT NULL DEFAULT 'a',
                   method TEXT NOT NULL, outcome TEXT NOT NULL, sequence INTEGER, message TEXT NOT NULL DEFAULT '');
                 INSERT INTO snapshots (tweak_id, target_kind, target_key, hive, path, value_name, value_existed,
                   value_type, original_data, status, app_version)
                 VALUES ('viejo', 'registry', 'reg:HKCU\\x|v', 'HKCU', 'x', 'v', 1, 4, x'07000000', 'reverted', '0.1.0');
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        }
        let engine = BackupEngine::open_path(&db).unwrap();
        let rows = engine.history(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tweak_id, "viejo");
        assert_eq!(rows[0].original_data.as_deref(), Some(&[7u8, 0, 0, 0][..]));
        engine
            .conn()
            .execute(
                "INSERT INTO snapshots (tweak_id, target_kind, target_key, path, value_name, value_existed, status, app_version)
                 VALUES ('nuevo', 'dns', 'dns:{x}|ipv4', '{x}', 'ipv4', 1, 'applied', '0.1.0')",
                [],
            )
            .expect("la v3 admite destinos dns");
        engine
            .conn()
            .execute(
                "INSERT INTO snapshots (tweak_id, target_kind, target_key, value_existed, status, app_version)
                 VALUES ('app.autostart', 'startup_task', 'task:autostart', 0, 'applied', '0.1.0')",
                [],
            )
            .expect("la v4 admite la tarea de inicio");
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const GARBAGE: &[u8] = &[b'x'; 4096];

    /// Motor en disco sobre el sistema falso (`open_path` usa el real).
    fn on_fake(mut engine: BackupEngine, sys: &Arc<FakeSystem>) -> BackupEngine {
        engine.sys = sys.clone();
        engine
    }

    #[test]
    fn base_danada_restaura_desde_la_copia_y_solo_escribe_al_adoptarla() {
        let dir = Scratch::new("recuperacion");
        let db = dir.0.join(DB_NAME);
        let sys = Arc::new(FakeSystem::new("recuperacion"));
        {
            let engine = on_fake(BackupEngine::open_path(&db).unwrap(), &sys);
            let snap = engine.snapshot_before_apply("app.autostart", &Target::StartupTask).unwrap();
            engine.system().set_startup_task(Some("<Task/>")).unwrap();
            engine.mark_applied(&snap).unwrap();
            engine.archive().unwrap().expect("copia en disco");
        }
        std::fs::write(&db, GARBAGE).unwrap();

        let engine = on_fake(BackupEngine::open_resilient(&dir.0).unwrap(), &sys);
        assert!(engine.recovery().is_some());
        assert!(matches!(
            engine.snapshot_before_apply("otro", &Target::StartupTask),
            Err(BackupError::RecoveryMode)
        ));
        assert!(matches!(engine.archive(), Err(BackupError::RecoveryMode)));
        assert_eq!(std::fs::read(&db).unwrap(), GARBAGE, "la base dañada no se toca sin permiso");

        // Restaurar sí se puede: para eso se abre la copia.
        engine.restore_tweak("app.autostart").unwrap();
        assert_eq!(sys.mem().startup_task, None);

        let aside = engine.adopt_recovery().unwrap().expect("había base que apartar");
        assert_eq!(std::fs::read(&aside).unwrap(), GARBAGE, "la dañada se aparta, no se borra");
        assert!(engine.recovery().is_none());
        assert!(matches!(engine.adopt_recovery(), Err(BackupError::NotInRecovery)));
        engine.snapshot_before_apply("app.autostart", &Target::StartupTask).unwrap();
        drop(engine);

        let reopened = BackupEngine::open_resilient(&dir.0).unwrap();
        assert!(reopened.recovery().is_none());
        assert_eq!(reopened.history(10).unwrap().len(), 2);
    }

    #[test]
    fn base_danada_sin_copia_es_un_error_y_no_se_toca() {
        let dir = Scratch::new("sin_copia");
        let db = dir.0.join(DB_NAME);
        std::fs::write(&db, GARBAGE).unwrap();
        assert!(BackupEngine::open_resilient(&dir.0).is_err());
        assert_eq!(std::fs::read(&db).unwrap(), GARBAGE);
    }

    const PROBE_KEY: &str = r"Software\KaelOSTest\Sonda";

    fn probe() -> Target {
        Target::registry(Hive::HKCU, PROBE_KEY, "v")
    }

    /// Dos cambios completos: la tarea de inicio y un valor de Registro.
    fn change_task(engine: &BackupEngine) {
        let snap = engine.snapshot_before_apply("app.autostart", &Target::StartupTask).unwrap();
        engine.system().set_startup_task(Some("<Task/>")).unwrap();
        engine.mark_applied(&snap).unwrap();
    }

    fn change_probe(engine: &BackupEngine, sys: &FakeSystem) {
        let snap = engine.snapshot_before_apply("sonda", &probe()).unwrap();
        sys.seed_key(Hive::HKCU, PROBE_KEY).set_value("v", &1u32).unwrap();
        engine.mark_applied(&snap).unwrap();
    }

    fn recovered(dir: &Path, sys: &Arc<FakeSystem>) -> BackupEngine {
        let engine = on_fake(BackupEngine::open_resilient(dir).unwrap(), sys);
        let recovery = engine.recovery().expect("modo recuperación");
        assert!(recovery.copy.ends_with(MIRROR_NAME), "{}", recovery.copy);
        engine
    }

    #[test]
    fn la_copia_incluye_el_ultimo_lote_y_los_cambios_sueltos() {
        let dir = Scratch::new("espejo");
        let db = dir.0.join(DB_NAME);
        let sys = Arc::new(FakeSystem::new("espejo"));
        let before = (sys.dump_registry(), sys.mem().clone());
        {
            let engine = on_fake(BackupEngine::open_path(&db).unwrap(), &sys);
            sys.seed_key(Hive::HKCU, PROBE_KEY);
            engine.archive().unwrap(); // la copia fechada es anterior a todo
            change_task(&engine);
            change_probe(&engine, &sys);
        }
        std::fs::write(&db, GARBAGE).unwrap();

        let engine = recovered(&dir.0, &sys);
        let summary = engine.restore_all().unwrap();
        assert_eq!((summary.restored.len(), summary.failed.len()), (2, 0));
        assert_eq!(sys.mem().clone(), before.1);
        assert!(!sys.dump_registry().keys().any(|k| k.ends_with("|v")));
    }

    #[test]
    fn restaurar_tambien_actualiza_la_copia() {
        let dir = Scratch::new("espejo_restaurar");
        let db = dir.0.join(DB_NAME);
        let sys = Arc::new(FakeSystem::new("espejo_restaurar"));
        {
            let engine = on_fake(BackupEngine::open_path(&db).unwrap(), &sys);
            change_task(&engine);
            engine.restore_tweak("app.autostart").unwrap();
        }
        // Cambio ajeno posterior: una copia atrasada lo pisaría al restaurar.
        sys.mem().startup_task = Some("<Ajena/>".into());
        std::fs::write(&db, GARBAGE).unwrap();
        assert!(recovered(&dir.0, &sys).restore_all().unwrap().restored.is_empty());
        assert_eq!(sys.mem().startup_task.as_deref(), Some("<Ajena/>"));
    }

    #[test]
    fn interrumpido_y_con_la_base_danada_se_recupera_desde_la_copia() {
        let dir = Scratch::new("espejo_pendiente");
        let db = dir.0.join(DB_NAME);
        let sys = Arc::new(FakeSystem::new("espejo_pendiente"));
        {
            let engine = on_fake(BackupEngine::open_path(&db).unwrap(), &sys);
            engine.snapshot_before_apply("app.autostart", &Target::StartupTask).unwrap();
            engine.system().set_startup_task(Some("<Task/>")).unwrap();
        }
        std::fs::write(&db, GARBAGE).unwrap();
        assert_eq!(recovered(&dir.0, &sys).recover_pending().unwrap().len(), 1);
        assert_eq!(sys.mem().startup_task, None);
    }

    #[test]
    fn sin_poder_escribir_la_copia_no_se_aplica_pero_se_restaura() {
        let dir = Scratch::new("espejo_bloqueado");
        let sys = Arc::new(FakeSystem::new("espejo_bloqueado"));
        let engine = on_fake(BackupEngine::open_path(&dir.0.join(DB_NAME)).unwrap(), &sys);
        change_task(&engine);
        // Una carpeta ocupando el fichero temporal impide escribir la copia.
        std::fs::create_dir_all(dir.0.join(MIRROR_TMP).join("ocupado")).unwrap();

        assert!(engine.snapshot_before_apply("sonda", &probe()).is_err());
        assert!(engine.snapshot_many("sonda", &[probe()]).is_err());
        assert!(engine.active_snapshot(&probe()).unwrap().is_none());
        assert_eq!(engine.restore_tweak("app.autostart").unwrap().restored.len(), 1);
        assert_eq!(sys.mem().startup_task, None);
    }

    #[test]
    fn base_borrada_o_vacia_no_pisa_la_copia() {
        let dir = Scratch::new("espejo_borrada");
        let db = dir.0.join(DB_NAME);
        let sys = Arc::new(FakeSystem::new("espejo_borrada"));
        change_task(&on_fake(BackupEngine::open_path(&db).unwrap(), &sys));

        std::fs::write(&db, b"").unwrap();
        assert_eq!(recovered(&dir.0, &sys).history(10).unwrap().len(), 1);

        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(with_suffix(&db, suffix));
        }
        let engine = recovered(&dir.0, &sys);
        assert_eq!(engine.history(10).unwrap().len(), 1);
        assert_eq!(engine.adopt_recovery().unwrap(), None, "no había nada que apartar");
        drop(engine);
        let reopened = BackupEngine::open_resilient(&dir.0).unwrap();
        assert!(reopened.recovery().is_none());
        assert_eq!(reopened.history(10).unwrap().len(), 1);
    }

    #[test]
    fn destinos_ida_y_vuelta_por_columnas() {
        let id = PowerSettingId { subgroup: 1, setting: 2 };
        for target in [
            Target::registry(Hive::HKLM, r"SYSTEM\X", "V"),
            Target::Service { name: "DiagTrack".into() },
            Target::PowerSetting { scheme: 3, id },
            Target::ActivePowerScheme { managed: 4 },
            Target::Dns { interface: "{abc}".into(), ipv6: true },
        ] {
            let (hive, path, value) = target.columns();
            let back = Target::from_columns(target.kind(), hive.map(String::from), Some(path), value);
            assert_eq!(back, Some(target));
        }
    }

    #[test]
    fn formato_valores() {
        assert_eq!(format_reg_value(4, &1u32.to_le_bytes()), "REG_DWORD 0x00000001 (1)");
        let sz: Vec<u8> = "hola\0".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        assert_eq!(format_reg_value(1, &sz), "REG_SZ \"hola\"");
        assert_eq!(format_reg_value(3, &[0xAB, 0x01]), "REG_BINARY [AB 01]");
    }
}
