'use strict';

// Statements that must hold for every input, not just for the examples we thought of.
// Inputs come from a seeded generator, so a failure prints the seed and repeats exactly.

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { MvSyncService, buildRegionsFromChunks } = require('../src/main/mvSyncService');
const { mapMvElapsedToSongTime } = require('../src/shared/timeline');

const { forAll } = require('./support/forAll');

// --- Lyrics time on a music video ---

/** Lyrics may wait, but never run backwards or faster than the video. */
function assertSteady(map, label) {
  let prev = mapMvElapsedToSongTime(0, map).songSec;
  for (let t = 0.5; t <= 320; t += 0.5) {
    const now = mapMvElapsedToSongTime(t, map).songSec;
    assert.ok(now >= prev - 0.001, `${label}: lyrics went back from ${prev} to ${now} at ${t}s ${JSON.stringify(map)}`);
    assert.ok(now - prev <= 0.5 + 0.001 || prev === 0, `${label}: lyrics jumped from ${prev} to ${now} at ${t}s ${JSON.stringify(map)}`);
    prev = now;
  }
}

test('invariant: audio alignment never makes the lyrics go back or skip, whatever the chunks say', () => {
  let multi = 0;
  forAll((r) => {
    const offsets = [r.int(-10, 60), r.int(-10, 90), r.int(-10, 110)];
    const chunks = Array.from({ length: 6 }, (_, i) => {
      const offsetSec = r.pick(offsets) + r.int(-3, 3) / 10;
      return { stStartSec: i * 25, offsetSec, mvStartSec: i * 25 + offsetSec, correlation: 0.3 + r.next() * 0.5, zScore: 3.5 + r.next() * 5 };
    });
    const regions = buildRegionsFromChunks(chunks);
    if (!regions) return;
    if (regions.length > 1) multi++;
    assertSteady({ kind: 'regions', regions }, 'regions');
  });
  assert.ok(multi >= 20, `generator reached only ${multi} videos with a cut in the middle`);
});

test('invariant: one wrong chunk does not move the lyrics of the whole video', () => {
  const chunk = (stStartSec, offsetSec) => ({ stStartSec, offsetSec, mvStartSec: stStartSec + offsetSec, correlation: 0.6, zScore: 7 });
  const regions = buildRegionsFromChunks([chunk(0, 60), chunk(25, 5), chunk(50, 5), chunk(75, 5), chunk(100, 5)]);
  assert.deepEqual(regions.map((x) => x.offsetSec), [5]);
});

test('invariant: SponsorBlock segments, overlapping or not, never make the lyrics go back or skip', () => {
  let overlaps = 0;
  forAll((r) => {
    const segments = Array.from({ length: r.int(1, 4) }, () => { const s = r.int(0, 250); return [s, s + r.int(1, 40)]; }).sort((a, b) => a[0] - b[0]);
    if (segments.some((s, i) => i && s[0] < segments[i - 1][1])) overlaps++;
    const map = { kind: 'sponsorblock', segments };
    assertSteady(map, 'sponsorblock');
    const covered = Array.from({ length: 3200 }, (_, i) => i / 10).filter((t) => segments.some(([s, e]) => t >= s && t < e)).length / 10;
    assert.ok(Math.abs(mapMvElapsedToSongTime(320, map).songSec - (320 - covered)) < 0.2, `removed more or less than the segments cover ${JSON.stringify(segments)}`);
  });
  assert.ok(overlaps >= 20, `generator reached only ${overlaps} overlapping cases`);
});

// --- "This video needs no sync" may only be remembered when every step really answered ---

const MV_TRACK = { title: 'T', artist: 'A', rawTitle: 'A - T (Official Music Video)', duration: 260, source: 'Chrome', hasAccurateTimestamp: true };
const MV_LYRICS = { hasSynced: true, duration: 240, trackName: 'T', artistName: 'A', syncedLines: [{ time: 1, text: 'one' }, { time: 2, text: 'two' }, { time: 3, text: 'three' }] };
const FOUND = { kind: 'regions', method: 'audio-spectral', regions: [{ fromMvSec: 0, offsetSec: 20 }] };

function mvService(cacheDir, overrides = {}) {
  return Object.assign(new MvSyncService({ cacheDir }), {
    findYouTubeVideo: async () => ({ videoId: 'mv' }),
    fetchSponsorBlockOfftopic: async () => [],
    fetchManualCaptionLines: async () => null,
    findStudioTrackOnYTM: async () => ({ videoId: 'studio', durSec: 240 }),
    alignViaAudioSpectral: async () => null
  }, overrides);
}

function withTempDir(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-test-'));
  return Promise.resolve(fn(dir)).finally(() => fs.rmSync(dir, { recursive: true, force: true }));
}

const broken = async () => { throw new Error('temporary failure'); };

for (const step of ['findYouTubeVideo', 'fetchSponsorBlockOfftopic', 'fetchManualCaptionLines', 'findStudioTrackOnYTM', 'alignViaAudioSpectral']) {
  test(`invariant: a temporary failure of ${step} does not switch off sync for that video for good`, () => withTempDir(async (dir) => {
    assert.equal(await mvService(dir, { [step]: broken }).resolveSyncMap(MV_TRACK, MV_LYRICS), null);
    const later = mvService(dir, { alignViaAudioSpectral: async () => FOUND });
    assert.deepEqual(await later.resolveSyncMap(MV_TRACK, MV_LYRICS), FOUND, 'must be analysed again after a restart');
  }));
}

test('a video that really needs no sync is remembered, and "null" left behind by 1.3.0 is checked again', () => withTempDir(async (dir) => {
  assert.equal(await mvService(dir).resolveSyncMap(MV_TRACK, MV_LYRICS), null);
  assert.equal(await mvService(dir, { findYouTubeVideo: broken, alignViaAudioSpectral: async () => FOUND }).resolveSyncMap(MV_TRACK, MV_LYRICS), null);
  const [file] = fs.readdirSync(dir);
  assert.ok(file, 'the answer should be on disk');
  fs.writeFileSync(path.join(dir, file), 'null');
  assert.deepEqual(await mvService(dir, { alignViaAudioSpectral: async () => FOUND }).resolveSyncMap(MV_TRACK, MV_LYRICS), FOUND);
}));

test('missing tools and refused requests count as temporary failures, not as "no sync needed"', async () => {
  const svc = new MvSyncService();
  const realFetch = global.fetch;
  global.fetch = async () => ({ ok: false, status: 429 });
  try {
    await assert.rejects(svc.findYouTubeVideo('T', 'A', 260));
    await assert.rejects(svc.findStudioTrackOnYTM('T', 'A', 240));
    await assert.rejects(svc.fetchSponsorBlockOfftopic('id'));
  } finally {
    global.fetch = realFetch;
  }
  svc._getYtDlpCandidates = () => [['lyricsmarquee-no-such-program', []]];
  await assert.rejects(svc.fetchManualCaptionLines('id'));
  await assert.rejects(svc.alignViaAudioSpectral('a', 'b', 260, 240));
});

test('changing the song while a helper program runs is reported as cancelled', async () => {
  const svc = new MvSyncService();
  svc._getYtDlpCandidates = () => [[process.execPath, ['-e', 'process.stdout.write("x"); setInterval(() => {}, 1000)']]];
  const controller = new AbortController();
  const pending = svc.fetchManualCaptionLines('id', { signal: controller.signal });
  setTimeout(() => controller.abort(), 50);
  await assert.rejects(pending, (err) => err.name === 'AbortError');
});

// --- "No lyrics" / "only plain lyrics" may only be remembered when every source really answered ---

const { LyricsService } = require('../src/main/lyricsService');
const { PROVIDERS } = require('../src/main/lyricsProviders');
const { TEST_PROVIDERS } = require('./support/providers');

const SONG = { title: '果實', artist: '陳粒', duration: 262, alternates: [], rawTitle: '陳粒 - 果實', rawArtist: '' };
const LRC = ['甲', '乙', '丙', '丁', '戊', '己'].map((t, i) => `[00:1${i}.00]${t}`).join('\n');
const SYNCED_RECORD = { trackName: '果實', artistName: '陳粒', duration: 262, syncedLyrics: LRC };
const PLAIN_RECORD = { trackName: '果實', artistName: '陳粒', duration: 262, plainLyrics: '甲\n乙' };
const networkDown = () => { throw new TypeError('fetch failed'); };

/** Every combination of "works / has nothing / is down" for LRCLIB and both fallback sources. */
test('invariant: whatever was down, the song is looked up again once the sources are back', async () => {
  const lrclib = { synced: () => [SYNCED_RECORD], plain: () => [PLAIN_RECORD], nothing: () => [], down: networkDown };
  const other = { nothing: () => ({}), down: networkDown };
  let remembered = 0;
  for (const [lrclibState, lrclibAnswer] of Object.entries(lrclib)) {
    for (const [firstState, firstSource] of Object.entries(other)) {
      for (const [secondState, secondSource] of Object.entries(other)) {
        await withTempDir(async (cacheDir) => {
          const label = `LRCLIB ${lrclibState}, first ${firstState}, second ${secondState}`;
          const first = new LyricsService({ cacheDir, providers: TEST_PROVIDERS });
          first._fetchJson = async (url) => (url.includes('/get?') ? (lrclibState === 'down' ? networkDown() : null) : lrclibAnswer());
          first._fetchFallbackJson = async (url) => (url.includes('first.example') ? firstSource() : secondSource());
          const anyDown = [lrclibState, firstState, secondState].includes('down');
          const before = await first.fetchLyrics(SONG).catch((err) => {
            assert.equal(err.name, 'LyricsUnavailableError', label);
            return 'unavailable';
          });
          if (lrclibState === 'synced') assert.equal(before.hasSynced, true, label);
          else if (lrclibState === 'plain') assert.equal(before.hasPlain, true, label);
          else assert.equal(before, anyDown ? 'unavailable' : null, label);

          // Same program, everything is back
          let asked = 0;
          first._fetchJson = async (url) => { asked++; return url.includes('/get?') ? null : [SYNCED_RECORD]; };
          first._fetchFallbackJson = async () => ({});
          const after = await first.fetchLyrics(SONG);
          if (lrclibState !== 'synced' && anyDown) assert.equal(after && after.hasSynced, true, `${label}: not looked up again`);
          else { assert.equal(asked, 0, `${label}: should have been remembered`); remembered++; }
        });
      }
    }
  }
  assert.equal(remembered, 6);
});

test('LRCLIB requests have a time limit, and a dead LRCLIB is given up after two failures', async () => {
  const realFetch = global.fetch;
  let signalGiven = null;
  global.fetch = async (url, options) => { signalGiven = options.signal; return { ok: true, status: 200, json: async () => [] }; };
  try {
    await new LyricsService()._fetchJson('https://lrclib.net/api/search?q=x');
  } finally {
    global.fetch = realFetch;
  }
  assert.ok(signalGiven instanceof AbortSignal, 'without a limit a silent server leaves the bar on "searching" forever');

  const svc = new LyricsService();
  let calls = 0;
  svc._fetchJson = async () => { calls++; return networkDown(); };
  svc._fetchFallbackJson = async () => ({});
  const alternates = ['一', '二', '三', '四', '五'].map((artist) => ({ artist, title: '果實' }));
  await assert.rejects(svc.fetchLyrics({ ...SONG, alternates }));
  assert.equal(calls, 2);
});

test('a song nobody has is given up after few waits in a row, not one wait per question', async () => {
  const svc = new LyricsService();
  let waits = 0;
  let open = 0;
  let mostAtOnce = 0;
  const answer = async (value) => {
    if (open++ === 0) waits++;
    mostAtOnce = Math.max(mostAtOnce, open);
    await new Promise((resolve) => setImmediate(resolve));
    open--;
    return value;
  };
  svc._fetchJson = (url) => answer(url.includes('/get?') ? null : []);
  svc._fetchFallbackJson = () => answer({});
  const alternates = ['一', '二', '三', '四', '五', '六', '七', '八'].map((artist) => ({ artist, title: '果實' }));
  assert.equal(await svc.fetchLyrics({ ...SONG, alternates }), null);
  assert.ok(mostAtOnce <= 4, `${mostAtOnce} questions at once is not polite to a free service`);
  assert.ok(waits <= 17, `${waits} waits in a row`);
});

test('the lyrics bar has no endless CSS animation', () => {
  // One 14-pixel icon animated by CSS redrew the transparent window on every screen refresh and used most of a CPU core
  const css = fs.readFileSync(path.join(__dirname, '..', 'src', 'renderer', 'styles.css'), 'utf8');
  assert.doesNotMatch(css, /animation[^;]*infinite/);
});

test('second-best lyrics are shown but not remembered while a source is down', async () => {
  const cases = {
    'instrumental from /get, search down': [(url) => (url.includes('/get?') ? { trackName: '果實', artistName: '陳粒', duration: 262, instrumental: true } : networkDown()), networkDown],
    'only a live version of another length': [networkDown, (url) => (url.includes('/search/get')
      ? { code: 200, result: { songs: [{ id: 1, name: '果实 (Live)', artists: [{ name: '陈粒' }], duration: 320000 }] } }
      : { lrc: { lyric: LRC } })],
    'the other source is down': [(url) => (url.includes('/get?') ? null : [PLAIN_RECORD]), networkDown]
  };
  for (const [label, [lrclib, other]] of Object.entries(cases)) {
    const svc = new LyricsService({ providers: TEST_PROVIDERS });
    svc._fetchJson = async (url) => lrclib(url);
    svc._fetchFallbackJson = async (url) => other(url);
    assert.ok(await svc.fetchLyrics(SONG), label);
    svc._fetchJson = async (url) => (url.includes('/get?') ? null : [SYNCED_RECORD]);
    svc._fetchFallbackJson = async () => ({});
    const later = await svc.fetchLyrics(SONG);
    assert.equal(later.duration, 262, label);
    assert.equal(later.hasSynced, true, label);
  }
});

test('a YouTube page without any video in it is a failure, not "this video needs no sync"', async () => {
  const realFetch = global.fetch;
  global.fetch = async () => ({ ok: true, text: async () => '<script>var ytInitialData = {"contents":{"somethingNew":[]}};</script>' });
  try {
    await assert.rejects(new MvSyncService().findYouTubeVideo('T', 'A', 260));
  } finally {
    global.fetch = realFetch;
  }
});

test('a source that refuses with HTTP 200 counts as a failure, not as "has no such song"', async () => {
  for (const provider of PROVIDERS) await assert.rejects(provider.search('果實', async () => ({ code: -460 })), provider.name);
});
