'use strict';

// Runs the real main-process class against a fake Electron, in every order of events up to a fixed length.

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const Module = require('node:module');

const userData = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-app-'));
test.after(() => fs.rmSync(userData, { recursive: true, force: true }));

const noop = () => {};
const fakeElectron = {
  app: {
    requestSingleInstanceLock: () => true, quit: noop, on: noop, whenReady: () => new Promise(noop),
    getPath: () => userData, getVersion: () => '0.0.0', getLocale: () => 'zh-TW', getLoginItemSettings: () => ({})
  },
  screen: {}, ipcMain: {}, dialog: {}, shell: {}, globalShortcut: {}, nativeImage: {}, Menu: {}, Tray: class {}, BrowserWindow: class {}
};
const realLoad = Module._load;
Module._load = (request, ...rest) => (request === 'electron' ? fakeElectron : realLoad(request, ...rest));
const { LyricsMarqueeApp } = require('../src/main/index.js');
const { LyricsUnavailableError } = require('../src/main/lyricsService');
Module._load = realLoad;

const song = (title, duration = 200) => ({
  title, artist: '歌手', rawTitle: `歌手 - ${title}`, rawArtist: '歌手', source: 'Chrome', alternates: [], isPlaying: true,
  duration, elapsedTime: 1, playbackRate: 1, hasAccurateTimestamp: Boolean(duration), capturedAt: 0
});
const lyricsFor = (track) => ({ hasSynced: true, hasPlain: false, syncedLines: [{ time: 1, text: track.title }], plainLines: [], trackName: track.title, duration: 200 });

function makeApp() {
  const app = new LyricsMarqueeApp();
  const pending = [];
  let shown = false;
  app._saveSettings = noop;
  app._applyOverlayBehavior = noop;
  app.overlayWindow = {
    isDestroyed: () => false, isVisible: () => shown, hide: () => { shown = false; }, showInactive: () => { shown = true; }, webContents: { send: noop }
  };
  app.lyricsService = {
    fetchLyrics: (track, { signal }) => new Promise((resolve, reject) => { pending.push({ track, signal, resolve, reject }); })
  };
  const syncedWith = [];
  app.mvSyncService = {
    fetchYouTubeCaptionsFallback: async () => null,
    shouldAnalyze: (track) => { syncedWith.push(track); return false; }
  };
  return { app, pending, syncedWith };
}

const settle = async () => { for (let i = 0; i < 6; i++) await null; };

const EVENTS = {
  'song A': ({ app }) => app._handleDetectedTrack(song('A')),
  'song A without length': ({ app }) => app._handleDetectedTrack(song('A', null)),
  'song B': ({ app }) => app._handleDetectedTrack(song('B')),
  'nothing playing': ({ app }) => app._handleDetectedTrack(null),
  'hide / show': ({ app }) => app._toggleVisible(),
  'manual search': ({ app }) => { app._startManualSearch('M', '歌手'); },
  'cancel manual search': ({ app }) => app._clearManualOverride(),
  'oldest lookup answers': ({ pending }) => { const p = pending.shift(); if (p) p.resolve(lyricsFor(p.track)); },
  'oldest lookup fails': ({ pending }) => { const p = pending.shift(); if (p) p.reject(new Error('HTTP 500')); }
};

function checkAlways({ app, pending }) {
  const track = app.manualTrack || app.currentTrack;
  const running = pending.some((p) => !p.signal.aborted);
  if (!track) {
    assert.equal(app.lyricsStatus, 'idle', 'nothing is playing');
    assert.equal(app.lyricsData, null, 'lyrics of a song that is gone');
    assert.equal(app.overlayWindow.isVisible(), false, 'bar shown although nothing is playing');
  }
  assert.equal(app.lyricsStatus === 'searching', running, `status is ${app.lyricsStatus}, lookup running: ${running}`);
  if (app.lyricsData) assert.equal(app.lyricsData.trackName, track.title, 'lyrics belong to another song');
  if (!app.settings.isVisible) assert.equal(app.overlayWindow.isVisible(), false, 'bar shown although hidden by the user');
}

async function explore(depth, { events = Object.keys(EVENTS) } = {}) {
  let sequences = 0;
  const run = async (names) => {
    sequences++;
    const ctx = makeApp();
    try {
      for (const name of names) {
        EVENTS[name](ctx);
        await settle();
        checkAlways(ctx);
      }
      // Let everything finish: the song that is playing must end up with its lyrics
      let failed = names.includes('oldest lookup fails');
      while (ctx.pending.length) { EVENTS['oldest lookup answers'](ctx); await settle(); checkAlways(ctx); }
      const { app, syncedWith } = ctx;
      const track = app.manualTrack || app.currentTrack;
      if (track && app.settings.isVisible && !failed) {
        assert.equal(app.lyricsStatus, 'synced', 'song is playing but has no lyrics in the end');
        if (!app.manualTrack && track.duration) assert.ok(syncedWith.some((t) => t.title === track.title && t.duration), 'MV sync never saw the length of the song');
      }
    } catch (err) {
      err.message = `${names.join(' → ')}: ${err.message}`;
      throw err;
    } finally {
      ctx.app.cleanupTimers();
    }
  };
  const walk = async (prefix) => {
    if (prefix.length === depth) return run(prefix);
    for (const name of events) await walk([...prefix, name]);
  };
  await walk([]);
  return sequences;
}

test('invariant: in every order of 4 events, status, lyrics and visibility match what is playing', async () => {
  assert.equal(await explore(4), 9 ** 4);
});

test('a lookup that could not reach the sources is repeated by itself while the song is still playing', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const ctx = makeApp();
  ctx.app._handleDetectedTrack(song('A'));
  ctx.pending.shift().reject(new LyricsUnavailableError());
  await settle();
  assert.equal(ctx.app.lyricsStatus, 'notFound');
  t.mock.timers.tick(60_000);
  await settle();
  assert.equal(ctx.pending.length, 1, 'should ask again');
  ctx.pending.shift().resolve(lyricsFor(song('A')));
  await settle();
  assert.equal(ctx.app.lyricsStatus, 'synced');

  // Really no lyrics: do not ask again. Another song: the old retry is dropped.
  ctx.app._handleDetectedTrack(song('B'));
  ctx.pending.shift().resolve(null);
  await settle();
  t.mock.timers.tick(600_000);
  await settle();
  assert.equal(ctx.pending.length, 0);
  ctx.app._handleDetectedTrack(song('A'));
  ctx.pending.shift().reject(new LyricsUnavailableError());
  await settle();
  ctx.app._handleDetectedTrack(null);
  t.mock.timers.tick(600_000);
  await settle();
  assert.equal(ctx.pending.length, 0);
});

test('the timing of a song that was just adjusted is the last one to be forgotten', () => {
  const { app } = makeApp();
  const adjust = (title, delta) => { app.currentTrack = song(title); app._adjustOffset(delta); };
  adjust('最愛的歌', 0.5);
  for (let i = 0; i < 499; i++) adjust(`s${i}`, 0.5);
  adjust('最愛的歌', 0.5);
  adjust('新的歌', 0.5);
  app.currentTrack = song('最愛的歌');
  assert.equal(app._getCurrentTrackManualOffset(), 1);
  assert.equal(Object.keys(app.trackOffsets).length, 500);
});

test('a length that was wrong at first is corrected, but a live stream that keeps growing does not restart the lookup forever', async () => {
  const ctx = makeApp();
  const { app, pending } = ctx;
  const answer = async () => { const p = pending.shift(); p.resolve({ ...lyricsFor(p.track), duration: p.track.duration }); await settle(); };
  app._handleDetectedTrack(song('A', 30)); // the length of the previous song
  await answer();
  app._handleDetectedTrack(song('A', 240));
  assert.equal(pending.length, 1, 'looked up again with the right length');
  await answer();
  let lookups = 0;
  for (let length = 260; length < 2000; length += 20) {
    app._handleDetectedTrack(song('A', length));
    while (pending.length) { lookups++; await answer(); }
  }
  assert.ok(lookups <= 2, `${lookups} lookups`);
  app.cleanupTimers();
});

test('"not found" is announced once, not again for every automatic retry', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const { app, pending } = makeApp();
  let notices = 0;
  const start = app._startNotFoundNotice.bind(app);
  app._startNotFoundNotice = () => { notices++; start(); };
  app._handleDetectedTrack(song('A'));
  for (const wait of [20_000, 60_000, 180_000, 600_000]) {
    const p = pending.shift();
    if (p) p.reject(new LyricsUnavailableError());
    await settle();
    t.mock.timers.tick(wait + 1000);
    await settle();
  }
  assert.equal(notices, 1);
});

test('looking a song up by hand also works for a video that was skipped as not being music', async () => {
  const { app, pending } = makeApp();
  const long = { ...song('A', 3000) };
  app._handleDetectedTrack(long);
  assert.equal(app.skippedReason, 'nonMusic');
  app._refetchCurrentLyrics(true);
  app._handleDetectedTrack(long);
  assert.equal(pending.filter((p) => !p.signal.aborted).length, 1, 'the next poll must not cancel it');
  app._handleDetectedTrack(song('B', 3000));
  assert.equal(app.skippedReason, 'nonMusic', 'only for that video');
});
