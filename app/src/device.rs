//! Thread che trova l'ArduinoDeck, mantiene il collegamento e smista i messaggi.

use crate::core::{Core, DeviceMsg, Status};
use serde::Serialize;
use serialport::{SerialPort, SerialPortType};
use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const BAUD: u32 = 115_200;
const HELLO_PREFIX: &str = "HELLO ArduinoDeck";
/// Produttori USB tipici di Arduino Uno e cloni (Arduino, CH340, FTDI, CP210x).
const KNOWN_VIDS: [u16; 5] = [0x2341, 0x2A03, 0x1A86, 0x0403, 0x10C4];

const PING_EVERY: Duration = Duration::from_secs(1);
const DEAD_AFTER: Duration = Duration::from_secs(5);
const HELLO_WAIT: Duration = Duration::from_millis(4000);
const RETRY_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize)]
pub struct PortInfo {
    pub name: String,
    pub label: String,
}

/// Porte seriali disponibili, per il menu a tendina dell'interfaccia.
pub fn list_ports() -> Vec<PortInfo> {
    let mut out: Vec<PortInfo> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.port_name.starts_with("/dev/tty.")) // su macOS basta /dev/cu.*
        .map(|p| {
            let label = match &p.port_type {
                SerialPortType::UsbPort(u) => {
                    let what = u
                        .product
                        .clone()
                        .or_else(|| u.manufacturer.clone())
                        .unwrap_or_else(|| format!("USB {:04x}:{:04x}", u.vid, u.pid));
                    format!("{} — {}", p.port_name, what)
                }
                _ => p.port_name.clone(),
            };
            PortInfo { name: p.port_name, label }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn auto_candidates() -> Vec<String> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.port_name.starts_with("/dev/tty."))
        .filter(|p| matches!(&p.port_type, SerialPortType::UsbPort(u) if KNOWN_VIDS.contains(&u.vid)))
        .map(|p| p.port_name)
        .collect()
}

/// Accumula i byte ricevuti e restituisce le righe complete.
struct LineReader {
    buf: Vec<u8>,
}

impl LineReader {
    fn new() -> Self {
        LineReader { buf: Vec::with_capacity(128) }
    }

    fn poll(&mut self, port: &mut dyn SerialPort) -> std::io::Result<Vec<String>> {
        let mut chunk = [0u8; 256];
        match port.read(&mut chunk) {
            Ok(0) => {}
            Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
        let mut lines = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let raw: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&raw).trim().to_string();
            if !line.is_empty() {
                lines.push(line);
            }
        }
        if self.buf.len() > 1024 {
            self.buf.clear(); // spazzatura senza \n: butta via
        }
        Ok(lines)
    }
}

struct Connection {
    port: Box<dyn SerialPort>,
    name: String,
    hello: String,
    reader: LineReader,
}

/// Apre una porta e aspetta il saluto del firmware.
/// Aprire la porta resetta l'Uno, quindi il HELLO arriva da solo dopo ~1-2 s;
/// se non arriva (scheda senza auto-reset) lo chiediamo con INFO.
fn try_open(name: &str) -> Option<Connection> {
    let mut port = serialport::new(name, BAUD)
        .timeout(Duration::from_millis(20))
        .open()
        .ok()?;
    let mut reader = LineReader::new();
    let start = Instant::now();
    let mut asked = false;
    while start.elapsed() < HELLO_WAIT {
        let lines = reader.poll(port.as_mut()).ok()?;
        if let Some(hello) = lines.into_iter().find(|l| l.starts_with(HELLO_PREFIX)) {
            return Some(Connection { port, name: name.to_string(), hello, reader });
        }
        if !asked && start.elapsed() > Duration::from_millis(2200) {
            asked = true;
            let _ = port.write_all(b"INFO\n");
        }
    }
    None
}

pub fn spawn(core: Arc<Core>, rx: Receiver<DeviceMsg>) {
    thread::Builder::new()
        .name("arduinodeck-serial".into())
        .spawn(move || run(core, rx))
        .expect("impossibile avviare il thread seriale");
}

fn run(core: Arc<Core>, rx: Receiver<DeviceMsg>) {
    loop {
        let wanted = core.config().port;
        let candidates = if wanted.is_empty() { auto_candidates() } else { vec![wanted.clone()] };

        if !candidates.is_empty() {
            core.set_status(Status {
                message: "Ricerca dell'ArduinoDeck…".into(),
                ..Default::default()
            });
        }

        let conn = candidates.iter().find_map(|name| try_open(name));

        match conn {
            Some(conn) => {
                let keep_going = session(&core, &rx, conn);
                core.on_disconnected();
                if !keep_going {
                    return;
                }
                core.set_status(Status {
                    message: "Collegamento perso, riprovo…".into(),
                    ..Default::default()
                });
            }
            None => {
                let message = if wanted.is_empty() {
                    "ArduinoDeck non trovato: collegalo via USB".to_string()
                } else {
                    format!("Nessun ArduinoDeck su {wanted}")
                };
                core.set_status(Status { message, ..Default::default() });
                // Aspetta prima di riprovare, ma reagisci subito a Reconnect/Shutdown.
                let deadline = Instant::now() + RETRY_EVERY;
                loop {
                    let left = deadline.saturating_duration_since(Instant::now());
                    match rx.recv_timeout(left) {
                        Ok(DeviceMsg::Line(_)) => continue, // non collegati: scarta
                        Ok(DeviceMsg::Reconnect) | Err(RecvTimeoutError::Timeout) => break,
                        Ok(DeviceMsg::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        }
    }
}

/// Gestisce una connessione attiva. Restituisce false se il programma sta chiudendo.
fn session(core: &Arc<Core>, rx: &Receiver<DeviceMsg>, mut conn: Connection) -> bool {
    // Scarta i comandi accumulati mentre eravamo scollegati: lo stato LED viene rimandato tutto.
    while let Ok(msg) = rx.try_recv() {
        if matches!(msg, DeviceMsg::Shutdown) {
            return false;
        }
    }

    // Ultimo valore inviato per ogni LED / luminosità: evita di rimandare lo stesso comando.
    let mut sent: HashMap<String, String> = HashMap::new();
    let mut awaiting_hello = true;

    macro_rules! write_line {
        ($line:expr) => {{
            let line: String = $line;
            if conn.port.write_all(format!("{line}\n").as_bytes()).is_err() {
                return true;
            }
        }};
    }

    write_line!("HI".to_string());
    core.on_connected(&conn.name, &conn.hello);

    let mut last_ping = Instant::now();
    let mut last_rx = Instant::now();

    loop {
        // --- in entrata
        let lines = match conn.reader.poll(conn.port.as_mut()) {
            Ok(lines) => lines,
            Err(_) => return true, // cavo staccato
        };
        for line in lines {
            last_rx = Instant::now();
            let mut parts = line.split_whitespace();
            match (parts.next(), parts.next()) {
                (Some("KD"), Some(id)) => {
                    if let Ok(id) = id.parse() {
                        core.on_key(id, true);
                    }
                }
                (Some("KU"), Some(id)) => {
                    if let Ok(id) = id.parse() {
                        core.on_key(id, false);
                    }
                }
                (Some("HELLO"), _) if awaiting_hello => awaiting_hello = false,
                // HELLO non richiesto = la scheda si è riavviata; W TIMEOUT = ci ha dato per persi.
                (Some("HELLO"), _) | (Some("W"), Some("TIMEOUT")) => {
                    awaiting_hello = true;
                    sent.clear();
                    write_line!("HI".to_string());
                    core.refresh_leds();
                }
                (Some("ERR"), _) => eprintln!("firmware: {line}"),
                _ => {}
            }
        }

        // --- in uscita
        loop {
            match rx.try_recv() {
                Ok(DeviceMsg::Line(line)) => {
                    // "L 1 SOLID FF0000" → chiave "L 1"; "B 80" → "B"; i flash (F) passano sempre.
                    let key = if line.starts_with("L ") {
                        Some(line.chars().take(3).collect::<String>())
                    } else if line.starts_with("B ") {
                        Some("B".to_string())
                    } else {
                        None
                    };
                    if let Some(key) = key {
                        if sent.get(&key) == Some(&line) {
                            continue;
                        }
                        sent.insert(key, line.clone());
                    }
                    write_line!(line);
                }
                Ok(DeviceMsg::Reconnect) => {
                    let _ = conn.port.write_all(b"BYE\n");
                    return true;
                }
                Ok(DeviceMsg::Shutdown) | Err(TryRecvError::Disconnected) => {
                    let _ = conn.port.write_all(b"BYE\n");
                    let _ = conn.port.flush();
                    return false;
                }
                Err(TryRecvError::Empty) => break,
            }
        }

        // --- heartbeat
        if last_ping.elapsed() >= PING_EVERY {
            last_ping = Instant::now();
            write_line!("PING".to_string());
        }
        if last_rx.elapsed() > DEAD_AFTER {
            return true; // nessuna risposta (nemmeno PONG): consideriamo la scheda persa
        }

        core.tick();
    }
}
