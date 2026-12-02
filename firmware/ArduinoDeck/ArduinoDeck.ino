/*
  ArduinoDeck — firmware v2.0.0 per Arduino Uno

  Hardware
    - Matrice 5x4 senza diodi: righe su pin 3-7, colonne su pin 8-11 (17 tasti)
    - 3 LED WS2812 (NeoPixel) sul pin 2

  Il firmware è "stupido" di proposito: segnala i tasti e accende i LED come
  gli viene detto. Tutta la logica (azioni, profili, long-press) sta nel
  programma sul PC. Il protocollo seriale è descritto in PROTOCOL.md.

  Comportamento dei LED
    - Senza programma collegato: respiro ambra "a onda" sui 3 LED, e un breve
      flash ciano a ogni pressione (così puoi provare i tasti senza PC).
    - Con il programma collegato (dopo HI): i LED sono suoi, partono spenti.
*/

#include <Adafruit_NeoPixel.h>
#include <stdlib.h>
#include <string.h>
#include <ctype.h>

// ============================================================ Identità
#define FW_NAME       "ArduinoDeck"
#define FW_VERSION    "2.0.0"
#define PROTO_VERSION 1

// ============================================================ Matrice
const uint8_t ROWS = 5;
const uint8_t COLS = 4;
const uint8_t rowPins[ROWS] = {3, 4, 5, 6, 7};
const uint8_t colPins[COLS] = {8, 9, 10, 11};

// ID del tasto (1..17) per ogni incrocio riga/colonna; 0 = nessun tasto.
const uint8_t keyMap[ROWS][COLS] = {
  {17, 16, 15,  0},   // riga pin 3
  { 0, 14, 13, 12},   // riga pin 4
  { 0, 11, 10,  9},   // riga pin 5
  { 8,  7,  6,  5},   // riga pin 6
  { 4,  3,  2,  1}    // riga pin 7
};
const uint8_t KEY_COUNT = 17;

const uint16_t SCAN_INTERVAL_US = 1000;  // una scansione completa ogni 1 ms
const uint8_t  DEBOUNCE_SCANS   = 5;     // stato stabile per 5 ms = cambio valido
const uint8_t  ROW_SETTLE_US    = 10;    // attesa dopo aver attivato una riga

uint8_t stableRows[ROWS];                // bit c = tasto premuto (stato debounced)
uint8_t debounceCnt[ROWS][COLS];
bool    ghostActive = false;

// ============================================================ LED
#define LED_PIN   2
#define LED_COUNT 3
Adafruit_NeoPixel strip(LED_COUNT, LED_PIN, NEO_GRB + NEO_KHZ800);

enum Effect : uint8_t { FX_OFF, FX_SOLID, FX_BLINK, FX_BREATHE };

struct LedFx {
  Effect   effect;
  uint8_t  r, g, b;
  uint16_t period;   // ms, per BLINK e BREATHE
  uint32_t start;    // millis() di avvio, così ogni effetto parte "da capo"
};

struct Flash {
  uint8_t  r, g, b;
  uint16_t duration; // ms; 0 = nessun flash attivo
  uint32_t start;
};

LedFx    leds[LED_COUNT];
Flash    flashes[LED_COUNT];
uint32_t shown[LED_COUNT];               // ultimo colore effettivamente inviato
bool     forceShow  = true;
uint8_t  brightness = 80;                // luminosità globale 0-255
const uint8_t FRAME_MS = 15;             // aggiornamento LED a ~66 fps max

const uint8_t  OFFLINE_R = 255, OFFLINE_G = 110, OFFLINE_B = 0;  // ambra
const uint16_t OFFLINE_PERIOD = 3000;
const uint8_t  OFFLINE_FLASH_R = 0, OFFLINE_FLASH_G = 200, OFFLINE_FLASH_B = 255;
const uint16_t OFFLINE_FLASH_MS = 90;

// ============================================================ Host
const uint16_t DEFAULT_TIMEOUT_MS = 3000;
bool     hostActive    = false;
uint32_t lastHostMs    = 0;
uint16_t hostTimeoutMs = DEFAULT_TIMEOUT_MS;   // 0 = nessun timeout (debug)

// ============================================================ Seriale
const uint8_t LINE_MAX = 48;
char    lineBuf[LINE_MAX + 1];
uint8_t lineLen      = 0;
bool    lineOverflow = false;

// ============================================================ Utility colori
static inline uint8_t chR(uint32_t c) { return (c >> 16) & 0xFF; }
static inline uint8_t chG(uint32_t c) { return (c >> 8) & 0xFF; }
static inline uint8_t chB(uint32_t c) { return c & 0xFF; }

uint32_t scaleColor(uint8_t r, uint8_t g, uint8_t b, uint8_t level) {
  return Adafruit_NeoPixel::Color(
    (uint16_t)r * level / 255,
    (uint16_t)g * level / 255,
    (uint16_t)b * level / 255);
}

uint32_t applyBrightness(uint32_t c) {
  return scaleColor(chR(c), chG(c), chB(c), brightness);
}

// Onda triangolare con curva quadratica: il respiro sembra più naturale.
uint8_t breatheLevel(uint32_t t, uint16_t period) {
  uint16_t half = period / 2;
  if (half == 0) return 255;
  uint32_t p = t % period;
  uint32_t tri = (p < half) ? (p * 255UL / half)
                            : ((period - p) * 255UL / (period - half));
  if (tri > 255) tri = 255;
  uint8_t lvl = (uint8_t)(tri * tri / 255);
  return lvl < 6 ? 6 : lvl;   // mai completamente spento
}

uint32_t fxColor(const LedFx& fx, uint32_t now) {
  uint32_t t = now - fx.start;
  switch (fx.effect) {
    case FX_SOLID:
      return Adafruit_NeoPixel::Color(fx.r, fx.g, fx.b);
    case FX_BLINK:
      return ((t % fx.period) < fx.period / 2)
             ? Adafruit_NeoPixel::Color(fx.r, fx.g, fx.b) : 0;
    case FX_BREATHE:
      return scaleColor(fx.r, fx.g, fx.b, breatheLevel(t, fx.period));
    default:
      return 0;
  }
}

uint32_t offlineColor(uint8_t i, uint32_t now) {
  uint32_t t = now + (uint32_t)i * (OFFLINE_PERIOD / 6);  // sfasati: effetto onda
  return scaleColor(OFFLINE_R, OFFLINE_G, OFFLINE_B, breatheLevel(t, OFFLINE_PERIOD));
}

void resetLeds() {
  for (uint8_t i = 0; i < LED_COUNT; i++) {
    leds[i].effect = FX_OFF;
    flashes[i].duration = 0;
  }
  forceShow = true;
}

void startFlash(uint8_t i, uint8_t r, uint8_t g, uint8_t b, uint16_t ms) {
  flashes[i].r = r; flashes[i].g = g; flashes[i].b = b;
  flashes[i].duration = ms;
  flashes[i].start = millis();
}

// Calcola i colori e chiama show() solo se qualcosa è cambiato:
// show() blocca gli interrupt per ~100 µs, meglio non farlo a vuoto.
void renderLeds(uint32_t now) {
  static uint32_t lastFrame = 0;
  if (!forceShow && (now - lastFrame) < FRAME_MS) return;
  lastFrame = now;

  bool changed = forceShow;
  forceShow = false;

  for (uint8_t i = 0; i < LED_COUNT; i++) {
    uint32_t c = hostActive ? fxColor(leds[i], now) : offlineColor(i, now);

    Flash& f = flashes[i];
    if (f.duration) {
      if ((now - f.start) < f.duration) c = Adafruit_NeoPixel::Color(f.r, f.g, f.b);
      else f.duration = 0;
    }

    c = applyBrightness(c);
    if (c != shown[i]) { shown[i] = c; changed = true; }
  }

  if (changed) {
    for (uint8_t i = 0; i < LED_COUNT; i++) strip.setPixelColor(i, shown[i]);
    strip.show();
  }
}

void bootAnimation() {
  uint32_t c = applyBrightness(Adafruit_NeoPixel::Color(0, 200, 255));
  for (uint8_t i = 0; i < LED_COUNT; i++) {
    strip.clear();
    strip.setPixelColor(i, c);
    strip.show();
    delay(120);
  }
  strip.clear();
  strip.show();
}

// ============================================================ Messaggi in uscita
void sendHello() {
  Serial.print(F("HELLO " FW_NAME " " FW_VERSION " "));
  Serial.print(PROTO_VERSION);
  Serial.print(' ');
  Serial.print(KEY_COUNT);
  Serial.print(' ');
  Serial.println(LED_COUNT);
}

void sendKeyState() {
  uint32_t mask = 0;
  for (uint8_t r = 0; r < ROWS; r++)
    for (uint8_t c = 0; c < COLS; c++) {
      uint8_t id = keyMap[r][c];
      if (id && (stableRows[r] & (1 << c))) mask |= 1UL << (id - 1);
    }
  Serial.print(F("KS "));
  Serial.println(mask, HEX);
}

void onKeyChange(uint8_t id, bool down) {
  Serial.print(down ? F("KD ") : F("KU "));
  Serial.println(id);

  if (down && !hostActive) {
    for (uint8_t i = 0; i < LED_COUNT; i++)
      startFlash(i, OFFLINE_FLASH_R, OFFLINE_FLASH_G, OFFLINE_FLASH_B, OFFLINE_FLASH_MS);
  }
}

// ============================================================ Scansione tasti
// Senza diodi, se la riga attiva fosse LOW e le altre HIGH, premendo due tasti
// sulla stessa colonna metteresti in corto due uscite. Per questo le righe
// inattive stanno in INPUT (alta impedenza) e solo quella attiva è OUTPUT LOW.
void readMatrix(uint8_t raw[ROWS]) {
  for (uint8_t r = 0; r < ROWS; r++) {
    pinMode(rowPins[r], OUTPUT);           // il registro PORT è già LOW
    delayMicroseconds(ROW_SETTLE_US);
    uint8_t bits = 0;
    for (uint8_t c = 0; c < COLS; c++)
      if (digitalRead(colPins[c]) == LOW) bits |= 1 << c;
    pinMode(rowPins[r], INPUT);
    raw[r] = bits;
  }
}

void scanKeys() {
  uint8_t raw[ROWS];
  readMatrix(raw);

  // Anti-ghosting: senza diodi, 3 tasti agli angoli di un rettangolo fanno
  // apparire chiuso anche il 4°. Due righe che condividono 2+ colonne chiuse
  // formano un rettangolo: quegli incroci sono ambigui e restano "congelati"
  // finché il rettangolo non si scioglie.
  uint8_t ambiguous[ROWS] = {0};
  bool ghost = false;
  for (uint8_t r1 = 0; r1 < ROWS; r1++)
    for (uint8_t r2 = r1 + 1; r2 < ROWS; r2++) {
      uint8_t common = raw[r1] & raw[r2];
      if (common & (common - 1)) {         // almeno 2 bit in comune
        ambiguous[r1] |= common;
        ambiguous[r2] |= common;
        ghost = true;
      }
    }
  if (ghost && !ghostActive) Serial.println(F("W GHOST"));
  ghostActive = ghost;

  for (uint8_t r = 0; r < ROWS; r++)
    for (uint8_t c = 0; c < COLS; c++) {
      uint8_t id = keyMap[r][c];
      if (!id) continue;
      uint8_t bit = 1 << c;

      if (ambiguous[r] & bit) { debounceCnt[r][c] = 0; continue; }

      bool pressed = raw[r] & bit;
      bool stable  = stableRows[r] & bit;
      if (pressed == stable) { debounceCnt[r][c] = 0; continue; }

      if (++debounceCnt[r][c] >= DEBOUNCE_SCANS) {
        debounceCnt[r][c] = 0;
        stableRows[r] ^= bit;
        onKeyChange(id, pressed);
      }
    }
}

// ============================================================ Parsing comandi
bool parseUInt(const char* s, uint32_t minV, uint32_t maxV, uint32_t& out) {
  if (!s || !isdigit((unsigned char)s[0])) return false;
  char* end;
  unsigned long v = strtoul(s, &end, 10);
  if (*end || v < minV || v > maxV) return false;
  out = v;
  return true;
}

bool parseColor(const char* s, uint8_t& r, uint8_t& g, uint8_t& b) {
  if (!s || strlen(s) != 6) return false;
  for (uint8_t i = 0; i < 6; i++)
    if (!isxdigit((unsigned char)s[i])) return false;
  uint32_t v = strtoul(s, NULL, 16);
  r = chR(v); g = chG(v); b = chB(v);
  return true;
}

// "0".."2" oppure "*" (tutti). Restituisce l'intervallo [first, last].
bool parseLedTarget(const char* s, uint8_t& first, uint8_t& last) {
  if (s && strcmp(s, "*") == 0) { first = 0; last = LED_COUNT - 1; return true; }
  uint32_t v;
  if (!parseUInt(s, 0, LED_COUNT - 1, v)) return false;
  first = last = (uint8_t)v;
  return true;
}

static inline char* nextTok() { return strtok(NULL, " "); }

void replyOk()               { Serial.println(F("OK")); }
void replyErr(const __FlashStringHelper* code) {
  Serial.print(F("ERR "));
  Serial.println(code);
}

void goOffline() {
  hostActive = false;
  resetLeds();
}

// L <led|*> OFF
// L <led|*> SOLID <RRGGBB>
// L <led|*> BLINK|BREATHE <RRGGBB> <periodo_ms>
void cmdLed() {
  uint8_t first, last;
  if (!parseLedTarget(nextTok(), first, last)) { replyErr(F("ARG")); return; }

  char* fxName = nextTok();
  if (!fxName) { replyErr(F("ARG")); return; }

  LedFx fx = {FX_OFF, 0, 0, 0, 1000, millis()};

  if (strcmp(fxName, "OFF") == 0) {
    fx.effect = FX_OFF;
  } else {
    if      (strcmp(fxName, "SOLID")   == 0) fx.effect = FX_SOLID;
    else if (strcmp(fxName, "BLINK")   == 0) fx.effect = FX_BLINK;
    else if (strcmp(fxName, "BREATHE") == 0) fx.effect = FX_BREATHE;
    else { replyErr(F("ARG")); return; }

    if (!parseColor(nextTok(), fx.r, fx.g, fx.b)) { replyErr(F("ARG")); return; }

    if (fx.effect != FX_SOLID) {
      uint32_t p;
      if (!parseUInt(nextTok(), 50, 60000, p)) { replyErr(F("ARG")); return; }
      fx.period = (uint16_t)p;
    }
  }
  if (nextTok()) { replyErr(F("ARG")); return; }

  for (uint8_t i = first; i <= last; i++) leds[i] = fx;
  forceShow = true;
  replyOk();
}

// F <led|*> <RRGGBB> <durata_ms>
void cmdFlash() {
  uint8_t first, last, r, g, b;
  uint32_t ms;
  if (!parseLedTarget(nextTok(), first, last) ||
      !parseColor(nextTok(), r, g, b) ||
      !parseUInt(nextTok(), 10, 5000, ms) ||
      nextTok()) { replyErr(F("ARG")); return; }

  for (uint8_t i = first; i <= last; i++) startFlash(i, r, g, b, (uint16_t)ms);
  forceShow = true;
  replyOk();
}

void handleLine(char* line) {
  char* cmd = strtok(line, " ");
  if (!cmd) return;

  // Qualsiasi riga dal programma vale come heartbeat.
  if (hostActive) lastHostMs = millis();

  if (strcmp(cmd, "HI") == 0) {
    uint32_t t = DEFAULT_TIMEOUT_MS;
    char* tok = nextTok();
    if (tok && !parseUInt(tok, 0, 60000, t)) { replyErr(F("ARG")); return; }
    hostActive    = true;
    hostTimeoutMs = (uint16_t)t;
    lastHostMs    = millis();
    resetLeds();
    sendHello();
    sendKeyState();
  } else if (strcmp(cmd, "PING") == 0) {
    Serial.println(F("PONG"));
  } else if (strcmp(cmd, "INFO") == 0) {
    sendHello();
  } else if (strcmp(cmd, "KS") == 0) {
    sendKeyState();
  } else if (strcmp(cmd, "BYE") == 0) {
    goOffline();
    replyOk();
  } else if (strcmp(cmd, "B") == 0) {
    uint32_t v;
    if (!parseUInt(nextTok(), 0, 255, v) || nextTok()) { replyErr(F("ARG")); return; }
    brightness = (uint8_t)v;
    forceShow = true;
    replyOk();
  } else if (strcmp(cmd, "L") == 0) {
    if (!hostActive) { replyErr(F("NOHOST")); return; }
    cmdLed();
  } else if (strcmp(cmd, "F") == 0) {
    if (!hostActive) { replyErr(F("NOHOST")); return; }
    cmdFlash();
  } else {
    replyErr(F("CMD"));
  }
}

void readSerial() {
  while (Serial.available() > 0) {
    char ch = (char)Serial.read();
    if (ch == '\r') continue;
    if (ch == '\n') {
      if (lineOverflow)  replyErr(F("LONG"));
      else if (lineLen)  { lineBuf[lineLen] = '\0'; handleLine(lineBuf); }
      lineLen = 0;
      lineOverflow = false;
    } else if (lineLen < LINE_MAX) {
      lineBuf[lineLen++] = ch;
    } else {
      lineOverflow = true;   // scarta il resto fino al prossimo \n
    }
  }
}

void checkHostTimeout(uint32_t now) {
  if (hostActive && hostTimeoutMs && (now - lastHostMs) > hostTimeoutMs) {
    goOffline();
    Serial.println(F("W TIMEOUT"));
  }
}

// ============================================================ Setup / loop
void setup() {
  Serial.begin(115200);

  for (uint8_t r = 0; r < ROWS; r++) {
    digitalWrite(rowPins[r], LOW);
    pinMode(rowPins[r], INPUT);
  }
  for (uint8_t c = 0; c < COLS; c++) pinMode(colPins[c], INPUT_PULLUP);

  strip.begin();
  strip.clear();
  strip.show();
  bootAnimation();
  resetLeds();

  sendHello();
}

void loop() {
  static uint32_t lastScanUs = 0;
  uint32_t nowUs = micros();
  uint32_t now   = millis();

  readSerial();
  checkHostTimeout(now);

  if ((nowUs - lastScanUs) >= SCAN_INTERVAL_US) {
    lastScanUs = nowUs;
    scanKeys();
  }

  renderLeds(now);
}
