// What the buttons do: captures through the daemon, and file actions on
// saved captures. Each reports its result in a toast.

import { call } from './api.js';
import { confirmDialog, copyText, formatBytes, formatDuration, showError, toast } from './ui.js';
import { loadCaptures, refreshStatus, setStatus, state } from './store.js';

const baseName = (path) => String(path).split('/').pop();

export async function startDaemon() {
  try {
    setStatus(await call('start_daemon'));
    toast('Daemon started');
  } catch (e) {
    showError(e, 'Couldn’t start the daemon');
  }
}

export async function takeScreenshot({ display = null, region = null } = {}) {
  try {
    const shot = await call('screenshot', { display, region });
    toast('Screenshot saved', {
      detail: `${baseName(shot.path)} · ${shot.width}×${shot.height}`,
      actions: [
        { label: 'Open', icon: 'external', run: () => openCapture(shot.path) },
        { label: 'Copy image', icon: 'copy', run: () => copyImage(shot.path) },
      ],
    });
    loadCaptures();
  } catch (e) {
    showError(e, 'No screenshot taken');
  }
}

/** Opens the drag-to-select overlay: `shot` or `record`. Rust announces
 *  the result, since this window is hidden meanwhile (D98). */
export async function selectArea(mode) {
  try {
    await call('select_start', { mode });
  } catch (e) {
    showError(e, mode === 'record' ? 'Couldn’t record an area' : 'Couldn’t select an area');
  }
}

export async function startRecording({ display = null } = {}) {
  // The portal may ask which screen to share. Say so if it takes a moment,
  // since its dialog can open behind other windows.
  let hint = null;
  const timer = setTimeout(() => {
    hint = toast('Choose a screen to share', {
      detail: 'Your desktop’s screen-sharing dialog is open. Pick a screen and press Share to start recording.',
      timeout: 0,
    });
  }, 1200);
  try {
    await call('record_start', { display });
  } catch (e) {
    showError(e, 'The recording didn’t start');
  } finally {
    clearTimeout(timer);
    hint?.remove();
  }
  await refreshStatus();
}

export async function stopRecording(id = null) {
  try {
    const saved = await call('record_stop', { id });
    toast('Recording saved', {
      detail: `${baseName(saved.path)} · ${formatDuration(saved.duration_secs)} · ${formatBytes(saved.size_bytes)}`,
      actions: [
        { label: 'Open', icon: 'external', run: () => openCapture(saved.path) },
        { label: 'Show in folder', icon: 'folder', run: () => showInFolder(saved.path) },
      ],
    });
    loadCaptures();
  } catch (e) {
    showError(e, 'Couldn’t stop the recording');
  }
  await refreshStatus();
}

/** Switches private mode; `on` undefined flips it. */
export async function setPrivate(on) {
  try {
    const result = await call('set_private', { on: on ?? !state.status.private_mode });
    if (result.stopped) {
      toast('Private mode is on', { detail: `The recording was stopped and saved: ${baseName(result.stopped.path)}` });
      loadCaptures();
    }
  } catch (e) {
    showError(e, 'Couldn’t switch private mode');
    throw e;
  } finally {
    await refreshStatus();
  }
}

export async function openCapture(path) {
  try {
    await call('open_capture', { path });
  } catch (e) {
    showError(e, 'Couldn’t open it');
  }
}

export async function showInFolder(path) {
  try {
    await call('show_capture', { path });
  } catch (e) {
    showError(e, 'Couldn’t show the folder');
  }
}

export async function copyImage(path) {
  try {
    await call('copy_image', { path });
    toast('Image copied');
  } catch (e) {
    showError(e, 'Couldn’t copy the image');
  }
}

export const copyPath = (path) => copyText(path, 'Path copied');

export async function openPlace(place) {
  try {
    await call('open_place', { place });
  } catch (e) {
    showError(e, 'Couldn’t open it');
  }
}

/** Asks, then deletes a capture. Resolves `true` when it was deleted. */
export async function deleteCapture(item) {
  const recording = item.kind === 'recording';
  const folder = recording ? state.settings?.video_dir : state.settings?.screenshot_dir;
  const ok = await confirmDialog({
    title: recording ? 'Delete this recording?' : 'Delete this screenshot?',
    body: `${item.name} will be deleted from ${folder ?? 'its folder'}. You can’t undo this.`,
    confirm: 'Delete',
    icon: 'trash',
    danger: true,
  });
  if (!ok) return false;
  try {
    await call('delete_capture', { path: item.path });
    toast(`Deleted ${item.name}`);
    await loadCaptures();
    return true;
  } catch (e) {
    showError(e, 'Couldn’t delete it');
    return false;
  }
}
