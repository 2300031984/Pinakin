// Home: what is happening now, the three capture actions, private mode,
// and the newest captures.

import { call } from '../api.js';
import { icon } from '../icons.js';
import { setPrivate, startDaemon, stopRecording, startRecording, takeScreenshot } from '../actions.js';
import { recall, recordingElapsed, remember, state, subscribe } from '../store.js';
import { tile, tileGrid } from '../tiles.js';
import {
  busy, button, field, fill, formatDuration, h, iconBox, kbd, keepFocus, pageHead, sectionHead, select, showError,
} from '../ui.js';

/** ` for claude-code` when an agent asked; nothing when you did. */
const forWhom = (client) => (client?.kind === 'agent' ? ` for ${client.name}` : '');

function displayOptions(first) {
  return [
    { value: '', label: first },
    ...state.displays.map((d) => ({ value: d.name, label: `${d.name} · ${d.logical.width}×${d.logical.height}` })),
  ];
}

/** The remembered display, if it still exists. */
function chosenDisplay(key) {
  const name = recall(key, '');
  return state.displays.some((d) => d.name === name) ? name : '';
}

export function mount(root) {
  const stops = [];

  // ---------- Header, with private mode ----------

  const privateToggle = h('button', {
    class: 'private-toggle', type: 'button', role: 'switch', 'aria-checked': 'false',
    onClick: async () => {
      privateToggle.disabled = true;
      try {
        await setPrivate(!state.status.private_mode);
      } catch {
        // Reported by setPrivate.
      } finally {
        privateToggle.disabled = false;
      }
    },
  }, icon('eyeoff'), h('span', { text: 'Private mode' }), h('span', { class: 'track', 'aria-hidden': 'true' }));

  root.append(pageHead('Home', 'Capture your screen, and see what agents capture.', privateToggle));

  // ---------- What is happening now ----------

  const bannerHost = h('div', { hidden: true });
  root.append(bannerHost);
  let bannerKey = null;
  const live = { timer: null, title: null, caption: null };

  function bannerState() {
    const s = state.status;
    const rec = s.recordings[0];
    if (!s.running) return { key: 'stopped' };
    if (s.private_mode) return { key: 'private' };
    if (rec) return { key: `rec:${rec.id}`, rec, act: s.active.find((a) => a.kind === 'recording') };
    const shot = s.active.find((a) => a.kind === 'screenshot');
    if (shot) return { key: 'shot', act: shot };
    return { key: 'idle' };
  }

  function recordingText(b) {
    return `Recording ${b.act ? b.act.target : 'a display'}${forWhom(b.act?.client)}`;
  }

  function recordingCaption(b) {
    const startedAt = new Date(Date.now() - recordingElapsed() * 1000)
      .toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false });
    const s = state.settings;
    const folder = s && String(b.rec.path).startsWith(s.video_dir_path) ? s.video_dir : String(b.rec.path).replace(/\/[^/]*$/, '');
    return `Started ${startedAt} · ${b.rec.fps} fps · saving to ${folder}`;
  }

  function renderBanner() {
    const b = bannerState();
    if (b.key === bannerKey) {
      if (live.timer) live.timer.textContent = formatDuration(recordingElapsed());
      if (b.rec && live.title) live.title.textContent = recordingText(b);
      if (b.act && b.key === 'shot' && live.title) live.title.textContent = `Taking a screenshot of ${b.act.target}${forWhom(b.act.client)}`;
      return;
    }
    bannerKey = b.key;
    live.timer = null;
    live.title = h('div', { class: 'strong' });
    live.caption = h('div', { class: 'caption' });
    let tone = '';
    let dot = '';
    let action = null;
    if (b.key === 'stopped') {
      live.title.textContent = 'The Pinakin daemon isn’t running';
      live.caption.textContent = 'It starts by itself when you or an agent capture.';
      tone = 'warning';
      dot = 'warning';
      action = button({ kind: 'secondary', icon: 'power', label: 'Start daemon', dataset: { key: 'banner-action' }, onClick: (e) => busy(e.currentTarget, startDaemon) });
    } else if (b.key === 'private') {
      live.title.textContent = 'Private mode is on';
      live.caption.textContent = 'Keybinds, the CLI and agents can’t capture until you turn it off.';
      tone = 'private';
      dot = 'private';
      action = button({ kind: 'secondary', label: 'Turn off', dataset: { key: 'banner-action' }, onClick: (e) => busy(e.currentTarget, () => setPrivate(false).catch(() => {})) });
    } else if (b.rec) {
      live.title.textContent = recordingText(b);
      live.caption.textContent = recordingCaption(b);
      live.timer = h('span', { class: 'timer', 'aria-hidden': 'true', text: formatDuration(recordingElapsed()) });
      tone = 'rec';
      dot = 'rec';
      action = button({ kind: 'secondary', icon: 'stop', label: 'Stop', dataset: { key: 'banner-action' }, onClick: (e) => busy(e.currentTarget, () => stopRecording(b.rec.id), 'Saving…') });
    } else if (b.key === 'shot') {
      live.title.textContent = `Taking a screenshot of ${b.act.target}${forWhom(b.act.client)}`;
      live.caption.textContent = 'Answer the dialog if one is open.';
      dot = 'success';
    }
    bannerHost.hidden = b.key === 'idle';
    keepFocus(bannerHost, () => fill(bannerHost, b.key === 'idle' ? null : h('div', { class: `banner ${tone}`, role: 'status' },
      h('span', { class: `dot big ${dot}` }),
      h('div', { class: 'stack' }, live.title, live.caption),
      live.timer, action)));
  }

  // ---------- Capture ----------

  const shotKeys = h('span', { style: 'display: contents' });
  const recKeys = h('span', { style: 'display: contents' });
  const shotCaption = h('p', { class: 'caption' });
  const recCaption = h('p', { class: 'caption' });
  const shotSelectHost = h('span', { class: 'select-host', style: 'display: contents' });
  const recSelectHost = h('span', { style: 'display: contents' });

  const shotButton = button({
    kind: 'primary', icon: 'camera', label: 'Capture',
    onClick: (e) => busy(e.currentTarget, () => takeScreenshot({ display: chosenDisplay('shotDisplay') || null }), 'Capturing…'),
  });

  const region = recall('region', { x: 0, y: 0, width: 1280, height: 720 });
  const coord = (name, label) => field({
    type: 'number', value: region[name], label, min: name === 'width' || name === 'height' ? '1' : null, step: '1',
    inputmode: 'numeric',
    onCommit: (v) => { region[name] = Number(v); remember('region', region); },
  });
  const coords = [coord('x', 'X'), coord('y', 'Y'), coord('width', 'Width'), coord('height', 'Height')];
  const regionButton = button({
    kind: 'secondary', icon: 'region', label: 'Capture region',
    onClick: (e) => {
      const r = {};
      for (const [i, name] of ['x', 'y', 'width', 'height'].entries()) r[name] = Number(coords[i].value);
      const bad = Object.entries(r).find(([k, v]) => !Number.isInteger(v) || ((k === 'width' || k === 'height') && v < 1));
      if (bad) {
        showError({ message: `${bad[0]} must be a whole number${bad[0] === 'width' || bad[0] === 'height' ? ' above 0' : ''}.` }, 'Check the region');
        coords[['x', 'y', 'width', 'height'].indexOf(bad[0])].focus();
        return undefined;
      }
      Object.assign(region, r);
      remember('region', region);
      return busy(e.currentTarget, () => takeScreenshot({ region: r }), 'Capturing…');
    },
  });

  const recButtonHost = h('span', { style: 'display: contents' });

  function card(iconName, tone, title, caption, keys, ...rest) {
    return h('section', { class: 'action', 'aria-label': title },
      h('div', { class: 'top' }, iconBox(iconName, tone), keys),
      h('div', { class: 'stack' }, h('h2', { text: title }), caption),
      ...rest);
  }

  const actions = h('div', { class: 'actions' },
    card('camera', '', 'Screenshot', shotCaption, shotKeys,
      h('div', { class: 'controls' }, shotSelectHost, shotButton)),
    card('region', '', 'Region', h('p', { class: 'caption', text: 'x, y, width and height, in logical pixels.' }), null,
      h('div', { class: 'coords' }, coords), regionButton),
    card('record', 'rec', 'Record', recCaption, recKeys,
      h('div', { class: 'controls' }, recSelectHost, recButtonHost)));

  root.append(h('section', { class: 'section' }, sectionHead('Capture'), actions));

  // The key chip shows what the compositor really binds. On niri, which
  // Pinakin can read, an unbound action links to the setup instead.
  let binds = null;
  function keysFor(host, id) {
    const b = binds?.binds.find((x) => x.id === id);
    if (!binds?.niri) {
      const keys = state.settings?.hotkeys?.[id];
      fill(host, keys ? kbd(keys) : null);
    } else if (b?.bound) {
      fill(host, h('kbd', { text: b.bound.replace(/^Mod\+/, 'Super+'), title: 'Bound in your niri config' }));
    } else {
      fill(host, h('a', { class: 'kbd-link', href: '#settings/shortcuts', text: 'Add shortcut', title: 'Set up a key for this in niri' }));
    }
  }
  async function loadBinds() {
    try {
      binds = await call('shortcuts');
    } catch {
      binds = null;
    }
    keysFor(shotKeys, 'screenshot');
    keysFor(recKeys, 'record');
  }

  function renderSettings() {
    const s = state.settings;
    loadBinds();
    shotCaption.textContent = `Saves one display, or all of them, as ${(s?.screenshot_format ?? 'png').toUpperCase()}.`;
    recCaption.textContent = `MP4 at ${s?.fps ?? 30} fps. Stops when you press it again.`;
  }

  function renderDisplays() {
    keepFocus(actions, () => {
      fill(shotSelectHost, select({
        key: 'shot-display', label: 'Display to capture', value: chosenDisplay('shotDisplay'),
        options: displayOptions('All displays'), onChange: (v) => remember('shotDisplay', v),
      }));
      fill(recSelectHost, select({
        key: 'rec-display', label: 'Display to record', value: chosenDisplay('recDisplay'),
        options: displayOptions('Choose in the dialog'), onChange: (v) => remember('recDisplay', v),
      }));
    });
  }

  let recShown = null;
  function renderRecordButton() {
    const rec = state.status.recordings[0];
    const id = rec?.id ?? '';
    if (recShown === id) return;
    recShown = id;
    keepFocus(actions, () => fill(recButtonHost, rec
      ? button({ kind: 'danger', icon: 'stop', label: 'Stop', dataset: { key: 'rec-button' }, onClick: (e) => busy(e.currentTarget, () => stopRecording(rec.id), 'Saving…') })
      : button({ kind: 'secondary', icon: 'record', label: 'Start', dataset: { key: 'rec-button' }, onClick: (e) => busy(e.currentTarget, () => startRecording({ display: chosenDisplay('recDisplay') || null }), 'Starting…') })));
  }

  function renderPrivate() {
    const on = state.status.private_mode;
    privateToggle.setAttribute('aria-checked', String(on));
    actions.classList.toggle('disabled', on);
    actions.inert = on;
  }

  // ---------- Recent captures ----------

  const recent = tileGrid('Recent captures');
  const recentEmpty = h('div', { class: 'empty', hidden: true },
    icon('gallery'), h('h2', { text: 'No captures yet' }),
    h('p', { text: 'Take a screenshot above, or use your keybind. Agents’ captures show up here too.' }));
  root.append(h('section', { class: 'section' },
    sectionHead('Recent captures', null, button({ kind: 'ghost', icon: 'gallery', label: 'Open gallery', onClick: () => { location.hash = '#gallery'; } })),
    recent, recentEmpty));

  let shownColumns = 0;
  function renderRecent() {
    const columns = getComputedStyle(recent).gridTemplateColumns.split(' ').filter(Boolean).length || 3;
    shownColumns = columns;
    const items = state.captures.slice(0, columns);
    recentEmpty.hidden = !state.capturesLoaded || items.length > 0;
    recent.hidden = items.length === 0;
    keepFocus(recent, () => fill(recent, items.map(tile)));
    recent.roving();
  }
  const resize = new ResizeObserver(() => {
    const columns = getComputedStyle(recent).gridTemplateColumns.split(' ').filter(Boolean).length;
    if (columns && columns !== shownColumns) renderRecent();
  });
  resize.observe(root);

  // ---------- Wiring ----------

  const onStatus = () => { renderBanner(); renderRecordButton(); renderPrivate(); };
  stops.push(subscribe('status', onStatus), subscribe('tick', renderBanner), subscribe('settings', renderSettings),
    subscribe('displays', renderDisplays), subscribe('captures', renderRecent));
  onStatus();
  renderSettings();
  renderDisplays();
  renderRecent();

  return () => {
    resize.disconnect();
    for (const stop of stops) stop();
  };
}
