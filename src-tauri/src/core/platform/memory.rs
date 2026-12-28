//! Purga de la *Standby List* (caché de archivos en RAM) a nivel de sistema.
//! No abre ni toca ningún proceso, tampoco los de los juegos.

use std::ffi::c_void;
use std::io;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_NOT_ALL_ASSIGNED, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, SetProcessWorkingSetSize};

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, info: *mut c_void, length: u32, returned: *mut u32) -> i32;
    fn NtSetSystemInformation(class: i32, info: *mut c_void, length: u32) -> i32;
}

const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
const MEMORY_PURGE_STANDBY_LIST: i32 = 4;
const PAGE_SIZE: u64 = 4096;

/// `SYSTEM_MEMORY_LIST_INFORMATION` (contadores en páginas).
#[repr(C)]
#[derive(Default)]
struct MemoryLists {
    zero: usize,
    free: usize,
    modified: usize,
    modified_no_write: usize,
    bad: usize,
    standby_by_priority: [usize; 8],
    repurposed_by_priority: [usize; 8],
    modified_page_file: usize,
}

/// `SeProfileSingleProcessPrivilege`: solo lo tiene un administrador elevado.
fn enable_privilege() -> io::Result<()> {
    // SAFETY: `luid` y `privileges` viven durante las llamadas; `token` se cierra una sola vez.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)
            .map_err(io::Error::other)?;
        let mut luid = LUID::default();
        let result = LookupPrivilegeValueW(None, w!("SeProfileSingleProcessPrivilege"), &mut luid).and_then(|()| {
            let privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
            };
            AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None)
        });
        // Devuelve éxito aunque no conceda el privilegio: hay que mirar LastError.
        let denied = GetLastError() == ERROR_NOT_ALL_ASSIGNED;
        let _ = CloseHandle(token);
        result.map_err(io::Error::other)?;
        if denied {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "hace falta ejecutar como administrador"));
        }
    }
    Ok(())
}

fn nt_check(status: i32, what: &str) -> io::Result<()> {
    if status >= 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("{what} devolvió NTSTATUS 0x{:08X}", status as u32)))
    }
}

/// Bytes que ocupa ahora la Standby List.
fn standby_bytes() -> io::Result<u64> {
    let mut lists = MemoryLists::default();
    let size = std::mem::size_of::<MemoryLists>() as u32;
    // SAFETY: `lists` va con su tamaño, y todo son números: cualquier valor es válido.
    let status = unsafe {
        NtQuerySystemInformation(SYSTEM_MEMORY_LIST_INFORMATION, &mut lists as *mut _ as *mut c_void, size, std::ptr::null_mut())
    };
    nt_check(status, "la consulta de memoria")?;
    Ok(lists.standby_by_priority.iter().map(|&p| p as u64).sum::<u64>() * PAGE_SIZE)
}

/// Devuelve al sistema las páginas que este proceso ya no usa, tras una tarea
/// pesada (benchmark). Solo afecta a la app; Windows las recarga si vuelven
/// a hacer falta.
pub fn trim_own_working_set() {
    // SAFETY: sobre el propio proceso y sin punteros.
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Vacía la Standby List. Devuelve `(antes, después)` en bytes.
pub fn purge_standby_list() -> io::Result<(u64, u64)> {
    if cfg!(test) {
        panic!("un test intentó purgar la memoria del equipo real");
    }
    enable_privilege()?;
    let before = standby_bytes()?;
    let mut command = MEMORY_PURGE_STANDBY_LIST;
    // SAFETY: la orden es un `i32`: se pasan sus 4 bytes, vivos durante la llamada.
    let status = unsafe {
        NtSetSystemInformation(SYSTEM_MEMORY_LIST_INFORMATION, &mut command as *mut _ as *mut c_void, 4)
    };
    nt_check(status, "la purga de memoria")?;
    Ok((before, standby_bytes()?))
}
