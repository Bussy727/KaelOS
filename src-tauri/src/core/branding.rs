//! Recursos de marca que lleva el propio ejecutable: el fondo
//! de escritorio de KaelOS. Van **dentro del binario** (`include_bytes!`): ni se
//! descargan ni se leen de una ruta que pueda cambiar.
//!
//! `data/branding/kaelos_desktop_4k.png` (3840x2160, lo genera `scripts/generate_wallpapers.py`)
//! se cambia sin tocar código: basta reemplazarlo y recompilar. `png_size` lo comprueba en un test.
//! Es PNG, sin pérdida: Windows lo recomprime una sola vez a su caché con la calidad de
//! `JPEGImportQuality` (100 con `ui.wallpaper.kaelos_4k`); un JPEG se comprimiría dos veces.

use std::io;
use std::path::{Path, PathBuf};

/// Identificador que usa un playbook (`"bundled": "kaelos"`). Lista cerrada.
pub const WALLPAPER_ID: &str = "kaelos";
pub const WALLPAPER_FILE: &str = "kaelos_desktop_4k.png";
/// Un fondo de pantalla de más no cabe en un binario «ultraligero».
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Los bytes del fondo incluido.
pub static WALLPAPER: &[u8] = include_bytes!("../../../data/branding/kaelos_desktop_4k.png");

/// Ancho y alto de un PNG válido (de su cabecera IHDR), o `None` si no lo es.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() > MAX_BYTES || bytes.len() < 24 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let read = |i: usize| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    Some((read(16), read(20)))
}

/// Dónde queda el fondo dentro de la carpeta de datos de la app.
pub fn wallpaper_target(data_dir: &Path) -> PathBuf {
    data_dir.join("branding").join(WALLPAPER_FILE)
}

/// Escribe el fondo en `data_dir\branding` (idempotente: si ya es idéntico no
/// reescribe) y devuelve la ruta. Escritura atómica: archivo temporal y renombrado.
pub fn install_wallpaper(data_dir: &Path) -> io::Result<PathBuf> {
    let target = wallpaper_target(data_dir);
    if std::fs::read(&target).is_ok_and(|current| current == WALLPAPER) {
        return Ok(target);
    }
    if png_size(WALLPAPER).is_none() {
        return Err(io::Error::other("el fondo incluido en la app no es un PNG válido"));
    }
    let dir = target.parent().expect("tiene carpeta");
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{WALLPAPER_FILE}.part"));
    std::fs::write(&temp, WALLPAPER)?;
    std::fs::rename(&temp, &target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings::tests::Scratch;

    #[test]
    fn el_fondo_incluido_es_un_png_4k() {
        assert_eq!(png_size(WALLPAPER), Some((3840, 2160)), "data/branding/kaelos_desktop_4k.png");
        assert_eq!(png_size(b"MZ no es una imagen"), None);
        assert_eq!(png_size(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(png_size(&[]), None);
    }

    #[test]
    fn instalar_el_fondo_es_atomico_e_idempotente() {
        let scratch = Scratch::new("branding_fondo");
        let path = install_wallpaper(&scratch.0).unwrap();
        assert_eq!(path, wallpaper_target(&scratch.0));
        assert_eq!(std::fs::read(&path).unwrap(), WALLPAPER);
        // Sin restos del archivo temporal.
        assert!(!path.with_file_name(format!("{WALLPAPER_FILE}.part")).exists());
        // Repetir no cambia nada; si alguien lo estropeó, se repone.
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        install_wallpaper(&scratch.0).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), modified);
        std::fs::write(&path, b"roto").unwrap();
        install_wallpaper(&scratch.0).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), WALLPAPER);
    }
}
