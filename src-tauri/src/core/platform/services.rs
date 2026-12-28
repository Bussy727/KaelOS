//! Servicios de Windows vía SCM. Lista de exclusión obligatoria: ningún servicio
//! o driver anti-cheat se puede modificar desde aquí.

use super::{ServiceConfig, SERVICE_AUTO};
use std::io;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW,
    QueryServiceConfig2W, QueryServiceConfigW, QueryServiceStatus, StartServiceW, ENUM_SERVICE_TYPE, QUERY_SERVICE_CONFIGW,
    SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONTROL_STOP,
    SERVICE_DELAYED_AUTO_START_INFO, SERVICE_ERROR, SERVICE_NO_CHANGE, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_START, SERVICE_START_TYPE, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED,
};

const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// Servicios y drivers anti-cheat (y cualquiera que lleve su nombre).
pub fn is_protected_service(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["vgc", "vgk", "beservice", "bedaisy"].contains(&n.as_str())
        || n.starts_with("ace-") // ACE (AntiCheatExpert): ACE-GAME, ACE-BASE…
        || ["easyanticheat", "faceit", "eaanticheat", "anticheat", "randgrid"].iter().any(|p| n.contains(p))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn io_error(e: windows::core::Error) -> io::Error {
    // HRESULT_FROM_WIN32 → código Win32 original (para mensajes y `ErrorKind`).
    let code = e.code().0 as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(e.message())
    }
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: es nuestro y se cierra solo aquí.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// `Ok(None)` si el servicio no existe.
fn open(name: &str, access: u32) -> io::Result<Option<(Handle, Handle)>> {
    // SAFETY: los nulos son el equipo local y la base de datos por defecto.
    let manager = Handle(unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }.map_err(io_error)?);
    let wide = wide(name);
    // SAFETY: `wide` acaba en 0 y vive durante la llamada.
    match unsafe { OpenServiceW(manager.0, PCWSTR(wide.as_ptr()), access) } {
        Ok(h) => Ok(Some((Handle(h), manager))),
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
        Err(e) => Err(io_error(e)),
    }
}

fn open_for_write(name: &str, access: u32) -> io::Result<(Handle, Handle)> {
    if is_protected_service(name) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("`{name}` es un servicio anti-cheat: no se toca")));
    }
    open(name, access)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("el servicio `{name}` no existe")))
}

fn status(service: &Handle) -> io::Result<SERVICE_STATUS> {
    let mut s = SERVICE_STATUS::default();
    // SAFETY: `service` está abierto y `s` vive durante la llamada.
    unsafe { QueryServiceStatus(service.0, &mut s) }.map_err(io_error)?;
    Ok(s)
}

pub(super) fn config(name: &str) -> io::Result<Option<ServiceConfig>> {
    let Some((service, _manager)) = open(name, SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS)? else {
        return Ok(None);
    };
    let mut needed = 0u32;
    // La primera llamada solo informa el tamaño.
    // SAFETY: sin búfer, solo escribe `needed`.
    let _ = unsafe { QueryServiceConfigW(service.0, None, 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    // Vec<u64> garantiza la alineación de la estructura.
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    let ptr = buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
    // SAFETY: `ptr` apunta a `needed` bytes de `buf`, alineados a 8.
    unsafe { QueryServiceConfigW(service.0, Some(ptr), needed, &mut needed) }.map_err(io_error)?;
    // SAFETY: la llamada anterior ha rellenado la estructura, y `buf` sigue vivo.
    let start_type = unsafe { (*ptr).dwStartType }.0;

    let delayed_auto = start_type == SERVICE_AUTO && delayed_flag(&service)?;
    let running = status(&service)?.dwCurrentState != SERVICE_STOPPED;
    Ok(Some(ServiceConfig { start_type, delayed_auto, running }))
}

/// Inicio retrasado de un servicio abierto con `SERVICE_QUERY_CONFIG`.
fn delayed_flag(service: &Handle) -> io::Result<bool> {
    let mut info = SERVICE_DELAYED_AUTO_START_INFO::default();
    // SAFETY: son los bytes de `info`, viva y sin otro uso mientras existe `bytes`; cualquier valor es válido.
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(&mut info as *mut _ as *mut u8, std::mem::size_of::<SERVICE_DELAYED_AUTO_START_INFO>())
    };
    let mut needed = 0u32;
    // SAFETY: `service` está abierto, y `bytes` lleva su tamaño.
    unsafe { QueryServiceConfig2W(service.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(bytes), &mut needed) }
        .map_err(io_error)?;
    Ok(info.fDelayedAutostart.as_bool())
}

pub(super) fn set_start(name: &str, start_type: u32, delayed_auto: bool) -> io::Result<()> {
    let (service, _manager) = open_for_write(name, SERVICE_CHANGE_CONFIG | SERVICE_QUERY_CONFIG)?;
    // SAFETY: `service` está abierto; los nulos y `SERVICE_NO_CHANGE` dejan lo demás como estaba.
    unsafe {
        ChangeServiceConfigW(
            service.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            SERVICE_START_TYPE(start_type),
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .map_err(io_error)?;
    // Escribir la marca crea `DelayedAutostart` en el Registro aunque no
    // existiera: solo se escribe si cambia, para que restaurar no deje restos.
    if start_type == SERVICE_AUTO && delayed_flag(&service)? != delayed_auto {
        let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: delayed_auto.into() };
        // SAFETY: `service` está abierto e `info`, del tipo que pide ese nivel, vive durante la llamada.
        unsafe {
            ChangeServiceConfig2W(service.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&info as *const _ as *const _))
        }
        .map_err(io_error)?;
    }
    Ok(())
}

pub(super) fn stop(name: &str) -> io::Result<()> {
    let (service, _manager) = open_for_write(name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    if status(&service)?.dwCurrentState == SERVICE_STOPPED {
        return Ok(());
    }
    let mut s = SERVICE_STATUS::default();
    // SAFETY: `service` está abierto y `s` vive durante la llamada.
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut s) } {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => return Ok(()),
        Err(e) => return Err(io_error(e)),
    }
    let deadline = Instant::now() + STOP_TIMEOUT;
    while status(&service)?.dwCurrentState != SERVICE_STOPPED {
        if Instant::now() > deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, format!("`{name}` no se detuvo a tiempo")));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

pub(super) fn start(name: &str) -> io::Result<()> {
    let (service, _manager) = open_for_write(name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    if status(&service)?.dwCurrentState == SERVICE_RUNNING {
        return Ok(());
    }
    // SAFETY: `service` está abierto; sin argumentos.
    match unsafe { StartServiceW(service.0, None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => Ok(()),
        Err(e) => Err(io_error(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anticheats_en_la_lista_de_exclusion() {
        for name in ["vgc", "VGK", "EasyAntiCheat", "EasyAntiCheat_EOS", "BEService", "BEDaisy", "FACEIT", "FACEITService", "ACE-GAME", "ACE-BASE", "AntiCheatExpert Service", "EAAntiCheatService", "atvi-randgrid_sr"] {
            assert!(is_protected_service(name), "{name}");
        }
        assert!(!is_protected_service("DiagTrack") && !is_protected_service("AceStream"));
    }
}
