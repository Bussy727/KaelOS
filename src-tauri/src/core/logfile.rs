//! `optimizer.log` en `%APPDATA%\KaelOS`: lo que la app hace sin que el
//! usuario esté mirando (Game Booster, bandeja, arranque). Sin telemetría: no sale
//! del equipo. Sin `init()` (tests) no escribe nada.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::System::SystemInformation::GetLocalTime;

const MAX_BYTES: u64 = 512 * 1024;
const FILE_NAME: &str = "optimizer.log";

static TARGET: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn init(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    *TARGET.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join(FILE_NAME));
}

pub fn info(message: &str) {
    let target = TARGET.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(path) = target.as_deref() {
        // Un fallo al registrar nunca interrumpe lo que se estaba haciendo.
        let _ = append(path, &timestamp(), message);
    }
}

/// Últimas líneas, de la más antigua a la más reciente.
pub fn tail(lines: usize) -> Vec<String> {
    let target = TARGET.lock().unwrap_or_else(|e| e.into_inner());
    target.as_deref().map_or_else(Vec::new, |p| read_tail(p, lines))
}

fn read_tail(path: &Path, lines: usize) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].iter().map(|l| l.to_string()).collect()
}

/// Una línea por mensaje; al superar el límite se conserva solo el fichero anterior.
fn append(path: &Path, stamp: &str, message: &str) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= MAX_BYTES) {
        let old = path.with_extension("log.1");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(path, old)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{stamp} {}", message.replace(['\r', '\n'], " "))
}

fn timestamp() -> String {
    // SAFETY: sin parámetros; devuelve la hora por valor.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings::tests::Scratch;

    #[test]
    fn rota_y_no_deja_saltos_de_linea() {
        let dir = Scratch::new("log");
        let path = dir.0.join(FILE_NAME);
        append(&path, "t", "una\r\ndos").unwrap();
        assert_eq!(read_tail(&path, 10), ["t una  dos"]);

        std::fs::write(&path, vec![b'x'; MAX_BYTES as usize]).unwrap();
        append(&path, "t", "nueva").unwrap();
        assert_eq!(read_tail(&path, 10), ["t nueva"]);
        assert!(path.with_extension("log.1").exists());
    }
}
