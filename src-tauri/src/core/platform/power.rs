//! Planes de energía por la API de `powrprof` (sin `powercfg`).
//! Solo se leen y escriben índices AC.

use super::{format_guid, PowerSettingId};
use std::io;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::RegKey;
use windows::core::GUID;
use windows::Win32::Foundation::{LocalFree, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HLOCAL, WIN32_ERROR};
use windows::Win32::System::Power::{
    PowerDeleteScheme, PowerDuplicateScheme, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadFriendlyName,
    PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteFriendlyName,
};

fn check(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.0 as i32))
    }
}

pub(super) fn active() -> io::Result<u128> {
    // SAFETY: Windows reserva el GUID: se copia y se libera una vez, con `LocalFree`, como pide la documentación.
    unsafe {
        let mut ptr: *mut GUID = std::ptr::null_mut();
        check(PowerGetActiveScheme(None, &mut ptr))?;
        if ptr.is_null() {
            return Err(io::Error::other("Windows no devolvió el plan de energía activo"));
        }
        let guid = *ptr;
        let _ = LocalFree(Some(HLOCAL(ptr as *mut _)));
        Ok(guid.to_u128())
    }
}

pub(super) fn exists(scheme: u128) -> io::Result<bool> {
    let guid = GUID::from_u128(scheme);
    let mut size = 0u32;
    // SAFETY: sin búfer, solo escribe `size`; `guid` vive durante la llamada.
    let code = unsafe { PowerReadFriendlyName(None, Some(&guid), None, None, None, &mut size) };
    match code {
        ERROR_SUCCESS => Ok(true),
        ERROR_FILE_NOT_FOUND => Ok(false),
        other => Err(io::Error::from_raw_os_error(other.0 as i32)),
    }
}

pub(super) fn create(sources: &[u128], new: u128, name: &str) -> io::Result<()> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no hay ningún plan de origen que duplicar");
    for &source in sources {
        let source = GUID::from_u128(source);
        // Con un puntero no nulo, Windows crea la copia con ese GUID fijo.
        let mut destination = GUID::from_u128(new);
        let mut destination_ptr: *mut GUID = &mut destination;
        // SAFETY: `destination_ptr` apunta a `destination`, viva durante la llamada: Windows no reserva nada.
        match check(unsafe { PowerDuplicateScheme(None, &source, &mut destination_ptr) }) {
            Ok(()) => {
                let guid = GUID::from_u128(new);
                let bytes: Vec<u8> = name.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect();
                // SAFETY: `bytes` va con su longitud e incluye el 0 final.
                return check(unsafe { PowerWriteFriendlyName(None, &guid, None, None, &bytes) });
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub(super) fn set_active(scheme: u128) -> io::Result<()> {
    let guid = GUID::from_u128(scheme);
    // SAFETY: `guid` vive durante la llamada.
    check(unsafe { PowerSetActiveScheme(None, Some(&guid)) })
}

pub(super) fn delete(scheme: u128) -> io::Result<()> {
    let guid = GUID::from_u128(scheme);
    // SAFETY: `guid` vive durante la llamada.
    check(unsafe { PowerDeleteScheme(None, &guid) })
}

pub(super) fn read_ac(scheme: u128, id: PowerSettingId) -> io::Result<u32> {
    let (scheme, sub, setting) = (GUID::from_u128(scheme), GUID::from_u128(id.subgroup), GUID::from_u128(id.setting));
    let mut value = 0u32;
    // SAFETY: los tres GUID y `value` viven durante la llamada.
    check(unsafe { PowerReadACValueIndex(None, Some(&scheme), Some(&sub), Some(&setting), &mut value) })?;
    Ok(value)
}

const SCHEMES: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
const AC_VALUE: &str = "ACSettingIndex";

/// La API no distingue un índice propio de uno heredado: se mira el Registro.
/// Solo lectura (esas claves son de SYSTEM y los administradores no las escriben).
pub(super) fn has_ac_override(scheme: u128, id: PowerSettingId) -> io::Result<bool> {
    let path = format!(
        r"{SCHEMES}\{}\{}\{}",
        format_guid(scheme),
        format_guid(id.subgroup),
        format_guid(id.setting)
    );
    let value = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)
        .and_then(|key| key.get_raw_value(AC_VALUE));
    match value {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Cualquier ajuste que algún plan de este equipo tenga escrito.
#[cfg(test)]
pub(super) fn first_ac_override() -> Option<(u128, PowerSettingId)> {
    use super::parse_guid;
    let open = |key: &RegKey, name: &str| key.open_subkey_with_flags(name, KEY_READ | KEY_WOW64_64KEY).ok();
    let root = open(&RegKey::predef(HKEY_LOCAL_MACHINE), SCHEMES)?;
    for scheme in root.enum_keys().flatten() {
        let Some(plan) = open(&root, &scheme) else { continue };
        for subgroup in plan.enum_keys().flatten() {
            let Some(group) = open(&plan, &subgroup) else { continue };
            for setting in group.enum_keys().flatten() {
                if open(&group, &setting).is_some_and(|k| k.get_raw_value(AC_VALUE).is_ok()) {
                    let id = PowerSettingId { subgroup: parse_guid(&subgroup)?, setting: parse_guid(&setting)? };
                    return Some((parse_guid(&scheme)?, id));
                }
            }
        }
    }
    None
}

pub(super) fn write_ac(scheme: u128, id: PowerSettingId, value: u32) -> io::Result<()> {
    let (guid, sub, setting) = (GUID::from_u128(scheme), GUID::from_u128(id.subgroup), GUID::from_u128(id.setting));
    // SAFETY: los tres GUID viven durante la llamada.
    check(unsafe { PowerWriteACValueIndex(None, &guid, Some(&sub), Some(&setting), value) })?;
    // Los cambios en el plan activo solo surten efecto al reactivarlo.
    if active()? == scheme {
        set_active(scheme)?;
    }
    Ok(())
}
