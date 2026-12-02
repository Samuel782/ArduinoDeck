//! Stato centrale: configurazione, stato del collegamento, logica dei tasti e dei LED.

use crate::actions;
use crate::config::{hex_color, Action, Config, KeyBinding, LedEffect, LedFollow};
use crate::midi::Midi;
use crate::obs::{ObsMsg, ObsSender, ObsState};
use crate::tray;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tauri::{AppHandle, Emitter};

/// Messaggi verso il thread che gestisce la porta seriale.
pub enum DeviceMsg {
    /// Riga di protocollo da inviare (senza \n).
    Line(String),
    /// Chiudi la porta e ricollegati (es. dopo aver cambiato porta).
    Reconnect,
    /// Chiusura del programma: manda BYE e termina.
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Status {
    pub connected: bool,
    pub port: Option<String>,
    pub firmware: Option<String>,
    pub message: String,
}

#[derive(Clone, Serialize)]
struct KeyEvent {
    id: u8,
    down: bool,
}

#[derive(Default)]
struct Runtime {
    /// Stato degli interruttori: (id profilo, id tasto) → acceso.
    toggles: HashMap<(String, u8), bool>,
    /// Tasti con azione lunga attualmente premuti.
    pressed: HashMap<u8, Instant>,
    long_fired: HashSet<u8>,
    status: Status,
}

pub struct Core {
    pub app: AppHandle,
    config: Mutex<Config>,
    rt: Mutex<Runtime>,
    out: Sender<DeviceMsg>,
    config_path: PathBuf,
    pub midi: Midi,
    pub obs_tx: ObsSender,
    obs_state: Mutex<ObsState>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Core {
    pub fn new(app: AppHandle, config_path: PathBuf, out: Sender<DeviceMsg>, obs_tx: ObsSender) -> Core {
        let config = Config::load(&config_path);
        let midi = Midi::new();
        midi.warm_up(&config.midi.port);
        Core {
            app,
            config: Mutex::new(config),
            rt: Mutex::new(Runtime::default()),
            out,
            config_path,
            midi,
            obs_tx,
            obs_state: Mutex::new(ObsState::default()),
        }
    }

    // ------------------------------------------------------------ configurazione

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    pub fn config_path(&self) -> &PathBuf {
        &self.config_path
    }

    pub fn save_config(&self, new: Config) -> Result<Config, String> {
        let new = new.sanitized();
        let (port_changed, midi_changed, obs_changed) = {
            let mut cfg = lock(&self.config);
            let changed = (cfg.port != new.port, cfg.midi != new.midi, cfg.obs != new.obs);
            *cfg = new.clone();
            changed
        };
        new.save(&self.config_path)?;
        if port_changed {
            self.send(DeviceMsg::Reconnect);
        }
        if midi_changed {
            self.midi.warm_up(&new.midi.port);
        }
        if obs_changed {
            let _ = self.obs_tx.send(ObsMsg::Reconfigure);
        }
        self.after_config_change(false);
        Ok(new)
    }

    pub fn set_active_profile(&self, id: &str) -> Result<(), String> {
        {
            let mut cfg = lock(&self.config);
            if !cfg.profiles.iter().any(|p| p.id == id) {
                return Err(format!("profilo \"{id}\" inesistente"));
            }
            if cfg.active_profile == id {
                return Ok(());
            }
            cfg.active_profile = id.to_string();
            cfg.save(&self.config_path)?;
        }
        self.after_config_change(true);
        Ok(())
    }

    pub fn cycle_profile(&self, delta: i32) -> Result<(), String> {
        let id = {
            let cfg = lock(&self.config);
            let n = cfg.profiles.len() as i32;
            let i = (cfg.active_index() as i32 + delta).rem_euclid(n);
            cfg.profiles[i as usize].id.clone()
        };
        self.set_active_profile(&id)
    }

    /// Dopo una modifica: aggiorna LED e menu, e (se serve) avvisa l'interfaccia.
    fn after_config_change(&self, notify_ui: bool) {
        self.refresh_leds();
        tray::refresh(&self.app);
        if notify_ui {
            let _ = self.app.emit("deck-config", self.config());
        }
    }

    // ------------------------------------------------------------ stato collegamento

    pub fn status(&self) -> Status {
        lock(&self.rt).status.clone()
    }

    pub fn set_status(&self, status: Status) {
        {
            let mut rt = lock(&self.rt);
            if rt.status.connected == status.connected
                && rt.status.message == status.message
                && rt.status.port == status.port
            {
                return;
            }
            rt.status = status.clone();
        }
        let _ = self.app.emit("deck-status", status);
        tray::refresh(&self.app);
    }

    pub fn on_connected(&self, port: &str, hello: &str) {
        {
            let mut rt = lock(&self.rt);
            rt.pressed.clear();
            rt.long_fired.clear();
        }
        let fw = hello.split_whitespace().nth(2).map(str::to_string);
        self.set_status(Status {
            connected: true,
            port: Some(port.to_string()),
            firmware: fw,
            message: format!("Collegato su {port}"),
        });
        self.refresh_leds();
    }

    pub fn on_disconnected(&self) {
        let mut rt = lock(&self.rt);
        rt.pressed.clear();
        rt.long_fired.clear();
    }

    // ------------------------------------------------------------ OBS

    pub fn obs_state(&self) -> ObsState {
        lock(&self.obs_state).clone()
    }

    pub fn set_obs_state(&self, state: ObsState) {
        *lock(&self.obs_state) = state.clone();
        self.refresh_leds();
        let _ = self.app.emit("obs-state", state);
    }

    // ------------------------------------------------------------ LED

    pub fn send(&self, msg: DeviceMsg) {
        let _ = self.out.send(msg);
    }

    fn send_line(&self, line: String) {
        self.send(DeviceMsg::Line(line));
    }

    /// Righe di protocollo che descrivono lo stato completo dei LED.
    pub fn led_lines(&self) -> Vec<String> {
        let cfg = lock(&self.config);
        let rt = lock(&self.rt);
        let obs = lock(&self.obs_state);
        let p = cfg.active();
        let is_on = |id: u8, kb: &KeyBinding| match &kb.led_follow {
            LedFollow::Toggle => *rt.toggles.get(&(p.id.clone(), id)).unwrap_or(&false),
            LedFollow::ObsRecording => obs.recording,
            LedFollow::ObsStreaming => obs.streaming,
            LedFollow::ObsVirtualcam => obs.virtualcam,
            LedFollow::ObsReplayBuffer => obs.replay_buffer,
            LedFollow::ObsInputMuted { input } => *obs.muted.get(input).unwrap_or(&false),
            LedFollow::ObsScene { scene } => obs.connected && !scene.is_empty() && &obs.scene == scene,
        };

        let mut lines = vec![format!("B {}", cfg.brightness)];
        lines.push(match p.led_effect {
            LedEffect::Solid => format!("L 0 SOLID {}", hex_color(&p.color)),
            LedEffect::Breathe => format!("L 0 BREATHE {} 3000", hex_color(&p.color)),
            LedEffect::Off => "L 0 OFF".to_string(),
        });
        for led in 1..=2u8 {
            let on = p.keys.iter().find(|(id, kb)| kb.toggle_led == led && is_on(**id, kb));
            lines.push(match on {
                Some((_, kb)) => format!("L {led} SOLID {}", hex_color(&kb.toggle_color)),
                None => format!("L {led} OFF"),
            });
        }
        lines
    }

    pub fn refresh_leds(&self) {
        for line in self.led_lines() {
            self.send_line(line);
        }
    }

    pub fn flash_error(&self) {
        self.send_line("F * FF0000 350".into());
    }

    // ------------------------------------------------------------ tasti

    fn binding(&self, id: u8) -> Option<(String, KeyBinding)> {
        let cfg = lock(&self.config);
        let p = cfg.active();
        p.keys.get(&id).map(|kb| (p.id.clone(), kb.clone()))
    }

    pub fn on_key(self: &Arc<Self>, id: u8, down: bool) {
        let _ = self.app.emit("deck-key", KeyEvent { id, down });

        if down {
            let (feedback, color) = {
                let cfg = lock(&self.config);
                (cfg.press_feedback, hex_color(&cfg.feedback_color))
            };
            if feedback {
                self.send_line(format!("F 0 {color} 80"));
            }
            let Some((profile, kb)) = self.binding(id) else { return };
            if kb.long_action.is_none() {
                // Nessuna azione lunga: parti subito, è più reattivo.
                self.trigger(id, &profile, kb, false, true);
            } else {
                let mut rt = lock(&self.rt);
                rt.pressed.insert(id, Instant::now());
                rt.long_fired.remove(&id);
            }
        } else {
            let (was_tracked, fire_short) = {
                let mut rt = lock(&self.rt);
                let tracked = rt.pressed.remove(&id).is_some();
                (tracked, tracked && !rt.long_fired.remove(&id))
            };
            let Some((profile, kb)) = self.binding(id) else { return };
            if fire_short {
                self.trigger(id, &profile, kb, false, false);
            } else if !was_tracked && kb.long_action.is_none() {
                // L'azione è partita alla pressione: chiudi note MIDI / OSC momentanei.
                actions::release(self, kb.action);
            }
        }
    }

    /// Chiamata di continuo dal thread seriale: fa partire le pressioni lunghe.
    pub fn tick(self: &Arc<Self>) {
        let threshold = lock(&self.config).long_press_ms as u128;
        let due: Vec<u8> = {
            let mut rt = lock(&self.rt);
            let ids: Vec<u8> = rt
                .pressed
                .iter()
                .filter(|(id, t)| !rt.long_fired.contains(id) && t.elapsed().as_millis() >= threshold)
                .map(|(id, _)| *id)
                .collect();
            for id in &ids {
                rt.long_fired.insert(*id);
            }
            ids
        };
        for id in due {
            if let Some((profile, kb)) = self.binding(id) {
                self.trigger(id, &profile, kb, true, false);
            }
        }
    }

    /// `momentary` = arriverà un rilascio (azione partita alla pressione, senza azione lunga).
    fn trigger(self: &Arc<Self>, id: u8, profile: &str, kb: KeyBinding, long: bool, momentary: bool) {
        let action: Action = if long { kb.long_action } else { kb.action };
        if !long && kb.toggle_led > 0 && kb.led_follow == LedFollow::Toggle {
            {
                let mut rt = lock(&self.rt);
                let state = rt.toggles.entry((profile.to_string(), id)).or_insert(false);
                *state = !*state;
            }
            self.refresh_leds();
        }
        actions::run(self, action, momentary);
    }

    // ------------------------------------------------------------ chiusura

    pub fn shutdown(&self) {
        self.send(DeviceMsg::Shutdown);
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}
