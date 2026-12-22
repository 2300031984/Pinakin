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

/** An error's message, for people. */
export function errorText(error) {
  if (error && typeof error === 'object' && typeof error.message === 'string') return error.message;
  return String(error);
}

/** An error's stable code, or `''`. */
export function errorCode(error) {
  return (error && typeof error === 'object' && error.code) || '';
}
