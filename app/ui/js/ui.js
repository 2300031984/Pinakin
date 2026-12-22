// Small DOM helpers and the shared controls from the mock: buttons, badges,
// switches, chips, selects, code blocks, toasts, menus and dialogs.
// Text from data always goes in as text nodes, never as markup.

import { call, errorText } from './api.js';
import { icon } from './icons.js';

/**
 * Makes an element. `props` keys: `class`, `text`, `on<Event>` handlers,
 * `dataset`, `style`, and attributes (`false`/`null` leave them out).
 */
export function h(tag, props = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props ?? {})) {
    if (value === undefined || value === null || value === false) continue;
    if (key === 'class') el.className = value;
    else if (key === 'text') el.textContent = value;
    else if (key === 'dataset') Object.assign(el.dataset, value);
    else if (key === 'style') el.style.cssText = value;
    else if (key.startsWith('on') && typeof value === 'function') el.addEventListener(key.slice(2).toLowerCase(), value);
    else if (key in el && typeof value !== 'string') el[key] = value;
    else el.setAttribute(key, value === true ? '' : String(value));
  }
  append(el, children);
  return el;
}

function append(el, children) {
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
}

/** A page's title row. The title takes the focus when the page opens. */
export function pageHead(title, caption, ...right) {
  return h('header', { class: 'page-head' },
    h('div', { class: 'stack' },
      h('h1', { text: title, tabindex: '-1' }),
      caption ? h('p', { class: 'lead', text: caption }) : null),
    ...right);
}

/** A section's heading, with an optional caption and controls. */
export function sectionHead(title, caption, ...right) {
  return h('div', { class: 'section-head' },
    h('div', { class: 'stack' }, h('h2', { text: title }), caption ? h('p', { class: 'caption', text: caption }) : null),
    ...right);
}

/** An icon in a tinted square. */
export function iconBox(name, tone = '', big = false) {
  return h('span', { class: `icon-box${big ? ' big' : ''}${tone ? ` ${tone}` : ''}`, 'aria-hidden': 'true' }, icon(name));
}

/** Replaces `el`'s children. */
export function fill(el, ...children) {
  el.replaceChildren();
  append(el, children);
  return el;
}

/** A button: `kind` is primary, secondary, ghost, danger or solid-danger. */
export function button({ kind = 'secondary', label, icon: name, onClick, title, small, disabled, iconOnly, type = 'button', ...rest } = {}) {
  const b = h('button', {
    class: `btn btn-${kind}${small ? ' small' : ''}${iconOnly ? ' icon-only' : ''}`,
    type, title: title ?? (iconOnly ? label : null), disabled,
    'aria-label': iconOnly ? label : null,
    onClick, ...rest,
  });
  if (name) b.append(icon(name));
  if (!iconOnly && label) b.append(h('span', { text: label }));
  return b;
}

/** Runs `action` with `btn` disabled and busy, so a click can't repeat it. */
export async function busy(btn, action, busyLabel) {
  if (btn.disabled) return undefined;
  const span = btn.querySelector('span');
  const before = span?.textContent;
  const glyph = btn.querySelector('svg.icon');
  const spinner = icon('spinner');
  btn.disabled = true;
  btn.setAttribute('aria-busy', 'true');
  if (glyph) glyph.replaceWith(spinner);
  if (span && busyLabel) span.textContent = busyLabel;
  try {
    return await action();
  } finally {
    btn.disabled = false;
    btn.removeAttribute('aria-busy');
    if (glyph) spinner.replaceWith(glyph);
    if (span && busyLabel) span.textContent = before;
  }
}

/** A pill: `tone` is neutral, accent, success, danger, private or warning. */
export function badge(tone, label) {
  return h('span', { class: `badge ${tone ?? ''}`, text: label });
}

/** A switch. `onChange(checked)` may return a promise; the switch waits. */
export function switchEl({ checked, label, onChange, disabled }) {
  const sw = h('button', {
    class: 'switch', type: 'button', role: 'switch',
    'aria-checked': String(Boolean(checked)), 'aria-label': label, disabled,
  });
  sw.addEventListener('click', async () => {
    const next = sw.getAttribute('aria-checked') !== 'true';
    sw.setAttribute('aria-checked', String(next));
    sw.disabled = true;
    try {
      await onChange?.(next);
    } catch {
      sw.setAttribute('aria-checked', String(!next));
    } finally {
      sw.disabled = false;
    }
  });
  return sw;
}

/**
 * One-of-several chips. `options` are `{ value, label }`; arrow keys move
 * the choice, like a radio group.
 */
export function chipGroup({ label, options, value, onChange }) {
  const group = h('div', { class: 'chips', role: 'radiogroup', 'aria-label': label });
  const chips = options.map((o) => h('button', {
    class: 'chip', type: 'button', role: 'radio', text: o.label,
    'aria-checked': String(o.value === value), tabindex: o.value === value ? '0' : '-1',
    dataset: { key: `chip:${label}:${o.value}` },
    onClick: () => choose(o.value, false),
  }));
  function choose(v, focus) {
    chips.forEach((c, i) => {
      const on = options[i].value === v;
      c.setAttribute('aria-checked', String(on));
      c.tabIndex = on ? 0 : -1;
      if (on && focus) c.focus();
    });
    onChange(v);
  }
  group.addEventListener('keydown', (e) => {
    const i = chips.indexOf(document.activeElement);
    if (i < 0) return;
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    choose(options[(i + step + options.length) % options.length].value, true);
  });
  group.append(...chips);
  if (!chips.some((c) => c.tabIndex === 0) && chips[0]) chips[0].tabIndex = 0;
  return group;
}

/** A divider between chip groups. */
export const chipDivider = () => h('span', { class: 'divider', 'aria-hidden': 'true' });

export const kbd = (keys) => h('kbd', { text: keys, title: 'Set in your compositor; see Settings › Shortcuts' });

let openListbox = null;

/**
 * A dropdown drawn by the app, not the toolkit, so it matches the theme.
 * `options` are `{ value, label }`. The button keeps a `value` property, and
 * `onChange(value, button)` runs when the choice changes.
 */
export function select({ value, options, onChange, label, disabled, id, key }) {
  const opts = options.map((o) => ({ value: String(o.value), label: o.label }));
  let current = String(value);
  const text = h('span', { class: 'select-text' });
  const btn = h('button', {
    class: 'select-button', type: 'button', id, disabled,
    'aria-haspopup': 'listbox', 'aria-expanded': 'false', 'aria-label': label,
    dataset: key ? { key } : null,
  }, text, icon('chevron'));
  const show = () => {
    const o = opts.find((x) => x.value === current);
    text.textContent = o ? o.label : current;
    btn.title = `${label}: ${text.textContent}`;
  };
  Object.defineProperty(btn, 'value', {
    get: () => current,
    set: (v) => { current = String(v); show(); },
  });
  show();

  function choose(v) {
    close(true);
    if (v === current) return;
    current = v;
    show();
    onChange?.(current, btn);
  }

  function close(focus) {
    if (openListbox?.btn !== btn) return;
    const { list, cleanup } = openListbox;
    openListbox = null;
    cleanup();
    list.remove();
    btn.setAttribute('aria-expanded', 'false');
    if (focus) btn.focus();
  }

  function open() {
    if (openListbox) openListbox.close(false);
    closeMenu(false);
    const listId = `lb-${Math.random().toString(36).slice(2)}`;
    const list = h('div', { class: 'listbox', role: 'listbox', id: listId, 'aria-label': label, tabindex: '-1' });
    const items = opts.map((o) => h('div', {
      class: 'option', role: 'option', id: `${listId}-${o.value}`, 'aria-selected': String(o.value === current),
      onClick: () => choose(o.value),
      onPointermove: () => setActive(items.indexOf(item(o.value))),
    }, icon('check'), h('span', { text: o.label })));
    const item = (v) => items[opts.findIndex((o) => o.value === v)];
    let active = Math.max(0, opts.findIndex((o) => o.value === current));
    function setActive(i) {
      if (i < 0) return;
      items[active]?.classList.remove('active');
      active = i;
      items[active].classList.add('active');
      items[active].scrollIntoView({ block: 'nearest' });
      list.setAttribute('aria-activedescendant', items[active].id);
    }
    list.append(...items);
    document.body.append(list);
    const r = btn.getBoundingClientRect();
    list.style.minWidth = `${r.width}px`;
    const below = window.innerHeight - r.bottom - 8;
    const height = Math.min(list.scrollHeight, 280);
    const up = below < height && r.top > below;
    list.style.left = `${Math.max(8, Math.min(r.left, window.innerWidth - list.offsetWidth - 8))}px`;
    list.style.top = up ? `${Math.max(8, r.top - height - 4)}px` : `${r.bottom + 4}px`;
    list.style.maxHeight = `${Math.max(120, up ? r.top - 12 : below)}px`;
    btn.setAttribute('aria-expanded', 'true');
    btn.setAttribute('aria-controls', listId);
    setActive(active);
    list.focus();

    let typed = '';
    let typedAt = 0;
    const onKey = (e) => {
      const n = items.length;
      if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); close(true); }
      else if (e.key === 'ArrowDown') { e.preventDefault(); setActive(Math.min(n - 1, active + 1)); }
      else if (e.key === 'ArrowUp') { e.preventDefault(); setActive(Math.max(0, active - 1)); }
      else if (e.key === 'Home') { e.preventDefault(); setActive(0); }
      else if (e.key === 'End') { e.preventDefault(); setActive(n - 1); }
      else if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); choose(opts[active].value); }
      else if (e.key.length === 1) {
        typed = Date.now() - typedAt > 700 ? e.key : typed + e.key;
        typedAt = Date.now();
        const i = opts.findIndex((o) => o.label.toLowerCase().startsWith(typed.toLowerCase()));
        setActive(i);
      }
    };
    const onDown = (e) => { if (!list.contains(e.target) && !btn.contains(e.target)) close(false); };
    const onAway = () => close(false);
    list.addEventListener('keydown', onKey);
    document.addEventListener('pointerdown', onDown, true);
    window.addEventListener('blur', onAway);
    window.addEventListener('resize', onAway);
    const main = document.getElementById('main');
    main?.addEventListener('scroll', onAway, { passive: true });
    openListbox = {
      btn, list, close,
      cleanup() {
        document.removeEventListener('pointerdown', onDown, true);
        window.removeEventListener('blur', onAway);
        window.removeEventListener('resize', onAway);
        main?.removeEventListener('scroll', onAway);
      },
    };
  }

  btn.addEventListener('click', () => (openListbox?.btn === btn ? close(true) : open()));
  btn.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (openListbox?.btn !== btn) open();
    }
  });
  return h('span', { class: 'select' }, btn);
}

/** A text field that reports on Enter or blur, if the value changed. */
export function field({ value = '', label, onCommit, mono, type = 'text', ...rest }) {
  const input = h('input', {
    class: `field${mono ? ' mono' : ''}`, type, value: String(value), 'aria-label': label,
    spellcheck: 'false', autocomplete: 'off', ...rest,
  });
  let committed = String(value);
  input.addEventListener('change', async () => {
    if (input.value === committed) return;
    try {
      await onCommit?.(input.value, input);
      committed = input.value;
      input.removeAttribute('aria-invalid');
    } catch {
      input.setAttribute('aria-invalid', 'true');
    }
  });
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && input.value !== committed) {
      e.stopPropagation();
      input.value = committed;
      input.removeAttribute('aria-invalid');
    }
  });
  input.reset = (v) => { committed = String(v); input.value = committed; input.removeAttribute('aria-invalid'); };
  return input;
}

/** Copies `text`, and says so. */
export async function copyText(text, what = 'Copied') {
  try {
    await call('copy_text', { text });
    toast(what);
  } catch (e) {
    showError(e, 'Couldn’t copy');
  }
}

/** Monospace text with a Copy button. */
export function codeBlock(text, label = 'Copy') {
  const pre = h('pre', { text });
  const b = button({ kind: 'ghost', small: true, icon: 'copy', label, onClick: () => copyText(pre.textContent, 'Copied to the clipboard') });
  const el = h('div', { class: 'code' }, pre, b);
  el.setText = (t) => { pre.textContent = t; };
  return el;
}

// ---------- Toasts ----------

const TOAST_MS = 5000;

/**
 * Shows a short message. `actions` are `{ label, run }` buttons.
 * Errors stay until closed, and are announced at once.
 */
export function toast(title, { detail, error, actions = [], timeout } = {}) {
  const host = document.getElementById('toasts');
  const close = () => el.remove();
  const el = h('div', { class: `toast${error ? ' error' : ''}`, role: error ? 'alert' : 'status' },
    icon(error ? 'alert' : 'check'),
    h('div', { class: 'stack' },
      h('div', { class: 'strong', text: title }),
      detail ? h('div', { class: 'caption selectable', text: detail }) : null,
      actions.length ? h('div', { class: 'toast-actions' }, actions.map((a) => button({
        kind: 'ghost', small: true, label: a.label, icon: a.icon,
        onClick: () => { close(); a.run(); },
      }))) : null),
    button({ kind: 'ghost', small: true, iconOnly: true, icon: 'close', label: 'Dismiss', onClick: close }));
  host.append(el);
  while (host.children.length > 4) host.firstElementChild.remove();
  const ms = timeout ?? (error ? 0 : TOAST_MS);
  if (ms > 0) {
    let timer = setTimeout(close, ms);
    el.addEventListener('mouseenter', () => clearTimeout(timer));
    el.addEventListener('mouseleave', () => { timer = setTimeout(close, ms); });
    el.addEventListener('focusin', () => clearTimeout(timer));
  }
  return el;
}

/** Shows an error from a command. */
export function showError(error, title = 'Something went wrong') {
  toast(title, { detail: errorText(error), error: true });
}

// ---------- Menus ----------

let openMenuState = null;

/** Closes the open menu, if any. */
export function closeMenu(restoreFocus = true) {
  if (!openMenuState) return;
  const { el, returnTo, onClose, cleanup } = openMenuState;
  openMenuState = null;
  cleanup();
  el.remove();
  onClose?.();
  if (restoreFocus && returnTo?.isConnected) returnTo.focus();
}

/**
 * Opens a menu at `{ x, y }`, or under `anchor`. `items` are
 * `{ label, icon, keys, danger, disabled, run }` or `'-'`.
 */
export function openMenu(items, { x, y, anchor, label, onClose } = {}) {
  closeMenu(false);
  openListbox?.close(false);
  const returnTo = document.activeElement;
  const el = h('div', { class: 'menu', role: 'menu', 'aria-label': label });
  for (const item of items) {
    if (item === '-') { el.append(h('div', { role: 'separator' })); continue; }
    el.append(h('button', {
      role: 'menuitem', type: 'button', tabindex: '-1', disabled: item.disabled,
      class: item.danger ? 'danger' : null,
      onClick: () => { closeMenu(true); item.run(); },
    }, icon(item.icon), h('span', { text: item.label }), item.keys ? h('span', { class: 'keys', text: item.keys }) : null));
  }
  document.body.append(el);
  if (anchor) {
    const r = anchor.getBoundingClientRect();
    x = r.right - el.offsetWidth;
    y = r.bottom + 4;
  }
  const maxX = window.innerWidth - el.offsetWidth - 8;
  const maxY = window.innerHeight - el.offsetHeight - 8;
  el.style.left = `${Math.max(8, Math.min(x, maxX))}px`;
  el.style.top = `${Math.max(8, Math.min(y, maxY))}px`;

  const entries = () => [...el.querySelectorAll('[role="menuitem"]:not(:disabled)')];
  const onKey = (e) => {
    const list = entries();
    const i = list.indexOf(document.activeElement);
    if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); closeMenu(true); }
    else if (e.key === 'ArrowDown') { e.preventDefault(); list[(i + 1) % list.length]?.focus(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); list[(i - 1 + list.length) % list.length]?.focus(); }
    else if (e.key === 'Home') { e.preventDefault(); list[0]?.focus(); }
    else if (e.key === 'End') { e.preventDefault(); list.at(-1)?.focus(); }
  };
  const onDown = (e) => { if (!el.contains(e.target)) closeMenu(false); };
  const onBlur = () => closeMenu(false);
  el.addEventListener('keydown', onKey);
  // Capture, so the click that opens another menu closes this one first.
  document.addEventListener('pointerdown', onDown, true);
  window.addEventListener('blur', onBlur);
  window.addEventListener('resize', onBlur);
  const main = document.getElementById('main');
  main.addEventListener('scroll', onBlur, { passive: true });
  openMenuState = {
    el, returnTo, onClose,
    cleanup() {
      document.removeEventListener('pointerdown', onDown, true);
      window.removeEventListener('blur', onBlur);
      window.removeEventListener('resize', onBlur);
      main.removeEventListener('scroll', onBlur);
    },
  };
  entries()[0]?.focus();
}

// ---------- Dialogs ----------

/**
 * Asks a yes/no question in a modal dialog. Resolves `true` when
 * confirmed. The safe answer has the focus.
 */
export function confirmDialog({ title, body, confirm = 'OK', icon: name = 'alert', danger }) {
  return new Promise((resolve) => {
    const titleId = `dlg-${Date.now()}`;
    const cancelBtn = button({ kind: 'secondary', label: 'Cancel', value: 'cancel', onClick: () => dlg.close('cancel') });
    const okBtn = button({
      kind: danger ? 'solid-danger' : 'primary', label: confirm, icon: danger ? 'trash' : null,
      onClick: () => dlg.close('ok'),
    });
    const dlg = h('dialog', { class: 'dialog', 'aria-labelledby': titleId },
      h('div', { class: 'content' },
        h('span', { class: `icon-box big${danger ? ' rec' : ''}` }, icon(name)),
        h('div', { class: 'stack' }, h('h2', { id: titleId, text: title }), h('p', { text: body }))),
      h('div', { class: 'buttons' }, cancelBtn, okBtn));
    dlg.addEventListener('close', () => {
      const ok = dlg.returnValue === 'ok';
      dlg.remove();
      resolve(ok);
    });
    dlg.addEventListener('click', (e) => { if (e.target === dlg) dlg.close('cancel'); });
    document.body.append(dlg);
    dlg.showModal();
    cancelBtn.focus();
  });
}

// ---------- Formatting ----------

/** `2.4 MB`, in the units file managers use. */
export function formatBytes(n) {
  if (!Number.isFinite(n)) return '';
  if (n < 1000) return `${n} B`;
  const units = ['kB', 'MB', 'GB', 'TB'];
  let v = n;
  let i = -1;
  do { v /= 1000; i += 1; } while (v >= 1000 && i < units.length - 1);
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

/** `00:42`, or `1:02:03` past an hour. */
export function formatDuration(secs) {
  const s = Math.max(0, Math.floor(secs));
  const hh = Math.floor(s / 3600);
  const mm = String(Math.floor((s % 3600) / 60)).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  return hh ? `${hh}:${mm}:${ss}` : `${mm}:${ss}`;
}

/** `21 Dec 14:02` for a local RFC 3339 time. */
export function formatWhen(rfc3339) {
  const d = new Date(rfc3339);
  if (Number.isNaN(d.getTime())) return '';
  const day = d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' });
  const time = d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', hour12: false });
  return `${day} ${time}`;
}

/**
 * Runs `render`, then puts the focus back on the element with the same
 * `data-key`, so live updates don't throw keyboard users out.
 */
export function keepFocus(container, render) {
  const active = document.activeElement;
  const key = container.contains(active) ? active?.dataset?.key : null;
  render();
  if (key) {
    const again = [...container.querySelectorAll('[data-key]')].find((el) => el.dataset.key === key);
    again?.focus({ preventScroll: true });
  }
}
