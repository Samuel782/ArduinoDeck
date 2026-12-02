// Niente finestra di console su Windows nelle build di rilascio.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod config;
mod core;
mod device;
mod midi;
mod obs;
mod osc;
mod tray;

use crate::config::{Action, Config};
use crate::core::{Core, DeviceMsg, Status};
use crate::device::PortInfo;
use crate::obs::ObsState;
use serde::Serialize;
use std::sync::{mpsc, Arc};
use tauri::{Manager, RunEvent, State, WindowEvent};

#[derive(Serialize)]
struct AppState {
    config: Config,
    status: Status,
    ports: Vec<PortInfo>,
    config_path: String,
    obs: ObsState,
    midi_ports: Vec<String>,
    midi_virtual: bool,
}

#[tauri::command]
fn get_state(core: State<Arc<Core>>) -> AppState {
    AppState {
        config: core.config(),
        status: core.status(),
        ports: device::list_ports(),
        config_path: core.config_path().display().to_string(),
        obs: core.obs_state(),
        midi_ports: midi::list_ports(),
        midi_virtual: midi::virtual_supported(),
    }
}

#[tauri::command]
fn list_midi_ports() -> Vec<String> {
    midi::list_ports()
}

#[tauri::command]
async fn obs_scene_items(core: State<'_, Arc<Core>>, scene: String) -> Result<Vec<String>, String> {
    obs::scene_items(&core.obs_tx, scene).await
}

#[tauri::command]
fn save_config(core: State<Arc<Core>>, config: Config) -> Result<Config, String> {
    core.save_config(config)
}

#[tauri::command]
fn set_active_profile(core: State<Arc<Core>>, id: String) -> Result<(), String> {
    core.set_active_profile(&id)
}

#[tauri::command]
fn list_ports() -> Vec<PortInfo> {
    device::list_ports()
}

#[tauri::command]
fn reconnect(core: State<Arc<Core>>) {
    core.send(DeviceMsg::Reconnect);
}

/// Prova un'azione dall'interfaccia (in un thread a parte: mai sul thread principale,
/// che serve alla tastiera virtuale).
#[tauri::command]
fn test_action(core: State<Arc<Core>>, action: Action) -> Result<(), String> {
    if let Action::Hotkey { keys } = &action {
        actions::parse_hotkey(keys)?;
    }
    actions::run(&core, action, false);
    Ok(())
}

#[tauri::command]
fn check_hotkey(keys: String) -> Result<(), String> {
    actions::parse_hotkey(&keys).map(|_| ())
}

fn main() {
    let app = tauri::Builder::default()
        .setup(|app| {
            // Solo icona nella barra dei menu, niente icona nel Dock.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let path = app.path().app_config_dir()?.join("config.json");
            let first_run = !path.exists();
            let (tx, rx) = mpsc::channel();
            let (obs_tx, obs_rx) = obs::channel();
            let core = Arc::new(Core::new(app.handle().clone(), path, tx, obs_tx));
            app.manage(core.clone());

            tray::create(app.handle())?;
            obs::spawn(core.clone(), obs_rx);
            device::spawn(core, rx);

            // Al primo avvio apri subito la configurazione.
            if first_run || std::env::args().any(|a| a == "--show") {
                tray::show_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Chiudere la finestra la nasconde soltanto: il programma resta nella barra.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_config,
            set_active_profile,
            list_ports,
            reconnect,
            test_action,
            check_hotkey,
            list_midi_ports,
            obs_scene_items
        ])
        .build(tauri::generate_context!())
        .expect("errore all'avvio di ArduinoDeck");

    app.run(|app, event| match event {
        // Senza finestre aperte il programma deve restare vivo nella barra.
        RunEvent::ExitRequested { api, code, .. } if code.is_none() => api.prevent_exit(),
        RunEvent::Exit => app.state::<Arc<Core>>().shutdown(),
        _ => {}
    });
}
