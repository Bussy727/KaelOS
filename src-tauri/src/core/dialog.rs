//! Diálogos nativos para elegir un archivo. La ruta la elige el usuario en
//! Windows y no pasa por el frontend.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

/// Bloquea hasta que el usuario elige o cancela: llamar desde un hilo propio.
pub fn pick_executable(owner: isize) -> Option<String> {
    pick(owner, "Programas (*.exe)\0*.exe\0", "Elige el ejecutable del juego")
}

/// Formatos que admite el fondo de escritorio de Windows.
pub fn pick_image(owner: isize) -> Option<String> {
    pick(owner, "Imágenes (*.jpg, *.jpeg, *.png, *.bmp)\0*.jpg;*.jpeg;*.png;*.bmp\0", "Elige tu fondo de escritorio")
}

/// `filter`: pares `descripción\0patrón\0`.
fn pick(owner: isize, filter: &'static str, title: &'static str) -> Option<String> {
    std::thread::spawn(move || {
        let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (filter, title) = (wide(filter), wide(title));
        let mut file = [0u16; 1024];
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: HWND(owner as *mut _),
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        // SAFETY: los textos, `file` y su tamaño viven durante la llamada; `filter` acaba en doble 0, como se pide.
        let chosen = unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let ok = GetOpenFileNameW(&mut dialog).as_bool();
            if init.is_ok() {
                CoUninitialize();
            }
            ok
        };
        let len = file.iter().position(|c| *c == 0).unwrap_or(0);
        (chosen && len > 0).then(|| String::from_utf16_lossy(&file[..len]))
    })
    .join()
    .ok()
    .flatten()
}
