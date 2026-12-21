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
  const wordLookups = [];
  app.wordLyrics = { find: (track, base, { signal }) => (base ? new Promise((resolve) => { wordLookups.push({ track, base, signal, resolve }); }) : Promise.resolve(app.wordsWithoutBase || null)) };
  const syncedWith = [];
  app.mvSyncService = {
    fetchYouTubeCaptionsFallback: async () => null,
    shouldAnalyze: (track) => { syncedWith.push(track); return false; }
  };
  return { app, pending, syncedWith, wordLookups };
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

const timings = (trackOffsets = {}) => {
  const { app } = makeApp();
  app._saveTrackOffsets = noop;
  app.trackOffsets = trackOffsets;
  const at = (length) => { app.currentTrack = song('A', length); return app._getCurrentTrackManualOffset(); };
  return { app, at, set: (length, sec) => app._adjustOffset(sec - at(length)), reset: (length) => { at(length); app._resetOffset(); } };
};
const stored = (length) => `歌手 - a::${length}`; // as written up to 1.5.0: length in steps of five seconds, 0 = not known

test('the timing of a song is kept when its length arrives later or differs a little', () => {
  const { at, set, reset } = timings();
  set(null, 1.5); // the browser has not said yet how long it is
  assert.equal(at(212.4), 1.5);
  set(212.4, 2);
  for (const length of [null, 212.4, 212.6, 211]) assert.equal(at(length), 2, `length ${length}`);
  set(212.6, 1);
  assert.equal(at(212.4), 1);
  reset(211.5);
  for (const length of [null, 212.4, 212.6]) assert.equal(at(length), 0, `length ${length}`);
});

test('every version of a song keeps its own timing, also when the lengths are close', () => {
  const { at, set, reset } = timings();
  set(210, 2);
  assert.equal(at(216), 0, 'another version');
  set(216, 1);
  set(300, -1);
  assert.deepEqual([at(210), at(216), at(300)], [2, 1, -1]);
  reset(216);
  assert.deepEqual([at(210), at(216), at(300)], [2, 0, -1]);
  assert.equal(at(null), 0, 'length not known yet: no guessing between two versions');
  set(null, 0.5);
  assert.deepEqual([at(210), at(300)], [2, -1]);
});

test('timings stored by 1.5.0 still apply, and setting one back to zero leaves no older one behind', () => {
  for (const old of [{ [stored(42)]: 2 }, { [stored(0)]: 1.5, [stored(42)]: 2 }, { [stored(42)]: 2, [stored(43)]: 0.5 }]) {
    const { app, at, set, reset } = timings({ ...old, 'other::42': 9 });
    assert.equal(at(210), 2);
    reset(212.4);
    assert.equal(at(212.4), 0, JSON.stringify(old));
    set(212.4, 0.5);
    set(212.4, 0);
    assert.equal(at(212.6), 0);
    assert.equal(app.trackOffsets['other::42'], 9);
  }
});

test('settings that cannot be read at the start are left alone instead of being replaced by the defaults', (t) => {
  const { settingsPath } = new LyricsMarqueeApp();
  fs.writeFileSync(settingsPath, '{"fontSize":32}');
  const read = fs.readFileSync;
  t.mock.method(fs, 'readFileSync', (target, ...rest) => {
    if (target === settingsPath) throw Object.assign(new Error('EBUSY'), { code: 'EBUSY' });
    return read(target, ...rest);
  });
  const app = new LyricsMarqueeApp();
  t.mock.restoreAll();
  try {
    app.settings = { ...app.settings, hasSeenWelcome: true };
    app._saveSettings();
    assert.equal(new LyricsMarqueeApp().settings.fontSize, 32);
  } finally {
    for (const file of [settingsPath, `${settingsPath}.bak`]) fs.rmSync(file, { force: true });
  }
});

test('what could not be saved is saved when the app closes', (t) => {
  const app = new LyricsMarqueeApp();
  const mock = t.mock.method(fs, 'writeFileSync', () => { throw Object.assign(new Error('ENOSPC'), { code: 'ENOSPC' }); });
  app.settings = { ...app.settings, fontSize: 32 };
  app._saveSettings();
  mock.mock.restore();
  try {
    assert.equal(fs.existsSync(app.settingsPath), false);
    app._saveWhatIsLeft();
    assert.equal(new LyricsMarqueeApp().settings.fontSize, 32);
  } finally {
    for (const file of [app.settingsPath, `${app.settingsPath}.bak`]) fs.rmSync(file, { force: true });
  }
});

test('damaged settings and timings come back from their backup at the next start', () => {
  const { settingsPath, trackOffsetsPath } = new LyricsMarqueeApp();
  const first = new LyricsMarqueeApp();
  first.settings = { ...first.settings, fontSize: 32, hasSeenWelcome: true };
  first._saveSettings();
  first.trackOffsets = { 'a::40': 1.5 };
  first._saveTrackOffsets();
  try {
    for (const file of [settingsPath, trackOffsetsPath]) fs.writeFileSync(file, '');
    const next = new LyricsMarqueeApp();
    assert.equal(next.settings.fontSize, 32);
    assert.equal(next.settings.hasSeenWelcome, true);
    assert.deepEqual(next.trackOffsets, { 'a::40': 1.5 });
  } finally {
    for (const file of [settingsPath, trackOffsetsPath]) { fs.rmSync(file, { force: true }); fs.rmSync(`${file}.bak`, { force: true }); }
  }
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

const WORDS = { lines: [{ time: 1, end: 2, text: '字', words: [{ time: 1, end: 2, text: '字' }] }], credit: null, source: 'amll' };
const playing = async (ctx, title, lines = 2) => {
  ctx.app.settings = { ...ctx.app.settings, visibleLines: lines };
  ctx.app._handleDetectedTrack(song(title));
  const p = ctx.pending.shift();
  p.resolve(lyricsFor(p.track));
  await settle();
};

test('word-by-word lyrics replace the line lyrics once, with any number of lines but not in the ticker', async () => {
  const ticker = makeApp();
  ticker.app.settings = { ...ticker.app.settings, displayMode: 'continuousTicker' };
  await playing(ticker, 'A', 5);
  assert.equal(ticker.wordLookups.length, 0, 'the ticker shows no single line to colour');
  ticker.app.cleanupTimers();

  for (const lines of [5, 'fullscreen']) {
    const ctx = makeApp();
    await playing(ctx, 'A', lines);
    assert.equal(ctx.wordLookups.length, 1, `looked up for ${lines} lines`);
    ctx.wordLookups[0].resolve(WORDS);
    await settle();
    assert.equal(ctx.app.lyricsData.syncedLines, WORDS.lines);
    assert.equal(ctx.app.lyricsData.trackName, 'A', 'everything else of the lyrics stays');
    ctx.app._updateSetting('visibleLines', 1);
    ctx.app._updateSetting('wordByWord', false);
    assert.equal(ctx.wordLookups.length, 1, 'not looked up again');
    ctx.app.cleanupTimers();
  }
});

test('word-by-word lyrics of the previous song never reach the next one', async () => {
  const ctx = makeApp();
  await playing(ctx, 'A');
  await playing(ctx, 'B');
  assert.equal(ctx.wordLookups[0].signal.aborted, true);
  ctx.wordLookups[0].resolve(WORDS);
  await settle();
  assert.equal(ctx.app.lyricsData.syncedLines[0].text, 'B');
  ctx.app.cleanupTimers();
});

test('a song without timed lyrics is shown when the word-by-word collections have it', async () => {
  for (const answer of [null, { hasSynced: false, hasPlain: true, syncedLines: [], plainLines: ['x'], trackName: 'A' }]) {
    const ctx = makeApp();
    ctx.app.wordsWithoutBase = WORDS;
    ctx.app._handleDetectedTrack(song('A'));
    ctx.pending.shift().resolve(answer);
    await settle();
    assert.equal(ctx.app.lyricsStatus, 'synced');
    assert.equal(ctx.app.lyricsData.syncedLines, WORDS.lines);
    assert.equal(ctx.syncedWith.length, 1, 'the video is still matched to the song');
    ctx.app.cleanupTimers();
  }
});

test('word-by-word lyrics are looked up when the browser reports the length only later', async () => {
  const ctx = makeApp();
  ctx.app.settings = { ...ctx.app.settings, visibleLines: 2 };
  ctx.app._handleDetectedTrack(song('A', null));
  const p = ctx.pending.shift();
  p.resolve(lyricsFor(p.track));
  await settle();
  assert.equal(ctx.wordLookups.length, 0, 'nothing to follow yet');
  ctx.app._handleDetectedTrack(song('A'));
  await settle();
  assert.equal(ctx.wordLookups.length, 1);
  ctx.app._handleDetectedTrack(song('A'));
  assert.equal(ctx.wordLookups.length, 1, 'not with every poll');
  ctx.app.cleanupTimers();
});

const PLAIN = { hasSynced: false, hasPlain: true, syncedLines: [], plainLines: ['x'], trackName: 'A' };

test('plain lyrics are shown at once and stay when the word-by-word lookup fails', async () => {
  const ctx = makeApp();
  let fail;
  ctx.app.wordLyrics.find = () => new Promise((_resolve, reject) => { fail = reject; });
  ctx.app._handleDetectedTrack(song('A'));
  ctx.pending.shift().resolve(PLAIN);
  await settle();
  assert.equal(ctx.app.lyricsStatus, 'plain');
  fail(new Error('broken'));
  await settle();
  assert.equal(ctx.app.lyricsStatus, 'plain');
  assert.equal(ctx.app.lyricsData, PLAIN);
  ctx.app.cleanupTimers();
});

test('when LRCLIB is down the other collections are asked, and when one of those is down the lookup is repeated', async () => {
  const down = makeApp();
  down.app.wordsWithoutBase = WORDS;
  down.app._handleDetectedTrack(song('A'));
  down.pending.shift().reject(new LyricsUnavailableError());
  await settle();
  assert.equal(down.app.lyricsStatus, 'synced');
  down.app.cleanupTimers();

  const unsure = makeApp();
  unsure.app.wordLyrics.find = async () => { throw new LyricsUnavailableError(); };
  unsure.app._handleDetectedTrack(song('A'));
  unsure.pending.shift().resolve(null);
  await settle();
  assert.equal(unsure.app.lyricsStatus, 'notFound');
  assert.ok(unsure.app.lookupRetryTimer, 'asked again later');
  unsure.app.cleanupTimers();
});

test('hiding and showing the bar during the word-by-word lookup starts it again', async () => {
  const ctx = makeApp();
  await playing(ctx, 'A');
  ctx.app._toggleVisible();
  assert.equal(ctx.wordLookups[0].signal.aborted, true);
  ctx.app._toggleVisible();
  assert.equal(ctx.wordLookups.length, 2);
  ctx.app.cleanupTimers();
});

test('Ctrl+Alt+P plays or pauses, and the tray shows the shortcut only when it works', () => {
  const keys = {};
  fakeElectron.globalShortcut.register = (accel, fn) => { keys[accel] = fn; return accel !== 'CommandOrControl+Shift+L'; };
  const { app } = makeApp();
  let toggles = 0;
  app.monitor = { togglePlayPause: () => { toggles++; return true; } };
  app._registerShortcuts();
  keys['CommandOrControl+Alt+P']();
  assert.equal(toggles, 1);
  const hint = /\((Ctrl\+Alt\+P|⌘⌥P)\)$/; // the label on Windows / on a Mac
  assert.match(app._withShortcut('trayPlayPause', 'play'), hint);
  assert.doesNotMatch(app._withShortcut('trayHideOverlay'), /\(.+\)$/, 'Ctrl+Shift+L was taken, so its hint goes');
  fakeElectron.globalShortcut.register = () => false;
  app._registerShortcuts();
  assert.doesNotMatch(app._withShortcut('trayPlayPause', 'play'), /\(.+\)$/);
  delete fakeElectron.globalShortcut.register;
});

test('when the player cannot be told to play or pause, the lyrics bar says so', () => {
  const { app } = makeApp();
  const notices = [];
  app._showOverlayNotice = (text) => notices.push(text);
  app.monitor = { togglePlayPause: () => true };
  app._togglePlayPause();
  assert.deepEqual(notices, []);
  app.monitor = { togglePlayPause: () => false };
  app._togglePlayPause();
  assert.deepEqual(notices, [app._t('playPauseFailed')]);
});

test('word-by-word colouring can be switched from the tray menu', () => {
  let menu = null;
  fakeElectron.Menu.buildFromTemplate = (t) => t;
  const { app } = makeApp();
  app.tray = { setToolTip: noop, setContextMenu: (m) => { menu = m; } };
  const find = (items) => items.flatMap((i) => [i, ...find(i.submenu || [])]);
  const item = () => find(menu).find((i) => i.label === app._t('toggleWordByWordTitle'));
  app._rebuildTrayMenu();
  assert.equal(item().checked, true);
  item().click();
  assert.equal(app.settings.wordByWord, false);
  assert.equal(item().checked, false, 'the menu shows the new state');
  delete fakeElectron.Menu.buildFromTemplate;
  app.cleanupTimers();
});

const UPDATE = { ok: true, hasUpdate: true, latestVersion: '9.0.0', currentVersion: '0.0.0', releaseUrl: 'https://example.com', installerAsset: { name: 'Setup.exe', isWindowsExe: true } };

test('there is one update dialog at most, and none while the update is downloading', async () => {
  const { app } = makeApp();
  const open = [];
  fakeElectron.dialog.showMessageBox = (options) => new Promise((resolve) => {
    const box = { resolve, closed: false };
    options.signal?.addEventListener('abort', () => { box.closed = true; resolve({ response: options.cancelId }); });
    open.push(box);
  });
  app.updateService = { checkForUpdates: async () => UPDATE };
  let windowsOpened = 0;
  app._openWelcomeWindow = () => { windowsOpened++; };
  try {
    for (let i = 0; i < 8; i++) { await app._checkForUpdates({ interactive: false }); await settle(); }
    assert.equal(open.length, 1, 'eight automatic checks, nobody answered');

    // Asked for by hand: the old one may be behind other windows, so it is replaced
    await app._checkForUpdates({ interactive: true });
    await settle();
    assert.deepEqual(open.map((box) => box.closed), [true, false]);
    assert.equal(app.settings.dismissedUpdateVersion, '', 'being replaced is not "Later"');

    open[1].resolve({ response: 2 });
    await settle();
    assert.equal(app.settings.dismissedUpdateVersion, '9.0.0');
    app.settings = { ...app.settings, dismissedUpdateVersion: '' };
    app.isDownloadingUpdate = true;
    await app._checkForUpdates({ interactive: false });
    assert.equal(windowsOpened, 0);
    await app._checkForUpdates({ interactive: true });
    assert.equal(open.length, 2, 'already downloading');
    assert.equal(windowsOpened, 1, 'asked by hand: shows how far it is');
  } finally {
    delete fakeElectron.dialog.showMessageBox;
    app.cleanupTimers();
  }
});

test('"Later" on the update dialog asks again after three days', async (t) => {
  const { app } = makeApp();
  let asked = 0;
  app._promptUpdateDialog = () => { asked++; };
  app.updateService = { checkForUpdates: async () => UPDATE };
  t.mock.timers.enable({ apis: ['Date'], now: 1_000_000_000_000 });
  app.settings = { ...app.settings, dismissedUpdateVersion: '9.0.0', dismissedUpdateAt: Date.now() };
  t.mock.timers.tick(2.9 * 24 * 3600 * 1000);
  await app._checkForUpdates({ interactive: false });
  assert.equal(asked, 0);
  t.mock.timers.tick(0.2 * 24 * 3600 * 1000);
  await app._checkForUpdates({ interactive: false });
  assert.equal(asked, 1);
});

test('the app closes for the installer only when that has really started', { skip: process.platform !== 'win32' }, async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  let quits = 0;
  fakeElectron.app.quit = () => { quits++; };
  try {
    const install = async (installer) => {
      const { app } = makeApp();
      app.updateInfo = UPDATE;
      app.updateService = { downloadWindowsInstaller: async () => installer };
      const result = await app._downloadAndInstallUpdate();
      t.mock.timers.tick(1000);
      return { app, result };
    };
    const gone = await install(path.join(userData, 'quarantined.exe')); // taken away by a virus scanner
    assert.equal(gone.result.ok, false);
    assert.equal(quits, 0);
    assert.equal(gone.app._buildPayload().updateProgress.state, 'error', 'the settings window can show it');
    assert.equal(gone.app.isDownloadingUpdate, false, 'can be tried again');

    const started = await install(path.join(process.env.SystemRoot, 'System32', 'rundll32.exe')); // does nothing by itself
    assert.equal(started.result.ok, true);
    assert.equal(quits, 1);
  } finally {
    fakeElectron.app.quit = noop;
  }
});

test('a disk image that cannot be opened is an error, not a finished update (macOS)', async () => {
  const platform = Object.getOwnPropertyDescriptor(process, 'platform');
  Object.defineProperty(process, 'platform', { ...platform, value: 'darwin' });
  try {
    const { app } = makeApp();
    app.updateInfo = { ...UPDATE, installerAsset: { name: 'App.dmg', isMacDmg: true } };
    app.updateService = { downloadMacDmg: async () => '/tmp/App.dmg' };
    fakeElectron.shell.openPath = async () => 'damaged';
    assert.deepEqual(await app._downloadAndInstallUpdate(), { ok: false, message: 'damaged' });
    assert.equal(app.updateProgress.state, 'error');
    fakeElectron.shell.openPath = async () => '';
    assert.equal((await app._downloadAndInstallUpdate()).ok, true);
    assert.equal(app.updateProgress, null);
  } finally {
    Object.defineProperty(process, 'platform', platform);
    delete fakeElectron.shell.openPath;
  }
});
