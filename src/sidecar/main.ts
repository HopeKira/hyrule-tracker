// Node sidecar for the Tauri build. Owns all the tracker logic (Controller) with no
// Electron dependency, and speaks line-delimited JSON-RPC over stdio to the Rust host.
//   request:  {"id": 7, "method": "state:get", "args": [...]}
//   response: {"id": 7, "result": ...}  |  {"id": 7, "error": "..."}
//   event:    {"event": "state" | "player" | "locale" | "log", "data": ...}
import path from 'node:path';
import fs from 'node:fs';
import readline from 'node:readline';
import { Controller } from '../main/controller.js';
import { SettingsStore } from '../main/settings.js';
import { trackerRpc } from '../main/tracker-rpc.js';
import { isLocale, isString, isStringArray, parseOverlayPatch, sanitizeUiPrefs, type MainLocale } from '../main/validate.js';
import { logError as writeErrorLog } from '../main/errorlog.js';
import type { AppState, PlayerState, UpdateState } from '../shared/types.js';

const appDir = process.env.OOT_APP_DIR!;
const userData = process.env.OOT_USER_DATA!;
const snapshots = process.env.OOT_SNAPSHOTS!;
const version = process.env.OOT_VERSION ?? '2.0.8';
const settingsFile = path.join(userData, 'settings.json');
const logDir = path.join(userData, 'logs');

const logError = (where: string, e: unknown) => writeErrorLog(userData, where, e);
const send = (obj: unknown) => { try { process.stdout.write(JSON.stringify(obj) + '\n'); } catch { /* huge/cyclic state */ } };
const event = (name: string, data: unknown) => send({ event: name, data });

process.on('uncaughtException', e => { logError('sidecar:uncaught', e); });
process.on('unhandledRejection', e => { logError('sidecar:unhandled', e); });

// ---------------- startup ----------------
const settings = new SettingsStore(settingsFile);
let controller: Controller;
try {
  controller = new Controller({ appDir, userData, snapshots, version }, settings);
} catch (e) {
  logError('sidecar:startup', e);
  event('fatal', { message: (e as Error)?.message ?? String(e) });
  process.exit(1);
}

// Auto-update is host work (and disabled on macOS anyway); sidecar reports idle.
let updateState: UpdateState = { status: 'idle' };

controller.onState((s: AppState) => event('state', s));
controller.onPlayer((p: PlayerState | undefined) => event('player', p ?? null));

// LAN server (pure Node, no Electron): reuse the existing implementation.
import { findPublicNetworks, lanUrls, startLanServer, type LanServer } from '../main/lan.js';
let lanServer: LanServer | null = null;
let lanBusy: Promise<void> = Promise.resolve();
const lanPort = () => {
  const p = settings.data.lan.port;
  return Number.isInteger(p) && p >= 1024 && p <= 65535 ? p : 5184;
};

async function applyLan(): Promise<AppState['lan']> {
  lanBusy = lanBusy.then(async () => {
    const want = settings.data.lan.enabled;
    const port = lanPort();
    if (lanServer && (!want || lanServer.port !== port)) { await lanServer.close(); lanServer = null; }
    let error = false;
    if (want && !lanServer) {
      try { lanServer = await startLanServer({ root: path.join(appDir, 'dist'), port, rpc: trackerRpc(controller) }); }
      catch (e) { error = true; logError('sidecar:lan', e); }
    }
    const publicNetworks = lanServer ? await findPublicNetworks() : [];
    controller.patch({ lan: { enabled: want, port, urls: lanServer ? lanUrls(lanServer.port) : [], error, publicNetworks } });
  });
  await lanBusy;
  return controller.state.lan;
}

const rpc = trackerRpc(controller);

// ---------------- command dispatch ----------------
// These mirror ipcMain.handle in main.ts. Commands that need native windows/dialogs
// (folder:browse, totk:browse, botw:browse, overlay:*, hotkeys:*, update:*, lan:network-settings,
// log:open, snapshot:open-folder) are handled by the Rust host and never sent here.
type Handler = (args: unknown[]) => unknown;
const handlers: Record<string, Handler> = {
  'state:get': () => controller.state,
  'update:get': () => updateState,
  'prefs:get': () => settings.data.ui,
  'locale:set': ([locale]) => {
    if (!isLocale(locale)) return;
    if (settings.data.locale !== locale) settings.update(s => (s.locale = locale));
    event('locale', locale);
  },
  'prefs:set': ([ui]) => {
    const next = sanitizeUiPrefs(ui, settings.data.ui);
    if (next) settings.update(s => (s.ui = next));
    return settings.data.ui;
  },
  'slot:pin': ([name]) => (name === null || isString(name, 100)) ? controller.pinSlot(name) : undefined,
  'profile:select': ([id]) => (id === null || isString(id, 64)) ? controller.selectProfile(id) : undefined,
  'manual:toggle': ([id]) => isString(id) ? controller.toggleManual(id) : undefined,
  'easter-eggs:set': ([id, found]) => controller.setEasterEggFound(id, found),
  'dev:set': ([on]) => controller.setDevPanel(on === true),
  'log:set': ([on]) => controller.setChangeLog(on === true),
  'snapshot:take': ([label]) => controller.takeSnapshot(isString(label, 200) ? label : ''),
  'identify:answer': ([reqId, itemIds]) => isString(reqId) && isStringArray(itemIds) ? controller.answerIdentify(reqId, itemIds) : undefined,
  'identify:skip': ([reqId]) => isString(reqId) ? controller.skipIdentify(reqId) : undefined,
  'identify:forget': ([itemId]) => isString(itemId) ? controller.forgetIdentification(itemId) : undefined,
  'identify:export': () => process.env.OOT_DEV === '1' ? controller.exportLearned() : 'Only available when running from source',
  'folder:find': () => controller.findSaveFolders(),
  'folder:select': ([dir]) => isString(dir, 4096) && controller.selectSaveFolder(dir),
  'folder:scan': () => controller.scanFolders(),
  'progress:refresh': () => controller.refreshNow(),
  'totk:refresh': () => controller.totk.refresh(true),
  'totk:pin': ([name]) => controller.totk.pin(name),
  'totk:mark': ([id, done]) => controller.totk.mark(id, done),
  'botw:refresh': () => controller.botw.refresh(true),
  'botw:pin': ([name]) => controller.botw.pin(name),
  'botw:mark': ([id, done]) => controller.botw.mark(id, done),
  // folder pick needs a native dialog: the host picks a dir then calls this.
  'folder:picked': ([dir]) => isString(dir, 4096) ? controller.pickFolder(dir) : controller.state,
  'totk:attach': ([dir]) => isString(dir, 4096) ? controller.totk.attach(dir) : null,
  'botw:attach': ([dir]) => isString(dir, 4096) ? controller.botw.attach(dir) : null,
  // overlay/window state is pushed from the host; patch it into controller state.
  'overlay:patch': ([patch]) => {
    const p = parseOverlayPatch(patch);
    if (p.opacity === undefined && !p.mode) return;
    settings.update(s => {
      if (p.opacity !== undefined) s.overlay.opacity = p.opacity;
      if (p.mode) s.overlay.mode = p.mode;
    });
  },
  'hotkeys:patch': ([hk]) => {
    const parsed = hk as { toggleOverlay?: string; lockOverlay?: string };
    if (parsed && typeof parsed === 'object') settings.update(s => (s.hotkeys = { toggleOverlay: parsed.toggleOverlay ?? s.hotkeys.toggleOverlay, lockOverlay: parsed.lockOverlay ?? s.hotkeys.lockOverlay }));
  },
  'paths:logDir': () => controller.logDir(),
  'paths:snapshots': () => controller.paths.snapshots,
  'lan:set': ([on]) => { settings.update(s => (s.lan.enabled = on === true)); return applyLan(); },
  'lan:check': () => applyLan(),
  // host tells sidecar the final overlay/hotkey state to publish into AppState
  'overlay:publish': ([o]) => controller.patch({ overlay: o as AppState['overlay'] }),
  'hotkeys:publish': ([h]) => controller.patch({ hotkeys: h as AppState['hotkeys'] }),
};

async function dispatch(id: unknown, method: unknown, args: unknown) {
  try {
    const fn = typeof method === 'string' ? handlers[method] : undefined;
    if (!fn) throw new Error(`unknown method: ${String(method)}`);
    const list = Array.isArray(args) ? args : [];
    const result = await fn(list);
    send({ id, result: result === undefined ? null : result });
  } catch (e) {
    logError(`sidecar:cmd:${String(method)}`, e);
    send({ id, error: (e as Error)?.message ?? String(e) });
  }
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on('line', line => {
  let msg: { id?: unknown; method?: unknown; args?: unknown };
  try { msg = JSON.parse(line); } catch { return; }
  void dispatch(msg.id, msg.method, msg.args);
});

void (async () => {
  await controller.start();
  void applyLan();
  event('ready', { version, userData });
})();
