# ArduinoDeck — protocollo seriale v1

- Porta seriale USB, **115200 baud, 8N1**.
- Testo ASCII, **una riga per messaggio**, chiusa da `\n` (il `\r` viene ignorato). Massimo 48 caratteri.
- Comandi in MAIUSCOLO, argomenti separati da uno spazio.
- Colori in esadecimale `RRGGBB` (es. `00FF40`). LED: `0`, `1`, `2` oppure `*` = tutti.

## Connessione

L'Arduino Uno **si resetta quando il PC apre la porta** (segnale DTR). Quindi il programma deve:

1. Aprire la porta e aspettare la riga `HELLO …` (circa 1–2 s, tra bootloader e animazione di avvio).
2. Mandare `HI` → da quel momento i LED sono del programma (partono spenti).
3. Mandare una riga qualsiasi (di solito `PING`) **almeno ogni 3 s**. Se smette, il firmware torna in modalità offline e scrive `W TIMEOUT`.
4. All'uscita mandare `BYE`, così i LED tornano subito in modalità offline.

## PC → Arduino

| Comando | Risposta | Effetto |
|---|---|---|
| `HI [timeout_ms]` | `HELLO …` + `KS …` | Il programma prende il controllo. Timeout opzionale da 0 a 60000 ms (default 3000, `0` = nessun timeout, utile per provare a mano). |
| `PING` | `PONG` | Heartbeat. |
| `INFO` | `HELLO …` | Chiede le informazioni sul firmware. |
| `KS` | `KS <mask>` | Chiede quali tasti sono premuti adesso. |
| `BYE` | `OK` | Rilascia il controllo e torna offline. |
| `B <0-255>` | `OK` | Luminosità globale (default 80). Funziona anche offline. |
| `L <led> OFF` | `OK` | Spegne il LED. |
| `L <led> SOLID <RRGGBB>` | `OK` | Colore fisso. |
| `L <led> BLINK <RRGGBB> <ms>` | `OK` | Lampeggio acceso/spento, periodo da 50 a 60000 ms. |
| `L <led> BREATHE <RRGGBB> <ms>` | `OK` | Respiro, periodo da 50 a 60000 ms. |
| `F <led> <RRGGBB> <ms>` | `OK` | Flash temporaneo (10–5000 ms) sopra l'effetto del momento. |

`L` e `F` richiedono di aver mandato prima `HI`, altrimenti la risposta è `ERR NOHOST`.

## Arduino → PC

| Messaggio | Significato |
|---|---|
| `HELLO ArduinoDeck <fw> <proto> <tasti> <led>` | All'avvio e in risposta a `HI`/`INFO`. Es. `HELLO ArduinoDeck 2.0.0 1 17 3`. |
| `KD <id>` | Tasto `id` (1–17) premuto. |
| `KU <id>` | Tasto `id` rilasciato. |
| `KS <mask>` | Tasti premuti, in esadecimale: bit `id-1` = tasto `id` (es. `KS 5` = tasti 1 e 3). |
| `OK` | Comando eseguito. |
| `ERR CMD` / `ERR ARG` / `ERR NOHOST` / `ERR LONG` | Comando sconosciuto / argomenti non validi / manca `HI` / riga troppo lunga. |
| `W GHOST` | Combinazione ambigua (3+ tasti in rettangolo, la matrice non ha diodi): i tasti coinvolti restano congelati finché non se ne rilascia uno. |
| `W TIMEOUT` | Heartbeat assente, il firmware è tornato offline. |

`KD`, `KU` e `W` arrivano in qualsiasi momento, anche in mezzo alle risposte. Il programma deve smistare le righe in base al prefisso. I tasti vengono segnalati anche senza `HI`, così si possono provare dal Serial Monitor.

Il firmware segnala solo premuto/rilasciato. Long-press, doppio tocco, profili e azioni li gestisce il programma sul PC.

## LED

- **Offline** (nessun `HI`, oppure dopo `BYE`/timeout): respiro ambra a onda sui 3 LED, flash ciano a ogni pressione.
- **Collegato**: i LED fanno solo quello che chiede il programma. Uso consigliato:
  - LED 0 = colore del profilo/pagina attiva
  - LED 1 e 2 = stato di qualcosa che si attiva e disattiva (microfono muto, OBS in registrazione, …)
  - `F` per dare un feedback quando un'azione riesce (verde) o fallisce (rosso)

## Prova veloce dal Serial Monitor

Imposta 115200 baud e "A capo (NL)", poi scrivi:

```
HI 0
L 0 SOLID 00FF40
L 1 BREATHE FF0000 2000
L 2 BLINK 0080FF 500
F * FFFFFF 200
B 150
BYE
```
