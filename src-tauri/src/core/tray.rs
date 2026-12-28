//! Bandeja del sistema: abrir, Game Booster, liberar
//! memoria, restauración de emergencia y salir.

use crate::commands::AppState;
use crate::shell;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

const TRAY: &str = "main";
const TITLE: &str = "KaelOS Manager";

struct BoosterItem(CheckMenuItem<Wry>);

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let enabled = app.state::<AppState>().settings.get().booster.enabled;
    let booster = CheckMenuItem::with_id(app, "booster", "Game Booster", true, enabled, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &item("open", "Abrir KaelOS Manager")?,
            &PredefinedMenuItem::separator(app)?,
            &booster,
            &item("purge", "Liberar memoria en espera")?,
            &PredefinedMenuItem::separator(app)?,
            &item("restore", "Restauración de emergencia")?,
            &item("quit", "Salir")?,
        ],
    )?;
    app.manage(BoosterItem(booster));

    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip(TITLE)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => shell::show_main(app),
            "booster" => {
                // Windows ya ha alternado la marca: se guarda lo que muestra.
                let checked = app.state::<BoosterItem>().0.is_checked().unwrap_or(false);
                shell::set_booster_enabled(app, checked);
            }
            "purge" => shell::quick_purge(app),
            "restore" => shell::emergency_restore(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                shell::show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn set_booster_checked(app: &AppHandle, checked: bool) {
    if let Some(item) = app.try_state::<BoosterItem>() {
        let _ = item.0.set_checked(checked);
    }
}

/// Windows recorta la etiqueta de la bandeja a 127 caracteres.
pub fn set_tooltip(app: &AppHandle, last: &str) {
    if let Some(tray) = app.tray_by_id(TRAY) {
        let text: String = format!("{TITLE}\n{last}").chars().take(127).collect();
        let _ = tray.set_tooltip(Some(text));
    }
}
