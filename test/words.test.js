'use strict';

// Word-by-word lyrics: reading the files, refusing the ones that only look word-by-word, fitting them to the recording.

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { forAll } = require('./support/forAll');
const { sungPosition } = require('../src/shared/timeline');
const { WordLyricsService, parseTtml, parseLyricsfile, isWordLevel, findOffset, convertLine } = require('../src/main/wordLyrics');

const stamp = (sec) => `${String(Math.floor(sec / 60)).padStart(2, '0')}:${(sec % 60).toFixed(3).padStart(6, '0')}`;
/** One word per character, 0.4 s each. */
const ttmlOf = (lines, shift = 0) => `<tt><head><metadata/></head><body><div>${lines.map(([time, text]) => {
  const spans = [...text].map((c, i) => `<span begin="${stamp(time + shift + i * 0.4)}" end="${stamp(time + shift + i * 0.4 + 0.4)}">${c}</span>`).join('');
  return `<p begin="${stamp(time + shift)}" end="${stamp(time + shift + text.length * 0.4)}">${spans}</p>`;
}).join('')}</div></body></tt>`;

const SONG = [[10, '第一句測試歌詞'], [15, '第二行不同內容'], [20, '再來一段文字喔'], [25, '重複的副歌在這'], [30, '最後還有這一句'], [40, '重複的副歌在這'], [45, '真的結束了謝謝']];
const BASE = { trackName: '測試歌', artistName: '某歌手', duration: 60, syncedLines: SONG.map(([time, text]) => ({ time, text })) };
const TRACK = { title: '測試歌', artist: '某歌手', duration: 60, alternates: [] };
const joined = (lines) => lines.every((l) => !l.words || l.words.map((w) => w.text).join('') === l.text);

test('parseTtml reads words, spaces and entities, and leaves out translations and background vocals', () => {
  const lines = parseTtml(`<tt><body><div>
    <p begin="0:09.5" end="0:12"><span begin="0:09.5" end="0:10">Rock</span> <span begin="0:10" end="0:10.4">&amp;</span> <span begin="0:10.4" end="0:11">ro</span><span begin="0:11" end="0:11.5">ll</span><span ttm:role="x-translation" xml:lang="zh">搖滾</span><span ttm:role="x-bg" begin="0:11" end="0:12"><span begin="0:11" end="0:12">(yeah)</span></span></p>
    <p begin="1:02:03.25" end="1:02:05">no words here</p>
  </div></body></tt>`);
  assert.equal(lines[0].text, 'Rock & roll');
  assert.deepEqual(lines[0].words.map((w) => [w.time, w.end, w.text]), [[9.5, 10, 'Rock '], [10, 10.4, '& '], [10.4, 11, 'ro'], [11, 11.5, 'll']]);
  assert.equal(lines[1].time, 3723.25);
  assert.equal(lines[1].words, null);
  assert.ok(joined(lines));
});

test('parseLyricsfile reads LRCLIB words, whose end is the start of the next one', () => {
  const lines = parseLyricsfile([
    "version: '1.0'", 'metadata:', '  title: x', 'lines:',
    "- text: It''s you", '  start_ms: 1000', '  end_ms: 2500', '  words:',
    "  - text: 'It''s '", '    start_ms: 1000', '  - text: you', '    start_ms: 1800',
    '- text: second', '  start_ms: 3000', 'plain: |-', '  - text: not a line', '    start_ms: 1'
  ].join('\n'));
  assert.equal(lines.length, 2);
  assert.deepEqual(lines[0].words, [{ time: 1, end: 1.8, text: "It's " }, { time: 1.8, end: 2.5, text: 'you' }]);
  assert.equal(lines[1].words, null);
  assert.deepEqual(parseLyricsfile('lines:\n- text: |\n    folded\n  start_ms: 1'), [], 'a notation it does not know is refused, not guessed');
});

test('anything unreadable gives no lines instead of an error', () => {
  for (const bad of [null, undefined, '', 'x', '<tt>', '<p begin="x"><span>', {}, 5]) {
    assert.deepEqual(parseTtml(bad), []);
    assert.deepEqual(parseLyricsfile(bad), []);
  }
});

test('lyrics that only time whole phrases are not word-by-word, even when labelled so', () => {
  assert.equal(isWordLevel(parseTtml(ttmlOf(SONG))), true);
  const phrases = SONG.map(([time, text]) => ({ time, end: time + 2, text, words: [{ time, end: time + 1, text: text.slice(0, 4) }, { time: time + 1, end: time + 2, text: text.slice(4) }] }));
  assert.equal(isWordLevel(phrases), false);
  const english = SONG.map(([time]) => ({ time, end: time + 2, text: 'hello big world', words: [{ time, end: time + 1, text: 'hello ' }, { time: time + 1, end: time + 2, text: 'big world' }] }));
  assert.equal(isWordLevel(english), true, 'two words together now and then is fine');
  const mostlyLines = parseTtml(ttmlOf(SONG)).map((l, i) => (i < 4 ? { ...l, words: null } : l));
  assert.equal(isWordLevel(mostlyLines), false);
});

test('property: whatever constant shift another release has, it is found from the line starts', () => {
  forAll((r) => {
    const shift = r.int(-80, 300) / 10;
    const jittered = BASE.syncedLines.map((l) => ({ ...l, time: l.time + r.int(-3, 3) / 10 }));
    const found = findOffset(parseTtml(ttmlOf(SONG, 10)).map((l) => ({ ...l, time: l.time + shift, end: l.end + shift })), jittered);
    assert.ok(found !== null && Math.abs(found + shift + 10) <= 0.31, `shift ${shift} -> ${found}`);
  });
});

test('another song, or another arrangement, does not fit', () => {
  const other = SONG.map(([t], i) => ({ time: t, text: `完全無關的句子${i}` }));
  assert.equal(findOffset(other, BASE.syncedLines), null);
  const stretched = SONG.map(([t, text]) => ({ time: t * 1.5, text }));
  assert.equal(findOffset(stretched, BASE.syncedLines), null);
});

test('convertLine keeps words and text in step, also when the conversion changes the length', () => {
  const line = { time: 1, end: 2, text: '后来里面', words: [...'后来里面'].map((text, i) => ({ time: 1 + i / 4, end: 1.25 + i / 4, text })) };
  const same = convertLine(line, (s) => s.replace('后来', '後來').replace('里面', '裡面'));
  assert.deepEqual(same.words.map((w) => w.text), ['後', '來', '裡', '面']);
  const longer = convertLine(line, (s) => s.replace(/面/g, '面邊'));
  assert.ok(joined([longer]));
  assert.equal(longer.text, '后来里面邊');
});

test('property: words change nothing about how a line is written in Traditional Chinese', () => {
  const { toTraditional } = require('../src/main/chineseConversion');
  const PARTS = ['互联网', '理发', '头发', '干杯', 'U盘', '短信', '出租车', '里面', '后来', '挂断', '我', '的', '在', '上', ' love ', '，', '皇后', '发', '面'];
  forAll((r) => {
    const text = Array.from({ length: r.int(1, 7) }, () => r.pick(PARTS)).join('').trim();
    if (!text) return;
    const words = [];
    for (let at = 0; at < text.length;) { // cut anywhere, also in the middle of a word
      const end = Math.min(text.length, at + r.int(1, 3));
      words.push({ time: words.length, end: words.length + 1, text: text.slice(at, end) });
      at = end;
    }
    const line = convertLine({ time: 0, end: words.length, text, words }, toTraditional);
    assert.equal(line.text, toTraditional(text), text);
    assert.ok(joined([line]), `${text}: words and line differ`);
    assert.ok(line.words.every((w) => w.text), 'every step colours something');
    assert.deepEqual([line.words[0].time, line.words.at(-1).end], [0, words.length], 'the whole time is covered');
    line.words.slice(1).forEach((w, i) => assert.equal(w.time, line.words[i].end));
  }, 2000);
});

test('property: the colour never goes back and ends with the whole line', () => {
  forAll((r) => {
    let t = r.int(0, 50) / 10;
    const words = Array.from({ length: r.int(1, 9) }, () => { const time = t; t += r.int(0, 12) / 10; return { time, end: time + r.int(0, 15) / 10, text: 'x' }; });
    let prev = 0;
    for (let sec = -1; sec < 30; sec += 0.05) {
      const pos = sungPosition(words, sec);
      assert.ok(pos >= prev && pos <= words.length, `${prev} -> ${pos} at ${sec}`);
      prev = pos;
    }
    assert.equal(prev, words.length);
    assert.equal(sungPosition(words, words[0].time - 0.01), 0);
  });
});

// --- The service, with a fake network ---

const AMLL_ROW = (file, name, artists) => JSON.stringify({ metadata: [['musicName', [name]], ['artists', artists]], rawLyricFile: file });
function makeService(given, options = {}) {
  const routes = { 'index.jsonl': () => AMLL_ROW('9-9-z.ttml', '別的歌', ['別人']), ...given };
  const calls = [];
  const svc = new WordLyricsService({
    ...options,
    fetchLrclib: async (url) => { calls.push(url); return routes.lrclib ? routes.lrclib(url) : []; }
  });
  svc._fetch = async (url) => {
    calls.push(url);
    const key = Object.keys(routes).find((k) => url.includes(k));
    const body = key ? await routes[key](url) : null;
    return body === null || body === undefined ? { status: 404, text: '', etag: '' } : { status: 200, text: body, etag: 'e1' };
  };
  return { svc, calls };
}
const lyricsfileOf = (lines) => ['lines:', ...lines.flatMap(([time, text]) => [
  `- text: ${text}`, `  start_ms: ${time * 1000}`, '  words:', ...[...text].flatMap((c, i) => [`  - text: ${c}`, `    start_ms: ${time * 1000 + i * 400}`])
])].join('\n');
const unisonOf = (extra = {}) => JSON.stringify({ success: true, data: { song: '測試歌', artist: '某歌手', format: 'ttml', syncType: 'richsync', videoId: 'abc_123', lyrics: ttmlOf(SONG), submitter: { keyId: 'k1', displayName: '小明' }, ...extra } });

test('AMLL comes first, moved to the recording that is playing; the other sources are then not asked', async () => {
  const { svc, calls } = makeService({ 'index.jsonl': () => AMLL_ROW('1-2-a.ttml', '测试歌', ['某歌手']), '1-2-a.ttml': () => ttmlOf(SONG, 3) });
  const found = await svc.find(TRACK, BASE);
  assert.equal(found.source, 'amll');
  assert.ok(Math.abs(found.lines[0].time - 10) < 0.01, `starts at ${found.lines[0].time}`);
  assert.ok(Math.abs(found.lines[0].words[1].time - 10.4) < 0.01);
  assert.ok(!calls.some((u) => u.includes('unison') || u.includes('lrclib')));
});

test('a difference smaller than the usual inaccuracy of line times is left alone', async () => {
  const { svc } = makeService({ 'index.jsonl': () => AMLL_ROW('1-2-a.ttml', '測試歌', ['某歌手']), '1-2-a.ttml': () => ttmlOf(SONG, 0.4) });
  assert.ok(Math.abs((await svc.find(TRACK, BASE)).lines[0].time - 10.4) < 0.01);
});

test('words of other lyrics under the same name and singer are refused, and the next source is asked', async () => {
  const other = SONG.map(([time], i) => [time, `完全無關的句子${i}`]);
  const { svc } = makeService({ 'index.jsonl': () => AMLL_ROW('1-2-a.ttml', '測試歌', ['某歌手']), '1-2-a.ttml': () => ttmlOf(other), unison: () => unisonOf() });
  assert.equal((await svc.find(TRACK, BASE)).source, 'unison');
});

test('AMLL: the same song name by another singer, or a strange file name, is never downloaded', async () => {
  const { svc, calls } = makeService({ 'index.jsonl': () => [AMLL_ROW('1-2-a.ttml', '測試歌', ['別人']), AMLL_ROW('../../evil.ttml', '測試歌', ['某歌手']), 'not json'].join('\n') });
  assert.equal(await svc.find(TRACK, BASE), null);
  assert.ok(!calls.some((u) => u.includes('.ttml')));
});

test('LRCLIB words are used when they are real, and Unison after that with its credit', async () => {
  const record = (lyricsfile) => [{ trackName: '測試歌', artistName: '某歌手', duration: 60, hasWordSync: true, lyricsfile }];
  const real = makeService({ lrclib: () => record(lyricsfileOf(SONG)), unison: () => unisonOf() });
  assert.equal((await real.svc.find(TRACK, BASE)).source, 'lrclib');

  const phrases = lyricsfileOf(SONG).split('\n').filter((l, i, all) => !/^ {2}- text/.test(l) && !/^ {4}start/.test(l)).join('\n');
  const fake = makeService({ lrclib: () => record(phrases), unison: () => unisonOf() });
  const found = await fake.svc.find(TRACK, BASE);
  assert.equal(found.source, 'unison');
  assert.deepEqual(found.credit, { text: 'Lyrics from Unison · submitted by 小明', url: 'https://unison.betterlyrics.org/song/abc_123', submitterUrl: 'https://unison.betterlyrics.org/curator/k1' });
  assert.equal(found.lines.at(-1).text, found.credit.text, 'the credit closes the lyrics');
  assert.equal(found.lines.at(-1).words, null);
});

test('without line lyrics to compare with, words longer than the track are refused', async () => {
  const routes = { unison: () => unisonOf() };
  assert.equal((await makeService(routes).svc.find(TRACK, null)).source, 'unison');
  assert.equal(await makeService(routes).svc.find({ ...TRACK, duration: 35 }, null), null);
});

test('answers are remembered, but not while a source was down', async (t) => {
  const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-words-'));
  t.after(() => fs.rmSync(cacheDir, { recursive: true, force: true }));
  const down = makeService({ unison: () => { throw new Error('offline'); } }, { cacheDir });
  await assert.rejects(down.svc.find(TRACK, BASE), { name: 'LyricsUnavailableError' }, 'not the same as "there are none"');
  const up = makeService({ unison: () => unisonOf() }, { cacheDir });
  assert.equal((await up.svc.find(TRACK, BASE)).source, 'unison');
  const again = makeService({}, { cacheDir });
  assert.equal((await again.svc.find(TRACK, BASE)).source, 'unison');
  assert.equal(again.calls.length, 0);
});

test('a cancelled lookup stops instead of asking the next source', async () => {
  const controller = new AbortController();
  const { svc, calls } = makeService({ 'index.jsonl': () => { controller.abort(); return ''; } });
  await assert.rejects(svc.find(TRACK, BASE, { signal: controller.signal }), { name: 'AbortError' });
  assert.ok(!calls.some((u) => u.includes('unison') || u.includes('lrclib')));
});

// --- Found by the review of the first version ---

const LONG = Array.from({ length: 50 }, (_, i) => [10 + i * 4, `第${String.fromCodePoint(0x4e00 + i * 7)}句測試歌詞`]);
const LONG_BASE = { ...BASE, duration: 215, syncedLines: LONG.map(([time, text]) => ({ time, text })) };
const LONG_TRACK = { ...TRACK, duration: 215 };

test('words for only a part of the song never replace complete line lyrics', async () => {
  for (const part of [LONG.slice(0, 8), LONG.slice(0, 20), LONG.slice(25)]) {
    const { svc } = makeService({ unison: () => unisonOf({ lyrics: ttmlOf(part) }) });
    assert.equal(await svc.find(LONG_TRACK, LONG_BASE), null, `${part.length} of 50 lines`);
  }
  const { svc } = makeService({ unison: () => unisonOf({ lyrics: ttmlOf(LONG) }) });
  assert.equal((await svc.find(LONG_TRACK, LONG_BASE)).source, 'unison');
});

test('an arrangement with an inserted part does not fit, however many lines agree on one side of it', async () => {
  for (const cut of [10, 23, 30, 40]) {
    const other = LONG.map(([time, text], i) => [i < cut ? time : time + 20, text]);
    const { svc } = makeService({ unison: () => unisonOf({ lyrics: ttmlOf(other) }) });
    assert.equal(await svc.find({ ...LONG_TRACK, duration: 240 }, LONG_BASE), null, `20 s inserted after line ${cut}`);
  }
});

test('a hostile or huge file is refused quickly', () => {
  for (const bad of ['<p '.repeat(300_000), '<p a="1">' + '<span '.repeat(150_000), '<p a="1">' + '<span begin="1" end="2">'.repeat(40_000) + '</p>', ttmlOf([[1, 'x'.repeat(5)]]).repeat(5000)]) {
    const started = Date.now();
    const lines = parseTtml(bad);
    isWordLevel(lines);
    findOffset(lines, BASE.syncedLines);
    assert.ok(Date.now() - started < 1000, `${bad.slice(0, 12)}… took ${Date.now() - started} ms`);
  }
});

test('more data than any lyrics need is not read to the end', async (t) => {
  const { svc } = makeService({});
  let sent = 0;
  t.mock.method(globalThis, 'fetch', async () => new Response(new ReadableStream({ pull(c) { sent++; c.enqueue(new Uint8Array(64 * 1024)); } })));
  delete svc._fetch;
  await assert.rejects(svc._fetch('https://example.invalid/x.ttml'), /large/);
  assert.ok(sent < 60, `read ${sent} pieces`);
});

test('a login page or an emptied list does not replace the song list, nor is "no words" remembered from it', async (t) => {
  const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-words-'));
  t.after(() => fs.rmSync(cacheDir, { recursive: true, force: true }));
  const good = { 'index.jsonl': () => AMLL_ROW('1-2-a.ttml', '測試歌', ['某歌手']), '1-2-a.ttml': () => ttmlOf(SONG) };
  for (const broken of [() => '<html>please log in</html>', () => null]) {
    await assert.rejects(makeService({ 'index.jsonl': broken }, { cacheDir }).svc.find(TRACK, BASE), { name: 'LyricsUnavailableError' });
  }
  assert.equal((await makeService(good, { cacheDir }).svc.find(TRACK, BASE)).source, 'amll');
  const file = path.join(cacheDir, 'amll-index.json');
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), checkedAt: 0 }));
  const later = makeService({ ...good, 'index.jsonl': () => '<html></html>' }, { cacheDir });
  assert.equal((await later.svc.find(TRACK, BASE, { bypassCache: true })).source, 'amll', 'the list of yesterday is used');
});

test('entries of the wrong shape in the song list are skipped', async () => {
  const odd = [JSON.stringify({ metadata: [['musicName', '測試歌'], ['artists', ['某歌手']]], rawLyricFile: '1-1-b.ttml' }), JSON.stringify({ metadata: [['musicName', [5, null]], ['artists', ['某歌手']]], rawLyricFile: '1-1-c.ttml' })];
  const { svc } = makeService({ 'index.jsonl': () => [...odd, AMLL_ROW('1-2-a.ttml', '測試歌', ['某歌手'])].join('\n'), '1-2-a.ttml': () => ttmlOf(SONG) });
  assert.equal((await svc.find(TRACK, BASE)).source, 'amll');
});

test('a song list that cannot be reached is not waited for again with every song', async () => {
  const { svc, calls } = makeService({ 'index.jsonl': () => { throw new Error('blocked'); }, unison: () => unisonOf() });
  for (let i = 0; i < 4; i++) await svc.find(TRACK, BASE);
  assert.equal(calls.filter((u) => u.includes('index.jsonl')).length, 1);
});

test('a remembered answer that cannot be used is asked for again', async (t) => {
  const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-words-'));
  t.after(() => fs.rmSync(cacheDir, { recursive: true, force: true }));
  await makeService({ unison: () => unisonOf() }, { cacheDir }).svc.find(TRACK, BASE);
  const name = fs.readdirSync(cacheDir).find((f) => f.startsWith('words-'));
  for (const found of [{}, { lines: 5 }, { lines: [{}] }]) {
    fs.writeFileSync(path.join(cacheDir, name), JSON.stringify({ savedAt: Date.now(), found }));
    assert.equal((await makeService({ unison: () => unisonOf() }, { cacheDir }).svc.find(TRACK, BASE)).source, 'unison');
  }
});

test('a long instrumental break is empty, as it is in line lyrics', async () => {
  const { svc } = makeService({ unison: () => unisonOf() });
  const { lines } = await svc.find(TRACK, BASE);
  const blanks = lines.filter((l) => !l.text);
  assert.equal(blanks.length, 1, 'only between 30 s and 40 s');
  assert.ok(blanks[0].time > 30 + 7 * 0.4 && blanks[0].time < 40);
  assert.ok(lines.every((l, i) => i === 0 || l.time >= lines[i - 1].time));
});

test('missing end times and scripts written without spaces', async () => {
  const noEnd = ttmlOf(SONG).replace(/(<p begin="[^"]+") end="[^"]+"/g, '$1');
  const { lines } = await makeService({ unison: () => unisonOf({ lyrics: noEnd }) }).svc.find(TRACK, BASE);
  assert.ok(Number.isFinite(lines.at(-1).time) && lines.at(-1).time > lines.at(-2).time);
  const thai = SONG.map(([time]) => ({ time, end: time + 2, text: 'ทดสอบเพลงนี้', words: [{ time, end: time + 2, text: 'ทดสอบเพลงนี้' }] }));
  assert.equal(isWordLevel(thai), false);
});

test('"no words" is only remembered for the line lyrics it was found out with', async (t) => {
  const cacheDir = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-words-'));
  t.after(() => fs.rmSync(cacheDir, { recursive: true, force: true }));
  // LRCLIB failed for a moment, so the lyrics of another arrangement were shown: the words did not fit those
  const other = { ...BASE, syncedLines: SONG.map(([time], i) => ({ time, text: `現場版改編的詞${i}` })) };
  const first = makeService({ unison: () => unisonOf() }, { cacheDir });
  assert.equal(await first.svc.find(TRACK, other), null);
  const again = makeService({ unison: () => unisonOf() }, { cacheDir });
  assert.equal(await again.svc.find(TRACK, other), null);
  assert.equal(again.calls.length, 0, 'still remembered for the same lyrics');
  const later = makeService({ unison: () => unisonOf() }, { cacheDir });
  assert.equal((await later.svc.find(TRACK, BASE))?.source, 'unison');
});
