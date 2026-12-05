// Tauri build: defines window.tracker with the exact same shape as the Electron
// preload bridge, so the entire renderer (7000 lines) stays untouched.
// Rust exposes a single `call` command; events are re-emitted under their names.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { TrackerApi } from '../preload/preload';

type Unlisten = () => void;
function subscribe<T>(event: string, fn: (v: T) => void): Unlisten {
  let alive = true;
  let unlisten: Unlisten = () => {};
  void listen<T>(event, e => { if (alive) fn(e.payload); }).then(fn2 => { unlisten = fn2; if (!alive) fn2(); });
  return () => { alive = false; unlisten(); };
}

const call = <T>(method: string, ...args: unknown[]): Promise<T> =>
  invoke<T>('call', { method, args });

const api: TrackerApi = {
  getState: () => call('state:get'),
  onState: fn => subscribe('state', fn),
  onPlayer: fn => subscribe('player', fn),
  getUpdate: () => call('update:get'),
  onUpdate: fn => subscribe('update', fn),
  updateNow: () => { void call('update:now'); },
  updateLater: () => { void call('update:later'); },
  installUpdate: () => { void call('update:install'); },
  getPrefs: () => call('prefs:get'),
  setLanguage: locale => call('locale:set', locale),
  onLanguage: fn => subscribe('locale', fn),
  setPrefs: p => call('prefs:set', p),
  pinSlot: name => call('slot:pin', name),
  selectProfile: id => call('profile:select', id),
  toggleManual: id => call('manual:toggle', id),
  setEasterEggFound: (id, found) => call('easter-eggs:set', id, found),
  setDevPanel: on => call('dev:set', on),
  setChangeLog: on => call('log:set', on),
  openLogFolder: () => call('log:open'),
  takeSnapshot: label => call('snapshot:take', label),
  openSnapshotFolder: () => call('snapshot:open-folder'),
  browseFolder: () => call('folder:browse'),
  findSaveFolders: () => call('folder:find'),
  selectSaveFolder: dir => call('folder:select', dir),
  scanFolders: () => call('folder:scan'),
  setLan: on => call('lan:set', on),
  checkLan: () => call('lan:check'),
  openNetworkSettings: () => call('lan:network-settings'),
  refreshProgress: () => call('progress:refresh'),
  browseTotkFolder: () => call('totk:browse'),
  refreshTotk: () => call('totk:refresh'),
  pinTotkSlot: name => call('totk:pin', name),
  markTotkExtra: (id, done) => call('totk:mark', id, done),
  browseBotwFolder: () => call('botw:browse'),
  refreshBotw: () => call('botw:refresh'),
  pinBotwSlot: name => call('botw:pin', name),
  markBotwExtra: (id, done) => call('botw:mark', id, done),
  answerIdentify: (reqId, itemIds) => call('identify:answer', reqId, itemIds),
  skipIdentify: reqId => call('identify:skip', reqId),
  forgetIdentification: itemId => call('identify:forget', itemId),
  exportLearned: () => call('identify:export'),
  toggleOverlay: () => call('overlay:toggle'),
  toggleOverlayLock: () => call('overlay:lock'),
  setOverlay: p => call('overlay:set', p),
  setHotkeys: hk => call('hotkeys:set', hk),
};

(window as unknown as { tracker: TrackerApi }).tracker = api;
