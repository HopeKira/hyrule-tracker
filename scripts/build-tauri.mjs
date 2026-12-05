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

// 4. sidecar bundle (koffi stays external; resolved from app resources at runtime)
import * as esbuild from 'esbuild';
fs.mkdirSync(path.join('src-tauri', 'binaries'), { recursive: true });
await esbuild.build({
  entryPoints: ['src/sidecar/main.ts'],
  bundle: true,
  platform: 'node',
  format: 'cjs',
  target: 'node22',
  external: ['koffi'],
  outfile: 'src-tauri/binaries/sidecar.cjs',
  logLevel: 'info',
});

console.log('Tauri renderer + sidecar built.');
