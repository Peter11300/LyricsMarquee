// What lyricsService.js and wordLyrics.js answer, for tests/lyrics_diff.rs to compare with.
// Writes tests/fixtures/lyrics_cases.json.gz; with a number, that many cases of each kind into target/lyrics_big.json.gz.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const service = require('../../src/main/lyricsService');
const words = require('../../src/main/wordLyrics');
const { parseTrackMetadata } = require('../../src/main/trackParser');

let seed = 20261222;
const pick = (n) => {
  seed = (seed * 48271) % 2147483647;
  return seed % n;
};
const one = (list) => list[pick(list.length)];
const maybe = (n, value, or = '') => (pick(n) === 0 ? value : or);

const SONGS = [
  ['晴天', '周杰倫'], ['晴天', '周杰伦'], ['稻香', '周杰倫'], ['Yellow', 'Coldplay'], ['Hello', 'Adele'], ['Hello', 'Lionel Richie'], ['小幸運', '田馥甄'],
  ['小幸运', '田馥甄 (Hebe Tien)'], ['Shape of You', 'Ed Sheeran'], ['Shape', 'Sugababes'], ['アイドル', 'YOASOBI'], ['Idol', 'YOASOBI'], ['Dynamite', 'BTS'], ['Dynamite', 'Taio Cruz'],
  ['Blinding Lights', 'The Weeknd'], ['Perfect', 'Ed Sheeran & Beyoncé'], ['Coldplay', 'Someone Else'], ['Adele', 'Adele'], ['告白氣球', '周杰倫 Jay Chou'], ['妳的名字', '張三, 李四'], ['I', 'A'], ['晴', '周']
];
const NOTES = ['', '', '', '', ' (Live)', ' [Remix]', ' (現場版)', ' - Acoustic Version', ' (Official Video)', ' DJ 版', ' (Cover)', ' feat. Someone'];
const ANY = [...new Set(SONGS.flat())];
const LENGTHS = [undefined, null, 0, 180, 181.5, 182, 184, 186, 187, 190, 192, 200, 210, 211, 260];

function track() {
  const [title, artist] = one(SONGS);
  const raw = one([`${artist} - ${title}`, `${title} - ${artist}`, `【${artist}】${title}`, title, `${title} cover by ${one(ANY)}`]) + one(NOTES);
  const channel = one([artist, one(ANY), `${artist} - Topic`, 'Some Channel']);
  const duration = one(LENGTHS) ?? null;
  if (pick(4) === 0) return { title, artist: maybe(2, artist), rawTitle: maybe(2, raw), rawArtist: maybe(2, channel), duration, isManual: pick(3) === 0, alternates: [] };
  const p = parseTrackMetadata(raw, channel);
  return { title: p.title ?? '', artist: p.artist ?? '', rawTitle: raw, rawArtist: channel, duration, isManual: false, alternates: (p.alternates || []).map((a) => ({ artist: a.artist ?? '', title: a.title ?? '' })) };
}

function record(t) {
  const own = pick(3) > 0;
  const name = own ? one([t.title, t.title, ...t.alternates.map((a) => a.title)]) : one(SONGS)[0];
  const artist = pick(3) > 0 ? one([t.artist, t.artist, ...t.alternates.map((a) => a.artist)]) : one(ANY);
  const kind = pick(12);
  return {
    trackName: name + one(NOTES), artistName: artist, duration: one(LENGTHS) ?? null,
    syncedLyrics: kind < 8 ? '[00:01.00]a' : maybe(2, ' '), plainLyrics: kind < 10 ? 'a' : '', instrumental: kind === 11
  };
}

const LRC_BITS = ['[00:01.00]', '[1:02]', '[001:02.5]', '[00:03:250]', '[12:34.567]', '<00:01.20>', '<00:01>', '[ar:x]', 'a', ' ', '你好', '\r\n', '\n', '\n', '\n', '\n[00:09.10]', '\n[00:05]', '[', ']', '[99:99.99]'];
const lrc = () => Array.from({ length: 1 + pick(25) }, () => one(LRC_BITS)).join('');

// Lines of a song in two cuts: the second one moved, with lines missing, changed or repeated
const VERSES = ['故事的小黃花', '從出生那年就飄著', '童年的盪鞦韆', '隨記憶一直晃到現在', 'Look at the stars', 'Look how they shine for you', '作詞：某人', '', '刮風這天', '我試過握著你手', 'And everything you do', 'Yeah they were all yellow', '但偏偏', '雨漸漸', '大到我看你不見', 'Hello', 'It is me'];
const round = (n) => Math.round(n * 100) / 100;
function cuts() {
  let time = pick(20);
  const base = Array.from({ length: 3 + pick(18) }, () => ({ time: (time = round(time + 0.5 + pick(60) / 10)), text: one(VERSES) }));
  const shift = one([0, 0.4, 3, -5, 25, 70]);
  const late = pick(3) === 0 ? one([1.5, 4, 15]) : 0;
  const from = pick(base.length);
  const cut = pick(4);
  const lines = base.filter((_, i) => pick(9) > 0 && !(cut === 0 && i > from && i < from + 5)).map((l, i) => ({
    time: round(l.time + shift + (i > from ? late : 0) + pick(5) / 10), end: null, text: pick(8) === 0 ? one(VERSES) : l.text
  }));
  for (const l of lines) l.end = round(l.time + 1 + pick(30) / 10);
  return [lines, base];
}

function wordLines() {
  const size = one([1, 1, 2, 4, 7]);
  return Array.from({ length: 1 + pick(12) }, (_, i) => {
    const text = one(VERSES) || 'x';
    if (pick(5) === 0) return { time: i * 4, end: i * 4 + 2, text };
    const parts = text.includes(' ') ? text.split(/(?<= )/) : text.match(new RegExp(`.{1,${size}}`, 'gu'));
    return { time: i * 4, end: i * 4 + 2, text, words: parts.map((p, k) => ({ time: i * 4 + k / 10, end: i * 4 + (k + 1) / 10, text: p })) };
  });
}

const TTML_BITS = ['<p begin="1.5" end="3">', '<p begin="00:04.250" end="0:06">', '<p end="9" begin="7s">', '</p>', '</p>', '<span begin="1" end="2">', '<span begin="00:02.100" end="00:02.900">', '<span>', '</span>', '</span>', '</span>', 'a', ' ', '\n  ', '你', '&amp;', '&#20320;', '&#x4f60;', '&nope;', '<span ttm:role="x-translation">', '<br/>', '<p begin="x">'];
const ttml = () => Array.from({ length: 3 + pick(30) }, () => one(TTML_BITS)).join('');
const YAML_BITS = ['lines:\n', 'lines:\n', 'plain: x\n', "  - text: 'It''s'\n", '  - text: "a \\"b\\""\n', '  - text: hello\n', '- text: plain\n', '    start_ms: 1000\n', '    end_ms: 2500\n', '    words:\n', '      - text: he\n', "      - text: 'llo '\n", '        start_ms: 1000\n', '        end_ms: 1500\n', '\n', '    other: 5\n', '  - text:\n'];
const yaml = () => 'lines:\n' + Array.from({ length: 3 + pick(25) }, () => one(YAML_BITS)).join('');

const plainLines = (lines) => lines.map((l) => [l.time, l.end ?? null, l.text, l.words ? l.words.map((w) => [w.time, w.end, w.text]) : null]);
const many = (n, make) => Array.from({ length: n }, make);
const big = Number(process.argv[2]) || 0;
if (big) seed = 7 + big;
const n = big || 1500;

const result = {
  scores: many(n * 4, () => { const t = track(); const r = record(t); return [t, r, service.scoreCandidate(r, service.buildQuery(t))]; }),
  lrc: many(n, () => { const text = lrc(); return [text, plainLines(service.parseLRC(text))]; }),
  offsets: many(n, () => { const [lines, base] = cuts(); return [plainLines(lines), plainLines(base), words.findOffset(lines, base)]; }),
  levels: many(n, () => { const lines = wordLines(); return [plainLines(lines), words.isWordLevel(lines)]; }),
  ttml: many(n, () => { const text = ttml(); return [text, plainLines(words.parseTtml(text))]; }),
  yaml: many(n, () => { const text = yaml(); return [text, plainLines(words.parseLyricsfile(text))]; }),
  convert: many(n, () => { const [line] = wordLines(); const toOther = pick(2) === 0; return [plainLines([line]), toOther, plainLines([words.convertLine(line, toOther ? service.toSimplified : service.toTraditional)])]; })
};
const json = JSON.stringify(result);
const packed = zlib.gzipSync(json, { level: 9 });
packed[9] = 255;
const out = big ? path.join(__dirname, '..', 'target', 'lyrics_big.json.gz') : path.join(__dirname, '..', 'tests', 'fixtures', 'lyrics_cases.json.gz');
fs.writeFileSync(out, packed);
const kinds = Object.entries(result).map(([k, v]) => `${k} ${v.length}`).join(', ');
const good = result.scores.filter((s) => s[2] >= 0).length;
console.log(`${kinds}; ${good} scores >= 0, ${result.offsets.filter((o) => o[2] != null).length} offsets, ${result.levels.filter((l) => l[1]).length} word level; ${packed.length} bytes: ${out}`);
