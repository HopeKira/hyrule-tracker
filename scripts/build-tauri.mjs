// Builds the Tauri app's renderer + Node sidecar.
//   1. ensure atlas images exist (same as the Electron build)
//   2. vite build with the Tauri entry -> dist/tauri.html
//   3. rename dist/tauri.html -> dist/index.html (WKWebView entry)
//   4. esbuild the Node sidecar with koffi kept external -> src-tauri/binaries/sidecar.cjs
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const run = (cmd, args, env = {}) => {
  console.log('+', cmd, args.join(' '));
  execFileSync(cmd, args, { stdio: 'inherit', env: { ...process.env, ...env } });
};

// 1. atlas images (skip network; upstream data already vendored)
if (fs.existsSync('scripts/ensure-atlas-images.mjs')) {
  run(process.execPath, ['scripts/ensure-atlas-images.mjs']);
}

// 2. renderer. Move the old dist aside instead of deleting it: the sandbox blocks
//    bulk deletes, and this keeps the previous Electron build recoverable.
if (fs.existsSync('dist')) {
  const stamp = Date.now();
  fs.renameSync('dist', `dist.before-tauri-${stamp}`);
  console.log('moved old dist ->', `dist.before-tauri-${stamp}`);
}
fs.mkdirSync('dist', { recursive: true });
run(process.execPath, ['node_modules/vite/bin/vite.js', 'build', '--config', 'vite.config.tauri.ts']);

// 3. rename tauri.html -> index.html
const tauriHtml = path.join('dist', 'tauri.html');
const indexHtml = path.join('dist', 'index.html');
if (fs.existsSync(tauriHtml)) {
  // Preserve an existing Electron index if present (don't delete, just overwrite target).
  if (fs.existsSync(indexHtml)) fs.copyFileSync(indexHtml, path.join('dist', 'index.electron.html'));
  fs.copyFileSync(tauriHtml, indexHtml);
} else {
  throw new Error('dist/tauri.html was not produced');
}

// 4. sidecar bundle (koffi stays external; only needed for Live memory mode)
import * as esbuild from 'esbuild';
const binDir = path.join('src-tauri', 'binaries');
fs.mkdirSync(binDir, { recursive: true });
const esbuildCommon = { bundle: true, platform: 'node', format: 'cjs', target: 'node22', external: ['koffi'], logLevel: 'info' };
await esbuild.build({
  ...esbuildCommon,
  entryPoints: ['src/sidecar/main.ts'],
  outfile: path.join(binDir, 'sidecar.cjs'),
});
// Live mode spawns a worker thread from this file (lives beside the sidecar at runtime).
await esbuild.build({
  ...esbuildCommon,
  entryPoints: ['src/main/live-worker.ts'],
  outfile: path.join(binDir, 'live-worker.cjs'),
});

// 5. Bundle the Node runtime so Finder-launched apps never depend on PATH.
//    Resolve from: OOT_NODE override -> the node running this script -> common locations.
const nodeCandidates = [
  process.env.OOT_NODE,
  process.execPath, // the node executing this build script (works on this machine)
  '/opt/homebrew/bin/node',
  '/usr/local/bin/node',
  '/usr/bin/node',
].filter(Boolean);
const nodeSrc = nodeCandidates.find(p => { try { return fs.statSync(p).isFile(); } catch { return false; } });
if (!nodeSrc) throw new Error('No Node binary found to bundle into the app');
fs.copyFileSync(nodeSrc, path.join(binDir, 'node'));
fs.chmodSync(path.join(binDir, 'node'), 0o755);
console.log('bundled Node runtime from', nodeSrc);

console.log('Tauri renderer + sidecar built.');
