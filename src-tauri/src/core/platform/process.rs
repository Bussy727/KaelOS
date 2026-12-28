//! Procesos con el mínimo acceso posible:
//! la lista sale de una instantánea de ToolHelp, que no abre ningún proceso; la
//! ruta se pide con `PROCESS_QUERY_LIMITED_INFORMATION` y la prioridad añade solo
//! `PROCESS_SET_INFORMATION`. Nunca lectura ni escritura de memoria. Si un
//! proceso protegido lo deniega, se acepta y no se reintenta.

use std::io;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, OpenProcess, QueryFullProcessImageNameW, SetPriorityClass, PROCESS_ACCESS_RIGHTS,
    PROCESS_CREATION_FLAGS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
};

pub const NORMAL_PRIORITY: u32 = 0x20;
pub const ABOVE_NORMAL_PRIORITY: u32 = 0x8000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    /// Nombre del ejecutable, sin ruta.
    pub name: String,
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: es nuestro y se cierra solo aquí.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn io_error(e: windows::core::Error) -> io::Error {
    let code = e.code().0 as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(e.message())
    }
}

pub fn snapshot() -> io::Result<Vec<ProcessEntry>> {
    // SAFETY: sin punteros.
    let list = Handle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(io_error)?);
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut out = Vec::new();
    // SAFETY: `list` está abierta, y `entry` lleva su `dwSize`.
    unsafe { Process32FirstW(list.0, &mut entry) }.map_err(io_error)?;
    loop {
        let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
        out.push(ProcessEntry { pid: entry.th32ProcessID, name: String::from_utf16_lossy(&entry.szExeFile[..len]) });
        // SAFETY: `list` está abierta, y `entry` lleva su `dwSize`.
        if unsafe { Process32NextW(list.0, &mut entry) }.is_err() {
            break;
        }
    }
    Ok(out)
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> io::Result<Handle> {
    // SAFETY: sin punteros; si el proceso ya no existe, devuelve error.
    unsafe { OpenProcess(access, false, pid) }.map(Handle).map_err(io_error)
}

pub fn image_path(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: `len` lleva lo que cabe en `buffer`, y los dos viven durante la llamada.
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

pub fn priority(pid: u32) -> io::Result<u32> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    // SAFETY: `process` está abierto.
    match unsafe { GetPriorityClass(process.0) } {
        0 => Err(io::Error::last_os_error()),
        class => Ok(class),
    }
}

/// Solo `Normal` y `Por encima de lo normal`: ni `Alta` ni `Tiempo real`.
pub fn set_priority(pid: u32, class: u32) -> io::Result<()> {
    if class != NORMAL_PRIORITY && class != ABOVE_NORMAL_PRIORITY {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "clase de prioridad no permitida"));
    }
    let process = open(pid, PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION)?;
    // SAFETY: `process` está abierto.
    unsafe { SetPriorityClass(process.0, PROCESS_CREATION_FLAGS(class)) }.map_err(io_error)
}
