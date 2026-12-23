// Starts the window: theme, sidebar, pages, and the backend's events.

import { call, on } from './api.js';
import { startDaemon } from './actions.js';
import { icon } from './icons.js';
import * as activity from './pages/activity.js';
import * as gallery from './pages/gallery.js';
import * as home from './pages/home.js';
import * as settings from './pages/settings.js';
import {
  emit, loadCaptures, loadSettings, recordingElapsed, refreshStatus, setStatus, state, subscribe,
} from './store.js';
import { button, closeMenu, fill, formatDuration, h, showError, toast } from './ui.js';

const PAGES = { home, gallery, activity, settings };
const ORDER = ['home', 'gallery', 'activity', 'settings'];

const main = document.getElementById('main');

// ---------- Theme ----------

/** `dark` or `light` from the desktop; anything else follows the webview. */
function applyTheme(theme) {
  const root = document.documentElement;
  if (theme === 'dark' || theme === 'light') root.dataset.theme = theme;
  else delete root.dataset.theme;
}

// ---------- Sidebar ----------

// Built once: only the title is a live region, so the recording timer in
// the caption isn't read out every second.
const daemonDot = h('span', { class: 'dot' });
const daemonTitle = h('span', { class: 'strong', 'aria-live': 'polite' });
const daemonCaption = h('div', { class: 'caption muted' });
const daemonStart = button({ kind: 'secondary', small: true, icon: 'power', label: 'Start daemon', onClick: startDaemon });
fill(document.getElementById('daemon'),
  h('div', { class: 'row' }, daemonDot, daemonTitle), daemonCaption, daemonStart);

function daemonState() {
  const s = state.status;
  if (!s.running) return 'stopped';
  if (s.private_mode) return 'private';
  if (s.recordings.length) return 'recording';
  return 'running';
}

function daemonCaptionText(kind) {
  const s = state.status;
  if (kind === 'stopped') return 'It starts when you capture.';
  if (kind === 'private') return 'Every capture is blocked.';
  if (kind === 'recording') {
    const target = s.active.find((a) => a.kind === 'recording')?.target ?? 'a display';
    return `${formatDuration(recordingElapsed())} · ${target}`;
  }
  const names = state.displays.map((d) => d.name).join(', ');
  return [s.version ? `Version ${s.version}` : null, names || null].filter(Boolean).join(' · ');
}

const DAEMON = {
  stopped: ['', 'Daemon stopped'],
  private: ['private', 'Private mode on'],
  recording: ['rec', 'Recording'],
  running: ['success', 'Daemon running'],
};

function renderDaemon() {
  const kind = daemonState();
  const [dot, title] = DAEMON[kind];
  daemonDot.className = `dot ${dot}`;
  if (daemonTitle.textContent !== title) daemonTitle.textContent = title;
  daemonCaption.textContent = daemonCaptionText(kind);
  daemonStart.hidden = kind !== 'stopped';
}

// ---------- Pages ----------

let current = null;

function parseHash() {
  const [name, ...rest] = location.hash.replace(/^#/, '').split('/');
  return { name: PAGES[name] ? name : 'home', params: rest };
}

function route() {
  const { name, params } = parseHash();
  if (current?.name === name) {
    current.route?.(params);
    return;
  }
  closeMenu(false);
  current?.unmount?.();
  const root = h('div', { class: 'page', dataset: { page: name } });
  main.replaceChildren(root);
  main.scrollTop = 0;
  const mounted = PAGES[name].mount(root, params);
  current = { name, ...(typeof mounted === 'function' ? { unmount: mounted } : mounted) };
  for (const a of document.querySelectorAll('.nav a')) {
    if (a.getAttribute('href') === `#${name}`) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  }
  document.title = `${root.querySelector('h1')?.textContent ?? 'Pinakin'} · Pinakin`;
  if (started) root.querySelector('h1')?.focus({ preventScroll: true });
}

let started = false;

document.addEventListener('keydown', (e) => {
  // Ctrl+1 to Ctrl+4 switch pages.
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && /^[1-4]$/.test(e.key)) {
    e.preventDefault();
    location.hash = `#${ORDER[Number(e.key) - 1]}`;
  }
});

// ---------- Start ----------

async function start() {
  for (const el of document.querySelectorAll('[data-icon]')) el.prepend(icon(el.dataset.icon));

  applyTheme(await call('theme').catch(() => null));
  on('theme', applyTheme);
  on('status', setStatus);
  on('captures-changed', () => loadCaptures());
  on('activity-changed', () => {
    emit('activity-changed');
    // A capture's source comes from the log, which may land after the file.
    loadCaptures();
  });
  on('toast', (error) => showError(error, 'The tray action failed'));
  on('announce', ({ title, detail }) => { toast(title, { detail }); loadCaptures(); });

  subscribe('status', renderDaemon);
  subscribe('displays', renderDaemon);
  subscribe('tick', renderDaemon);
  // The recording dot blinks with the second's tick (see .dot.rec).
  let dim = false;
  subscribe('tick', () => {
    dim = !dim;
    for (const dot of document.querySelectorAll('.dot.rec')) dot.classList.toggle('dim', dim);
  });

  const [, loaded] = await Promise.allSettled([refreshStatus(), loadSettings()]);
  if (loaded.status === 'rejected') showError(loaded.reason, 'Couldn’t read the settings');
  renderDaemon();

  window.addEventListener('hashchange', route);
  route();
  started = true;
  loadCaptures();
}

start().catch((e) => showError(e, 'Pinakin couldn’t start'));
