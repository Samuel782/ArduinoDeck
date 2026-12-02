//! Esecuzione delle azioni associate ai tasti.

use crate::config::Action;
use crate::core::Core;
use crate::midi::MidiMsg;
use crate::{obs, osc};
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

/// Esegue un'azione in un thread a parte, così la lettura dei tasti non si blocca mai.
/// `momentary`: arriverà anche il rilascio del tasto (vedi [`release`]).
pub fn run(core: &Arc<Core>, action: Action, momentary: bool) {
    if action.is_none() {
        return;
    }
    let core = core.clone();
    thread::spawn(move || {
        if let Err(e) = execute(&core, &action, momentary) {
            eprintln!("azione fallita: {e}");
            core.flash_error();
        }
    });
}

/// Rilascio del tasto: spegne le note/CC MIDI momentanei e manda l'OSC di rilascio.
pub fn release(core: &Arc<Core>, action: Action) {
    let core = core.clone();
    thread::spawn(move || {
        let result = match &action {
            Action::Midi { kind, channel, number, value, mode } => {
                let m = MidiMsg { kind: *kind, channel: *channel, number: *number, value: *value, mode: *mode };
                core.midi.release(&core.config().midi.port, m)
            }
            Action::Osc { address, release_args, target, .. } if !release_args.trim().is_empty() => {
                osc::send(&osc_target(&core, target), address, release_args)
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            eprintln!("rilascio fallito: {e}");
            core.flash_error();
        }
    });
}

fn osc_target(core: &Core, target: &str) -> String {
    if target.trim().is_empty() {
        core.config().osc.target
    } else {
        target.trim().to_string()
    }
}

pub fn execute(core: &Arc<Core>, action: &Action, momentary: bool) -> Result<(), String> {
    match action {
        Action::None => Ok(()),
        Action::Hotkey { keys } => {
            let combo = parse_hotkey(keys)?;
            with_keyboard(core, move |e| press_combo(e, &combo))
        }
        Action::Text { text } => {
            let text = text.clone();
            with_keyboard(core, move |e| e.text(&text).map_err(|e| e.to_string()))
        }
        Action::Media { key } => {
            let k = media_key(key)?;
            with_keyboard(core, move |e| e.key(k, Direction::Click).map_err(|e| e.to_string()))
        }
        Action::OpenUrl { url } => {
            if url.trim().is_empty() {
                return Err("URL vuoto".into());
            }
            open::that_detached(url.trim()).map_err(|e| e.to_string())
        }
        Action::OpenApp { path } => open_app(path.trim()),
        Action::Shell { command } => run_shell(command),
        Action::SwitchProfile { profile } => core.set_active_profile(profile),
        Action::NextProfile => core.cycle_profile(1),
        Action::PrevProfile => core.cycle_profile(-1),
        Action::Delay { ms } => {
            thread::sleep(Duration::from_millis((*ms).min(60_000) as u64));
            Ok(())
        }
        Action::Multi { actions } => {
            // Dentro una macro non c'è un rilascio per ogni passo: niente momentanei.
            for a in actions {
                execute(core, a, false)?;
            }
            Ok(())
        }
        Action::Midi { kind, channel, number, value, mode } => {
            let m = MidiMsg { kind: *kind, channel: *channel, number: *number, value: *value, mode: *mode };
            core.midi.press(&core.config().midi.port, m, momentary)
        }
        Action::Osc { address, args, release_args, target } => {
            let target = osc_target(core, target);
            osc::send(&target, address, args)?;
            // Senza rilascio (macro, pressione lunga) manda subito anche il messaggio di rilascio.
            if !momentary && !release_args.trim().is_empty() {
                thread::sleep(Duration::from_millis(60));
                osc::send(&target, address, release_args)?;
            }
            Ok(())
        }
        Action::Obs { op, scene, input, source } => obs::run_blocking(
            &core.obs_tx,
            obs::ObsOp { op: op.clone(), scene: scene.clone(), input: input.clone(), source: source.clone() },
        ),
    }
}

// ------------------------------------------------------------ tastiera virtuale

/// Su macOS la simulazione della tastiera va fatta sul thread principale.
fn with_keyboard<F>(core: &Arc<Core>, f: F) -> Result<(), String>
where
    F: FnOnce(&mut Enigo) -> Result<(), String> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    core.app
        .run_on_main_thread(move || {
            let result = Enigo::new(&Settings::default())
                .map_err(|e| format!("tastiera virtuale non disponibile: {e}"))
                .and_then(|mut e| f(&mut e));
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|_| "la tastiera virtuale non ha risposto".to_string())?
}

pub struct Combo {
    mods: Vec<Key>,
    key: Key,
}

fn press_combo(e: &mut Enigo, combo: &Combo) -> Result<(), String> {
    let mut result = Ok(());
    let mut held = Vec::new();
    for m in &combo.mods {
        if let Err(err) = e.key(*m, Direction::Press) {
            result = Err(err.to_string());
            break;
        }
        held.push(*m);
    }
    if result.is_ok() {
        result = e.key(combo.key, Direction::Click).map_err(|e| e.to_string());
    }
    // Rilascia sempre i modificatori, anche in caso di errore.
    for m in held.iter().rev() {
        let _ = e.key(*m, Direction::Release);
    }
    result
}

fn modifier(name: &str) -> Option<Key> {
    Some(match name {
        "cmd" | "command" | "meta" | "win" | "super" => Key::Meta,
        "ctrl" | "control" => Key::Control,
        "alt" | "option" | "opt" => Key::Alt,
        "shift" => Key::Shift,
        _ => return None,
    })
}

fn key_name(name: &str) -> Option<Key> {
    let k = match name {
        "enter" | "return" => Key::Return,
        "esc" | "escape" => Key::Escape,
        "space" => Key::Space,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "capslock" => Key::CapsLock,
        "plus" => Key::Unicode('+'),
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        "f13" => Key::F13,
        "f14" => Key::F14,
        "f15" => Key::F15,
        "f16" => Key::F16,
        "f17" => Key::F17,
        "f18" => Key::F18,
        "f19" => Key::F19,
        "f20" => Key::F20,
        _ => {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Unicode(c),
                _ => return None,
            }
        }
    };
    Some(k)
}

/// "cmd+shift+4", "ctrl+alt+t", "f13", "cmd+plus"...
pub fn parse_hotkey(s: &str) -> Result<Combo, String> {
    let lower = s.trim().to_lowercase();
    if lower.is_empty() {
        return Err("scorciatoia vuota".into());
    }
    let mut mods = Vec::new();
    let mut key = None;
    for token in lower.split('+').map(str::trim) {
        if token.is_empty() {
            return Err(format!("\"{s}\": usa \"plus\" per il tasto +"));
        }
        if let Some(m) = modifier(token) {
            mods.push(m);
        } else if key.is_none() {
            key = Some(key_name(token).ok_or_else(|| format!("tasto sconosciuto: \"{token}\""))?);
        } else {
            return Err(format!("\"{s}\": più di un tasto non modificatore"));
        }
    }
    // Solo modificatori (es. "shift"): premi l'ultimo come tasto.
    let key = match key {
        Some(k) => k,
        None => mods.pop().ok_or("scorciatoia vuota")?,
    };
    Ok(Combo { mods, key })
}

fn media_key(name: &str) -> Result<Key, String> {
    Ok(match name {
        "play_pause" => Key::MediaPlayPause,
        "next" => Key::MediaNextTrack,
        "prev" => Key::MediaPrevTrack,
        "volume_up" => Key::VolumeUp,
        "volume_down" => Key::VolumeDown,
        "mute" => Key::VolumeMute,
        other => return Err(format!("tasto multimediale sconosciuto: {other}")),
    })
}

// ------------------------------------------------------------ programmi e comandi

fn open_app(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("nessuna applicazione indicata".into());
    }
    #[cfg(target_os = "macos")]
    {
        // Nome semplice ("Spotify") → open -a; percorso → open.
        let mut cmd = Command::new("open");
        if path.contains('/') {
            cmd.arg(path);
        } else {
            cmd.args(["-a", path]);
        }
        let status = cmd.status().map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("impossibile aprire \"{path}\""))
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        Command::new("cmd")
            .args(["/C", "start", "", path])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        open::that_detached(path).map_err(|e| e.to_string())
    }
}

fn run_shell(command: &str) -> Result<(), String> {
    if command.trim().is_empty() {
        return Err("comando vuoto".into());
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.args(["/C", command]).creation_flags(0x0800_0000);
        c
    };
    // -l: shell di login, così il PATH è quello del terminale e non quello ridotto delle app.
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("/bin/zsh");
        c.args(["-lc", command]);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    let status = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("il comando è terminato con {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys() {
        let c = parse_hotkey("Cmd+Shift+4").unwrap();
        assert_eq!(c.mods, vec![Key::Meta, Key::Shift]);
        assert_eq!(c.key, Key::Unicode('4'));
        assert_eq!(parse_hotkey("f13").unwrap().key, Key::F13);
        assert_eq!(parse_hotkey("ctrl+plus").unwrap().key, Key::Unicode('+'));
        assert!(parse_hotkey("ctrl++").is_err());
        assert!(parse_hotkey("a+b").is_err());
        assert!(parse_hotkey("ctrl+boh").is_err());
    }
}
