//! Puntos de restauración de Windows (complementan a `backups.db`, no lo sustituyen).
//!
//! 1. API nativa `SRSetRestorePointW` (sin shells).
//! 2. Si falla por un motivo distinto de "Protección del sistema desactivada",
//!    respaldo con `Checkpoint-Computer` (una de las dos excepciones de shell
//!    permitidas): ruta absoluta de PowerShell, script literal sin datos del
//!    usuario, `-NoProfile -NonInteractive` y `CREATE_NO_WINDOW`.

use crate::core::system::is_elevated;
use crate::core::wmi;
use serde::Serialize;
use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::Restore::{
    SRSetRestorePointW, BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE, MODIFY_SETTINGS, RESTOREPOINTINFOW,
    STATEMGRSTATUS,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Crear un punto tarda normalmente menos de un minuto.
const CHECKPOINT_TIMEOUT: Duration = Duration::from_secs(180);
const ERROR_SERVICE_DISABLED: u32 = 1058;
const ERROR_ACCESS_DENIED: u32 = 5;
pub const DESCRIPTION: &str = "KaelOS - antes de aplicar optimizaciones";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Created,
    /// Windows no crea otro punto si ya hay uno de las últimas 24 h
    /// (`SystemRestorePointCreationFrequency`, 1440 min por defecto).
    SkippedRecent,
    /// La API aceptó la petición pero WMI no pudo confirmar el punto.
    Unverified,
    Disabled,
    NotElevated,
    Failed,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Created => "created",
            Outcome::SkippedRecent => "skipped_recent",
            Outcome::Unverified => "unverified",
            Outcome::Disabled => "disabled",
            Outcome::NotElevated => "not_elevated",
            Outcome::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePointResult {
    pub outcome: Outcome,
    pub method: &'static str,
    pub sequence: Option<i64>,
    pub message: String,
}

/// Etapas para la barra de progreso de la UI.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Checking,
    Creating,
    Verifying,
    Fallback,
}

/// Crea el punto de restauración. Bloqueante (puede tardar 10–60 s):
/// llamar desde un hilo de trabajo, nunca desde el hilo de la UI.
pub fn create(progress: impl Fn(Stage, &str)) -> RestorePointResult {
    progress(Stage::Checking, "Comprobando privilegios de administrador…");
    if !is_elevated() {
        return RestorePointResult {
            outcome: Outcome::NotElevated,
            method: "none",
            sequence: None,
            message: "Se necesitan privilegios de administrador (la versión de desarrollo corre como asInvoker)."
                .into(),
        };
    }

    // Foto de los puntos existentes ANTES de la llamada: SRSetRestorePointW
    // devuelve éxito y el número del ÚLTIMO punto existente cuando Windows omite
    // el nuevo por el límite de 24 h. Solo cuenta como creado un número mayor
    // que el máximo previo y con nuestra descripción.
    let before = list_restore_points();

    progress(Stage::Creating, "Creando punto de restauración con la API de Windows…");
    match sr_set_restore_point(DESCRIPTION) {
        Ok(seq) => {
            progress(Stage::Verifying, "Comprobando en Windows que el punto existe…");
            let verdict = match &before {
                Err(e) => Err(e.clone()),
                Ok(points) => verify_with_retries(max_sequence(points), seq),
            };
            match verdict {
                Ok(Verdict::Created) => RestorePointResult {
                    outcome: Outcome::Created,
                    method: "sr_api",
                    sequence: Some(seq),
                    message: format!("Punto de restauración #{seq} creado y comprobado."),
                },
                Ok(Verdict::Reused { description }) => RestorePointResult {
                    outcome: Outcome::SkippedRecent,
                    method: "sr_api",
                    sequence: None,
                    message: format!(
                        "Windows no creó un punto nuevo: ya existe uno de las últimas 24 horas{}. \
                         Ese punto sigue disponible en Restaurar sistema.",
                        description.map(|d| format!(" («{d}»)")).unwrap_or_default()
                    ),
                },
                Err(e) => RestorePointResult {
                    outcome: Outcome::Unverified,
                    method: "sr_api",
                    sequence: Some(seq),
                    message: format!(
                        "Windows aceptó la petición, pero no se pudo comprobar si creó un punto nuevo ({e}). \
                         Revísalo en Restaurar sistema (rstrui.exe)."
                    ),
                },
            }
        }
        Err(ERROR_SERVICE_DISABLED) => RestorePointResult {
            outcome: Outcome::Disabled,
            method: "sr_api",
            sequence: None,
            message: "La Protección del sistema está desactivada en la unidad del sistema. \
                      Actívala en Propiedades del sistema → Protección del sistema."
                .into(),
        },
        Err(code) => {
            progress(Stage::Fallback, "Reintentando con Checkpoint-Computer…");
            let mut r = checkpoint_computer();
            if r.outcome == Outcome::Failed {
                r.message = format!("API nativa: error Win32 {code}. PowerShell: {}", r.message);
            }
            r
        }
    }
}

fn sr_set_restore_point(description: &str) -> Result<i64, u32> {
    let mut info = RESTOREPOINTINFOW { dwEventType: BEGIN_SYSTEM_CHANGE, dwRestorePtType: MODIFY_SETTINGS, ..Default::default() };
    let mut desc = [0u16; 256];
    for (slot, ch) in desc.iter_mut().zip(description.encode_utf16().take(255)) {
        *slot = ch;
    }
    info.szDescription = desc;

    let mut status = STATEMGRSTATUS::default();
    // SAFETY: `info` y `status` viven durante la llamada, y el texto acaba en 0.
    let ok = unsafe { SRSetRestorePointW(&info, &mut status) }.as_bool();
    // Structs `packed(1)`: copiar los campos por valor, nunca tomar referencias.
    let code = status.nStatus.0;
    let seq = status.llSequenceNumber;
    if !ok {
        return Err(if code == 0 { ERROR_ACCESS_DENIED } else { code });
    }

    info.dwEventType = END_SYSTEM_CHANGE;
    info.llSequenceNumber = seq;
    let mut end_status = STATEMGRSTATUS::default();
    // SAFETY: como arriba, con el número que ha dado Windows.
    let _ = unsafe { SRSetRestorePointW(&info, &mut end_status) };
    Ok(seq)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingPoint {
    pub sequence: i64,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Created,
    /// Windows devolvió un punto que ya existía (o ninguno nuevo apareció).
    Reused { description: Option<String> },
}

fn max_sequence(points: &[ExistingPoint]) -> Option<i64> {
    points.iter().map(|p| p.sequence).max()
}

/// Decisión pura (testeable sin WMI): creado solo si `seq` es posterior a
/// todo lo que había antes y el punto existe ahora con nuestra descripción.
pub fn classify(before_max: Option<i64>, seq: i64, after: &[ExistingPoint]) -> Verdict {
    let found = after.iter().find(|p| p.sequence == seq);
    let is_new = before_max.is_none_or(|m| seq > m);
    match found {
        Some(p) if is_new && p.description == DESCRIPTION => Verdict::Created,
        Some(p) => Verdict::Reused { description: Some(p.description.clone()) },
        None => Verdict::Reused { description: None },
    }
}

/// El punto puede tardar un instante en aparecer en WMI tras END_SYSTEM_CHANGE.
fn verify_with_retries(before_max: Option<i64>, seq: i64) -> Result<Verdict, String> {
    let mut verdict = Verdict::Reused { description: None };
    for attempt in 0..3 {
        verdict = classify(before_max, seq, &list_restore_points()?);
        if verdict == Verdict::Created || before_max.is_some_and(|m| seq <= m) {
            break; // creado, o número antiguo: esperar no cambiará nada
        }
        if attempt < 2 {
            std::thread::sleep(std::time::Duration::from_millis(800));
        }
    }
    Ok(verdict)
}

/// Lee `root\default:SystemRestore` (solo lectura). Requiere elevación.
pub fn list_restore_points() -> Result<Vec<ExistingPoint>, String> {
    wmi::query(r"ROOT\DEFAULT", "SELECT SequenceNumber, Description FROM SystemRestore", |row| {
        Ok(ExistingPoint {
            sequence: wmi::get_i64(row, w!("SequenceNumber"))?,
            description: wmi::get_string(row, w!("Description"))?,
        })
    })
}

fn checkpoint_computer() -> RestorePointResult {
    // Script fijo: no se interpola nada. exit 2 = Windows avisó de que ya hay
    // un punto reciente (advertencia de la frecuencia de 1440 min).
    const SCRIPT: &str = "$ErrorActionPreference='Stop'; \
        Checkpoint-Computer -Description 'KaelOS - antes de aplicar optimizaciones' \
        -RestorePointType MODIFY_SETTINGS -WarningVariable w -WarningAction SilentlyContinue; \
        if ($w) { exit 2 } else { exit 0 }";

    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let ps = std::path::PathBuf::from(system_root)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");

    let output = Command::new(ps)
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|child| wait_at_most(child, CHECKPOINT_TIMEOUT));

    let (outcome, message) = match output {
        Ok(o) if o.status.code() == Some(0) => (Outcome::Created, "Punto de restauración creado.".to_string()),
        Ok(o) if o.status.code() == Some(2) => (
            Outcome::SkippedRecent,
            "Windows no creó otro punto: ya existe uno de las últimas 24 horas.".to_string(),
        ),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            let msg: String = err.trim().chars().take(400).collect();
            (Outcome::Failed, if msg.is_empty() { format!("código {:?}", o.status.code()) } else { msg })
        }
        Err(e) => (Outcome::Failed, format!("PowerShell: {e}")),
    };
    RestorePointResult { outcome, method: "checkpoint_computer", sequence: None, message }
}

/// Espera a que termine y, si no lo hace a tiempo, lo cierra: WMI puede quedarse colgado y la
/// app no debe esperarlo para siempre.
fn wait_at_most(mut child: Child, limit: Duration) -> io::Result<Output> {
    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("sin respuesta en {} s", limit.as_secs())));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    child.wait_with_output()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_proceso_colgado_no_bloquea_la_app() {
        let start = Instant::now();
        let ping = |n: &str| Command::new("ping").args(["-n", n, "127.0.0.1"]).creation_flags(CREATE_NO_WINDOW).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        assert_eq!(wait_at_most(ping("30"), Duration::from_millis(300)).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(wait_at_most(ping("1"), Duration::from_secs(10)).unwrap().status.success());
    }

    fn p(sequence: i64, description: &str) -> ExistingPoint {
        ExistingPoint { sequence, description: description.into() }
    }

    /// Humo de la cadena COM/WMI. Sin elevación WMI devuelve "Acceso denegado"
    /// (Err, aceptable); elevado, debe listar sin fallar.
    #[test]
    fn wmi_lista_sin_romper_com() {
        match list_restore_points() {
            Ok(points) => assert!(points.iter().all(|p| p.sequence > 0)),
            Err(e) => assert!(e.starts_with("WMI:"), "{e}"),
        }
    }

    /// Caso real: Windows Update creó #76 y la API devolvió
    /// #76 con "éxito" sin crear nada. No puede contar como creado.
    #[test]
    fn secuencia_existente_no_cuenta_como_creada() {
        let before = [p(75, "Antiguo"), p(76, "Windows Update")];
        let v = classify(max_sequence(&before), 76, &before);
        assert_eq!(v, Verdict::Reused { description: Some("Windows Update".into()) });
    }

    #[test]
    fn punto_nuevo_con_nuestra_descripcion_es_creado() {
        let before = [p(76, "Windows Update")];
        let after = [p(76, "Windows Update"), p(77, DESCRIPTION)];
        assert_eq!(classify(max_sequence(&before), 77, &after), Verdict::Created);
    }

    #[test]
    fn punto_nuevo_ajeno_no_es_nuestro() {
        let before = [p(76, "Windows Update")];
        let after = [p(77, "Instalador de otro programa")];
        assert!(matches!(classify(max_sequence(&before), 77, &after), Verdict::Reused { .. }));
    }

    #[test]
    fn sin_puntos_previos_y_nuevo_es_creado() {
        assert_eq!(classify(None, 1, &[p(1, DESCRIPTION)]), Verdict::Created);
    }

    #[test]
    fn numero_que_no_aparece_no_es_creado() {
        assert_eq!(classify(Some(76), 77, &[p(76, "Windows Update")]), Verdict::Reused { description: None });
    }
}
