// Exports the *expanded* checklist + mapping (after applyDescriptions + extendChecklist)
// to data/checklist.rust.json and data/save-mapping.rust.json, plus the static
// marker-to-row links used by the companion map. The pure-Rust tracker reads these
// directly instead of porting extendChecklist / linkAtlas / joinMarkerFlags.
// Run from the project root: node scripts/export-core-data.mjs
import { build } from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const entry = `
import fs from 'node:fs';
import { applyDescriptions } from '${root}/src/core/tracker.ts';
import { extendChecklist } from '${root}/src/core/companion.ts';
import { joinMarkerFlags, linkAtlas } from '${root}/src/core/atlas.ts';
const read = (f) => JSON.parse(fs.readFileSync('${root}/data/' + f, 'utf8'));
const baseIds = new Set(read('checklist.json').categories.flatMap(c => c.items.map(i => i.id)));
let checklist = read('checklist.json');
checklist = applyDescriptions(checklist, read('descriptions.json'));
const mapping = read('save-mapping.json');
const companion = read('companion.json');
extendChecklist(checklist, mapping, companion);
const atlas = read('atlas.json');
const paired = joinMarkerFlags(atlas.items, mapping.entries);
const atlasLinks = { ...linkAtlas(atlas.items, mapping.entries, id => !baseIds.has(id)), ...paired };
process.stdout.write(JSON.stringify({ checklist, mapping, atlasLinks }));
`;

const tmp = path.join(os.tmpdir(), `hyrule-export-${Date.now()}.mjs`);
fs.writeFileSync(tmp, entry);
const out = path.join(os.tmpdir(), `hyrule-export-bundle-${Date.now()}.cjs`);
await build({ entryPoints: [tmp], bundle: true, platform: 'node', format: 'cjs', outfile: out, logLevel: 'silent' });

const { execFileSync } = await import('node:child_process');
const json = JSON.parse(execFileSync(process.execPath, [out], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));
fs.writeFileSync(path.join(root, 'data/checklist.rust.json'), JSON.stringify(json.checklist));
fs.writeFileSync(path.join(root, 'data/save-mapping.rust.json'), JSON.stringify(json.mapping));
fs.writeFileSync(path.join(root, 'data/atlas-links.rust.json'), JSON.stringify(json.atlasLinks));
fs.unlinkSync(tmp);
fs.unlinkSync(out);
console.log('exported: checklist categories =', json.checklist.categories.length,
  ', mapping entries =', Object.keys(json.mapping.entries).length,
  ', atlas links =', Object.keys(json.atlasLinks).length);
