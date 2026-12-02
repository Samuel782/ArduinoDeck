# ArduinoDeck — programma per PC/Mac

Programma in Rust (Tauri 2) che resta nella barra dei menu (macOS) o nell'area di notifica (Windows), parla con il firmware via seriale e permette di configurare il pad.

## Avvio in sviluppo

```bash
cargo run -- --show
```

`--show` apre subito la finestra di configurazione. Senza, compare solo l'icona nella barra: clicca l'icona → **Configura…**.

> Chiudi il Serial Monitor dell'Arduino IDE: tiene occupata la porta e il programma non riesce a collegarsi.

## Creare l'app installabile

```bash
cargo install tauri-cli --version "^2"
cargo tauri build
```

Il risultato è in `target/release/bundle/` (`.app`/`.dmg` su macOS, `.msi`/`.exe` su Windows, da compilare su Windows).

## Permessi su macOS

Scorciatoie, testo e tasti multimediali simulano la tastiera, quindi serve il permesso **Accessibilità** (Impostazioni di Sistema → Privacy e sicurezza → Accessibilità). In sviluppo il permesso va dato al Terminale o all'app da cui lanci `cargo run`.

## OBS, MIDI e OSC

- **OBS Studio** (28 o più recente): in OBS apri *Strumenti → Impostazioni server WebSocket*, attiva il server, poi in ArduinoDeck *Impostazioni → OBS* inserisci porta e password. Comandi disponibili: cambio scena, registrazione, diretta, muto degli ingressi, mostra/nascondi fonte, camera virtuale, replay buffer. I LED 1 e 2 possono seguire lo stato reale di OBS (registrazione, diretta, muto, scena in onda).
- **MIDI**: su macOS il programma crea una porta virtuale "ArduinoDeck" che le app musicali vedono come ingresso. Su Windows serve una porta virtuale creata con loopMIDI, da scegliere nelle impostazioni. Note, CC e Program Change, in modalità momentanea (on alla pressione, off al rilascio), a impulso o a interruttore.
- **OSC**: messaggi UDP verso `host:porta` (predefinito nelle impostazioni, modificabile per tasto), con argomenti alla pressione e, se vuoi, al rilascio.

## Struttura

| File | Cosa fa |
|---|---|
| `src/main.rs` | Avvio, comandi chiamati dall'interfaccia |
| `src/core.rs` | Stato centrale: profili, tasti premuti, pressione lunga, LED |
| `src/device.rs` | Ricerca della scheda, collegamento seriale, heartbeat, riconnessione |
| `src/actions.rs` | Esecuzione delle azioni (scorciatoie, testo, media, app, shell, macro, MIDI, OSC, OBS) |
| `src/obs.rs` | Collegamento a OBS (obs-websocket 5), stato in tempo reale e comandi |
| `src/midi.rs` | Uscita MIDI (porta virtuale o porta esistente) |
| `src/osc.rs` | Invio di messaggi OSC via UDP |
| `src/config.rs` | Formato della configurazione (JSON) |
| `src/tray.rs` | Icona e menu nella barra |
| `ui/` | Interfaccia di configurazione (HTML/CSS/JS, nessuna dipendenza) |

La configurazione è salvata in `~/Library/Application Support/com.arduinodeck.app/config.json` (macOS) o `%APPDATA%\com.arduinodeck.app\config.json` (Windows). Il protocollo con il firmware è descritto in `../firmware/PROTOCOL.md`.
