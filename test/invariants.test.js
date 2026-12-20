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

const RUNS = 400;

/** Small seeded generator (mulberry32). */
function rng(seed) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return {
    next,
    int: (lo, hi) => lo + Math.floor(next() * (hi - lo + 1)),
    pick: (list) => list[Math.floor(next() * list.length)]
  };
}

function forAll(check, runs = RUNS) {
  for (let seed = 1; seed <= runs; seed++) {
    try {
      check(rng(seed));
    } catch (err) {
      err.message = `seed ${seed}: ${err.message}`;
      throw err;
    }
  }
}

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
