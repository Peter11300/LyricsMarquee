'use strict';

// Settings and lyric timings: small JSON files that, unlike a cache, cannot be downloaded again. They are written
// next to the old file and then swapped in, so there is a whole file at every moment, and kept twice.

const fs = require('fs');
const path = require('path');

const LOCKED = new Set(['EBUSY', 'EPERM', 'EACCES']); // held by a virus scanner or a backup program
const LOCK_TRIES = 10;
const LOCK_WAIT_MS = 50;

const backupOf = (file) => `${file}.bak`;
const pause = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

function whileLocked(action) {
  for (let tries = 1; ; tries++) {
    try {
      return action();
    } catch (err) {
      if (!LOCKED.has(err.code) || tries >= LOCK_TRIES) throw err;
      pause(LOCK_WAIT_MS);
    }
  }
}

function replaceFile(file, text, { flush = false } = {}) {
  const fresh = `${file}.tmp`;
  try {
    fs.writeFileSync(fresh, text, { encoding: 'utf8', flush });
    whileLocked(() => fs.renameSync(fresh, file));
  } catch (err) {
    fs.rmSync(fresh, { force: true });
    throw err;
  }
}

function parseFile(file) {
  const text = whileLocked(() => fs.readFileSync(file, 'utf8'));
  const value = JSON.parse(text);
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error(`${path.basename(file)} holds no settings`);
  return { value, text };
}

/** @returns {object | null} null when there is no such file, or neither it nor its backup can be read */
function readUserFile(file, onError = () => {}) {
  try {
    const { value, text } = parseFile(file);
    try {
      if (!fs.existsSync(backupOf(file))) replaceFile(backupOf(file), text);
    } catch (err) {
      onError(err); // the file itself is fine
    }
    return value;
  } catch (err) {
    if (err.code === 'ENOENT') return null;
    onError(err);
  }
  try {
    return parseFile(backupOf(file)).value;
  } catch (err) {
    onError(err);
    return null;
  }
}

/** @throws when it could not be saved; the file is then what it was before */
function writeUserFile(file, value) {
  const text = JSON.stringify(value, null, 2);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  replaceFile(file, text, { flush: true }); // on the disk before the old one goes, in case the power does
  replaceFile(backupOf(file), text);
}

module.exports = { readUserFile, writeUserFile };
