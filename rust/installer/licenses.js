// The licences of everything inside the program, as they ask for. `node installer/licenses.js <output file> [target]`
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

const root = path.join(__dirname, '..');
const target = process.argv[3] ?? 'x86_64-pc-windows-gnu';
const tree = execFileSync('cargo', ['tree', '--edges', 'normal', '--target', target, '--prefix', 'none', '--format', '{p}'], { cwd: root, encoding: 'utf8' });
const used = new Set(tree.split(/\r?\n/).map((l) => l.replace(/ \(.*$/, '').trim()).filter(Boolean));
const { packages } = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--filter-platform', target], { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 }));

const texts = new Map(); // text -> who uses it
const add = (text, who) => texts.set(text, [...(texts.get(text) ?? []), who]);
const missing = [];
for (const p of packages) {
  const name = `${p.name} v${p.version}`;
  if (!used.has(name) || p.name === 'lyrics-marquee') continue;
  const folder = path.dirname(p.manifest_path);
  const files = fs.readdirSync(folder).filter((f) => /^(licen[cs]e|copying|notice|unlicense)/i.test(f) && fs.statSync(path.join(folder, f)).isFile());
  if (!files.length) missing.push(`${name} (${p.license})`);
  for (const f of files) add(fs.readFileSync(path.join(folder, f), 'utf8').replace(/\r\n/g, '\n').trim(), `${name} (${p.license})${/MPL/.test(p.license) ? `, source code: ${p.repository}` : ''}`); // the MPL asks to say where
}
const opencc = path.join(root, 'assets', 'opencc', 'licenses');
for (const f of ['LICENSE', 'THIRD_PARTY_LICENSES.md', 'Apache-2.0.txt']) {
  add(fs.readFileSync(path.join(opencc, f), 'utf8').replace(/\r\n/g, '\n').trim(), 'OpenCC dictionaries, from opencc-js');
}

const line = '='.repeat(100);
const list = missing.length ? `Without a licence file of their own, under the licence they name:\n${missing.join('\n')}\n\n` : '';
const out = [`LyricsMarquee contains the following software.\n\n${list}`, ...[...texts].map(([text, who]) => `${line}\n${[...new Set(who)].join('\n')}\n${line}\n\n${text}\n\n`)].join('');
fs.writeFileSync(process.argv[2], target.includes('windows') ? out.replace(/\n/g, '\r\n') : out);
console.log(`${used.size - 1} packages, ${texts.size} different texts, without a file: ${missing.join(', ') || 'none'}`);
