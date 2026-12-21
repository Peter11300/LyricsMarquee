'use strict';

// Settings and lyric timings cannot be downloaded again: nothing that goes wrong with the files may lose them.

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { readUserFile, writeUserFile } = require('../src/main/userFile');

const withFile = (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lm-files-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return path.join(dir, 'settings.json');
};
const failure = (code) => Object.assign(new Error(code), { code });

test('what was saved is read back, and a file that is not there is no error', (t) => {
  const file = withFile(t);
  assert.equal(readUserFile(file), null);
  writeUserFile(file, { fontSize: 32 });
  assert.deepEqual(readUserFile(file), { fontSize: 32 });
});

test('a file cut off at any place is replaced by its backup', (t) => {
  const file = withFile(t);
  const saved = { fontSize: 32, ignoredSources: ['VLC'], name: '設定' };
  writeUserFile(file, saved);
  const whole = fs.readFileSync(file);
  for (let length = 0; length < whole.length; length++) {
    fs.writeFileSync(file, whole.subarray(0, length));
    assert.deepEqual(readUserFile(file), saved, `cut off after ${length} bytes`);
  }
});

test('the first start after an update already makes a backup of the old file', (t) => {
  const file = withFile(t);
  fs.writeFileSync(file, '{"fontSize":32}'); // as written up to 1.5.0
  readUserFile(file);
  fs.writeFileSync(file, '');
  assert.deepEqual(readUserFile(file), { fontSize: 32 });
});

test('a full disk leaves the file as it was, and says so', (t) => {
  const file = withFile(t);
  writeUserFile(file, { fontSize: 32 });
  const write = fs.writeFileSync;
  t.mock.method(fs, 'writeFileSync', (target, data, options) => { // the file is emptied first, then there is no room
    write(target, '', options);
    throw failure('ENOSPC');
  });
  assert.throws(() => writeUserFile(file, { fontSize: 21 }), { code: 'ENOSPC' });
  t.mock.restoreAll();
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), { fontSize: 32 }, 'the file itself, not only its backup');
  assert.deepEqual(fs.readdirSync(path.dirname(file)).filter((name) => name.endsWith('.tmp')), []);
});

test('a file that another program holds for a moment is waited for, and for long is read from the backup', (t) => {
  const file = withFile(t);
  writeUserFile(file, { fontSize: 32 });
  const read = fs.readFileSync;
  let locked = 3;
  t.mock.method(fs, 'readFileSync', (target, ...rest) => {
    if (target === file && locked-- > 0) throw failure('EBUSY');
    return read(target, ...rest);
  });
  assert.deepEqual(readUserFile(file), { fontSize: 32 });
  assert.ok(locked < 0, 'the file itself was read in the end');
  locked = Infinity;
  const errors = [];
  assert.deepEqual(readUserFile(file, (err) => errors.push(err.code)), { fontSize: 32 });
  assert.deepEqual(errors, ['EBUSY']);
});

test('no room for the backup does not make a good file unreadable', (t) => {
  const file = withFile(t);
  fs.writeFileSync(file, '{"fontSize":32}');
  t.mock.method(fs, 'writeFileSync', () => { throw failure('ENOSPC'); });
  const errors = [];
  assert.deepEqual(readUserFile(file, (err) => errors.push(err.code)), { fontSize: 32 });
  assert.deepEqual(errors, ['ENOSPC']);
});

test('a file that is gone is read from its backup', (t) => {
  const file = withFile(t);
  writeUserFile(file, { fontSize: 32 });
  fs.rmSync(file); // quarantined, or deleted by mistake
  assert.deepEqual(readUserFile(file), { fontSize: 32 });
});

test('a file that is locked and has no backup is an error, not "nothing saved yet"', (t) => {
  const file = withFile(t);
  fs.writeFileSync(file, '{"fontSize":32}');
  const read = fs.readFileSync;
  t.mock.method(fs, 'readFileSync', (target, ...rest) => { if (target === file) throw failure('EBUSY'); return read(target, ...rest); });
  assert.throws(() => readUserFile(file), { code: 'EBUSY' });
});

test('what is saved is on the disk before the old file goes, and a file that cannot be replaced is written in place', (t) => {
  const file = withFile(t);
  writeUserFile(file, { fontSize: 32 });
  const write = fs.writeFileSync;
  const rename = fs.renameSync;
  const written = [];
  let locked = 2;
  t.mock.method(fs, 'writeFileSync', (target, text, options) => { written.push([path.basename(target), options.flush]); write(target, text, options); });
  t.mock.method(fs, 'renameSync', (from, to) => { if (to === file && locked-- > 0) throw failure('EPERM'); rename(from, to); });
  writeUserFile(file, { fontSize: 21 });
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), { fontSize: 21 });
  assert.deepEqual(written, [['settings.json.bak.tmp', true], ['settings.json.tmp', true]], 'locked for a moment: still replaced as a whole');

  locked = Infinity; // a backup program that has it open: may be written, not replaced
  writeUserFile(file, { fontSize: 26 });
  t.mock.restoreAll();
  assert.deepEqual(JSON.parse(fs.readFileSync(file, 'utf8')), { fontSize: 26 });
  assert.deepEqual(fs.readdirSync(path.dirname(file)).sort(), ['settings.json', 'settings.json.bak']);
});

test('a backup that is locked does not keep the file itself from being saved', (t) => {
  const file = withFile(t);
  writeUserFile(file, { fontSize: 32 });
  const rename = fs.renameSync;
  t.mock.method(fs, 'renameSync', (from, to) => { if (to.endsWith('.bak')) throw failure('EPERM'); rename(from, to); });
  writeUserFile(file, { fontSize: 21 });
  assert.deepEqual(readUserFile(file), { fontSize: 21 });
});
