//! `kaelfetch.exe`: resumen del equipo para Windows Terminal, con el logo de KaelOS.
//! Solo lee (Registro, `GlobalMemoryStatusEx`, `NtQueryTimerResolution`); no escribe nada.

use windows::Win32::System::Console::{GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_OUTPUT_HANDLE};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[path = "../osinfo.rs"]
mod osinfo;
#[cfg(test)]
use osinfo::product;

#[link(name = "ntdll")]
unsafe extern "system" {
    /// En unidades de 100 ns. Sin documentar en el SDK, pero estable desde Windows XP.
    fn NtQueryTimerResolution(max: *mut u32, min: *mut u32, current: *mut u32) -> i32;
}

const LOGO: [&str; 8] = [
    "       ▄▄▀▀▄▄       ",
    "   ▄▄▀▀      ▀▀▄▄   ",
    "  █▀▀▄▄      ▄▄▀▀█  ",
    "  █    ▀▀▄▄▀▀    █  ",
    "  █      █       █  ",
    "  █      █       █  ",
    "   ▀▀▄▄  █   ▄▄▀▀   ",
    "       ▀▀█▀▀        ",
];

/// 100 ns → «0,500 ms».
fn ms(units: u32) -> String {
    format!("{:.3} ms", units as f64 / 10_000.0).replace('.', ",")
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64).replace('.', ",")
}

fn on_off(v: bool) -> &'static str {
    if v { "activo" } else { "apagado" }
}

fn info() -> Vec<(&'static str, String)> {
    let (so, kernel) = osinfo::windows();

    let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `mem` lleva su tamaño en `dwLength` y vive durante la llamada.
    let ram = match unsafe { GlobalMemoryStatusEx(&mut mem) } {
        Ok(()) => format!("{} libres de {}", gb(mem.ullAvailPhys), gb(mem.ullTotalPhys)),
        Err(_) => "sin datos".into(),
    };
    let (mut max, mut min, mut cur) = (0u32, 0u32, 0u32);
    // SAFETY: escribe tres `u32`, vivos durante la llamada.
    let timer = if unsafe { NtQueryTimerResolution(&mut max, &mut min, &mut cur) } >= 0 {
        // `max` es el intervalo más largo (15,625 ms) y `min` el más fino que admite el equipo.
        format!("{} (más fina {} · de serie {})", ms(cur), ms(min), ms(max))
    } else {
        "sin datos".into()
    };
    let game_mode = osinfo::game_mode();
    vec![
        ("SO", so),
        ("Kernel", kernel),
        ("RAM", ram),
        ("Temporizador", timer),
        ("Modo de juego", on_off(game_mode).into()),
    ]
}

fn main() {
    // SAFETY: `mode` vive durante las llamadas; la salida estándar no se cierra.
    let color = unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = Default::default();
        std::env::var_os("NO_COLOR").is_none()
            && h.is_ok_and(|h| GetConsoleMode(h, &mut mode).is_ok() && SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING).is_ok())
    };
    let (violet, bold, dim, reset) = if color { ("\x1b[38;2;139;92;246m", "\x1b[1m", "\x1b[38;2;107;114;128m", "\x1b[0m") } else { ("", "", "", "") };
    let mut right = vec![format!("{violet}{bold}KaelOS{reset}"), format!("{dim}───────{reset}")];
    right.extend(info().into_iter().map(|(k, v)| format!("{violet}{bold}{k:<14}{reset}{v}")));
    println!();
    for i in 0..LOGO.len().max(right.len()) {
        println!("{violet}{}{reset}  {}", LOGO.get(i).copied().unwrap_or("                    "), right.get(i).map(String::as_str).unwrap_or(""));
    }
    println!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatos() {
        assert_eq!(product("Windows 10 Pro", 26300), "Windows 11 Pro");
        assert_eq!(product("Windows 10 Pro", 19045), "Windows 10 Pro");
        assert_eq!(ms(5000), "0,500 ms");
        assert_eq!(ms(156_250), "15,625 ms");
        assert_eq!(gb(16 << 30), "16,0 GB");
        assert!(LOGO.iter().all(|l| l.chars().count() == 20), "el logo alinea la columna de datos");
    }
}
