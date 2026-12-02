# ArduinoDeck

Uno stream deck fatto in casa: **17 tasti meccanici e 3 LED RGB** su un **Arduino Uno**, con un programma per Mac e Windows che resta nella barra dei menu e permette di configurare ogni tasto: scorciatoie, macro, app, **OBS Studio**, **MIDI** e **OSC**.

<p align="center">
  <img src="docs/arduinodeck.svg" alt="Schema del pad con il numero di ogni tasto e la posizione dei LED" width="380">
</p>

## Cosa sa fare

- **Profili**: ogni profilo ha i suoi tasti e il suo colore sul LED 0. Si cambia profilo da un tasto, dalla barra dei menu o dalla finestra.
- **Azioni per tasto**, con pressione normale e pressione lunga separate:
  - scorciatoie da tastiera (con registrazione della combinazione), testo, tasti multimediali;
  - aprire siti, app e file, comandi di shell;
  - macro: più azioni in sequenza con pause;
  - **OBS Studio**: cambio scena, registrazione, diretta, muto degli ingressi, mostra/nascondi fonte, camera virtuale, replay buffer;
  - **MIDI**: note, CC e Program Change su una porta virtuale "ArduinoDeck" (macOS) o su una porta esistente;
  - **OSC**: messaggi UDP verso TouchDesigner, QLab, Resolume, Reaper e simili.
- **LED che seguono lo stato reale**: i LED 1 e 2 possono mostrare se OBS sta registrando o è in diretta, se il microfono è muto, quale scena è in onda, oppure fare da semplice interruttore.
- **Si ricollega da solo** se stacchi il cavo o riavvii OBS.

## Hardware

| Componente | Note |
|---|---|
| Arduino Uno (o clone con CH340) | Collegato al computer via USB |
| 17 switch meccanici + keycap | In matrice 5×4, **senza diodi** (il firmware gestisce il ghosting) |
| 3 LED WS2812 / NeoPixel | In catena, dati sul pin 2; il primo della catena (LED 0) è quello a destra |

### Collegamenti

| Pin Arduino | Funzione | Tasti |
|---|---|---|
| 2 | Dati LED WS2812 | — |
| 3 | Riga 1 | 17, 16, 15 |
| 4 | Riga 2 | 14, 13, 12 |
| 5 | Riga 3 | 11, 10, 9 |
| 6 | Riga 4 | 8, 7, 6, 5 |
| 7 | Riga 5 | 4, 3, 2, 1 |
| 8, 9, 10, 11 | Colonne 1–4 | — |

L'abbinamento completo riga/colonna → tasto è la tabella `keyMap` in [`firmware/ArduinoDeck/ArduinoDeck.ino`](firmware/ArduinoDeck/ArduinoDeck.ino). Senza diodi, se premi tre tasti agli angoli di un rettangolo il firmware blocca quei tasti invece di segnalare un tasto fantasma.

## Firmware

1. Installa la libreria **Adafruit NeoPixel** dall'Arduino IDE.
2. Apri [`firmware/ArduinoDeck/ArduinoDeck.ino`](firmware/ArduinoDeck/ArduinoDeck.ino) e caricalo sull'Uno.
3. Prova (facoltativo): Serial Monitor a 115200 baud con "A capo (NL)", premi i tasti e guarda arrivare `KD 5` / `KU 5`.

Il protocollo seriale (testo, una riga per messaggio) è descritto in [`firmware/PROTOCOL.md`](firmware/PROTOCOL.md): si può usare anche con un programma tuo.

## Programma per il computer

Scritto in **Rust** con **Tauri 2**; il codice è in [`app/`](app/).

### Installazione (macOS)

Scarica il `.dmg` dalle [Release](../../releases), trascina ArduinoDeck in Applicazioni e avvialo.

- L'app non è firmata con un certificato Apple: la prima volta fai **tasto destro → Apri**.
- Per scorciatoie, testo e tasti multimediali concedi il permesso **Accessibilità** (Impostazioni di Sistema → Privacy e sicurezza → Accessibilità).
- Chiudi il Serial Monitor dell'Arduino IDE: occupa la porta seriale.

### Compilare da sorgente

Serve [Rust](https://rustup.rs). Su Windows anche WebView2 (già presente in Windows 10/11).

```bash
cd app
cargo run -- --show                # sviluppo
cargo install tauri-cli --version "^2"
cargo tauri build                  # installer in target/release/bundle/
```

### OBS, MIDI e OSC

- **OBS** (28 o più recente): in OBS *Strumenti → Impostazioni server WebSocket* → attiva il server; poi in ArduinoDeck *Impostazioni → OBS* inserisci porta e password.
- **MIDI**: su macOS compare da solo l'ingresso "ArduinoDeck" nelle app musicali. Su Windows crea una porta con [loopMIDI](https://www.tobias-erichsen.de/software/loopmidi.html) e sceglila nelle impostazioni.
- **OSC**: imposta la destinazione `host:porta` nelle impostazioni o sul singolo tasto.

## Struttura del repository

```
firmware/   sketch Arduino e descrizione del protocollo seriale
app/        programma Rust/Tauri (barra dei menu + finestra di configurazione)
docs/       schema del pad
```

## Licenza

[MIT](LICENSE)
