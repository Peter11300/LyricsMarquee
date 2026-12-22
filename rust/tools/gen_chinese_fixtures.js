// What chineseConversion.js answers, for tests/chinese_diff.rs to compare with. Writes
//   tests/fixtures/chinese_cases.json.gz   about 3000 texts, in the repository
//   target/chinese_big.json.gz             every word of the dictionaries and 100,000 sentences, local only
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const { toTraditional, toTraditionalChars, toSimplified } = require('../../src/main/chineseConversion');

// The same words and sentences as test/chinese.test.js
const words = [...new Set(fs.readFileSync(require.resolve('../../node_modules/opencc-js'), 'utf8').match(/\p{Script=Han}+/gu))];
if (words.length < 50000) throw new Error(`only ${words.length} words found in the dictionary`);

let seed = 20261221;
const pick = (n) => {
  seed = (seed * 48271) % 2147483647;
  return seed % n;
};
const glue = ['', '', '', ' ', 'Love ', '，'];
const sentence = () => Array.from({ length: 3 }, () => words[pick(words.length)] + glue[pick(glue.length)]).join('');
const sentences = Array.from({ length: 100000 }, sentence);

// Single characters of every kind the converter treats specially, mixed at random
const odd = [...'⿰⿱⿲⿳⿴⿻⿿钅监发干里后台面系么只制复历钟云丑体ＡａあアイのㇰK한글𠮷𡞱𠀾🎵👨‍👩‍👧 \n\t|「」《》豈更車賈𝐀‍︀'];
const word = () => words[pick(words.length)];
const mixed = () => Array.from({ length: 1 + pick(12) }, () => (pick(3) === 0 ? word().slice(0, 1 + pick(3)).toWellFormed() : odd[pick(odd.length)])).join('');
const fixed = ['', 'Hello 123 ♪', '拋出去', '導出去', '抛出去', '导出去', '信息视频软件', '资讯影片', '⿰钅监发', '⿰⿰发', '⿲发发', '⿰', '头发发展', '干净干部', '皇后以后', '只有一只'];

const answers = (text) => [text, toTraditional(text), toTraditionalChars(text), toSimplified(text)];

function write(file, texts) {
  const json = JSON.stringify(texts.map(answers));
  const packed = zlib.gzipSync(json, { level: 9 });
  packed[9] = 255;
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, packed);
  console.log(`${texts.length} texts, ${json.length} -> ${packed.length} bytes: ${file}`);
}

// Traditional texts too, for the way back
const traditional = (texts) => texts.map(toTraditional);

const sample = (count, make) => Array.from({ length: count }, make);
const changing = words.filter((w) => toTraditional(w) !== w || toSimplified(w) !== w);
const small = [
  ...fixed,
  ...sample(1200, () => changing[pick(changing.length)]),
  ...traditional(sample(500, () => changing[pick(changing.length)])),
  ...sample(700, sentence),
  ...traditional(sample(200, sentence)),
  ...sample(400, mixed)
];
write(path.join(__dirname, '..', 'tests', 'fixtures', 'chinese_cases.json.gz'), small);
write(path.join(__dirname, '..', 'target', 'chinese_big.json.gz'), [...fixed, ...words, ...sentences, ...traditional(words), ...traditional(sentences.slice(0, 20000)), ...sample(20000, mixed)]);
