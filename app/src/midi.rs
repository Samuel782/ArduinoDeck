//! Uscita MIDI: il pad come controller MIDI per DAW, luci, VJ, ecc.

use crate::config::{MidiKind, MidiMode};
use midir::{MidiOutput, MidiOutputConnection};
use std::collections::HashMap;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const VIRTUAL_PORT_NAME: &str = "ArduinoDeck";
const CLIENT_NAME: &str = "ArduinoDeck";

pub struct Midi {
    /// Connessione aperta e impostazione a cui corrisponde.
    conn: Mutex<Option<(String, MidiOutputConnection)>>,
    /// Stato degli interruttori MIDI: (canale, tipo, numero) → acceso.
    toggles: Mutex<HashMap<(u8, u8, u8), bool>>,
}

/// Un messaggio MIDI configurato su un tasto.
#[derive(Clone, Copy)]
pub struct MidiMsg {
    pub kind: MidiKind,
    pub channel: u8,
    pub number: u8,
    pub value: u8,
    pub mode: MidiMode,
}

impl MidiMsg {
    fn ch(&self) -> u8 {
        self.channel.clamp(1, 16) - 1
    }
    fn num(&self) -> u8 {
        self.number.min(127)
    }
    fn val(&self) -> u8 {
        self.value.min(127)
    }
    fn on(&self) -> Vec<u8> {
        match self.kind {
            MidiKind::Note => vec![0x90 | self.ch(), self.num(), self.val().max(1)],
            MidiKind::Cc => vec![0xB0 | self.ch(), self.num(), self.val()],
            MidiKind::Program => vec![0xC0 | self.ch(), self.num()],
        }
    }
    fn off(&self) -> Option<Vec<u8>> {
        match self.kind {
            MidiKind::Note => Some(vec![0x80 | self.ch(), self.num(), 0]),
            MidiKind::Cc => Some(vec![0xB0 | self.ch(), self.num(), 0]),
            MidiKind::Program => None,
        }
    }
    fn key(&self) -> (u8, u8, u8) {
        (self.ch(), self.kind as u8, self.num())
    }
}

/// Porte MIDI di uscita disponibili (esclusa la nostra porta virtuale).
pub fn list_ports() -> Vec<String> {
    let Ok(out) = MidiOutput::new(CLIENT_NAME) else { return vec![] };
    out.ports()
        .iter()
        .filter_map(|p| out.port_name(p).ok())
        .filter(|n| !n.contains(VIRTUAL_PORT_NAME))
        .collect()
}

pub fn virtual_supported() -> bool {
    cfg!(unix)
}

impl Midi {
    pub fn new() -> Midi {
        Midi { conn: Mutex::new(None), toggles: Mutex::new(HashMap::new()) }
    }

    fn open(setting: &str) -> Result<MidiOutputConnection, String> {
        let out = MidiOutput::new(CLIENT_NAME).map_err(|e| e.to_string())?;
        if setting.is_empty() {
            #[cfg(unix)]
            {
                use midir::os::unix::VirtualOutput;
                return out
                    .create_virtual(VIRTUAL_PORT_NAME)
                    .map_err(|e| format!("porta MIDI virtuale non creata: {e}"));
            }
            #[cfg(not(unix))]
            {
                return Err("su Windows scegli una porta MIDI nelle impostazioni (es. una porta di loopMIDI)".into());
            }
        }
        let port = out
            .ports()
            .into_iter()
            .find(|p| out.port_name(p).map(|n| n == setting).unwrap_or(false))
            .ok_or_else(|| format!("porta MIDI \"{setting}\" non trovata"))?;
        out.connect(&port, "ArduinoDeck-out").map_err(|e| e.to_string())
    }

    fn send(&self, setting: &str, bytes: &[u8]) -> Result<(), String> {
        let mut guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().map(|(s, _)| s != setting).unwrap_or(true) {
            *guard = None; // chiudi la vecchia prima di aprirne un'altra
            *guard = Some((setting.to_string(), Self::open(setting)?));
        }
        let (_, conn) = guard.as_mut().unwrap();
        if let Err(e) = conn.send(bytes) {
            *guard = None; // porta sparita: riapri al prossimo invio
            return Err(format!("invio MIDI fallito: {e}"));
        }
        Ok(())
    }

    /// Apre subito la porta, così la porta virtuale compare nelle app musicali all'avvio.
    pub fn warm_up(&self, setting: &str) {
        let mut guard = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().map(|(s, _)| s == setting).unwrap_or(false) {
            return;
        }
        *guard = None;
        match Self::open(setting) {
            Ok(c) => *guard = Some((setting.to_string(), c)),
            Err(e) => eprintln!("MIDI: {e}"),
        }
    }

    /// Pressione. `momentary_ok` è falso nelle macro e nelle pressioni lunghe,
    /// dove non arriva un rilascio: lì "momentaneo" diventa un impulso.
    pub fn press(&self, setting: &str, m: MidiMsg, momentary_ok: bool) -> Result<(), String> {
        match (m.mode, m.kind) {
            (_, MidiKind::Program) => self.send(setting, &m.on()),
            (MidiMode::Toggle, _) => {
                let on = {
                    let mut t = self.toggles.lock().unwrap_or_else(|e| e.into_inner());
                    let s = t.entry(m.key()).or_insert(false);
                    *s = !*s;
                    *s
                };
                let bytes = if on { m.on() } else { m.off().unwrap_or_default() };
                self.send(setting, &bytes)
            }
            (MidiMode::Momentary, _) if momentary_ok => self.send(setting, &m.on()),
            _ => {
                self.send(setting, &m.on())?;
                thread::sleep(Duration::from_millis(60));
                match m.off() {
                    Some(off) => self.send(setting, &off),
                    None => Ok(()),
                }
            }
        }
    }

    /// Rilascio del tasto: chiude le note/CC momentanei.
    pub fn release(&self, setting: &str, m: MidiMsg) -> Result<(), String> {
        if m.mode == MidiMode::Momentary {
            if let Some(off) = m.off() {
                return self.send(setting, &off);
            }
        }
        Ok(())
    }
}
