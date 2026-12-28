//! Tarea programada «al iniciar sesión» (API COM del Programador de tareas, sin
//! `schtasks.exe`). Windows omite sin avisar los programas `requireAdministrator`
//! registrados en `HKCU\...\Run`; una tarea con privilegios altos es la forma
//! admitida de arrancar con la sesión.

use std::io;
use windows::core::{BSTR, HRESULT, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;

pub const STARTUP_TASK: &str = "KaelOS Autostart";
pub const AUTOSTART_ARG: &str = "--autostart";

/// Ejecuta `job` sobre la carpeta raíz. Todo tipo COM muere antes de `CoUninitialize`.
fn with_folder<T>(job: impl FnOnce(&ITaskFolder) -> windows::core::Result<T>) -> io::Result<T> {
    // SAFETY: COM se inicia y se cierra en este hilo, y lo que se crea en el cierre muere antes de `CoUninitialize`.
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| {
            let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            job(&service.GetFolder(&BSTR::from("\\"))?)
        })()
        .map_err(|e: windows::core::Error| io::Error::other(format!("Programador de tareas: {}", e.message())));
        if init.is_ok() {
            CoUninitialize();
        }
        result
    }
}

fn is_missing(e: &windows::core::Error) -> bool {
    e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0)
}

pub(super) fn read() -> io::Result<Option<String>> {
    // SAFETY: `folder` es una interfaz COM viva y el texto vive durante la llamada.
    with_folder(|folder| match unsafe { folder.GetTask(&BSTR::from(STARTUP_TASK)) } {
        // SAFETY: `task` es una interfaz COM viva.
        Ok(task) => Ok(Some(unsafe { task.Xml() }?.to_string())),
        Err(e) if is_missing(&e) => Ok(None),
        Err(e) => Err(e),
    })
}

pub(super) fn write(xml: Option<&str>) -> io::Result<()> {
    with_folder(|folder| {
        let name = BSTR::from(STARTUP_TASK);
        match xml {
            Some(xml) => {
                let empty = VARIANT::default();
                // SAFETY: `folder` es una interfaz COM viva; los textos y las `VARIANT` viven durante la llamada.
                unsafe {
                    folder.RegisterTask(
                        &name,
                        &BSTR::from(xml),
                        TASK_CREATE_OR_UPDATE.0,
                        &empty,
                        &empty,
                        TASK_LOGON_INTERACTIVE_TOKEN,
                        &empty,
                    )
                }
                .map(|_| ())
            }
            // SAFETY: `folder` es una interfaz COM viva y `name` vive durante la llamada.
            None => match unsafe { folder.DeleteTask(&name, 0) } {
                Err(e) if !is_missing(&e) => Err(e),
                _ => Ok(()),
            },
        }
    })
}

/// SID del usuario de este proceso, en texto.
fn current_user_sid() -> io::Result<String> {
    let other = |e: windows::core::Error| io::Error::other(e.message());
    // SAFETY: `buffer` va con su tamaño y alineado; si la lectura acierta, empieza por un `TOKEN_USER` cuyo SID
    // apunta dentro de él. `token` y `text` se liberan una sola vez.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(other)?;
        // `u64` para que el búfer quede alineado como `TOKEN_USER`.
        let mut buffer = [0u64; 32];
        let mut len = 0u32;
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            std::mem::size_of_val(&buffer) as u32,
            &mut len,
        );
        let _ = CloseHandle(token);
        read.map_err(other)?;
        let user = &*(buffer.as_ptr().cast::<TOKEN_USER>());
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).map_err(other)?;
        let sid = text.to_string().map_err(|e| io::Error::other(e.to_string()));
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        sid
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Definición de la tarea para `exe` y el usuario actual.
pub fn startup_task_xml(exe: &str) -> io::Result<String> {
    Ok(task_xml(exe, &current_user_sid()?))
}

fn task_xml(exe: &str, sid: &str) -> String {
    let (exe, sid) = (escape(exe), escape(sid));
    // Prioridad 5 = normal (el valor por defecto de una tarea es 7, por debajo).
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>Kael</Author><Description>Inicia KaelOS Manager en la bandeja al iniciar sesión.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{AUTOSTART_ARG}</Arguments></Exec></Actions>
</Task>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_xml_escapa_la_ruta_y_pide_privilegios_altos() {
        let xml = task_xml(r"C:\Program Files\A&B <x>\app.exe", "S-1-5-21-1");
        assert!(xml.contains(r"<Command>C:\Program Files\A&amp;B &lt;x&gt;\app.exe</Command>"), "{xml}");
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<Arguments>--autostart</Arguments>"));
    }

    #[test]
    fn el_sid_del_usuario_actual_se_lee() {
        assert!(current_user_sid().unwrap().starts_with("S-1-"));
    }
}
