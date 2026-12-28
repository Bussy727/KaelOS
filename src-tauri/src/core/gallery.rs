//! Galería de fondos propios de KaelOS (pantalla «Fondos»). Lista cerrada: el frontend solo
//! envía un id. Las imágenes 4K no van en el binario; el Playbook las deja en la carpeta
//! `wallpapers` junto al `.exe` y las generan `scripts/generate_gallery.py` y `generate_scenes.py`.
//! También pone una imagen del usuario: la ruta sale del diálogo de Windows, no del frontend.
//!
//! El fondo es **un** ajuste con muchos valores posibles, así que solo se respalda la primera
//! vez: cambiar de un fondo a otro reutiliza el respaldo vivo (también el del perfil Mega).
//! Otro snapshot guardaría como «original» un fondo que puso KaelOS.

use crate::core::backup::{utf16_text, BackupEngine, Hive, RestoreSummary, Target};
use crate::core::branding::png_size;
use crate::core::platform::SystemApi;
use crate::core::playbook::run::write_text;
use crate::core::tweaks::change::{read_value, DesiredValue};
use crate::core::tweaks::{account_block, Change};
use serde::Serialize;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use winreg::enums::{KEY_SET_VALUE, KEY_WOW64_64KEY, REG_SZ};
use winreg::RegValue;

/// Dueño de los respaldos que crea la galería.
pub const OWNER: &str = "ui.wallpaper.gallery";
const DESKTOP: &str = r"Control Panel\Desktop";
/// `WallPaper` va el último: es el que hace visible el cambio.
const VALUES: [&str; 3] = ["WallpaperStyle", "TileWallpaper", "WallPaper"];

/// Id y archivo. La interfaz (`src/lib/wallpapers.ts`) pone el nombre y la miniatura.
pub const WALLPAPERS: &[(&str, &str)] = &[
    ("topografia", crate::core::branding::WALLPAPER_FILE),
    ("aurora", "kael_aurora.png"),
    ("cumbres", "kael_cumbres.png"),
    ("nebulosa", "kael_nebulosa.png"),
    ("seda", "kael_seda.png"),
    ("orbita", "kael_orbita.png"),
    ("facetas", "kael_facetas.png"),
    ("frecuencia", "kael_frecuencia.png"),
    ("cometa", "kael_cometa.jpg"),
    ("lluvia", "kael_lluvia.jpg"),
    ("petalos", "kael_petalos.jpg"),
    ("medianoche", "kael_medianoche.jpg"),
    ("neon", "kael_neon.jpg"),
    ("bosque", "kael_bosque.jpg"),
    ("pradera", "kael_pradera.jpg"),
    ("mar", "kael_mar.jpg"),
    ("abismo", "kael_abismo.jpg"),
    ("eclipse", "kael_eclipse.jpg"),
    ("fuego", "kael_fuego.jpg"),
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryView {
    /// Ids cuya imagen está instalada y es un 4K válido.
    pub installed: Vec<&'static str>,
    /// El que está puesto ahora, si es de la galería.
    pub current: Option<&'static str>,
    /// Hay un respaldo vivo: se puede volver al fondo de antes de KaelOS.
    pub has_backup: bool,
}

/// `wallpapers` junto al ejecutable (`C:\Program Files\KaelOS\wallpapers` en KaelOS).
pub fn default_dir() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe.parent().ok_or_else(|| io::Error::other("el ejecutable no tiene carpeta"))?.join("wallpapers"))
}

fn header(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut bytes));
    if read.is_err() {
        bytes.clear();
    }
    bytes
}

/// Ancho y alto de un JPEG: están en el primer segmento SOF. `None` si no aparece en `bytes`.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let read = |i: usize| Some(u32::from(u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?])));
    let mut at = bytes.starts_with(&[0xFF, 0xD8]).then_some(2)?;
    loop {
        match (*bytes.get(at)?, *bytes.get(at + 1)?) {
            (0xFF, 0xC0..=0xC3) => return Some((read(at + 7)?, read(at + 5)?)),
            (0xFF, _) => at += 2 + read(at + 2)? as usize,
            _ => return None,
        }
    }
}

fn is_4k(path: &Path) -> bool {
    let bytes = header(path);
    png_size(&bytes).or_else(|| jpeg_size(&bytes)) == Some((3840, 2160))
}

/// ¿Empieza como un JPG, un PNG o un BMP? Los tres los admite el fondo de Windows.
fn is_image(path: &Path) -> bool {
    let bytes = header(path);
    [&b"\xFF\xD8\xFF"[..], b"\x89PNG\r\n\x1a\n", b"BM"].iter().any(|magic| bytes.starts_with(magic))
}

fn targets() -> [Target; 3] {
    VALUES.map(|name| Target::registry(Hive::HKCU, DESKTOP, name))
}

pub fn view(backup: &BackupEngine, dir: &Path) -> Result<GalleryView, String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let path = read_value(backup.system(), Hive::HKCU, DESKTOP, "WallPaper")
        .map_err(|e| text(&e))?
        .filter(|raw| raw.vtype == REG_SZ)
        .map(|raw| utf16_text(&raw.bytes))
        .unwrap_or_default();
    // Por nombre de archivo: el perfil Mega usa la copia de la carpeta de datos.
    let file = Path::new(&path).file_name().unwrap_or_default();
    let mut has_backup = false;
    for target in targets() {
        has_backup |= backup.active_snapshot(&target).map_err(|e| text(&e))?.is_some();
    }
    Ok(GalleryView {
        installed: WALLPAPERS.iter().filter(|(_, f)| is_4k(&dir.join(f))).map(|(id, _)| *id).collect(),
        current: WALLPAPERS.iter().find(|(_, f)| file.eq_ignore_ascii_case(f)).map(|(id, _)| *id),
        has_backup,
    })
}

/// Pone un valor tal como estaba (o lo borra si no existía).
fn put_back(sys: &dyn SystemApi, name: &str, previous: &Option<RegValue<'static>>) -> io::Result<()> {
    let (hive, path) = sys.reg_location(Hive::HKCU, DESKTOP);
    crate::core::platform::check_registry_write(hive, &path);
    let key = hive.root().open_subkey_with_flags(path, KEY_SET_VALUE | KEY_WOW64_64KEY)?;
    match previous {
        Some(value) => key.set_raw_value(name, value),
        None => match key.delete_value(name) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// Pone un fondo de la galería.
pub fn apply(backup: &BackupEngine, dir: &Path, id: &str) -> Result<(), String> {
    let (_, file) = WALLPAPERS.iter().find(|(known, _)| *known == id).ok_or("Ese fondo no existe.")?;
    let path = dir.join(file);
    if !is_4k(&path) {
        return Err(format!("Falta el archivo del fondo o está dañado: {}", path.display()));
    }
    set(backup, &path)
}

/// Pone una imagen del usuario, sin copiarla: si la mueve o la borra, Windows deja de encontrarla.
pub fn apply_own(backup: &BackupEngine, path: &Path) -> Result<(), String> {
    if !is_image(path) {
        return Err("Ese archivo no es una imagen JPG, PNG o BMP válida.".into());
    }
    set(backup, path)
}

/// Si una escritura falla, todo queda como estaba.
fn set(backup: &BackupEngine, path: &Path) -> Result<(), String> {
    let sys = backup.system();
    if let Some(reason) = account_block(sys, &[Change::registry(Hive::HKCU, DESKTOP, "WallPaper", DesiredValue::Sz(""), true)]) {
        return Err(reason);
    }
    let mut fresh = Vec::new();
    for target in targets() {
        if backup.active_snapshot(&target).map_err(|e| e.to_string())?.is_none() {
            fresh.push(target);
        }
    }
    let previous = VALUES
        .iter()
        .map(|name| read_value(sys, Hive::HKCU, DESKTOP, name))
        .collect::<io::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    // Regla de oro: el respaldo, confirmado antes de la primera escritura.
    let snaps = backup.snapshot_many(OWNER, &fresh).map_err(|e| e.to_string())?;
    let path = path.to_string_lossy();
    // «Rellenar» y sin mosaico: la imagen cubre la pantalla.
    for (name, text) in VALUES.iter().zip(["10", "0", &*path]) {
        if let Err(e) = write_text(sys, Hive::HKCU, DESKTOP, name, text) {
            for (name, value) in VALUES.iter().zip(&previous) {
                put_back(sys, name, value).map_err(|e| e.to_string())?;
            }
            backup.abort_many(&snaps, &e.to_string()).map_err(|e| e.to_string())?;
            return Err(format!("No se pudo cambiar el fondo: {e}"));
        }
    }
    for snap in &snaps {
        backup.mark_applied(snap).map_err(|e| e.to_string())?;
    }
    sys.refresh_desktop(true).map_err(|e| format!("El fondo está guardado, pero se verá al volver a iniciar sesión ({e})."))
}

/// Vuelve al fondo de antes de KaelOS, sea quien sea el que lo respaldó.
pub fn restore(backup: &BackupEngine) -> Result<(), String> {
    let mut summary = RestoreSummary::default();
    for target in targets() {
        if let Some(snap) = backup.active_snapshot(&target).map_err(|e| e.to_string())? {
            match backup.restore(&snap) {
                Ok(()) => summary.restored.push(snap.id),
                Err(e) => summary.failed.push((snap.id, e.to_string())),
            }
        }
    }
    let _ = backup.system().refresh_desktop(true);
    match summary.failed.first() {
        Some((_, reason)) => Err(format!("No se pudo restaurar el fondo del todo: {reason}")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::platform::fake::FakeSystem;
    use crate::core::settings::tests::Scratch;
    use std::sync::Arc;

    fn value(backup: &BackupEngine, name: &str) -> Option<String> {
        read_value(backup.system(), Hive::HKCU, DESKTOP, name).unwrap().map(|raw| utf16_text(&raw.bytes))
    }

    fn setup(name: &str) -> (Arc<FakeSystem>, BackupEngine, Scratch) {
        let sys = Arc::new(FakeSystem::new(name));
        let backup = BackupEngine::open_in_memory_with(sys.clone()).unwrap();
        write_text(backup.system(), Hive::HKCU, DESKTOP, "WallPaper", r"C:\mio.jpg").unwrap();
        let dir = Scratch::new(name);
        std::fs::create_dir_all(&dir.0).unwrap();
        for (_, file) in WALLPAPERS {
            std::fs::write(dir.0.join(file), &crate::core::branding::WALLPAPER[..64]).unwrap();
        }
        (sys, backup, dir)
    }

    #[test]
    fn cambiar_dos_veces_conserva_el_fondo_original() {
        let (sys, backup, dir) = setup("galeria_ida_y_vuelta");
        assert!(!view(&backup, &dir.0).unwrap().has_backup);
        apply(&backup, &dir.0, "aurora").unwrap();
        apply(&backup, &dir.0, "seda").unwrap();
        let seen = view(&backup, &dir.0).unwrap();
        assert_eq!((seen.current, seen.has_backup, seen.installed.len()), (Some("seda"), true, WALLPAPERS.len()));
        assert_eq!(value(&backup, "WallpaperStyle").as_deref(), Some("10"));
        assert_eq!(backup.active_for_tweak(OWNER).unwrap().len(), 3, "un solo respaldo por valor");
        restore(&backup).unwrap();
        assert_eq!(value(&backup, "WallPaper").as_deref(), Some(r"C:\mio.jpg"));
        assert_eq!(value(&backup, "WallpaperStyle"), None, "no existía: se borra");
        assert!(!view(&backup, &dir.0).unwrap().has_backup);
        assert_eq!(*sys.desktop_refreshes.lock().unwrap(), [true, true, true]);
    }

    #[test]
    fn reutiliza_el_respaldo_del_perfil_mega() {
        let (_sys, backup, dir) = setup("galeria_mega");
        let snap = backup.snapshot_before_apply("playbook:kael.mega.optimizacion", &targets()[2]).unwrap();
        write_text(backup.system(), Hive::HKCU, DESKTOP, "WallPaper", r"D:\datos\kaelos_desktop_4k.png").unwrap();
        backup.mark_applied(&snap).unwrap();
        assert_eq!(view(&backup, &dir.0).unwrap().current, Some("topografia"));
        apply(&backup, &dir.0, "orbita").unwrap();
        assert_eq!(backup.active_for_tweak(OWNER).unwrap().len(), 2, "solo lo que Mega no respaldó");
        restore(&backup).unwrap();
        assert_eq!(value(&backup, "WallPaper").as_deref(), Some(r"C:\mio.jpg"));
    }

    #[test]
    fn rechaza_ids_desconocidos_y_archivos_que_faltan_sin_escribir() {
        let (_sys, backup, dir) = setup("galeria_rechazos");
        assert!(apply(&backup, &dir.0, r"..\otro").is_err());
        std::fs::write(dir.0.join("kael_aurora.png"), b"roto").unwrap();
        assert!(apply(&backup, &dir.0, "aurora").is_err());
        assert_eq!(value(&backup, "WallPaper").as_deref(), Some(r"C:\mio.jpg"));
        assert!(!view(&backup, &dir.0).unwrap().installed.contains(&"aurora"));
    }

    #[test]
    fn una_imagen_propia_se_pone_y_se_puede_volver_al_original() {
        let (_sys, backup, dir) = setup("galeria_propia");
        let (photo, text) = (dir.0.join("mi foto.JPG"), dir.0.join("nota.jpg"));
        std::fs::write(&photo, b"\xFF\xD8\xFF\xE0foto").unwrap();
        std::fs::write(&text, b"no soy una imagen").unwrap();
        assert!(apply_own(&backup, &text).is_err());
        assert!(apply_own(&backup, &dir.0.join("no existe.png")).is_err());
        assert!(!view(&backup, &dir.0).unwrap().has_backup, "un rechazo no deja respaldo");
        apply(&backup, &dir.0, "aurora").unwrap();
        apply_own(&backup, &photo).unwrap();
        assert_eq!(value(&backup, "WallPaper").as_deref(), photo.to_str());
        assert_eq!(view(&backup, &dir.0).unwrap().current, None);
        restore(&backup).unwrap();
        assert_eq!(value(&backup, "WallPaper").as_deref(), Some(r"C:\mio.jpg"));
    }

    #[test]
    fn lee_el_tamano_de_un_jpeg_sin_fiarse_de_el() {
        let jpeg = b"\xFF\xD8\xFF\xE0\x00\x04ab\xFF\xC0\x00\x11\x08\x08\x70\x0F\x00";
        assert_eq!(jpeg_size(jpeg), Some((3840, 2160)));
        for cut in 0..jpeg.len() {
            assert_eq!(jpeg_size(&jpeg[..cut]), None, "cortado en {cut}");
        }
        assert_eq!(jpeg_size(b"\xFF\xD8\xFF\xE0\x00\x00\x00\x00"), None);
    }

    #[test]
    fn todos_los_fondos_estan_en_el_repositorio() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/branding");
        for (id, file) in WALLPAPERS {
            assert!(is_4k(&data.join(file)) || is_4k(&data.join("gallery").join(file)), "{id}");
            let thumb = data.join("../../src/assets/wallpapers").join(format!("{id}.webp"));
            assert!(thumb.is_file(), "miniatura de {id}");
        }
    }
}
