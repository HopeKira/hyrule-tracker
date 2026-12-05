// Builds the pure-Rust Tauri app's renderer + pre-expanded core data.
//   1. export the expanded checklist + mapping (post applyDescriptions + extendChecklist)
//   2. vite build with the Tauri entry -> dist/tauri.html
//   3. copy dist/tauri.html -> dist/index.html (WKWebView entry)
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const run = (cmd, args, env = {}) => {
  console.log('+', cmd, args.join(' '));
  execFileSync(cmd, args, { stdio: 'inherit', env: { ...process.env, ...env } });
};

// 1. Expanded core data for the Rust tracker (offline snapshot of the Node logic).
run(process.execPath, ['scripts/export-core-data.mjs']);

// 2. renderer. Move the old dist aside instead of deleting it (sandbox blocks bulk deletes).
if (fs.existsSync('dist')) {
  const stamp = Date.now();
  fs.renameSync('dist', `dist.before-tauri-${stamp}`);
  console.log('moved old dist ->', `dist.before-tauri-${stamp}`);
}
fs.mkdirSync('dist', { recursive: true });
run(process.execPath, ['node_modules/vite/bin/vite.js', 'build', '--config', 'vite.config.tauri.ts']);

// 3. tauri.html -> index.html
const tauriHtml = path.join('dist', 'tauri.html');
const indexHtml = path.join('dist', 'index.html');
if (!fs.existsSync(tauriHtml)) throw new Error('dist/tauri.html was not produced');
fs.copyFileSync(tauriHtml, indexHtml);

console.log('Tauri renderer + Rust core data built.');
