// What the window knows, and who wants to hear when it changes.
// Topics: status, settings, displays, captures, activity-changed, tick.

import { call } from './api.js';

export const state = {
  status: { running: false, version: null, private_mode: false, recordings: [], active: [] },
  settings: null,
  displays: [],
  captures: [],
  capturesLoaded: false,
  capturesError: null,
};

const subscribers = new Map();

/** Calls `handler` on each `topic`; returns a function that stops it. */
export function subscribe(topic, handler) {
  if (!subscribers.has(topic)) subscribers.set(topic, new Set());
  subscribers.get(topic).add(handler);
  return () => subscribers.get(topic)?.delete(handler);
}

export function emit(topic, payload) {
  for (const handler of [...(subscribers.get(topic) ?? [])]) {
    try {
      handler(payload);
    } catch (e) {
      console.error(`${topic} handler failed`, e);
    }
  }
}

export function set(key, value) {
  state[key] = value;
  emit(key, value);
}

// ---------- Status ----------

let clock = null;

/** Takes a status from the daemon (or the backend's poll). */
export function setStatus(status) {
  const wasRunning = state.status.running;
  const rec = status.recordings?.[0];
  clock = rec ? { id: rec.id, start: performance.now() - rec.elapsed_secs * 1000 } : null;
  set('status', status);
  if (status.running && !wasRunning) loadDisplays();
}

/** Seconds the current recording has run, counted locally between polls. */
export function recordingElapsed() {
  return clock ? (performance.now() - clock.start) / 1000 : 0;
}

export async function refreshStatus() {
  try {
    setStatus(await call('status'));
  } catch (e) {
    console.warn('status failed', e);
  }
}

// A second's tick while recording, for timers.
setInterval(() => { if (clock) emit('tick'); }, 1000);

// ---------- Settings, displays, captures ----------

export async function loadSettings() {
  set('settings', await call('settings'));
  return state.settings;
}

/** Asks the daemon for its displays, if it runs: this never starts it. */
export async function loadDisplays() {
  if (!state.status.running) return;
  try {
    set('displays', await call('displays'));
  } catch (e) {
    console.warn('displays failed', e);
  }
}

let loading = null;
let again = false;

/** Reloads the captures; calls made while one runs are merged into one more. */
export async function loadCaptures() {
  if (loading) {
    again = true;
    return loading;
  }
  loading = (async () => {
    do {
      again = false;
      try {
        state.captures = await call('captures');
        state.capturesError = null;
      } catch (e) {
        state.capturesError = e;
      }
      state.capturesLoaded = true;
      emit('captures', state.captures);
    } while (again);
  })();
  try {
    await loading;
  } finally {
    loading = null;
  }
}

// ---------- Small preferences, kept in the webview ----------

export function remember(key, value) {
  try {
    localStorage.setItem(`pinakin.${key}`, JSON.stringify(value));
  } catch {
    // Storage full or off: the choice just isn't kept.
  }
}

export function recall(key, fallback) {
  try {
    const v = localStorage.getItem(`pinakin.${key}`);
    return v === null ? fallback : JSON.parse(v);
  } catch {
    return fallback;
  }
}
