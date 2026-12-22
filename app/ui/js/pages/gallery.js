// Gallery: every capture in the output folders, newest first, with
// thumbnails, filters by kind and by source, and the file actions.

import { icon } from '../icons.js';
import { errorText } from '../api.js';
import { openPlace } from '../actions.js';
import { loadCaptures, state, subscribe } from '../store.js';
import { tile, tileGrid } from '../tiles.js';
import { button, chipDivider, chipGroup, fill, h, keepFocus, openMenu, pageHead } from '../ui.js';

/** The newest captures the backend lists (the daemon's list limit). */
const LIST_LIMIT = 200;

// Kept while the window is open, so coming back shows the same view.
const filters = { kind: 'all', source: 'everyone' };

function matches(item) {
  if (filters.kind !== 'all' && item.kind !== filters.kind) return false;
  if (filters.source === 'you') return item.source && !item.source.agent;
  if (filters.source === 'agents') return Boolean(item.source?.agent);
  return true;
}

function plural(n, one, many) {
  return `${n} ${n === 1 ? one : many}`;
}

export function mount(root) {
  const caption = h('p', { class: 'lead' });

  const folderButton = button({
    kind: 'secondary', icon: 'folder', label: 'Open folder',
    onClick: (e) => {
      const s = state.settings;
      if (!s || s.screenshot_dir_path === s.video_dir_path) return openPlace('screenshots');
      return openMenu([
        { label: `Screenshots: ${s.screenshot_dir}`, icon: 'gallery', run: () => openPlace('screenshots') },
        { label: `Recordings: ${s.video_dir}`, icon: 'record', run: () => openPlace('recordings') },
      ], { anchor: e.currentTarget, label: 'Open a folder' });
    },
    'aria-haspopup': 'menu',
  });

  const head = pageHead('Gallery', null, folderButton);
  head.querySelector('.stack').append(caption);
  root.append(head);

  const chipsHost = h('div', { class: 'chips' });
  function renderChips() {
    fill(chipsHost,
      chipGroup({
        label: 'Kind', value: filters.kind,
        options: [{ value: 'all', label: 'All' }, { value: 'screenshot', label: 'Screenshots' }, { value: 'recording', label: 'Recordings' }],
        onChange: (v) => { filters.kind = v; render(); },
      }),
      chipDivider(),
      chipGroup({
        label: 'Source', value: filters.source,
        options: [{ value: 'everyone', label: 'Everyone' }, { value: 'you', label: 'You' }, { value: 'agents', label: 'Agents' }],
        onChange: (v) => { filters.source = v; render(); },
      }));
  }
  renderChips();
  root.append(chipsHost);

  const grid = tileGrid('Captures');
  const empty = h('div', { class: 'empty', hidden: true });
  const note = h('p', { class: 'caption muted', hidden: true });
  root.append(grid, empty, note);

  // Tiles are kept between renders, so thumbnails don't flash.
  let tiles = new Map();
  const keyOf = (item) => `${item.path}|${item.modified}|${item.size_bytes}|${item.source?.name ?? ''}`;

  function render() {
    const all = state.captures;
    const shots = all.filter((c) => c.kind === 'screenshot').length;
    caption.textContent = state.capturesLoaded
      ? `${plural(shots, 'screenshot', 'screenshots')} and ${plural(all.length - shots, 'recording', 'recordings')}`
      : 'Loading…';

    if (state.capturesError) {
      grid.hidden = true;
      note.hidden = true;
      empty.hidden = false;
      fill(empty, icon('alert'), h('h2', { text: 'Couldn’t read the capture folders' }),
        h('p', { class: 'selectable', text: errorText(state.capturesError) }),
        button({ kind: 'secondary', label: 'Try again', onClick: () => loadCaptures() }));
      return;
    }

    const items = all.filter(matches);
    const next = new Map();
    for (const item of items) {
      const key = keyOf(item);
      next.set(key, tiles.get(key) ?? tile(item));
    }
    tiles = next;
    keepFocus(grid, () => fill(grid, [...next.values()]));
    grid.roving();
    grid.hidden = items.length === 0;

    empty.hidden = !state.capturesLoaded || items.length > 0;
    if (!empty.hidden) {
      fill(empty, icon('gallery'), ...(all.length === 0
        ? [h('h2', { text: 'No captures yet' }),
          h('p', { text: 'Screenshots and recordings from you and from agents show up here as soon as they’re saved.' })]
        : [h('h2', { text: 'Nothing matches these filters' }),
          button({ kind: 'secondary', label: 'Show everything', onClick: () => { filters.kind = 'all'; filters.source = 'everyone'; renderChips(); render(); } })]));
    }
    note.hidden = all.length < LIST_LIMIT;
    note.textContent = `Showing the newest ${LIST_LIMIT}. Open the folder to see older captures.`;
  }

  const stop = subscribe('captures', render);
  render();
  if (!state.capturesLoaded) loadCaptures();
  return stop;
}
