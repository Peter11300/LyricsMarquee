'use strict';

// Settings and lyric timings: small JSON files that, unlike a cache, cannot be downloaded again. They are written
// next to the old file and then swapped in, so there is a whole file at every moment, and kept twice.

const fs = require('fs');
const path = require('path');

const LOCKED = new Set(['EBUSY', 'EPERM', 'EACCES']); // held by a virus scanner or a backup program
const LOCK_WAIT_MS = 50;
const READ_TRIES = 10;
const REPLACE_TRIES = 3;

const backupOf = (file) => `${file}.bak`;
const pause = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

function whileLocked(maxTries, action) {
  for (let tries = 1; ; tries++) {
    try {
      return action();
    } catch (err) {
      if (!LOCKED.has(err.code) || tries >= maxTries) throw err;
      pause(LOCK_WAIT_MS);
    }
  }
}

function replaceFile(file, text) {
  const fresh = `${file}.tmp`;
  try {
    fs.writeFileSync(fresh, text, { encoding: 'utf8', flush: true }); // on the disk before the old one goes, in case the power does
    whileLocked(REPLACE_TRIES, () => fs.renameSync(fresh, file));
  } catch (err) {
    fs.rmSync(fresh, { force: true });
    throw err;
  }
}

function parseFile(file) {
  const text = whileLocked(READ_TRIES, () => fs.readFileSync(file, 'utf8'));
  const value = JSON.parse(text);
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error(`${path.basename(file)} holds no settings`);
  return { value, text };
}

/**
 * @param {(err: Error) => void} onError told about problems that lose nothing
 * @returns {object | null} null when nothing usable was ever saved
 * @throws when there is a file, but another program does not let us read it: do not save over it
 */
function readUserFile(file, onError = () => {}) {
  let problem;
  try {
    const { value, text } = parseFile(file);
    try {
      if (!fs.existsSync(backupOf(file))) replaceFile(backupOf(file), text);
    } catch (err) {
      onError(err); // the file itself is fine
    }
    return value;
  } catch (err) {
    problem = err;
  }
  try {
    const { value } = parseFile(backupOf(file));
    onError(problem);
    return value;
  } catch (err) {
    if (LOCKED.has(problem.code)) throw problem;
    if (problem.code !== 'ENOENT') onError(problem);
    return null;
  }
}

/** @throws when it could not be saved; what was saved before is then still there */
function writeUserFile(file, value) {
  const text = JSON.stringify(value, null, 2);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  try {
    replaceFile(backupOf(file), text);
  } catch (err) {
    if (!LOCKED.has(err.code)) throw err; // locked: an older backup is still a whole one
  }
  try {
    replaceFile(file, text);
  } catch (err) {
    if (!LOCKED.has(err.code)) throw err;
    fs.writeFileSync(file, text, 'utf8'); // open in a program that allows writing but not replacing; the backup is whole
  }
}

module.exports = { readUserFile, writeUserFile };
