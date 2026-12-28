//! ¿La app se elevó con una cuenta distinta de la que tiene la sesión? Entonces
//! `HKCU`, `%APPDATA%` y la tarea de inicio son del administrador, no de quien
//! usa el equipo.

use std::ffi::c_void;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    EqualSid, GetTokenInformation, LookupAccountNameW, TokenUser, PSID, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::System::RemoteDesktop::{
    WTSDomainName, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SERVER_HANDLE,
    WTS_CURRENT_SESSION, WTS_INFO_CLASS,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Memoria alineada de sobra para un `TOKEN_USER` o un SID (68 bytes como mucho).
type SidBuffer = [u64; 32];

/// Cuenta que tiene la sesión, solo si es otra que la de este proceso. `None`
/// también si Windows no deja averiguarlo.
pub(super) fn foreign_session_user() -> Option<String> {
    session_owner().filter(|(ours, _)| !ours).map(|(_, name)| name)
}

/// `(¿es la cuenta de este proceso?, nombre)` de quien tiene la sesión. Se
/// comparan SID, no nombres.
fn session_owner() -> Option<(bool, String)> {
    let user = session_text(WTSUserName)?;
    if user.is_empty() {
        return None;
    }
    let account = format!(r"{}\{user}", session_text(WTSDomainName)?);
    let mut session = SidBuffer::default();
    let mut sid_size = std::mem::size_of::<SidBuffer>() as u32;
    let mut domain = [0u16; 256];
    let mut domain_size = domain.len() as u32;
    let mut kind = SID_NAME_USE::default();
    let session_sid = PSID(session.as_mut_ptr().cast::<c_void>());
    // SAFETY: `session` y `domain` van con su tamaño, y todo vive durante la llamada.
    unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            &HSTRING::from(account.as_str()),
            Some(session_sid),
            &mut sid_size,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_size,
            &mut kind,
        )
        .ok()?;
    }
    let process = process_token_user()?;
    // SAFETY: el búfer empieza por un `TOKEN_USER` cuyo SID apunta dentro de él mismo.
    let process_sid = unsafe { (*process.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    // SAFETY: los dos SID los acaba de escribir Windows, en `session` y `process`, que siguen vivos.
    let ours = unsafe { EqualSid(session_sid, process_sid) }.is_ok();
    Some((ours, account))
}

fn session_text(class: WTS_INFO_CLASS) -> Option<String> {
    let mut text = PWSTR::null();
    let mut bytes = 0u32;
    // SAFETY: si la llamada acierta, `text` acaba en 0: se copia y se libera una sola vez.
    unsafe {
        WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), WTS_CURRENT_SESSION, class, &mut text, &mut bytes)
            .ok()?;
        let out = text.to_string().ok();
        WTSFreeMemory(text.0.cast::<c_void>());
        out
    }
}

fn process_token_user() -> Option<Box<SidBuffer>> {
    let mut buffer = Box::new(SidBuffer::default());
    // SAFETY: `buffer` va con su tamaño y alineado; `token` se cierra una sola vez.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut len = 0u32;
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            std::mem::size_of::<SidBuffer>() as u32,
            &mut len,
        );
        let _ = CloseHandle(token);
        read.ok()?;
    }
    Some(buffer)
}

#[cfg(test)]
mod tests {
    /// Lectura real: los tests corren con la cuenta que tiene la sesión.
    #[test]
    fn la_sesion_actual_es_de_este_usuario() {
        assert!(matches!(super::session_owner(), Some((true, _))));
        assert_eq!(super::foreign_session_user(), None);
    }
}
