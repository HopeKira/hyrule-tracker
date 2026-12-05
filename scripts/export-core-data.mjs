// Exports the *expanded* checklist + mapping (after applyDescriptions + extendChecklist)
// to data/checklist.rust.json and data/save-mapping.rust.json. The pure-Rust tracker
// reads these directly, so it never needs to port the 130 lines of extendChecklist
// and its constant tables. Run from the project root: node scripts/export-core-data.mjs
// Outputs are build artifacts (gitignored) and bundled into the Tauri app.
import { build } from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';

const root = process.cwd();
const entry = `
import fs from 'node:fs';
import { applyDescriptions } from '${root}/src/core/tracker.ts';
import { extendChecklist } from '${root}/src/core/companion.ts';
const read = (f) => JSON.parse(fs.readFileSync('data/' + f, 'utf8'));
let checklist = read('checklist.json');
checklist = applyDescriptions(checklist, read('descriptions.json'));
const mapping = read('save-mapping.json');
const companion = read('companion.json');
extendChecklist(checklist, mapping, companion);
process.stdout.write(JSON.stringify({ checklist, mapping }));
`;

const tmp = path.join(os.tmpdir(), `hyrule-export-${Date.now()}.mjs`);
fs.writeFileSync(tmp, entry);
const out = path.join(os.tmpdir(), `hyrule-export-bundle-${Date.now()}.cjs`);
await build({ entryPoints: [tmp], bundle: true, platform: 'node', format: 'cjs', outfile: out, logLevel: 'silent' });

const { execFileSync } = await import('node:child_process');
const json = JSON.parse(execFileSync(process.execPath, [out], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));
fs.writeFileSync('data/checklist.rust.json', JSON.stringify(json.checklist));
fs.writeFileSync('data/save-mapping.rust.json', JSON.stringify(json.mapping));
fs.unlinkSync(tmp);
fs.unlinkSync(out);
console.log('exported: checklist categories =', json.checklist.categories.length,
  ', mapping entries =', Object.keys(json.mapping.entries).length);
