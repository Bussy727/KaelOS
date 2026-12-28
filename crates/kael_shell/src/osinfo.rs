//! Lecturas del sistema compartidas por el shell y `kaelfetch.exe` (este lo incluye con `#[path]`).
//! Solo leen el Registro.
#![allow(dead_code)] // cada binario usa una parte

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};

pub fn reg_sz(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: `key` y `name` son siempre `w!`, y `len` lleva los bytes que caben en `buf`.
    unsafe { RegGetValueW(root, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)) }.ok().ok()?;
    let n = (len as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n]))
}

pub fn reg_dword(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    // SAFETY: como en `reg_sz`; con `RRF_RT_REG_DWORD` Windows solo escribe 4 bytes, los de `v`.
    unsafe { RegGetValueW(root, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as _), Some(&mut n)) }.ok().ok()?;
    Some(v)
}

/// El Registro sigue diciendo «Windows 10» en Windows 11 (compilación 22000 en adelante).
pub fn product(name: &str, build: u32) -> String {
    if build >= 22_000 { name.replacen("Windows 10", "Windows 11", 1) } else { name.to_string() }
}

/// Modo de juego: sin el valor, Windows lo deja encendido.
pub fn game_mode() -> bool {
    reg_dword(HKEY_CURRENT_USER, w!(r"Software\Microsoft\GameBar"), w!("AutoGameModeEnabled")) != Some(0)
}

/// «Windows 11 Pro 25H2» y «NT 10.0.26300.1234».
pub fn windows() -> (String, String) {
    let nt = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let build: u32 = reg_sz(HKEY_LOCAL_MACHINE, nt, w!("CurrentBuildNumber")).and_then(|b| b.parse().ok()).unwrap_or(0);
    let ubr = reg_dword(HKEY_LOCAL_MACHINE, nt, w!("UBR")).unwrap_or(0);
    let name = product(&reg_sz(HKEY_LOCAL_MACHINE, nt, w!("ProductName")).unwrap_or_else(|| "Windows".into()), build);
    let display = reg_sz(HKEY_LOCAL_MACHINE, nt, w!("DisplayVersion")).unwrap_or_default();
    (format!("{name} {display}").trim_end().to_string(), format!("NT 10.0.{build}.{ubr}"))
}
