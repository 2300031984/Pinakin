// Agent activity: what is capturing now, and the audit log as a table,
// newest first, filtered by client and by result.

import { call, errorText } from '../api.js';
import { openPlace } from '../actions.js';
import { icon } from '../icons.js';
import { recordingElapsed, state, subscribe } from '../store.js';
import {
  badge, button, chipDivider, chipGroup, fill, formatDuration, h, keepFocus, pageHead,
} from '../ui.js';

/** Rows asked for; the backend allows up to 2000. */
const LIMIT = 500;

/** How each refusal or error shows in the Result column. */
const RESULTS = {
  scope_denied: ['danger', 'Scope denied'],
  consent_denied: ['warning', 'Denied by you'],
  approval_timeout: ['warning', 'No answer'],
  approval_unavailable: ['warning', 'Couldn’t ask'],
  agent_not_allowed: ['danger', 'Not allowed'],
  private_mode: ['private', 'Private mode'],
};

const filters = { client: '', result: 'all' };

function resultBadge(row) {
  if (row.ok) return badge('success', 'OK');
  const [tone, label] = RESULTS[row.code] ?? ['danger', (row.code ?? 'error').replaceAll('_', ' ')];
  return badge(tone, label);
}

/** `Today`, `Yesterday`, or `Mon 21 Dec`, for a `2026-12-21` day. */
function dayLabel(day) {
  const [y, m, d] = day.split('-').map(Number);
  if (!y) return 'Unknown day';
  const date = new Date(y, m - 1, d);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const diff = Math.round((today - date) / 86400000);
  if (diff === 0) return 'Today';
  if (diff === 1) return 'Yesterday';
  const opts = { weekday: 'short', day: 'numeric', month: 'short' };
  if (date.getFullYear() !== today.getFullYear()) opts.year = 'numeric';
  return date.toLocaleDateString(undefined, opts);
}

export function mount(root) {
  let rows = [];
  let loaded = false;
  let error = null;

  root.append(pageHead('Agent activity', 'Every capture call from agents, the CLI and this window, read from the audit log.',
    button({ kind: 'secondary', icon: 'external', label: 'Open log file', onClick: () => openPlace('audit') })));

  // ---------- Live ----------

  const liveHost = h('div', { role: 'status' });
  root.append(liveHost);
  let liveKey = null;
  let liveTimer = null;

  function renderLive() {
    const s = state.status;
    const key = !s.running ? 'stopped' : s.private_mode ? 'private' : JSON.stringify(s.active);
    if (key === liveKey) {
      if (liveTimer) liveTimer.textContent = formatDuration(recordingElapsed());
      return;
    }
    liveKey = key;
    liveTimer = null;
    if (!s.running || s.private_mode || !s.active.length) {
      const text = !s.running ? 'The daemon isn’t running, so nothing is capturing.'
        : s.private_mode ? 'Private mode is on: every capture is refused.'
          : 'Nothing is capturing right now.';
      fill(liveHost, h('div', { class: 'banner' },
        h('span', { class: `dot${s.private_mode ? ' private' : ''}` }),
        h('span', { class: 'grow', text })));
      return;
    }
    fill(liveHost, ...s.active.map((a) => {
      const recording = a.kind === 'recording';
      const name = a.client.kind === 'agent' ? a.client.name : 'You';
      const verb = a.client.kind === 'agent' ? 'is' : 'are';
      const timer = recording ? h('span', { class: 'mono muted', 'aria-hidden': 'true', text: formatDuration(recordingElapsed()) }) : null;
      if (timer) liveTimer = timer;
      return h('div', { class: 'banner' },
        badge(recording ? 'danger' : 'accent', recording ? 'Live' : 'Now'),
        h('span', { class: 'strong grow truncate', text: `${name} ${verb} ${recording ? 'recording' : 'taking a screenshot of'} ${a.target}` }),
        h('span', { class: 'mono muted', text: a.client.tool ?? (recording ? 'record_start' : 'screenshot') }),
        timer);
    }));
  }

  // ---------- Filters ----------

  const filtersHost = h('div', { class: 'chips' });
  root.append(filtersHost);
  let clientsShown = '';

  function renderFilters() {
    const clients = [...new Set(rows.map((r) => r.client))].slice(0, 8);
    if (filters.client && !clients.includes(filters.client)) clients.push(filters.client);
    const key = clients.join('\n');
    if (key === clientsShown && filtersHost.childElementCount) return;
    clientsShown = key;
    keepFocus(filtersHost, () => fill(filtersHost,
      chipGroup({
        label: 'Client', value: filters.client,
        options: [{ value: '', label: 'All clients' }, ...clients.map((c) => ({ value: c, label: c }))],
        onChange: (v) => { filters.client = v; renderTable(); },
      }),
      chipDivider(),
      chipGroup({
        label: 'Result', value: filters.result,
        options: [{ value: 'all', label: 'All results' }, { value: 'refused', label: 'Refused or failed' }],
        onChange: (v) => { filters.result = v; renderTable(); },
      })));
  }

  // ---------- Table ----------

  const tableHost = h('div');
  const note = h('p', { class: 'caption muted', hidden: true, text: `Showing the newest ${LIMIT} calls. The log file has them all.` });
  root.append(tableHost, note);

  function renderTable() {
    if (error) {
      fill(tableHost, h('div', { class: 'empty' }, icon('alert'), h('h2', { text: 'Couldn’t read the audit log' }),
        h('p', { class: 'selectable', text: errorText(error) }),
        button({ kind: 'secondary', label: 'Try again', onClick: load })));
      return;
    }
    if (!loaded) return;
    const shown = rows.filter((r) => (!filters.client || r.client === filters.client) && (filters.result === 'all' || !r.ok));
    note.hidden = rows.length < LIMIT;
    if (!shown.length) {
      fill(tableHost, h('div', { class: 'empty' }, icon('activity'),
        h('h2', { text: rows.length ? 'No calls match these filters' : 'No calls yet' }),
        h('p', { text: rows.length ? 'Choose “All clients” and “All results” to see every call.' : 'Captures by agents, the CLI and this window are listed here as they happen.' })));
      return;
    }
    const body = h('tbody');
    let day = null;
    for (const r of shown) {
      if (r.day !== day) {
        day = r.day;
        body.append(h('tr', { class: 'day' }, h('th', { colspan: '5', scope: 'colgroup', text: dayLabel(r.day) })));
      }
      body.append(h('tr', { title: r.detail || null },
        h('td', { class: 'time mono', text: r.clock }),
        h('td', { class: 'client' }, h('span', { class: `row${r.agent ? '' : ' user'}` },
          icon(r.agent ? 'bot' : 'user'), h('span', { class: 'strong truncate', text: r.client }))),
        h('td', { class: 'tool mono truncate', text: r.tool }),
        h('td', { class: 'args truncate selectable', text: r.args }),
        h('td', { class: 'result' }, resultBadge(r), r.detail ? h('span', { class: 'visually-hidden', text: `: ${r.detail}` }) : null)));
    }
    fill(tableHost, h('div', { class: 'card' }, h('table', { class: 'log' },
      h('caption', { class: 'visually-hidden', text: 'Audit log, newest first' }),
      h('thead', {}, h('tr', {},
        h('th', { class: 'time label', scope: 'col', text: 'Time' }),
        h('th', { class: 'client label', scope: 'col', text: 'Client' }),
        h('th', { class: 'tool label', scope: 'col', text: 'Tool' }),
        h('th', { class: 'args label', scope: 'col', text: 'Arguments' }),
        h('th', { class: 'result label', scope: 'col', text: 'Result' }))),
      body)));
  }

  let loading = false;
  let again = false;
  async function load() {
    if (loading) { again = true; return; }
    loading = true;
    try {
      do {
        again = false;
        try {
          rows = await call('activity', { limit: LIMIT });
          error = null;
        } catch (e) {
          error = e;
        }
        loaded = true;
        renderFilters();
        renderTable();
      } while (again);
    } finally {
      loading = false;
    }
  }

  const stops = [subscribe('status', renderLive), subscribe('tick', renderLive), subscribe('activity-changed', load)];
  renderLive();
  load();
  return () => { for (const stop of stops) stop(); };
}
