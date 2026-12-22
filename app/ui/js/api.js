// The window's only door to Rust: Tauri commands and events.

const tauri = window.__TAURI__;

/** Runs a command. Rejects with `{ code, message }`. */
export function call(command, args = {}) {
  return tauri.core.invoke(command, args);
}

/** Calls `handler(payload)` for each `event`. */
export function on(event, handler) {
  return tauri.event.listen(event, (e) => handler(e.payload));
}

/** A URL the webview can load a cached thumbnail from. */
export function fileSrc(path) {
  return tauri.core.convertFileSrc(path);
}

/** Plain words for the errors people meet most; the rest keep their own. */
const FRIENDLY = {
  portal_cancelled: 'You closed the screen-sharing dialog, so nothing was captured.',
  portal_denied: 'Screen sharing was refused. Try again and choose Share.',
  portal_timeout: 'Nobody answered the screen-sharing dialog in time. Try again.',
  portal_unavailable: 'The screen-sharing service (xdg-desktop-portal) isn’t answering. Is a portal backend installed for your desktop?',
  private_mode: 'Private mode is on. Turn it off to capture.',
  already_recording: 'A recording is already running. Stop it first.',
  not_recording: 'That recording has already stopped.',
  encoder_unavailable: 'No H.264 encoder is installed. Install gstreamer1-plugins-ugly (x264) or a VA-API driver.',
};

function sentence(text) {
  const t = String(text).trim();
  if (!t) return t;
  return t[0].toUpperCase() + t.slice(1) + (/[.!?]$/.test(t) ? '' : '.');
}

/** An error's message, for people. */
export function errorText(error) {
  if (error && typeof error === 'object') {
    if (FRIENDLY[error.code]) return FRIENDLY[error.code];
    if (typeof error.message === 'string') return sentence(error.message);
  }
  return sentence(error);
}

/** An error's stable code, or `''`. */
export function errorCode(error) {
  return (error && typeof error === 'object' && error.code) || '';
}
