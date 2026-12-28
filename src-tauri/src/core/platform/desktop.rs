//! Escritorio y aplicaciones de la cuenta: avisar a Windows de un cambio de
//! tema o de fondo, y desinstalar aplicaciones de serie. Sin PowerShell ni
//! `DISM`: el instalador de paquetes se maneja con su API (`PackageManager`).

use std::io;
use windows::core::HSTRING;
use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::{COLORREF, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::Graphics::Gdi::{SetSysColors, COLOR_BACKGROUND};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, SystemParametersInfoW, HWND_BROADCAST, SMTO_ABORTIFHUNG, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SPI_SETDESKWALLPAPER, WM_SETTINGCHANGE,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

/// Texto del error sin retener un `IErrorInfo` (hay que soltarlo antes de
/// `CoUninitialize`).
fn text(error: windows::core::Error) -> io::Error {
    io::Error::other(error.message())
}

/// `R G B` de `Control Panel\Colors\Background`, tal como lo guarda Windows.
fn background_color() -> Option<COLORREF> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Control Panel\Colors").ok()?;
    let text: String = key.get_value("Background").ok()?;
    let mut parts = text.split_whitespace().map(|p| p.parse::<u8>());
    let (r, g, b) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    Some(COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16))
}

/// Con `wallpaper`, vuelve a cargar fondo y color de fondo **desde el Registro**
/// (así sirve igual al aplicar que al restaurar). En todo caso avisa a las
/// ventanas de que el tema pudo cambiar.
pub fn refresh(wallpaper: bool) -> io::Result<()> {
    let mut result = Ok(());
    if wallpaper {
        if let Some(color) = background_color() {
            let element = COLOR_BACKGROUND.0;
            // SAFETY: un elemento y un color, ambos vivos durante la llamada.
            unsafe { SetSysColors(1, &element, &color) }.map_err(text)?;
        }
        // Sin puntero: Windows relee el fondo del Registro.
        // SAFETY: llamada sin punteros.
        result = unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, None, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }
            .map_err(text);
    }
    let area = HSTRING::from("ImmersiveColorSet");
    // SAFETY: `area` vive durante la llamada; el mensaje es de difusión estándar.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
    result
}


/// Desinstala `package` (nombre del paquete, sin versión) **para la cuenta
/// actual**. No toca la imagen de Windows ni a los demás usuarios.
pub fn remove_app(package: &str) -> io::Result<()> {
    // SAFETY: COM se inicializa y se libera en este mismo hilo.
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let result = remove_inner(package);
    if init.is_ok() {
        // SAFETY: solo si lo inició esta función, y ya sin ningún objeto COM vivo.
        unsafe { CoUninitialize() };
    }
    result
}

fn remove_inner(package: &str) -> io::Result<()> {
    let manager = PackageManager::new().map_err(text)?;
    // Cadena vacía = la cuenta que ejecuta la app.
    let found = manager.FindPackagesByUserSecurityId(&HSTRING::new()).map_err(text)?;
    let mut full_names = Vec::new();
    for pkg in found {
        let id = pkg.Id().map_err(text)?;
        if id.Name().map_err(text)?.to_string().eq_ignore_ascii_case(package) {
            full_names.push(id.FullName().map_err(text)?);
        }
    }
    if full_names.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "la aplicación no está instalada para esta cuenta"));
    }
    for full in full_names {
        let done = manager.RemovePackageAsync(&full).map_err(text)?.join().map_err(text)?;
        let code = done.ExtendedErrorCode().map_err(text)?;
        if code.is_err() {
            let reason = done.ErrorText().map(|t| t.to_string()).unwrap_or_default();
            return Err(io::Error::other(format!("Windows no pudo quitarla ({reason})")));
        }
    }
    Ok(())
}
