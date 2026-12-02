//! Configurazione persistente (profili, tasti, azioni) salvata in JSON.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Numero di tasti fisici del pad (ID 1..=17, come nel firmware).
pub const KEY_COUNT: u8 = 17;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Porta seriale; stringa vuota = ricerca automatica.
    pub port: String,
    /// Luminosità globale dei LED (0-255).
    pub brightness: u8,
    /// Oltre questa durata una pressione conta come "lunga".
    pub long_press_ms: u32,
    /// Flash sul LED 0 a ogni pressione.
    pub press_feedback: bool,
    pub feedback_color: String,
    /// ID del profilo attivo.
    pub active_profile: String,
    pub profiles: Vec<Profile>,
    pub midi: MidiSettings,
    pub osc: OscSettings,
    pub obs: ObsSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct MidiSettings {
    /// Porta MIDI di uscita; vuota = porta virtuale "ArduinoDeck" (macOS/Linux).
    pub port: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OscSettings {
    /// Destinazione predefinita "host:porta" dei messaggi OSC.
    pub target: String,
}

impl Default for OscSettings {
    fn default() -> Self {
        OscSettings { target: "127.0.0.1:8000".into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ObsSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub password: String,
}

impl Default for ObsSettings {
    fn default() -> Self {
        ObsSettings { enabled: false, host: "localhost".into(), port: 4455, password: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Colore del LED 0 quando il profilo è attivo.
    pub color: String,
    pub led_effect: LedEffect,
    pub keys: BTreeMap<u8, KeyBinding>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum LedEffect {
    #[default]
    Solid,
    Breathe,
    Off,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyBinding {
    pub label: String,
    /// Emoji o testo breve mostrato sul tasto nell'interfaccia.
    pub icon: String,
    pub color: String,
    /// Azione alla pressione normale.
    pub action: Action,
    /// Azione alla pressione lunga (None = disattivata, allora `action` parte subito).
    pub long_action: Action,
    /// 0 = nessuno, 1 o 2 = il tasto comanda quel LED.
    pub toggle_led: u8,
    pub toggle_color: String,
    /// Cosa accende il LED: le pressioni del tasto o uno stato di OBS.
    pub led_follow: LedFollow,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LedFollow {
    /// Ogni pressione accende/spegne (stato interno del programma).
    #[default]
    Toggle,
    ObsRecording,
    ObsStreaming,
    ObsVirtualcam,
    ObsReplayBuffer,
    /// Acceso quando l'ingresso audio è muto.
    ObsInputMuted { input: String },
    /// Acceso quando questa scena è in onda.
    ObsScene { scene: String },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MidiKind {
    #[default]
    Note,
    Cc,
    Program,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MidiMode {
    /// Acceso alla pressione, spento al rilascio (come un tasto di un controller).
    #[default]
    Momentary,
    /// Acceso e subito spento.
    Trigger,
    /// Una pressione accende, la successiva spegne.
    Toggle,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    #[default]
    None,
    /// Scorciatoia da tastiera, es. "cmd+shift+4" o "ctrl+alt+t".
    Hotkey { keys: String },
    /// Scrive un testo come se fosse digitato.
    Text { text: String },
    /// Tasto multimediale: play_pause, next, prev, volume_up, volume_down, mute.
    Media { key: String },
    OpenUrl { url: String },
    /// Applicazione o file da aprire (nome app su macOS, percorso altrove).
    OpenApp { path: String },
    /// Comando di shell (sh su macOS/Linux, cmd su Windows).
    Shell { command: String },
    SwitchProfile { profile: String },
    NextProfile,
    PrevProfile,
    Delay { ms: u32 },
    /// Messaggio MIDI. Canale 1-16, numero e valore 0-127.
    Midi {
        kind: MidiKind,
        channel: u8,
        number: u8,
        value: u8,
        #[serde(default)]
        mode: MidiMode,
    },
    /// Messaggio OSC via UDP. `args` separati da spazi (numeri, true/false, "testo").
    Osc {
        address: String,
        #[serde(default)]
        args: String,
        /// Se non vuoto, inviato al rilascio del tasto.
        #[serde(default)]
        release_args: String,
        /// "host:porta"; vuoto = destinazione predefinita.
        #[serde(default)]
        target: String,
    },
    /// Comando OBS (obs-websocket 5).
    Obs {
        op: String,
        #[serde(default)]
        scene: String,
        #[serde(default)]
        input: String,
        #[serde(default)]
        source: String,
    },
    /// Macro: più azioni in sequenza.
    Multi { actions: Vec<Action> },
}

impl Action {
    pub fn is_none(&self) -> bool {
        matches!(self, Action::None)
    }
}

impl Default for Config {
    fn default() -> Self {
        // Predefiniti allineati ai keycap: F9 (9) muto, F10 (10) vol −, F11 (11) vol +, F8 (13) play.
        let media = |label: &str, icon: &str, key: &str| KeyBinding {
            label: label.into(),
            icon: icon.into(),
            action: Action::Media { key: key.into() },
            ..Default::default()
        };
        let mut keys = BTreeMap::new();
        keys.insert(9, media("Muto", "🔇", "mute"));
        keys.insert(10, media("Vol −", "🔉", "volume_down"));
        keys.insert(11, media("Vol +", "🔊", "volume_up"));
        keys.insert(13, media("Play/Pausa", "⏯", "play_pause"));
        keys.insert(
            17,
            KeyBinding {
                label: "Profilo".into(),
                icon: "⇄".into(),
                action: Action::NextProfile,
                ..Default::default()
            },
        );
        Config {
            port: String::new(),
            brightness: 80,
            long_press_ms: 500,
            press_feedback: true,
            feedback_color: "#ffffff".into(),
            active_profile: "default".into(),
            profiles: vec![
                Profile {
                    id: "default".into(),
                    name: "Generale".into(),
                    color: "#00c8ff".into(),
                    led_effect: LedEffect::Solid,
                    keys,
                },
                Profile {
                    id: "stream".into(),
                    name: "Streaming".into(),
                    color: "#a040ff".into(),
                    led_effect: LedEffect::Breathe,
                    keys: BTreeMap::from([(
                        17,
                        KeyBinding {
                            label: "Profilo".into(),
                            icon: "⇄".into(),
                            action: Action::NextProfile,
                            ..Default::default()
                        },
                    )]),
                },
            ],
            midi: MidiSettings::default(),
            osc: OscSettings::default(),
            obs: ObsSettings::default(),
        }
    }
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            id: String::new(),
            name: "Nuovo profilo".into(),
            color: "#00c8ff".into(),
            led_effect: LedEffect::Solid,
            keys: BTreeMap::new(),
        }
    }
}

impl Default for KeyBinding {
    fn default() -> Self {
        KeyBinding {
            label: String::new(),
            icon: String::new(),
            color: String::new(),
            action: Action::None,
            long_action: Action::None,
            toggle_led: 0,
            toggle_color: "#ff2020".into(),
            led_follow: LedFollow::Toggle,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Config {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(cfg) => cfg.sanitized(),
                Err(e) => {
                    // Non sovrascrivere un file rovinato: tienine una copia.
                    eprintln!("config non valida ({e}), uso quella predefinita");
                    let _ = fs::copy(path, path.with_extension("json.bak"));
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // Scrittura atomica: file temporaneo + rename.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    /// Corregge valori incoerenti (profili vuoti, profilo attivo inesistente...).
    pub fn sanitized(mut self) -> Config {
        if self.profiles.is_empty() {
            self.profiles = Config::default().profiles;
        }
        for (i, p) in self.profiles.iter_mut().enumerate() {
            if p.id.is_empty() {
                p.id = format!("profile-{i}");
            }
            p.keys.retain(|k, _| (1..=KEY_COUNT).contains(k));
            for kb in p.keys.values_mut() {
                if kb.toggle_led > 2 {
                    kb.toggle_led = 0;
                }
            }
        }
        if !self.profiles.iter().any(|p| p.id == self.active_profile) {
            self.active_profile = self.profiles[0].id.clone();
        }
        self.long_press_ms = self.long_press_ms.clamp(150, 5000);
        self
    }

    pub fn active(&self) -> &Profile {
        self.profiles
            .iter()
            .find(|p| p.id == self.active_profile)
            .unwrap_or(&self.profiles[0])
    }

    pub fn active_index(&self) -> usize {
        self.profiles
            .iter()
            .position(|p| p.id == self.active_profile)
            .unwrap_or(0)
    }
}

/// "#RRGGBB" o "RRGGBB" → "RRGGBB" maiuscolo per il firmware.
pub fn hex_color(s: &str) -> String {
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        h.to_ascii_uppercase()
    } else {
        "000000".into()
    }
}
