'use strict';

// Updating the app: whatever goes wrong, it ends, says so, and can be tried again.

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { UpdateService } = require('../src/main/updateService');
const { runPage } = require('./support/fakePage');

const SIZE = 2 * 1024 * 1024;
const body = () => { const b = Buffer.alloc(SIZE, 1); b.write('MZ'); return b; };
/** Piece by piece, as from a real network: an error of the disk comes long before the end. */
const inPieces = () => {
  const whole = body();
  let at = 0;
  return new ReadableStream({
    async pull(controller) {
      await new Promise((resolve) => { setTimeout(resolve, 5); });
      if (at >= SIZE) return controller.close();
      controller.enqueue(whole.subarray(at, (at += SIZE / 8)));
    }
  });
};
const KINDS = {
  downloadWindowsInstaller: { name: 'Setup.exe', isWindowsExe: true },
  downloadMacDmg: { name: 'App.dmg', isMacDmg: true }
};

function prepare(t, answer) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-update-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  t.mock.method(os, 'tmpdir', () => dir);
  t.mock.method(globalThis, 'fetch', async () => new Response(answer(), { headers: { 'content-length': String(SIZE) } }));
  return dir;
}

for (const [method, asset] of Object.entries(KINDS)) {
  const download = (onProgress) => new UpdateService()[method]({ ...asset, size: SIZE, downloadUrl: 'https://example.com/file' }, onProgress);

  test(`${method}: the file arrives whole, and the progress never goes back`, async (t) => {
    prepare(t, inPieces);
    const seen = [];
    const file = await download(({ pct }) => seen.push(pct));
    assert.deepEqual(fs.readFileSync(file), body());
    assert.deepEqual(seen, [...seen].sort((a, b) => a - b));
    assert.equal(seen.at(-1), 100);
  });

  test(`${method}: a file that cannot be written ends the download with an error`, { timeout: 10_000 }, async (t) => {
    const dir = prepare(t, inPieces);
    fs.mkdirSync(path.join(dir, asset.name)); // stands for "in use" and "disk full": opening it for writing fails
    await assert.rejects(download());
  });

  test(`${method}: an answer without content, or with something else, is an error and leaves nothing behind`, { timeout: 10_000 }, async (t) => {
    let answer = null;
    const dir = prepare(t, () => answer);
    const wrong = [null, Buffer.from('MZ too small'), ...(asset.isWindowsExe ? [Buffer.alloc(SIZE, '<html>')] : [])];
    for (answer of wrong) {
      await assert.rejects(download());
      assert.deepEqual(fs.readdirSync(dir), []);
    }
  });

  test(`${method}: a connection that breaks leaves no half file behind`, async (t) => {
    const dir = prepare(t, () => new ReadableStream({
      start(controller) { controller.enqueue(body().subarray(0, 1000)); },
      pull(controller) { controller.error(new Error('connection lost')); }
    }));
    await assert.rejects(download(), /connection lost/);
    assert.deepEqual(fs.readdirSync(dir), []);
  });
}

test('the settings window keeps showing how the update is going, whatever else changes', async () => {
  let push;
  let progress;
  const state = {
    settings: {}, track: null, i18n: new Proxy({}, { get: (_, key) => `<${String(key)}>` }),
    updateInfo: { ok: true, hasUpdate: true, latestVersion: '9.0.0', installerAsset: { isWindowsExe: true } }
  };
  const { byId } = runPage(path.join(__dirname, '..', 'src', 'renderer', 'welcome.js'), {
    onStateUpdate: (listener) => { push = listener; },
    onUpdateProgress: (listener) => { progress = listener; },
    installUpdate: async () => ({ ok: true, openedBrowser: true }),
    requestInitialState: async () => null,
    getEngineStatus: async () => ({ ready: true })
  });
  const shown = () => [byId('btnInstallUpdate').textContent, byId('btnInstallUpdate').disabled, byId('updateSub').textContent];
  const showing = (updateProgress, expected) => {
    progress(updateProgress);
    assert.deepEqual(shown(), expected, 'at once');
    push({ ...state, updateProgress });
    assert.deepEqual(shown(), expected, 'after the next state update, which comes about every second');
  };
  push({ ...state, updateProgress: null });
  assert.deepEqual(shown(), ['<btnUpdateNow>', false, '<updateBannerSub>']);
  showing({ state: 'downloading', pct: 40, text: '40%' }, ['<btnDownloadingPct>', true, '40%']);
  showing({ state: 'installing', pct: 100, text: 'starting' }, ['<btnInstalling>', true, 'starting']);
  showing({ state: 'error', text: 'disk full' }, ['<btnRetryUpdate>', false, 'disk full']);
  showing(null, ['<btnUpdateNow>', false, '<updateBannerSub>']);
  await byId('btnInstallUpdate').listeners.click();
  assert.deepEqual(shown(), ['<btnUpdateNow>', false, '<updateBannerSub>'], 'only the download page was opened');
});
