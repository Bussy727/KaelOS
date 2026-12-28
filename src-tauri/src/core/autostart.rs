//! Inicio con Windows mediante una tarea programada, tratada como cualquier otro
//! cambio: se respalda antes de registrarla y «Restaurar todo» la quita.

use crate::core::backup::{BackupEngine, Target};
use crate::core::platform::{self, SystemApi};

const OWNER: &str = "app.autostart";

/// Una tarea con privilegios altos solo puede apuntar a un ejecutable que un
/// usuario normal no pueda sustituir: si no, cualquiera ganaría administrador al
/// iniciar sesión.
pub fn eligibility(exe: &str, elevated: bool) -> Result<(), String> {
    if !elevated {
        return Err("Hace falta ejecutar la app como administrador.".into());
    }
    let exe = exe.to_lowercase();
    let protected = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .any(|dir| exe.starts_with(&format!("{}\\", dir.to_lowercase())));
    if protected && !exe.contains("\\..") {
        Ok(())
    } else {
        Err("Instala la aplicación (en «Archivos de programa») para poder iniciarla con Windows.".into())
    }
}

/// Elevada con otra cuenta, la tarea arrancaría para el administrador.
pub fn account_reason(sys: &dyn SystemApi) -> Option<String> {
    sys.foreign_session_user()
        .map(|user| format!("La app se ejecuta con otra cuenta de administrador, no con la de {user}."))
}

pub fn is_enabled(backup: &BackupEngine) -> Result<bool, String> {
    backup.system().startup_task().map(|t| t.is_some()).map_err(|e| e.to_string())
}

pub fn enable(backup: &BackupEngine, exe: &str, elevated: bool) -> Result<(), String> {
    eligibility(exe, elevated)?;
    if let Some(reason) = account_reason(backup.system()) {
        return Err(reason);
    }
    let xml = platform::startup_task_xml(exe).map_err(|e| e.to_string())?;
    write(backup, Some(&xml))
}

pub fn disable(backup: &BackupEngine) -> Result<(), String> {
    let restored = backup.restore_tweak(OWNER).map_err(|e| e.to_string())?;
    if let Some((_, error)) = restored.failed.first() {
        return Err(error.clone());
    }
    // Si ya existía antes de nuestro respaldo, quitarla es un cambio nuevo.
    if is_enabled(backup)? {
        write(backup, None)?;
    }
    Ok(())
}

fn write(backup: &BackupEngine, xml: Option<&str>) -> Result<(), String> {
    let owned = backup.active_snapshot(&Target::StartupTask).map_err(|e| e.to_string())?;
    let fresh = match owned {
        Some(_) => None, // el original ya está guardado
        None => Some(backup.snapshot_before_apply(OWNER, &Target::StartupTask).map_err(|e| e.to_string())?),
    };
    match (backup.system().set_startup_task(xml), fresh) {
        (Ok(()), Some(snap)) => backup.mark_applied(&snap).map_err(|e| e.to_string()),
        (Ok(()), None) => Ok(()),
        (Err(e), snap) => {
            if let Some(snap) = snap {
                backup.abort(&snap, &e.to_string()).map_err(|a| format!("{e}; al restaurar: {a}"))?;
            }
            Err(e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tweaks::catalog::tests::{engine, factory};

    fn installed() -> String {
        format!(r"{}\KaelOS\kael_optimizer.exe", std::env::var("ProgramFiles").unwrap())
    }

    #[test]
    fn solo_desde_una_carpeta_protegida_y_elevado() {
        assert!(eligibility(&installed(), true).is_ok());
        assert!(eligibility(&installed(), false).is_err());
        let escape = format!(r"{}\..\Users\x\app.exe", std::env::var("ProgramFiles").unwrap());
        for exe in [r"C:\Users\x\Downloads\kael_optimizer.exe", r"C:\Program FilesFalsos\a.exe", escape.as_str()] {
            assert!(eligibility(exe, true).is_err(), "{exe}");
        }
    }

    #[test]
    fn con_otra_cuenta_no_se_registra_la_tarea() {
        let mut sys = factory("autostart_otra_cuenta");
        std::sync::Arc::get_mut(&mut sys).unwrap().session_user = Some(r"PC\Jugador".into());
        let backup = engine(&sys);
        assert!(enable(&backup, &installed(), true).unwrap_err().contains("Jugador"));
        assert!(!is_enabled(&backup).unwrap());
        assert!(backup.history(10).unwrap().is_empty());
    }

    #[test]
    fn activar_y_desactivar_deja_todo_como_estaba() {
        let sys = factory("autostart");
        let backup = engine(&sys);
        enable(&backup, &installed(), true).unwrap();
        enable(&backup, &installed(), true).unwrap();
        assert!(is_enabled(&backup).unwrap());
        assert_eq!(backup.history(10).unwrap().len(), 1);
        disable(&backup).unwrap();
        assert!(!is_enabled(&backup).unwrap());
        disable(&backup).unwrap();
    }

    #[test]
    fn restaurar_todo_quita_la_tarea_y_respeta_una_previa() {
        let sys = factory("autostart_restaurar");
        let backup = engine(&sys);
        enable(&backup, &installed(), true).unwrap();
        assert!(backup.restore_all().unwrap().failed.is_empty());
        assert!(!is_enabled(&backup).unwrap());

        sys.mem().startup_task = Some("<Task>previa</Task>".into());
        enable(&backup, &installed(), true).unwrap();
        backup.restore_all().unwrap();
        // La nuestra, no el XML guardado: `backups.db` lo puede modificar cualquier programa.
        assert_eq!(sys.mem().startup_task.as_deref(), Some("<Task>propia</Task>"));
        disable(&backup).unwrap();
        assert!(!is_enabled(&backup).unwrap(), "desactivar quita también una tarea previa");
    }
}
