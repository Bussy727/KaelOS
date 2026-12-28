//! Límites del shell: no engancha teclado ni eventos ni inyecta nada, solo `taskbar.rs` toca la
//! barra de tareas de Windows (y siempre la devuelve), y los módulos retirados no vuelven.

use std::fs;
use std::path::{Path, PathBuf};

fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x == "rs") { out.push(p) }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&root, &mut files);
    assert!(files.len() > 5, "no se encontró el código fuente");
    files.into_iter()
        .map(|p| (p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), fs::read_to_string(&p).unwrap()))
        .collect()
}

fn files_with(needle: &str) -> Vec<String> {
    sources().into_iter().filter(|(_, s)| s.contains(needle)).map(|(n, _)| n).collect()
}

#[test]
fn sin_ganchos_ni_inyeccion() {
    for api in [
        "WH_KEYBOARD_LL", "WH_MOUSE_LL", "SetWindowsHookEx", "SetWinEventHook", "RegisterHotKey",
        "CreateRemoteThread", "WriteProcessMemory", "VirtualAllocEx", "LoadLibrary", "OpenProcess(",
    ] {
        assert!(files_with(api).is_empty(), "{api} en {:?}", files_with(api));
    }
}

#[test]
fn solo_taskbar_toca_la_barra_de_windows() {
    for api in ["ABS_AUTOHIDE", "ABM_SETSTATE", "DWMWA_BORDER_COLOR"] {
        assert_eq!(files_with(api), ["taskbar.rs"], "{api}");
    }
    // Los demás la nombran solo para compararla: pantalla completa, título, foco y ventanas del dock.
    let mut names = files_with("Shell_TrayWnd");
    names.sort();
    assert_eq!(names, ["a11y.rs", "dock.rs", "fullscreen.rs", "status.rs", "taskbar.rs"]);
    for f in ["a11y.rs", "fullscreen.rs", "status.rs"] {
        assert!(!sources().iter().any(|(n, s)| n == f && (s.contains("ShowWindow") || s.contains("SetWindowPos"))), "{f} mueve ventanas");
    }
}

/// `ShowWindow` y `WM_CLOSE` no llegan a una ventana de administrador (UIPI); las órdenes de su
/// menú de sistema, sí. El dock solo puede usar estas con ventanas ajenas.
#[test]
fn el_dock_ordena_con_el_menu_de_sistema() {
    let dock = sources().into_iter().find(|(f, _)| f == "dock.rs").map(|(_, s)| s).unwrap();
    let code: String = dock.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    for sc in ["SC_MINIMIZE", "SC_RESTORE", "SC_CLOSE"] {
        assert!(code.contains(sc), "falta {sc}");
    }
    for no in ["SW_MINIMIZE", "SW_RESTORE", "WM_CLOSE", "CloseWindow(", "OpenIcon("] {
        assert!(!code.contains(no), "{no} en dock.rs");
    }
}

#[test]
fn solo_mueve_sus_propias_ventanas() {
    // `SetWindowPos` solo en `appbar.rs` (franja propia) y los pop-ups propios; nada de tiling.
    for f in files_with("SetWindowPos") {
        assert!(["appbar.rs", "main.rs", "panel.rs", "calendar.rs"].contains(&f.as_str()), "SetWindowPos en {f}");
    }
    assert!(files_with("MoveWindow(").is_empty());
}

#[test]
fn los_modulos_retirados_no_vuelven() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for m in ["switcher", "winkey", "config", "dashboard", "music", "image", "borders", "launcher", "apps", "legacy"] {
        assert!(!src.join(format!("{m}.rs")).exists(), "{m}.rs sigue");
        assert!(files_with(&format!("mod {m};")).is_empty(), "mod {m} sigue declarado");
    }
    for name in ["BlockWinKeyInGames", "\"AltTab\"", "HOTKEY_PANIC", "--restart"] {
        assert!(files_with(name).is_empty(), "{name} en {:?}", files_with(name));
    }
}

/// Toda ventana del shell se maneja con el teclado y la lee Narrador. El atajo de entrada lo escucha
/// el Explorador (acceso «Barra de KaelOS»): aquí sigue sin registrarse ninguno.
#[test]
fn todas_las_ventanas_tienen_teclado_y_lector() {
    let windows = files_with("CreateWindowExW(ex");
    assert_eq!(windows.len(), 5, "{windows:?}");
    for (f, src) in sources().into_iter().filter(|(f, _)| windows.contains(f)) {
        for call in ["a11y::mine(", "WM_GETOBJECT => a11y::object(", "a11y::focused("] {
            assert!(src.contains(call), "{call} falta en {f}");
        }
    }
}

/// Ningún `unwrap()`/`expect()` fuera de los tests (un fallo de Win32/DWM/COM se anota en
/// `shell.log` y se sigue), y nada de las interfaces COM sin documentar de escritorios virtuales.
#[test]
fn sin_unwrap_ni_com_sin_documentar() {
    for (file, src) in sources() {
        let code = src.split("#[cfg(test)]").next().unwrap_or("");
        for (n, line) in code.lines().enumerate() {
            let line = line.split("//").next().unwrap_or("");
            assert!(!line.contains(".unwrap()") && !line.contains(".expect("), "{file}:{}: {line}", n + 1);
        }
        for com in ["IVirtualDesktopManagerInternal", "IVirtualDesktop", "IApplicationViewCollection"] {
            assert!(!src.contains(com), "{com} en {file}");
        }
    }
}

/// Instancia única, DPI por monitor antes de crear ventanas, y las franjas y la barra de
/// Windows devueltas por todos los caminos de salida.
#[test]
fn ciclo_de_vida_blindado() {
    let main = sources().into_iter().find(|(f, _)| f == "main.rs").map(|(_, s)| s).unwrap_or_default();
    let pos = |s: &str| main.find(s).unwrap_or_else(|| panic!("falta {s}"));
    assert!(pos("DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)") < pos("CreateWindowExW"));
    assert!(pos("CreateMutexW") < pos("CreateWindowExW"));
    for path in ["WM_CLOSE =>", "WM_ENDSESSION if", "WM_DESTROY =>", "impl Drop for Release", "set_hook"] {
        let at = pos(path);
        assert!(main[at..].find("appbar::release()").is_some_and(|d| d < 400), "{path} no libera la franja");
    }
    // `WM_CLOSE` acaba en `WM_DESTROY`, que cierra el dock (y este devuelve la barra de Windows).
    for (path, call) in [
        ("WM_ENDSESSION if", "taskbar::restore()"),
        ("WM_DESTROY =>", "dock::close()"),
        ("impl Drop for Release", "taskbar::restore()"),
        ("set_hook", "taskbar::restore()"),
    ] {
        assert!(main[pos(path)..].find(call).is_some_and(|d| d < 400), "{path} no devuelve la barra de Windows");
    }
    assert!(pos("taskbar::cleanup()") < pos("dock::sync(inst)"), "primero se deshace lo de un cierre brusco");
    assert!(main.contains("WM_DPICHANGED | WM_DISPLAYCHANGE"));
    assert!(main.contains("WS_EX_NOACTIVATE") && main.contains("WS_EX_TOOLWINDOW"));
}
