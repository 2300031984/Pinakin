// Settings: the fields of config.toml (5.5) in four tabs. Each change is
// written at once; the daemon reads the file on every request.

import { call } from '../api.js';
import { openPlace } from '../actions.js';
import { icon } from '../icons.js';
import { set, state, subscribe } from '../store.js';
import {
  badge, busy, button, chipGroup, codeBlock, field, fill, h, iconBox, keepFocus, pageHead, sectionHead, select,
  showError, switchEl, toast,
} from '../ui.js';

const TABS = [
  { id: 'general', label: 'General' },
  { id: 'privacy', label: 'Privacy' },
  { id: 'connect', label: 'Connect agents' },
  { id: 'shortcuts', label: 'Shortcuts' },
];

/** A select's options, plus the current value if it isn't one of them. */
function withCurrent(options, value, label) {
  return options.some((o) => String(o.value) === String(value)) ? options : [...options, { value, label: label(value) }];
}

function setting(title, caption, ...controls) {
  return h('div', { class: 'setting' },
    h('div', { class: 'stack' }, h('h3', { text: title }), caption ? h('p', { class: 'caption', text: caption }) : null),
    h('div', { class: 'controls' }, ...controls));
}

export function mount(root, params) {
  const saved = badge('success', 'Saved');
  saved.classList.add('saved', 'faded');
  saved.setAttribute('role', 'status');
  let fade = null;
  root.append(pageHead('Settings', null, saved));

  /** Writes one setting. Rejects (after saying why) if it was refused. */
  async function save(key, value) {
    try {
      set('settings', await call('set_setting', { key, value }));
      saved.classList.remove('faded');
      clearTimeout(fade);
      fade = setTimeout(() => saved.classList.add('faded'), 2000);
    } catch (e) {
      showError(e, 'Not saved');
      throw e;
    }
  }

  // ---------- Tabs ----------

  const tabs = TABS.map((t) => h('button', {
    class: 'tab', type: 'button', role: 'tab', id: `tab-${t.id}`, text: t.label,
    'aria-controls': 'settings-panel', 'aria-selected': 'false', tabindex: '-1',
    onClick: () => choose(t.id, false),
  }));
  const tablist = h('div', { class: 'tabs', role: 'tablist', 'aria-label': 'Settings' }, tabs);
  tablist.addEventListener('keydown', (e) => {
    const i = tabs.indexOf(document.activeElement);
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (i < 0) return;
    if (step) {
      e.preventDefault();
      choose(TABS[(i + step + TABS.length) % TABS.length].id, true);
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      choose(TABS[e.key === 'Home' ? 0 : TABS.length - 1].id, true);
    }
  });
  const panel = h('div', { class: 'tab-panel', role: 'tabpanel', id: 'settings-panel', tabindex: '-1' });
  root.append(tablist, panel);

  let current = null;
  let panelStops = [];

  function choose(id, focusTab) {
    if (!TABS.some((t) => t.id === id)) id = 'general';
    tabs.forEach((tab, i) => {
      const on = TABS[i].id === id;
      tab.setAttribute('aria-selected', String(on));
      tab.tabIndex = on ? 0 : -1;
      if (on && focusTab) tab.focus();
    });
    panel.setAttribute('aria-labelledby', `tab-${id}`);
    if (location.hash !== `#settings/${id}`) history.replaceState(null, '', `#settings/${id}`);
    if (current === id) return;
    current = id;
    for (const stop of panelStops) stop();
    panelStops = [];
    panel.replaceChildren();
    ({ general, privacy, connect, shortcuts })[id](panel, panelStops);
  }

  // ---------- General ----------

  function general(host, stops) {
    const shotDir = field({ label: 'Screenshot folder', onCommit: (v) => save('screenshot_dir', v) });
    const videoDir = field({ label: 'Recording folder', onCommit: (v) => save('video_dir', v) });
    const formatHost = h('span', { style: 'display: contents' });
    const fpsHost = h('span', { style: 'display: contents' });
    const configPath = h('span');
    const autostartHost = h('span', { style: 'display: contents' });

    host.append(
      sectionHead('Output', 'Used by keybinds, the CLI, this window and agents.'),
      h('div', { class: 'card' },
        setting('Screenshot folder', 'Where screenshots are saved. Type a path; ~ is your home folder.',
          shotDir, button({ kind: 'secondary', icon: 'folder', label: 'Open', onClick: () => openPlace('screenshots') })),
        setting('Recording folder', 'Where recordings are saved.',
          videoDir, button({ kind: 'secondary', icon: 'folder', label: 'Open', onClick: () => openPlace('recordings') })),
        setting('Screenshot format', 'For keybinds, the CLI and this window. Agents choose their own.', formatHost)),
      sectionHead('Recording'),
      h('div', { class: 'card' },
        setting('Frame rate', 'Frames per second for new recordings.', fpsHost)),
      sectionHead('Startup'),
      h('div', { class: 'card' },
        setting('Start in the tray when you log in',
          'Adds Pinakin to your desktop\'s autostart (~/.config/autostart), which niri runs. Hyprland doesn\'t: run pinakin-app --hidden from hl.on("hyprland.start", …) in hyprland.lua instead, or exec-once in hyprland.conf on 0.56 and older.',
          autostartHost)),
      h('p', { class: 'foot' }, icon('check'),
        h('span', {}, 'Changes are saved to ', configPath, ' at once. The daemon reads it on every request. '),
        h('button', { class: 'link', type: 'button', text: 'Open file', onClick: () => openPlace('config') })));

    function render() {
      const s = state.settings;
      if (!s) return;
      if (document.activeElement !== shotDir) shotDir.reset(s.screenshot_dir);
      if (document.activeElement !== videoDir) videoDir.reset(s.video_dir);
      configPath.textContent = s.config_path;
      keepFocus(host, () => {
        fill(formatHost, select({
          key: 'format', label: 'Screenshot format', value: s.screenshot_format,
          options: [{ value: 'png', label: 'PNG' }, { value: 'jpeg', label: 'JPEG' }],
          onChange: (v, sel) => save('screenshot_format', v).catch(() => { sel.value = state.settings.screenshot_format; }),
        }));
        fill(fpsHost, select({
          key: 'fps', label: 'Frame rate', value: s.fps,
          options: withCurrent([15, 24, 30, 60, 120].map((n) => ({ value: n, label: `${n} fps` })), s.fps, (n) => `${n} fps`),
          onChange: (v, sel) => save('fps', Number(v)).catch(() => { sel.value = String(state.settings.fps); }),
        }));
      });
    }
    stops.push(subscribe('settings', render));
    render();

    // Autostart is a file of the desktop's, not a config.toml setting (D92).
    function renderAutostart(on) {
      fill(autostartHost, switchEl({
        checked: on, label: 'Start in the tray when you log in',
        onChange: async (next) => {
          try {
            await call('set_autostart', { on: next });
          } catch (e) {
            showError(e, 'Not saved');
            throw e; // the switch flips back
          }
        },
      }));
    }
    call('autostart').then(renderAutostart, (e) => showError(e, 'Couldn\'t read the autostart setting'));
  }

  // ---------- Privacy ----------

  function privacy(host, stops) {
    const approvalHost = h('span', { style: 'display: contents' });
    const daysHost = h('span', { style: 'display: contents' });
    const startPrivate = h('span', { style: 'display: contents' });
    const fullDisplay = h('span', { style: 'display: contents' });
    const approvedNote = h('p', { class: 'caption' });
    const approvedList = h('div', { class: 'card' });

    host.append(
      h('div', { class: 'card' },
        setting('Start in private mode', 'Blocks every capture when the daemon starts, until you turn it off. To turn it on now, use Home or the tray.', startPrivate),
        setting('Agent approval', 'Ask before an agent sees your screen. “Ask once” remembers your answer for each agent.', approvalHost),
        setting('Let agents capture every display at once', 'When off, agents must name one display or a region.', fullDisplay),
        setting('Keep the audit log for', 'Older entries are removed once a day.', daysHost)),
      sectionHead('Approved agents', 'Agents you allowed under “Ask once”. Revoke one to be asked again next time.'),
      approvedList, approvedNote);

    function render() {
      const s = state.settings;
      if (!s) return;
      keepFocus(host, () => {
        fill(startPrivate, switchEl({ checked: s.private_mode, label: 'Start in private mode', onChange: (on) => save('private_mode', on) }));
        fill(fullDisplay, switchEl({ checked: s.agent_full_display, label: 'Let agents capture every display at once', onChange: (on) => save('agent_full_display', on) }));
        fill(approvalHost, select({
          key: 'approval', label: 'Agent approval', value: s.agent_approval,
          options: [
            { value: 'always', label: 'Ask every time' },
            { value: 'ask-once', label: 'Ask once per agent' },
            { value: 'never', label: 'Never ask' },
          ],
          onChange: (v, sel) => save('agent_approval', v).catch(() => { sel.value = state.settings.agent_approval; }),
        }));
        const dayLabel = (n) => (Number(n) === 0 ? 'Forever' : `${n} ${Number(n) === 1 ? 'day' : 'days'}`);
        fill(daysHost, select({
          key: 'days', label: 'Keep the audit log for', value: s.audit_log_days,
          options: withCurrent([7, 14, 30, 90, 365, 0].map((n) => ({ value: n, label: dayLabel(n) })), s.audit_log_days, dayLabel),
          onChange: (v, sel) => save('audit_log_days', Number(v)).catch(() => { sel.value = String(state.settings.audit_log_days); }),
        }));
      });
      approvedNote.textContent = s.agent_approval === 'ask-once' ? ''
        : `These are used only when Agent approval is “Ask once per agent”. Now: ${s.agent_approval === 'always' ? 'Ask every time' : 'Never ask'}.`;
      approvedNote.hidden = !approvedNote.textContent;
    }

    function renderApprovals(list) {
      keepFocus(approvedList, () => fill(approvedList, list.length
        ? list.map((a) => h('div', { class: 'list-row' },
          icon('bot'),
          h('div', { class: 'stack grow' }, h('h3', { text: a.client }), h('p', { class: 'caption muted', text: `Allowed ${a.since}` })),
          button({
            kind: 'ghost', label: 'Revoke', dataset: { key: `revoke:${a.client}` }, 'aria-label': `Revoke ${a.client}`,
            onClick: (e) => busy(e.currentTarget, async () => {
              try {
                renderApprovals(await call('revoke', { client: a.client }));
                toast(`${a.client} will be asked again`);
              } catch (err) {
                showError(err, 'Couldn’t revoke it');
              }
            }),
          })))
        : h('div', { class: 'list-row empty-row', text: 'No agents approved yet.' })));
    }

    stops.push(subscribe('settings', render));
    render();
    call('approvals').then(renderApprovals, (e) => showError(e, 'Couldn’t read the approvals'));
  }

  // ---------- Connect agents ----------

  function connect(host) {
    const list = h('div', { class: 'section' });
    const recheck = button({ kind: 'ghost', small: true, icon: 'refresh', label: 'Check again', onClick: (e) => busy(e.currentTarget, load) });
    host.append(
      h('div', { class: 'row' },
        h('p', { class: 'lead grow', text: 'Agents get eight tools over MCP: screenshots, recordings and frames from them. Connect an agent once; it starts the Pinakin daemon when it needs it.' }),
        recheck),
      list);

    const claudeStatus = h('span', { style: 'display: contents' });
    const codexStatus = h('span', { style: 'display: contents' });
    const claudeCode = codeBlock('…');
    const codexCode = codeBlock('…');
    const genericCode = codeBlock('…');
    const claudeCaption = h('p', { class: 'caption' });
    const codexCaption = h('p', { class: 'caption' });

    function agentCard(name, iconName, caption, status, code) {
      return h('section', { class: 'card agent', 'aria-label': name },
        h('div', { class: 'top' }, iconBox(iconName, '', true),
          h('div', { class: 'stack grow' }, h('h2', { text: name }), caption), status),
        code);
    }
    list.append(
      agentCard('Claude Code', 'bot', claudeCaption, claudeStatus, claudeCode),
      agentCard('Codex', 'bot', codexCaption, codexStatus, codexCode),
      agentCard('Any MCP client', 'plug',
        h('p', { class: 'caption', text: 'Paste this into the client’s MCP settings. Pinakin talks MCP over stdio.' }), null, genericCode));

    function status(id, label, agent) {
      if (!agent) return [badge('', 'Checking…')];
      const connected = agent.connected;
      const out = [];
      if (connected === true) out.push(badge('success', 'Connected'));
      else if (id === 'claude' && !agent.installed) out.push(badge('', 'Not installed'));
      else if (connected === false) out.push(badge('', 'Not connected'));
      else out.push(badge('warning', 'Unknown'));
      const canRun = id !== 'claude' || agent.installed;
      out.push(connected
        ? button({ kind: 'secondary', label: 'Remove', dataset: { key: `${id}-action` }, 'aria-label': `Remove Pinakin from ${label}`, disabled: !canRun, onClick: (e) => busy(e.currentTarget, () => change(id, label, false), 'Removing…') })
        : button({ kind: 'primary', icon: 'plug', label: 'Connect', dataset: { key: `${id}-action` }, 'aria-label': `Connect ${label}`, disabled: !canRun, onClick: (e) => busy(e.currentTarget, () => change(id, label, true), 'Connecting…') }));
      return out;
    }

    function render(agents) {
      keepFocus(host, () => {
        fill(claudeStatus, ...status('claude', 'Claude Code', agents?.claude));
        fill(codexStatus, ...status('codex', 'Codex', agents?.codex));
      });
      if (!agents) return;
      claudeCaption.textContent = agents.claude.installed
        ? 'Connect runs this command, which adds Pinakin to your user MCP servers.'
        : 'The claude command isn’t on your PATH. Install Claude Code, then run this:';
      codexCaption.textContent = `Connect adds this entry to ${agents.codex.target}.${agents.codex.installed ? '' : ' Codex isn’t on your PATH yet; it reads the entry once installed.'}`;
      claudeCode.setText(agents.claude.snippet);
      codexCode.setText(agents.codex.snippet);
      genericCode.setText(agents.generic);
    }

    async function change(id, label, on) {
      try {
        render(await call('connect_agent', { agent: id, connect: on }));
        toast(on ? `${label} is connected` : `Pinakin was removed from ${label}`,
          { detail: on ? 'Restart the agent, or start a new session, to load the tools.' : null });
      } catch (e) {
        showError(e, on ? `Couldn’t connect ${label}` : `Couldn’t remove Pinakin from ${label}`);
      }
    }

    async function load() {
      render(null);
      try {
        render(await call('agents'));
      } catch (e) {
        showError(e, 'Couldn’t check the agents');
      }
    }
    load();
  }

  // ---------- Shortcuts ----------

  const NAMES = { niri: 'niri', hyprland: 'Hyprland', hyprland_conf: 'Hyprland 0.56 or older', cosmic: 'COSMIC', gnome: 'GNOME' };
  const NOTES = {
    niri: 'Or save it as pinakin.kdl beside config.kdl, and add include "pinakin.kdl" to config.kdl. niri reloads its config when you save it.',
    hyprland: 'Hyprland reloads its config when you save it.',
    hyprland_conf: 'Hyprland reloads its config when you save it.',
    cosmic: 'COSMIC keeps shortcuts in its settings, so add them there.',
    gnome: 'GNOME keeps shortcuts in its settings. Check for existing shortcut conflicts before adding them.',
  };

  function shortcuts(host) {
    let data = null;
    let chosen = null;
    const detected = h('h3');
    const chipsHost = h('div', { style: 'flex: none' });
    const tbody = h('tbody');
    const target = h('h3', { class: 'grow' });
    const note = h('p', { class: 'caption muted' });
    const snippet = codeBlock('…');
    const setupHost = h('div', { hidden: true });
    const statusHead = h('th', { class: 'status-col label', scope: 'col', text: 'Status' });

    host.append(
      h('div', { class: 'row', style: 'gap: 12px' }, iconBox('monitor', '', true),
        h('div', { class: 'stack grow' }, detected,
          h('p', { class: 'caption', text: 'Wayland apps can’t grab global keys, so binds live in your compositor’s config. Pinakin never edits that file.' })),
        chipsHost),
      setupHost,
      h('div', { class: 'card' }, h('table', { class: 'binds' },
        h('caption', { class: 'visually-hidden', text: 'Keybinds' }),
        h('thead', {}, h('tr', {},
          h('th', { class: 'action-col label', scope: 'col', text: 'Action' }),
          h('th', { class: 'keys-col label', scope: 'col', text: 'Keys' }),
          statusHead,
          h('th', { class: 'label', scope: 'col', text: 'Command' }))),
        tbody)),
      h('div', { class: 'section', style: 'gap: 8px' }, h('div', { class: 'row' }, target, note), snippet),
      h('p', { class: 'foot note' }, icon('keyboard'), h('span', { text: 'Keys are kept in config.toml as a reference. Change them here, then update your compositor’s config.' })));

    async function load() {
      try {
        data = await call('shortcuts');
        render();
      } catch (e) {
        showError(e, 'Couldn’t read the shortcuts');
      }
    }

    function status(b) {
      if (!data.niri) return null;
      if (b.bound) return badge('success', b.bound === b.keys ? 'Set up' : `Set up as ${b.bound}`);
      if (b.conflict) return h('span', { class: 'badge warning', title: `Your niri config already uses ${b.keys} for: ${b.conflict}`, text: `Clashes: ${b.conflict}` });
      return badge('neutral', 'Not set up');
    }

    function renderSetup() {
      const n = data.niri;
      setupHost.hidden = !n;
      if (!n) return;
      const allBound = data.binds.every((b) => b.bound);
      const clashes = data.binds.filter((b) => !b.bound && b.conflict);
      const step = (done, title, body, ...right) => h('div', { class: 'setting' },
        h('span', { class: `step-dot${done ? ' done' : ''}`, 'aria-hidden': 'true' }, done ? icon('check') : null),
        h('div', { class: 'stack grow' }, h('div', { class: 'strong', text: title }), h('p', { class: 'caption', text: body })),
        h('div', { class: 'controls' }, ...right));
      keepFocus(setupHost, () => fill(setupHost, h('div', { class: 'card' },
        h('div', { class: 'setting' }, h('div', { class: 'stack grow' },
          h('h3', { text: allBound ? 'Your shortcuts are set up' : 'Set up your shortcuts in two steps' }),
          h('p', { class: 'caption', text: allBound
            ? 'niri runs Pinakin when you press these keys. Change a key below, then save the file again.'
            : 'Pinakin writes its binds to their own file. You add one line to niri’s config, once.' })),
          button({ kind: 'ghost', small: true, icon: 'refresh', label: 'Check again', dataset: { key: 'recheck' }, onClick: (e) => busy(e.currentTarget, load) })),
        clashes.length ? h('div', { class: 'setting' }, h('p', { class: 'caption warn-text', text:
          `${clashes.map((b) => b.keys).join(', ')} ${clashes.length === 1 ? 'is' : 'are'} already used in your niri config. Pinakin’s file is read last, so its bind would replace yours. Pick other keys below to keep both.` })) : null,
        step(n.saved, n.saved ? `Saved ${n.file}` : `Save ${n.file}`, 'Holds the binds shown below.',
          button({ kind: n.saved ? 'secondary' : 'primary', icon: 'download', label: n.saved ? 'Save again' : 'Save file', dataset: { key: 'save-binds' },
            onClick: (e) => busy(e.currentTarget, async () => {
              try {
                const where = await call('save_niri_binds');
                toast('Shortcuts saved', { detail: n.included ? `${where}. niri has reloaded them.` : `${where}. Now add the include line.` });
              } catch (err) {
                showError(err, 'Couldn’t save the shortcuts');
              }
              await load();
            }, 'Saving…') })),
        step(n.included, n.included ? 'niri’s config includes it' : 'Add this line to the end of niri’s config.kdl',
          n.included ? 'Nothing more to do.' : 'niri reloads its config as soon as you save it.',
          n.included ? null : codeBlock(n.include_line)))));
    }

    function renderChoice() {
      const s = data.snippets.find((x) => x.compositor === chosen) ?? data.snippets[0];
      if (s.compositor === 'cosmic' || s.compositor === 'gnome') target.textContent = `Add these in ${s.target}`;
      else if (s.compositor === 'niri' && data.niri) target.textContent = 'This is what Save file writes';
      else target.textContent = `Paste into ${s.target}`;
      note.textContent = s.compositor === 'niri' && data.niri ? '' : (NOTES[s.compositor] ?? '');
      snippet.setText(s.text);
    }

    function render() {
      detected.textContent = data.detected ? `${NAMES[data.detected]} detected` : 'No supported compositor detected';
      chosen ??= data.detected ?? 'niri';
      statusHead.hidden = !data.niri;
      renderSetup();
      keepFocus(host, () => {
        fill(chipsHost, chipGroup({
          label: 'Compositor', value: chosen,
          options: data.snippets.map((s) => ({ value: s.compositor, label: NAMES[s.compositor] ?? s.compositor })),
          onChange: (v) => { chosen = v; renderChoice(); },
        }));
        fill(tbody, data.binds.map((b) => h('tr', {},
          h('td', { class: 'strong', text: b.label }),
          h('td', {}, field({
            value: b.keys, label: `Keys for ${b.label}`, mono: true, dataset: { key: `keys:${b.id}` },
            onCommit: async (v) => {
              await save(`hotkeys.${b.id}`, v);
              await load();
            },
          })),
          data.niri ? h('td', {}, status(b)) : null,
          h('td', { class: 'command mono selectable', text: b.command }))));
      });
      renderChoice();
    }

    load();
  }

  // ---------- Start ----------

  if (!state.settings) {
    panel.append(h('p', { class: 'caption', text: 'Loading…' }));
    const stop = subscribe('settings', () => { stop(); current = null; choose(params[0] ?? 'general', false); });
  } else {
    choose(params[0] ?? 'general', false);
  }

  return {
    unmount: () => { clearTimeout(fade); for (const stop of panelStops) stop(); },
    route: (p) => choose(p[0] ?? 'general', false),
  };
}
