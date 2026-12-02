//! Icona nella barra dei menu (macOS) / area di notifica (Windows).

use crate::core::{Core, DeviceMsg};
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

const TRAY_ID: &str = "main";

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let core = app.state::<Arc<Core>>();
    let cfg = core.config();
    let status = core.status();

    let dot = if status.connected { "🟢" } else { "⚪️" };
    let status_item = MenuItem::with_id(app, "status", format!("{dot} {}", status.message), false, None::<&str>)?;

    let profile_items: Vec<CheckMenuItem<Wry>> = cfg
        .profiles
        .iter()
        .map(|p| {
            CheckMenuItem::with_id(
                app,
                format!("profile:{}", p.id),
                &p.name,
                true,
                p.id == cfg.active_profile,
                None::<&str>,
            )
        })
        .collect::<tauri::Result<_>>()?;
    let profile_refs: Vec<&dyn IsMenuItem<Wry>> = profile_items.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    let profiles = Submenu::with_items(app, "Profilo", true, &profile_refs)?;

    let open = MenuItem::with_id(app, "open", "Configura…", true, None::<&str>)?;
    let reconnect = MenuItem::with_id(app, "reconnect", "Ricollega", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Esci da ArduinoDeck", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &status_item,
            &PredefinedMenuItem::separator(app)?,
            &profiles,
            &open,
            &reconnect,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )
}

pub fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let menu = build_menu(app)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .tooltip("ArduinoDeck")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            let core = app.state::<Arc<Core>>();
            match id {
                "open" => show_window(app),
                "reconnect" => core.send(DeviceMsg::Reconnect),
                "quit" => app.exit(0),
                _ => {
                    if let Some(pid) = id.strip_prefix("profile:") {
                        let _ = core.set_active_profile(pid);
                    }
                }
            }
        })
        .build(app)?;
    Ok(())
}

/// Ricostruisce il menu (stato del collegamento, profilo attivo).
pub fn refresh(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    if let Ok(menu) = build_menu(app) {
        let _ = tray.set_menu(Some(menu));
    }
    let core = app.state::<Arc<Core>>();
    let status = core.status();
    let _ = tray.set_tooltip(Some(format!("ArduinoDeck — {}", status.message)));
}
