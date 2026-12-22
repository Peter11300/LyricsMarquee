// Writes rust/assets/opencc/*.gz from the dictionaries of the installed opencc-js, one file per step that
// src/chinese.rs takes. Run from anywhere: node rust/tools/gen_opencc_dicts.js
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const OpenCC = require('../../node_modules/opencc-js');

const { s2twp, s2tw, tw2s } = OpenCC.Locale.configs;
const [stPhrases, stGenerated, stCharacters] = s2twp.conversionChain[0];
const [twPhrases, twVariantsPhrases, twVariants] = s2twp.conversionChain[1];
const [tsPhrases] = tw2s.segmentation;
const [, tsCharacters] = tw2s.conversionChain[1];

/** Dictionaries of one group as the trie holds them: the first dictionary wins, within one the last entry. */
function merge(group) {
  const entries = new Map();
  for (const dictionary of [...group].reverse()) {
    for (const line of dictionary.split('|')) {
      const [from, to] = line.split(' ');
      if (from) entries.set(from, to);
    }
  }
  return entries;
}

const files = {
  normalize: s2twp.normalizationChain[0],
  st_phrases: [stPhrases, stGenerated],
  st_characters: [stCharacters],
  tw_wording: [twPhrases, twVariantsPhrases, twVariants],
  tw_variants: s2tw.conversionChain[1],
  tw_variants_back: tw2s.conversionChain[0],
  ts_phrases: [tsPhrases],
  ts_all: [tsPhrases, tsCharacters]
};

const out = path.join(__dirname, '..', 'assets', 'opencc');
fs.mkdirSync(out, { recursive: true });
let total = 0;
for (const [name, group] of Object.entries(files)) {
  const entries = [...merge(group)].sort(([a], [b]) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
  // "from to\n", sorted by the bytes of "from": src/chinese.rs searches this text as it is
  const text = entries.map(([from, to]) => `${from} ${to}\n`).join('');
  const packed = zlib.gzipSync(text, { level: 9 });
  packed[9] = 255; // "unknown" operating system, so every machine writes the same bytes
  fs.writeFileSync(path.join(out, `${name}.gz`), packed);
  total += packed.length;
  console.log(name, entries.length, 'entries,', Buffer.byteLength(text), '->', packed.length, 'bytes');
}
console.log('total', total, 'bytes');
