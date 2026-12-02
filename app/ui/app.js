'use strict';

// Fuori da Tauri (es. anteprima nel browser) usa un finto backend, così l'interfaccia si vede lo stesso.
const TAURI = window.__TAURI__;
const invoke = TAURI ? TAURI.core.invoke : mockInvoke;
const listen = TAURI ? TAURI.event.listen : () => {};

// Disposizione fisica del pad (griglia 4×5): id del tasto, colonna, riga, larghezza.
// 1 è in alto a sinistra, 17 è il tasto "-" in basso a destra; il 15 è largo due tasti.
const LAYOUT = [
  { id: 1, col: 1, row: 1 }, { id: 2, col: 2, row: 1 }, { id: 3, col: 3, row: 1 }, { id: 4, col: 4, row: 1 },
  { id: 5, col: 1, row: 2 }, { id: 6, col: 2, row: 2 }, { id: 7, col: 3, row: 2 }, { id: 8, col: 4, row: 2 },
  { id: 9, col: 1, row: 3 }, { id: 10, col: 2, row: 3 }, { id: 11, col: 3, row: 3 },
  { id: 12, col: 1, row: 4 }, { id: 13, col: 2, row: 4 }, { id: 14, col: 3, row: 4 },
  { id: 15, col: 1, row: 5, w: 2 }, { id: 16, col: 3, row: 5 }, { id: 17, col: 4, row: 5 },
];

// Ordine dei LED da sinistra a destra sul pad (il LED 0 è quello a destra).
const LED_ORDER = [2, 1, 0];

const ACTION_TYPES = [
  ['none', 'Nessuna'],
  ['hotkey', 'Scorciatoia da tastiera'],
  ['text', 'Scrivi testo'],
  ['media', 'Tasto multimediale'],
  ['open_url', 'Apri sito web'],
  ['open_app', 'Apri applicazione / file'],
  ['shell', 'Comando di shell'],
  ['obs', 'OBS Studio'],
  ['midi', 'MIDI'],
  ['osc', 'OSC'],
  ['switch_profile', 'Passa al profilo…'],
  ['next_profile', 'Profilo successivo'],
  ['prev_profile', 'Profilo precedente'],
  ['delay', 'Attendi'],
  ['multi', 'Macro (più azioni in sequenza)'],
];

const MEDIA_KEYS = [
  ['play_pause', 'Play / Pausa'],
  ['next', 'Traccia successiva'],
  ['prev', 'Traccia precedente'],
  ['volume_up', 'Volume +'],
  ['volume_down', 'Volume −'],
  ['mute', 'Muto'],
];

const OBS_OPS = [
  ['scene', 'Passa alla scena'],
  ['record_toggle', 'Registrazione: avvia / ferma'],
  ['record_start', 'Registrazione: avvia'],
  ['record_stop', 'Registrazione: ferma'],
  ['record_pause', 'Registrazione: pausa / riprendi'],
  ['stream_toggle', 'Diretta: avvia / ferma'],
  ['stream_start', 'Diretta: avvia'],
  ['stream_stop', 'Diretta: ferma'],
  ['mute_toggle', 'Muta / riattiva ingresso audio'],
  ['source_toggle', 'Mostra / nascondi fonte'],
  ['virtualcam_toggle', 'Camera virtuale: avvia / ferma'],
  ['replay_toggle', 'Replay buffer: avvia / ferma'],
  ['replay_save', 'Replay buffer: salva clip'],
];

// Per i comandi OBS che hanno uno stato, il LED può seguirlo da solo.
const OBS_OP_TO_FOLLOW = {
  scene: (a) => ({ type: 'obs_scene', scene: a.scene }),
  record_toggle: () => ({ type: 'obs_recording' }),
  record_start: () => ({ type: 'obs_recording' }),
  record_stop: () => ({ type: 'obs_recording' }),
  stream_toggle: () => ({ type: 'obs_streaming' }),
  stream_start: () => ({ type: 'obs_streaming' }),
  stream_stop: () => ({ type: 'obs_streaming' }),
  mute_toggle: (a) => ({ type: 'obs_input_muted', input: a.input }),
  virtualcam_toggle: () => ({ type: 'obs_virtualcam' }),
  replay_toggle: () => ({ type: 'obs_replay_buffer' }),
};

const LED_FOLLOW = [
  ['toggle', 'A ogni pressione (acceso / spento)'],
  ['obs_recording', 'OBS: sta registrando'],
  ['obs_streaming', 'OBS: è in diretta'],
  ['obs_virtualcam', 'OBS: camera virtuale attiva'],
  ['obs_replay_buffer', 'OBS: replay buffer attivo'],
  ['obs_input_muted', 'OBS: ingresso audio muto'],
  ['obs_scene', 'OBS: scena in onda'],
];

const MIDI_KINDS = [['note', 'Nota'], ['cc', 'Control Change (CC)'], ['program', 'Program Change']];
const MIDI_MODES = [
  ['momentary', 'Momentaneo: acceso finché tieni premuto'],
  ['trigger', 'Impulso: acceso e subito spento'],
  ['toggle', 'Interruttore: una pressione accende, la successiva spegne'],
];
const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

const IS_MAC = /Mac/i.test(navigator.userAgent);

const state = {
  config: null,
  status: { connected: false, message: 'Avvio…' },
  ports: [],
  configPath: '',
  obs: { enabled: false, connected: false, message: '', scenes: [], inputs: [], muted: {} },
  midiPorts: [],
  midiVirtual: true,
  selectedKey: null,
  tab: 'key',
};

// ------------------------------------------------------------------ utilità DOM

function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = v;
    else if (k === 'style') el.style.cssText = v;
    else if (k in el && typeof v !== 'string') el[k] = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children.flat()) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

function field(label, ...content) {
  return h('label', { class: 'field' }, h('span', {}, label), ...content);
}

function select(options, value, onchange) {
  const el = h('select', { onchange: (e) => onchange(e.target.value) },
    options.map(([v, l]) => h('option', { value: v }, l)));
  el.value = value;
  return el;
}

/** Campo di testo legato a obj[prop]. */
function textInput(obj, prop, attrs = {}, after) {
  const tag = attrs.multiline ? 'textarea' : 'input';
  const el = h(tag, {
    type: attrs.multiline ? undefined : 'text',
    class: attrs.mono ? 'mono' : undefined,
    placeholder: attrs.placeholder,
    spellcheck: 'false',
    oninput: (e) => {
      obj[prop] = e.target.value;
      scheduleSave();
      if (after) after(e.target.value);
    },
  });
  el.value = obj[prop] ?? '';
  return el;
}

let datalistSeq = 0;

/** Campo di testo con suggerimenti (es. scene e ingressi di OBS). */
function suggestInput(obj, prop, suggestions, attrs = {}, after) {
  const id = 'dl-' + (++datalistSeq);
  const el = textInput(obj, prop, attrs, after);
  el.setAttribute('list', id);
  const dl = h('datalist', { id }, suggestions.map((v) => h('option', { value: v })));
  return h('div', {}, el, dl);
}

function numberInput(obj, prop, min, max, after) {
  const el = h('input', {
    type: 'number', min, max,
    oninput: (e) => {
      const v = parseInt(e.target.value, 10);
      if (Number.isNaN(v)) return;
      obj[prop] = Math.max(min, Math.min(max, v));
      scheduleSave();
      if (after) after(obj[prop]);
    },
  });
  el.value = obj[prop];
  return el;
}

function noteName(n) {
  return NOTE_NAMES[n % 12] + (Math.floor(n / 12) - 1);
}

function colorInput(value, onchange) {
  return h('input', {
    type: 'color',
    value: value || '#ffffff',
    oninput: (e) => onchange(e.target.value),
  });
}

// ------------------------------------------------------------------ dati

function activeProfile() {
  const c = state.config;
  return c.profiles.find((p) => p.id === c.active_profile) || c.profiles[0];
}

function newBinding() {
  return {
    label: '', icon: '', color: '',
    action: { type: 'none' },
    long_action: { type: 'none' },
    toggle_led: 0,
    toggle_color: '#ff2020',
    led_follow: { type: 'toggle' },
  };
}

function binding(id, create = false) {
  const p = activeProfile();
  if (!p.keys[id] && create) p.keys[id] = newBinding();
  return p.keys[id];
}

function newAction(type) {
  switch (type) {
    case 'hotkey': return { type, keys: '' };
    case 'text': return { type, text: '' };
    case 'media': return { type, key: 'play_pause' };
    case 'open_url': return { type, url: 'https://' };
    case 'open_app': return { type, path: '' };
    case 'shell': return { type, command: '' };
    case 'switch_profile': {
      const other = state.config.profiles.find((p) => p.id !== state.config.active_profile);
      return { type, profile: (other || activeProfile()).id };
    }
    case 'delay': return { type, ms: 200 };
    case 'multi': return { type, actions: [] };
    case 'midi': return { type, kind: 'note', channel: 1, number: 60, value: 127, mode: 'momentary' };
    case 'osc': return { type, address: '/arduinodeck/1', args: '1', release_args: '', target: '' };
    case 'obs': return { type, op: 'scene', scene: state.obs.scenes[0] || '', input: '', source: '' };
    default: return { type };
  }
}

function isEmptyBinding(kb) {
  return !kb.label && !kb.icon && !kb.color && kb.action.type === 'none'
    && kb.long_action.type === 'none' && !kb.toggle_led;
}

/** Copia da salvare, senza i tasti lasciati vuoti. */
function configForSave() {
  const c = structuredClone(state.config);
  for (const p of c.profiles) {
    for (const [id, kb] of Object.entries(p.keys)) {
      if (isEmptyBinding(kb)) delete p.keys[id];
    }
  }
  return c;
}

function describeAction(a) {
  if (!a || a.type === 'none') return '';
  switch (a.type) {
    case 'hotkey': return a.keys || 'scorciatoia';
    case 'text': return '“' + (a.text || '').slice(0, 14) + '”';
    case 'media': return (MEDIA_KEYS.find(([k]) => k === a.key) || [, 'media'])[1];
    case 'open_url': return (a.url || '').replace(/^https?:\/\//, '').slice(0, 18);
    case 'open_app': return (a.path || '').split(/[\\/]/).pop();
    case 'shell': return '$ ' + (a.command || '').slice(0, 14);
    case 'switch_profile': {
      const p = state.config.profiles.find((x) => x.id === a.profile);
      return '→ ' + (p ? p.name : '?');
    }
    case 'next_profile': return 'Profilo ▶';
    case 'prev_profile': return '◀ Profilo';
    case 'delay': return a.ms + ' ms';
    case 'multi': return 'Macro (' + a.actions.length + ')';
    case 'midi':
      if (a.kind === 'note') return 'MIDI ' + noteName(a.number);
      if (a.kind === 'cc') return 'MIDI CC' + a.number;
      return 'MIDI PC' + a.number;
    case 'osc': return a.address || 'OSC';
    case 'obs': {
      if (a.op === 'scene') return a.scene || 'Scena';
      if (a.op === 'mute_toggle') return 'Muto ' + (a.input || '');
      if (a.op === 'source_toggle') return a.source || 'Fonte';
      return (OBS_OPS.find(([k]) => k === a.op) || [, 'OBS'])[1].split(':')[0];
    }
    default: return a.type;
  }
}

// ------------------------------------------------------------------ salvataggio

let saveTimer = null;

function setSaveState(text, error = false) {
  const el = document.getElementById('save-state');
  el.textContent = text;
  el.classList.toggle('error', error);
}

function scheduleSave(delay = 400) {
  clearTimeout(saveTimer);
  setSaveState('Modifiche…');
  saveTimer = setTimeout(saveNow, delay);
}

async function saveNow() {
  clearTimeout(saveTimer);
  saveTimer = null;
  try {
    await invoke('save_config', { config: configForSave() });
    setSaveState('Salvato');
  } catch (e) {
    setSaveState('Errore: ' + e, true);
  }
}

// ------------------------------------------------------------------ barra in alto

function renderStatus() {
  const el = document.getElementById('status');
  el.classList.toggle('on', !!state.status.connected);
  let text = state.status.message || '';
  if (state.status.connected && state.status.firmware) text += ' · fw ' + state.status.firmware;
  el.querySelector('.text').textContent = text;
  el.title = text;
}

function renderProfiles() {
  const nav = document.getElementById('profiles');
  nav.replaceChildren(
    ...state.config.profiles.map((p) => h('button', {
      class: p.id === state.config.active_profile ? 'active' : '',
      onclick: () => switchProfile(p.id),
    }, h('span', { class: 'swatch', style: `background:${p.color}` }), p.name || 'Senza nome')),
    h('button', { class: 'add', title: 'Nuovo profilo', onclick: addProfile }, '+ Profilo'),
  );
}

function switchProfile(id) {
  state.config.active_profile = id;
  renderAll();
  saveNow(); // subito: il pad deve cambiare colore adesso
}

function addProfile() {
  const p = {
    id: 'p-' + Date.now().toString(36),
    name: 'Profilo ' + (state.config.profiles.length + 1),
    color: '#3cdc78',
    led_effect: 'solid',
    keys: {},
  };
  state.config.profiles.push(p);
  state.tab = 'profile';
  switchProfile(p.id);
}

// ------------------------------------------------------------------ pad

function renderDeck() {
  const p = activeProfile();

  // LED
  const leds = document.getElementById('leds');
  const led0 = h('div', {
    class: 'led ' + (p.led_effect === 'off' ? '' : 'lit ' + (p.led_effect === 'breathe' ? 'breathe' : '')),
    style: `--c:${p.color}`,
    'data-tip': 'LED 0 · profilo',
  });
  const toggleLeds = [1, 2].map((n) => {
    const owner = Object.entries(p.keys).find(([, kb]) => kb.toggle_led === n);
    return h('div', {
      class: 'led ' + (owner ? 'dim' : ''),
      style: owner ? `--c:${owner[1].toggle_color}` : '',
      'data-tip': owner ? `LED ${n} · tasto ${owner[0]}` : `LED ${n} · libero`,
    });
  });
  const byIndex = [led0, ...toggleLeds];
  leds.replaceChildren(...LED_ORDER.map((i) => byIndex[i]));

  // Tasti
  const grid = document.getElementById('grid');
  grid.replaceChildren(...LAYOUT.map(({ id, col, row, w = 1 }) => {
    const pos = `grid-column:${col} / span ${w};grid-row:${row};`;
    const kb = p.keys[id];
    const empty = !kb || isEmptyBinding(kb);
    const label = kb ? (kb.label || describeAction(kb.action)) : '';
    const badges = [];
    if (kb && kb.long_action.type !== 'none') badges.push(h('span', { title: 'Pressione lunga' }, '⏱'));
    if (kb && kb.toggle_led) badges.push(h('span', { title: 'Interruttore LED ' + kb.toggle_led }, '◉' + kb.toggle_led));
    return h('button', {
      class: 'key' + (empty ? ' empty' : '') + (state.selectedKey === id ? ' selected' : ''),
      'data-id': id,
      style: pos + (kb && kb.color ? `--kc:${kb.color}` : ''),
      title: `Tasto ${id}`,
      onclick: () => selectKey(id),
    },
    h('span', { class: 'num' }, id),
    h('span', { class: 'badges' }, badges),
    h('span', { class: 'icon' }, kb && kb.icon ? kb.icon : (empty ? '+' : '')),
    h('span', { class: 'label' }, label || (empty ? 'Vuoto' : '')));
  }));
}

function selectKey(id) {
  state.selectedKey = id;
  state.tab = 'key';
  renderDeck();
  renderPanel();
}

// ------------------------------------------------------------------ editor azioni

/** Registra una combinazione premuta nella finestra. */
function hotkeyFromEvent(e) {
  const c = e.code;
  let key = null;
  if (/^Key[A-Z]$/.test(c)) key = c.slice(3).toLowerCase();
  else if (/^Digit\d$/.test(c)) key = c.slice(5);
  else if (/^F\d{1,2}$/.test(c)) key = c.toLowerCase();
  else {
    const named = {
      Enter: 'enter', NumpadEnter: 'enter', Escape: 'esc', Space: 'space', Tab: 'tab',
      Backspace: 'backspace', Delete: 'delete', ArrowUp: 'up', ArrowDown: 'down',
      ArrowLeft: 'left', ArrowRight: 'right', Home: 'home', End: 'end',
      PageUp: 'pageup', PageDown: 'pagedown',
    };
    if (named[c]) key = named[c];
    else if (e.key && e.key.length === 1) key = e.key === '+' ? 'plus' : e.key.toLowerCase();
  }
  if (!key) return null;
  const mods = [];
  if (e.ctrlKey) mods.push('ctrl');
  if (e.altKey) mods.push(IS_MAC ? 'option' : 'alt');
  if (e.shiftKey) mods.push('shift');
  if (e.metaKey) mods.push(IS_MAC ? 'cmd' : 'win');
  return [...mods, key].join('+');
}

let stopRecording = null;

function hotkeyField(action) {
  const hint = h('p', { class: 'hint' });
  const validate = async (v) => {
    if (!v) { hint.className = 'hint'; hint.replaceChildren(examplesHint()); return; }
    try {
      await invoke('check_hotkey', { keys: v });
      hint.className = 'hint';
      hint.textContent = '✓ Scorciatoia valida';
    } catch (err) {
      hint.className = 'hint error';
      hint.textContent = String(err);
    }
  };
  const input = textInput(action, 'keys', { mono: true, placeholder: IS_MAC ? 'cmd+shift+4' : 'ctrl+shift+s' }, validate);

  const rec = h('button', { class: 'btn', type: 'button' }, '⏺ Registra');
  rec.addEventListener('click', () => {
    if (stopRecording) { stopRecording(); return; }
    rec.classList.add('recording');
    rec.textContent = 'Premi la combinazione…';
    const onKey = (e) => {
      if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) return; // aspetta il tasto vero
      e.preventDefault();
      e.stopPropagation();
      const combo = hotkeyFromEvent(e);
      if (combo) {
        action.keys = combo;
        input.value = combo;
        scheduleSave();
        validate(combo);
        renderDeck();
      }
      stopRecording();
    };
    window.addEventListener('keydown', onKey, true);
    stopRecording = () => {
      window.removeEventListener('keydown', onKey, true);
      rec.classList.remove('recording');
      rec.textContent = '⏺ Registra';
      stopRecording = null;
    };
  });

  validate(action.keys);
  return [h('div', { class: 'row' }, h('div', { class: 'grow' }, input), rec), hint];
}

function examplesHint() {
  return h('span', {}, 'Esempi: ',
    h('code', {}, IS_MAC ? 'cmd+c' : 'ctrl+c'), ' ',
    h('code', {}, 'ctrl+alt+t'), ' ',
    h('code', {}, 'f13'), ' — modificatori: cmd/win, ctrl, alt/option, shift');
}

/**
 * Editor di un'azione. get/set leggono e sostituiscono l'oggetto azione,
 * così cambiare tipo rimpiazza l'azione intera.
 */
function actionEditor(get, set, { allowMulti = true, kb = null } = {}) {
  const wrap = h('div', { class: 'action-editor' });

  const draw = () => {
    if (stopRecording) stopRecording();
    const a = get();
    const types = ACTION_TYPES.filter(([t]) => allowMulti || t !== 'multi');
    const typeSelect = select(types, a.type, (t) => {
      set(newAction(t));
      scheduleSave();
      draw();
      renderDeck();
    });
    const fields = h('div', { class: 'action-fields' });
    const refresh = () => renderDeck();

    switch (a.type) {
      case 'hotkey':
        fields.append(...hotkeyField(a));
        break;
      case 'text':
        fields.append(textInput(a, 'text', { multiline: true, placeholder: 'Testo da scrivere' }, refresh),
          h('p', { class: 'hint' }, 'Viene digitato nella finestra in primo piano.'));
        break;
      case 'media':
        fields.append(select(MEDIA_KEYS, a.key, (v) => { a.key = v; scheduleSave(); refresh(); }));
        break;
      case 'open_url':
        fields.append(textInput(a, 'url', { placeholder: 'https://…' }, refresh));
        break;
      case 'open_app':
        fields.append(textInput(a, 'path', {
          placeholder: IS_MAC ? 'Spotify  oppure  /Applications/OBS.app' : 'C:\\Program Files\\…\\app.exe',
        }, refresh), h('p', { class: 'hint' }, IS_MAC
          ? 'Nome dell\'app o percorso completo di un\'app/file.'
          : 'Percorso di un programma o file, oppure un nome riconosciuto da "start".'));
        break;
      case 'shell':
        fields.append(textInput(a, 'command', { multiline: true, mono: true, placeholder: IS_MAC ? 'osascript -e \'…\'' : 'echo ciao' }, refresh),
          h('p', { class: 'hint' }, IS_MAC ? 'Eseguito con zsh (shell di login).' : 'Eseguito con cmd.exe.'));
        break;
      case 'switch_profile':
        fields.append(select(state.config.profiles.map((p) => [p.id, p.name]), a.profile,
          (v) => { a.profile = v; scheduleSave(); refresh(); }));
        break;
      case 'delay': {
        const n = h('input', {
          type: 'number', min: 0, max: 60000, step: 50,
          oninput: (e) => { a.ms = Math.max(0, Math.min(60000, parseInt(e.target.value, 10) || 0)); scheduleSave(); refresh(); },
        });
        n.value = a.ms;
        fields.append(h('div', { class: 'row' }, n, h('span', {}, 'ms')));
        break;
      }
      case 'multi':
        fields.append(stepsEditor(a));
        break;
      case 'midi': {
        const isProgram = a.kind === 'program';
        const numLabel = h('span', {});
        const updateNum = () => {
          numLabel.textContent = a.kind === 'note' ? 'Nota (' + noteName(a.number) + ')'
            : a.kind === 'cc' ? 'Numero CC' : 'Programma';
          refresh();
        };
        updateNum();
        fields.append(
          h('div', { class: 'row' },
            h('label', { class: 'field grow' }, h('span', {}, 'Tipo'),
              select(MIDI_KINDS, a.kind, (v) => { a.kind = v; scheduleSave(); draw(); refresh(); })),
            h('label', { class: 'field', style: 'width:76px' }, h('span', {}, 'Canale'),
              numberInput(a, 'channel', 1, 16))),
          h('div', { class: 'row' },
            h('label', { class: 'field grow' }, numLabel, numberInput(a, 'number', 0, 127, updateNum)),
            isProgram ? null : h('label', { class: 'field grow' },
              h('span', {}, a.kind === 'note' ? 'Velocity' : 'Valore'), numberInput(a, 'value', 0, 127))),
          isProgram ? null : field('Comportamento',
            select(MIDI_MODES, a.mode, (v) => { a.mode = v; scheduleSave(); })),
        );
        break;
      }
      case 'osc':
        fields.append(
          field('Indirizzo', textInput(a, 'address', { mono: true, placeholder: '/obs/scene' }, refresh)),
          field('Argomenti alla pressione', textInput(a, 'args', { mono: true, placeholder: '1   0.5   true   "testo"' })),
          field('Argomenti al rilascio (facoltativo)', textInput(a, 'release_args', { mono: true, placeholder: 'es. 0' })),
          field('Destinazione', textInput(a, 'target', { mono: true, placeholder: state.config.osc.target + ' (predefinita)' })),
          h('p', { class: 'hint' }, 'Numeri interi e decimali, true/false e "testo" vengono riconosciuti da soli; prefissi i: f: s: per forzare il tipo.'),
        );
        break;
      case 'obs': {
        const opSelect = select(OBS_OPS, a.op, (v) => {
          a.op = v;
          linkLed();
          scheduleSave();
          draw();
          refresh();
        });
        // Se il tasto comanda un LED, collegalo allo stato OBS corrispondente.
        const linkLed = () => {
          if (!kb || !kb.toggle_led || !OBS_OP_TO_FOLLOW[a.op]) return;
          kb.led_follow = OBS_OP_TO_FOLLOW[a.op](a);
        };
        fields.append(opSelect);
        if (a.op === 'scene' || a.op === 'source_toggle') {
          fields.append(field('Scena', suggestInput(a, 'scene', state.obs.scenes, { placeholder: 'Nome della scena' },
            () => { linkLed(); refresh(); })));
        }
        if (a.op === 'mute_toggle') {
          const audio = Object.keys(state.obs.muted || {});
          fields.append(field('Ingresso audio', suggestInput(a, 'input', audio.length ? audio : state.obs.inputs,
            { placeholder: 'es. Mic/Aux' }, () => { linkLed(); refresh(); })));
        }
        if (a.op === 'source_toggle') {
          const box = h('div', {});
          const drawSource = (items) => box.replaceChildren(
            field('Fonte', suggestInput(a, 'source', items, { placeholder: 'Nome della fonte' }, refresh)));
          drawSource([]);
          if (state.obs.connected && a.scene) {
            invoke('obs_scene_items', { scene: a.scene }).then(drawSource).catch(() => {});
          }
          fields.append(box);
        }
        if (!state.obs.enabled) {
          fields.append(h('p', { class: 'hint error' }, 'OBS non è attivo: abilitalo in Impostazioni → OBS.'));
        } else if (!state.obs.connected) {
          fields.append(h('p', { class: 'hint' }, 'OBS non collegato: i suggerimenti di scene e ingressi compaiono quando è aperto.'));
        }
        break;
      }
    }
    wrap.replaceChildren(typeSelect, fields);
  };

  draw();
  return wrap;
}

function stepsEditor(multi) {
  const box = h('div', { class: 'steps' });
  const draw = () => {
    const steps = multi.actions.map((step, i) => {
      const move = (d) => {
        const j = i + d;
        if (j < 0 || j >= multi.actions.length) return;
        [multi.actions[i], multi.actions[j]] = [multi.actions[j], multi.actions[i]];
        scheduleSave();
        draw();
      };
      return h('div', { class: 'step' },
        h('div', { class: 'step-num' }, i + 1),
        actionEditor(() => multi.actions[i], (na) => { multi.actions[i] = na; }, { allowMulti: false }),
        h('div', { class: 'step-tools' },
          h('button', { class: 'btn icon-only', title: 'Su', disabled: i === 0, onclick: () => move(-1) }, '↑'),
          h('button', { class: 'btn icon-only', title: 'Giù', disabled: i === multi.actions.length - 1, onclick: () => move(1) }, '↓'),
          h('button', {
            class: 'btn icon-only danger', title: 'Rimuovi',
            onclick: () => { multi.actions.splice(i, 1); scheduleSave(); draw(); renderDeck(); },
          }, '✕')));
    });
    box.replaceChildren(...steps,
      h('div', { class: 'row' },
        h('button', {
          class: 'btn', type: 'button',
          onclick: () => { multi.actions.push(newAction('hotkey')); scheduleSave(); draw(); renderDeck(); },
        }, '+ Aggiungi passo'),
        h('button', {
          class: 'btn', type: 'button',
          onclick: () => { multi.actions.push(newAction('delay')); scheduleSave(); draw(); renderDeck(); },
        }, '+ Pausa')));
  };
  draw();
  return box;
}

// ------------------------------------------------------------------ pannelli

function renderKeyPanel() {
  const id = state.selectedKey;
  if (!id) {
    return h('div', { class: 'empty-state' },
      h('div', { class: 'big' }, '⌨︎'),
      h('div', {}, 'Clicca un tasto sul pad qui a fianco,'),
      h('div', {}, 'oppure premilo sul pad vero.'));
  }
  const kb = binding(id, true);
  const refresh = () => renderDeck();

  const testBtn = (label, getAction) => h('button', {
    class: 'btn', type: 'button',
    onclick: async () => {
      try { await invoke('test_action', { action: getAction() }); }
      catch (e) { setSaveState('Errore: ' + e, true); }
    },
  }, label);

  return h('div', {},
    h('h2', {}, `Tasto ${id}`),

    h('h3', {}, 'Aspetto'),
    h('div', { class: 'row' },
      h('label', { class: 'field', style: 'width:72px' }, h('span', {}, 'Icona'),
        textInput(kb, 'icon', { placeholder: '🎙' }, refresh)),
      h('label', { class: 'field grow' }, h('span', {}, 'Etichetta'),
        textInput(kb, 'label', { placeholder: 'Nome del tasto' }, refresh)),
      h('label', { class: 'field' }, h('span', {}, 'Colore'),
        colorInput(kb.color || '#3a3f48', (v) => { kb.color = v; scheduleSave(); refresh(); }))),

    h('h3', {}, 'Pressione'),
    actionEditor(() => kb.action, (a) => { kb.action = a; }, { kb }),

    h('h3', {}, 'Pressione lunga'),
    actionEditor(() => kb.long_action, (a) => { kb.long_action = a; }, { kb }),
    h('p', { class: 'hint' }, 'Se impostata, la pressione normale parte al rilascio del tasto.'),

    h('h3', {}, 'LED'),
    ledSection(kb, refresh),

    h('div', { class: 'btn-row' },
      testBtn('▶ Prova', () => kb.action),
      kb.long_action.type !== 'none' ? testBtn('▶ Prova lunga', () => kb.long_action) : null,
      h('button', {
        class: 'btn danger', type: 'button',
        onclick: () => {
          activeProfile().keys[id] = newBinding();
          scheduleSave();
          renderAll();
        },
      }, 'Svuota tasto')),
  );
}

function ledSection(kb, refresh) {
  if (!kb.led_follow) kb.led_follow = { type: 'toggle' };
  const box = h('div', {});
  const draw = () => {
    const f = kb.led_follow;
    const parts = [
      h('div', { class: 'row' },
        h('div', { class: 'grow' }, select([[0, 'Nessun LED'], [1, 'Comanda il LED 1'], [2, 'Comanda il LED 2']],
          kb.toggle_led, (v) => { kb.toggle_led = parseInt(v, 10); scheduleSave(); draw(); refresh(); })),
        kb.toggle_led ? colorInput(kb.toggle_color, (v) => { kb.toggle_color = v; scheduleSave(); refresh(); }) : null),
    ];
    if (kb.toggle_led) {
      parts.push(field('Si accende quando',
        select(LED_FOLLOW, f.type, (v) => {
          kb.led_follow = v === 'obs_input_muted' ? { type: v, input: '' }
            : v === 'obs_scene' ? { type: v, scene: '' } : { type: v };
          scheduleSave();
          draw();
        })));
      if (f.type === 'obs_input_muted') {
        const audio = Object.keys(state.obs.muted || {});
        parts.push(field('Ingresso audio', suggestInput(f, 'input', audio, { placeholder: 'es. Mic/Aux' })));
      }
      if (f.type === 'obs_scene') {
        parts.push(field('Scena', suggestInput(f, 'scene', state.obs.scenes, { placeholder: 'Nome della scena' })));
      }
      parts.push(h('p', { class: 'hint' }, f.type === 'toggle'
        ? 'Lo stato è tenuto dal programma: non sa se l\'app controllata cambia da sola.'
        : 'Il LED segue lo stato reale di OBS, anche se lo cambi dal mouse.'));
    }
    box.replaceChildren(...parts);
  };
  draw();
  return box;
}

function renderProfilePanel() {
  const p = activeProfile();
  const profiles = state.config.profiles;
  const idx = profiles.indexOf(p);
  const refreshAll = () => { renderProfiles(); renderDeck(); };

  const move = (d) => {
    const j = idx + d;
    if (j < 0 || j >= profiles.length) return;
    [profiles[idx], profiles[j]] = [profiles[j], profiles[idx]];
    scheduleSave();
    renderAll();
  };

  return h('div', {},
    h('h2', {}, 'Profilo'),
    field('Nome', textInput(p, 'name', { placeholder: 'Nome del profilo' }, refreshAll)),
    h('div', { class: 'row' },
      h('label', { class: 'field' }, h('span', {}, 'Colore LED 0'),
        colorInput(p.color, (v) => { p.color = v; scheduleSave(); refreshAll(); })),
      h('label', { class: 'field grow' }, h('span', {}, 'Effetto'),
        select([['solid', 'Fisso'], ['breathe', 'Respiro'], ['off', 'Spento']], p.led_effect,
          (v) => { p.led_effect = v; scheduleSave(); refreshAll(); }))),
    h('p', { class: 'hint' }, 'Il LED 0 mostra il profilo attivo. I LED 1 e 2 sono a disposizione dei tasti interruttore.'),

    h('div', { class: 'btn-row' },
      h('button', { class: 'btn', disabled: idx === 0, onclick: () => move(-1) }, '← Sposta'),
      h('button', { class: 'btn', disabled: idx === profiles.length - 1, onclick: () => move(1) }, 'Sposta →'),
      h('button', {
        class: 'btn',
        onclick: () => {
          const copy = structuredClone(p);
          copy.id = 'p-' + Date.now().toString(36);
          copy.name = p.name + ' (copia)';
          profiles.splice(idx + 1, 0, copy);
          switchProfile(copy.id);
        },
      }, 'Duplica'),
      h('button', {
        class: 'btn danger',
        disabled: profiles.length === 1,
        onclick: () => {
          if (!confirm(`Eliminare il profilo "${p.name}"?`)) return;
          profiles.splice(idx, 1);
          switchProfile(profiles[Math.max(0, idx - 1)].id);
        },
      }, 'Elimina')),
  );
}

function renderSettingsPanel() {
  const c = state.config;

  const portOptions = [['', 'Automatica']].concat(state.ports.map((p) => [p.name, p.label]));
  if (c.port && !state.ports.some((p) => p.name === c.port)) portOptions.push([c.port, c.port + ' (non trovata)']);

  const pct = (v) => Math.round((v / 255) * 100) + '%';
  const briLabel = h('span', {}, pct(c.brightness));
  const bri = h('input', {
    type: 'range', min: 0, max: 255,
    oninput: (e) => { c.brightness = parseInt(e.target.value, 10); briLabel.textContent = pct(c.brightness); scheduleSave(150); },
  });
  bri.value = c.brightness;

  const lpLabel = h('span', {}, c.long_press_ms + ' ms');
  const lp = h('input', {
    type: 'range', min: 200, max: 1500, step: 50,
    oninput: (e) => { c.long_press_ms = parseInt(e.target.value, 10); lpLabel.textContent = c.long_press_ms + ' ms'; scheduleSave(); },
  });
  lp.value = c.long_press_ms;

  const fb = h('input', { type: 'checkbox', onchange: (e) => { c.press_feedback = e.target.checked; scheduleSave(); } });
  fb.checked = c.press_feedback;

  return h('div', {},
    h('h3', {}, 'Collegamento'),
    field('Porta seriale',
      h('div', { class: 'row' },
        h('div', { class: 'grow' }, select(portOptions, c.port, (v) => { c.port = v; saveNow(); })),
        h('button', {
          class: 'btn', title: 'Aggiorna elenco',
          onclick: async () => { state.ports = await invoke('list_ports'); renderPanel(); },
        }, '↻'))),
    h('p', { class: 'hint' }, 'In automatico vengono provate le porte USB di Arduino e dei cloni (CH340, FTDI, CP210x).'),
    h('div', { class: 'btn-row' },
      h('button', { class: 'btn', onclick: () => invoke('reconnect') }, 'Ricollega')),

    h('h3', {}, 'LED'),
    field('Luminosità', h('div', { class: 'row' }, h('div', { class: 'grow' }, bri), briLabel)),
    h('label', { class: 'check' }, fb, 'Flash sul LED 0 a ogni pressione',
      colorInput(c.feedback_color, (v) => { c.feedback_color = v; scheduleSave(); })),

    h('h3', {}, 'Tasti'),
    field('Durata della pressione lunga', h('div', { class: 'row' }, h('div', { class: 'grow' }, lp), lpLabel)),

    ...obsSettings(c),
    ...midiSettings(c),

    h('h3', {}, 'OSC'),
    field('Destinazione predefinita', textInput(c.osc, 'target', { mono: true, placeholder: '127.0.0.1:8000' })),
    h('p', { class: 'hint' }, 'host:porta UDP a cui inviare i messaggi OSC (si può cambiare per ogni tasto).'),

    h('h3', {}, 'Informazioni'),
    IS_MAC ? h('div', { class: 'callout' },
      'Per le scorciatoie e il testo, macOS chiede il permesso di ',
      h('b', {}, 'Accessibilità'),
      ' (Impostazioni di Sistema → Privacy e sicurezza → Accessibilità). Senza permesso i tasti di quel tipo non fanno nulla.') : null,
    h('p', { class: 'hint' }, 'File di configurazione:'),
    h('div', { class: 'path' }, state.configPath),
  );
}

function obsSettings(c) {
  const o = c.obs;
  const enable = h('input', {
    type: 'checkbox',
    onchange: (e) => { o.enabled = e.target.checked; saveNow(); },
  });
  enable.checked = o.enabled;
  const pw = textInput(o, 'password', { placeholder: 'Password del server WebSocket' });
  pw.type = 'password';
  return [
    h('h3', {}, 'OBS Studio'),
    h('label', { class: 'check' }, enable, 'Collega a OBS'),
    h('div', { class: 'status-line' + (state.obs.connected ? ' on' : '') },
      h('span', { class: 'dot' }), state.obs.message || '—'),
    h('div', { class: 'row', style: 'margin-top:10px' },
      h('label', { class: 'field grow' }, h('span', {}, 'Indirizzo'), textInput(o, 'host', { placeholder: 'localhost' })),
      h('label', { class: 'field', style: 'width:90px' }, h('span', {}, 'Porta'), numberInput(o, 'port', 1, 65535))),
    field('Password', pw),
    h('p', { class: 'hint' }, 'In OBS: Strumenti → Impostazioni server WebSocket → attiva il server. Porta e password sono lì ("Mostra info di connessione").'),
  ];
}

function midiSettings(c) {
  const opts = [['', state.midiVirtual ? 'Porta virtuale "ArduinoDeck"' : '— scegli una porta —']]
    .concat(state.midiPorts.map((p) => [p, p]));
  if (c.midi.port && !state.midiPorts.includes(c.midi.port)) opts.push([c.midi.port, c.midi.port + ' (non trovata)']);
  return [
    h('h3', {}, 'MIDI'),
    field('Porta di uscita',
      h('div', { class: 'row' },
        h('div', { class: 'grow' }, select(opts, c.midi.port, (v) => { c.midi.port = v; saveNow(); })),
        h('button', {
          class: 'btn', title: 'Aggiorna elenco',
          onclick: async () => { state.midiPorts = await invoke('list_midi_ports'); renderPanel(); },
        }, '↻'))),
    h('p', { class: 'hint' }, state.midiVirtual
      ? 'La porta virtuale "ArduinoDeck" compare come ingresso MIDI in Ableton, Logic, Resolume… finché il programma è aperto.'
      : 'Su Windows serve una porta virtuale: installa loopMIDI, crea una porta e sceglila qui.'),
  ];
}

function renderObsStatus() {
  const el = document.getElementById('obs-status');
  el.hidden = !state.obs.enabled;
  el.classList.toggle('on', !!state.obs.connected);
  let text = 'OBS';
  if (state.obs.connected) {
    if (state.obs.streaming) text += ' · 🔴 diretta';
    else if (state.obs.recording) text += ' · ⏺ registra';
    else text += ' · ' + (state.obs.scene || 'collegato');
  }
  el.querySelector('.text').textContent = text;
  el.title = state.obs.message || '';
}

function renderPanel() {
  for (const b of document.querySelectorAll('.tabs button')) {
    b.classList.toggle('active', b.dataset.tab === state.tab);
  }
  const body = document.getElementById('panel');
  const content = state.tab === 'profile' ? renderProfilePanel()
    : state.tab === 'settings' ? renderSettingsPanel()
      : renderKeyPanel();
  body.replaceChildren(content);
}

function renderAll() {
  renderStatus();
  renderObsStatus();
  renderProfiles();
  renderDeck();
  renderPanel();
}

// ------------------------------------------------------------------ avvio

async function init() {
  for (const b of document.querySelectorAll('.tabs button')) {
    b.addEventListener('click', () => { state.tab = b.dataset.tab; renderPanel(); });
  }

  const s = await invoke('get_state');
  state.config = s.config;
  state.status = s.status;
  state.ports = s.ports;
  state.configPath = s.config_path;
  state.obs = s.obs;
  state.midiPorts = s.midi_ports;
  state.midiVirtual = s.midi_virtual;
  renderAll();

  listen('obs-state', (e) => {
    const was = state.obs;
    state.obs = e.payload;
    renderObsStatus();
    // Ridisegna il pannello solo se cambia qualcosa di utile ai menu (non a ogni evento).
    const lists = (o) => [o.enabled, o.connected, o.message, o.scenes.join('|'), o.inputs.join('|')].join('#');
    if (lists(was) !== lists(state.obs) && !document.activeElement.matches('input, textarea')) renderPanel();
  });

  listen('deck-status', (e) => { state.status = e.payload; renderStatus(); });

  // Il profilo è stato cambiato dal menu o da un tasto: aggiorna solo quello,
  // per non perdere modifiche locali non ancora salvate.
  listen('deck-config', (e) => {
    if (e.payload.active_profile !== state.config.active_profile) {
      state.config.active_profile = e.payload.active_profile;
      renderAll();
    }
  });

  listen('deck-key', (e) => {
    const { id, down } = e.payload;
    const el = document.querySelector(`.key[data-id="${id}"]`);
    if (el) el.classList.toggle('pressed', down);
    if (down && document.hasFocus() && document.getElementById('select-on-press').checked && state.selectedKey !== id) {
      selectKey(id);
      const again = document.querySelector(`.key[data-id="${id}"]`);
      if (again) again.classList.add('pressed');
    }
  });

  // Salva prima di nascondere/chiudere la finestra.
  window.addEventListener('blur', () => { if (saveTimer) saveNow(); });
}

init().catch((e) => setSaveState('Errore di avvio: ' + e, true));

// ------------------------------------------------------------------ finto backend (solo anteprima)

function mockInvoke(cmd, args) {
  const defaults = {
    port: '', brightness: 80, long_press_ms: 500, press_feedback: true, feedback_color: '#ffffff',
    midi: { port: '' }, osc: { target: '127.0.0.1:8000' },
    obs: { enabled: true, host: 'localhost', port: 4455, password: '' },
    active_profile: 'default',
    profiles: [
      {
        id: 'default', name: 'Generale', color: '#00c8ff', led_effect: 'solid',
        keys: {
          9: { ...newBindingStatic(), label: 'Muto', icon: '🔇', action: { type: 'media', key: 'mute' } },
          10: { ...newBindingStatic(), label: 'Vol −', icon: '🔉', action: { type: 'media', key: 'volume_down' } },
          11: { ...newBindingStatic(), label: 'Vol +', icon: '🔊', action: { type: 'media', key: 'volume_up' } },
          13: { ...newBindingStatic(), label: 'Play/Pausa', icon: '⏯', action: { type: 'media', key: 'play_pause' } },
          5: { ...newBindingStatic(), label: 'Mic', icon: '🎙', color: '#ff4040', action: { type: 'hotkey', keys: 'cmd+shift+m' }, toggle_led: 1 },
          15: { ...newBindingStatic(), label: 'Blocca', icon: '🔒', action: { type: 'hotkey', keys: 'ctrl+cmd+q' } },
          1: { ...newBindingStatic(), label: 'REC', icon: '⏺', color: '#ff3030', action: { type: 'obs', op: 'record_toggle', scene: '', input: '', source: '' }, toggle_led: 2, led_follow: { type: 'obs_recording' } },
          2: { ...newBindingStatic(), label: 'Gameplay', icon: '🎮', action: { type: 'obs', op: 'scene', scene: 'Gameplay', input: '', source: '' } },
          4: { ...newBindingStatic(), label: 'Kick', icon: '🥁', action: { type: 'midi', kind: 'note', channel: 10, number: 36, value: 110, mode: 'momentary' } },
          17: { ...newBindingStatic(), label: 'Profilo', icon: '⇄', action: { type: 'next_profile' } },
        },
      },
      { id: 'stream', name: 'Streaming', color: '#a040ff', led_effect: 'breathe', keys: {} },
    ],
  };
  switch (cmd) {
    case 'get_state':
      return Promise.resolve({
        config: defaults,
        status: { connected: false, message: 'Anteprima senza backend' },
        ports: [{ name: '/dev/cu.usbmodem1101', label: '/dev/cu.usbmodem1101 — Arduino Uno' }],
        config_path: '~/Library/Application Support/com.arduinodeck.app/config.json',
        obs: {
          enabled: true, connected: true, message: 'Collegato a OBS 31.0.0', recording: true, streaming: false,
          scene: 'Gameplay', scenes: ['Inizio', 'Gameplay', 'Webcam', 'Fine'],
          inputs: ['Mic/Aux', 'Audio desktop', 'Webcam'], muted: { 'Mic/Aux': false, 'Audio desktop': false },
        },
        midi_ports: ['IAC Driver Bus 1'],
        midi_virtual: true,
      });
    case 'check_hotkey':
      return /^[a-z0-9+]+$/i.test(args.keys) ? Promise.resolve() : Promise.reject('tasto sconosciuto');
    case 'list_ports':
      return Promise.resolve([]);
    default:
      return Promise.resolve(null);
  }
}

function newBindingStatic() {
  return {
    label: '', icon: '', color: '',
    action: { type: 'none' }, long_action: { type: 'none' },
    toggle_led: 0, toggle_color: '#ff2020', led_follow: { type: 'toggle' },
  };
}
