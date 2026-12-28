//! Diagnóstico en `%LOCALAPPDATA%\KaelOS\shell.log`: hora, severidad, módulo y, en los fallos de
//! Win32/COM, el código (`HRESULT`; para Win32, `0x8007xxxx` lleva `GetLastError` en sus 16 bits).
//! Una línea igual a la anterior no se repite: un fallo en cada pintado no llena el disco.

use std::io::Write;
use std::panic::Location;
use std::sync::Mutex;
use windows::core::Error;

const MAX_BYTES: u64 = 256 * 1024;
static LAST: Mutex<String> = Mutex::new(String::new());

#[track_caller]
fn put(level: &str, msg: &str) {
    let file = Location::caller().file();
    let module = file.rsplit(['/', '\\']).next().unwrap_or(file).trim_end_matches(".rs");
    let line = format!("{level:<5} {module}: {msg}");
    // `try_lock`: el gancho de pánico puede llegar con el candado cogido.
    if let Ok(mut last) = LAST.try_lock() {
        if *last == line {
            return;
        }
        last.clone_from(&line);
    }
    let Ok(base) = std::env::var("LOCALAPPDATA") else { return };
    let dir = std::path::Path::new(&base).join("KaelOS");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("shell.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, dir.join("shell.old.log"));
    }
    // SAFETY: sin parámetros; devuelve la hora por valor.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        // Una sola escritura por línea: en modo «append» no se mezcla con otra copia del shell.
        let text = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}  {line}\n", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
        let _ = f.write_all(text.as_bytes());
    }
}

#[track_caller]
pub fn info(msg: &str) {
    put("INFO", msg);
}

#[track_caller]
pub fn warn(msg: &str) {
    put("WARN", msg);
}

#[track_caller]
pub fn error(msg: &str) {
    put("ERROR", msg);
}

/// Fallo con `HRESULT`.
#[track_caller]
pub fn hr(what: &str, e: &Error) {
    put("ERROR", &format!("{what}: HRESULT 0x{:08X} {}", e.code().0, e.message()));
}

/// Fallo de una llamada Win32 que solo devuelve «no»: se lee `GetLastError` en el momento.
#[track_caller]
pub fn last(what: &str) {
    hr(what, &Error::from_thread());
}

/// Deja pasar el resultado y anota el error con quién lo pidió.
#[track_caller]
pub fn check<T>(what: &str, r: windows::core::Result<T>) -> windows::core::Result<T> {
    if let Err(e) = &r {
        hr(what, e);
    }
    r
}
