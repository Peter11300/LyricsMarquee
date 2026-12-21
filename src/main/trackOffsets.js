'use strict';

// The lyric timing the user set for single songs: { "<title>::<length>": seconds }. The length tells versions of a song
// apart: "212.4s", or up to 1.5.0 in steps of five seconds ("42"). "0" = the browser had not reported it yet.

const SAME_LENGTH_SEC = 2; // players do not always report the same length for the same recording
const OLD_STEP_SEC = 5;
const OLD_TOLERANCE_SEC = 0.5;

const titleKey = (track) => `${(track.rawTitle || track.title || '').toLowerCase()}::`;

/** Every key that means this song, the surest first. */
function keysOf(offsets, track) {
  const title = titleKey(track);
  const entries = Object.keys(offsets)
    .filter((key) => key.startsWith(title) && /^\d+(\.\d+s)?$/.test(key.slice(title.length)))
    .map((key) => ({ key, isOld: !key.endsWith('s'), length: parseFloat(key.slice(title.length)) }));
  const unknown = entries.filter((e) => e.length === 0);
  // With several versions stored, guessing which one is playing would change the wrong one
  if (!(track.duration > 0)) return (unknown.length || entries.length !== 1 ? unknown : entries).map((e) => e.key);

  const known = entries.filter((e) => e.length > 0).map(({ key, isOld, length }) => {
    const away = Math.abs(track.duration - (isOld ? length * OLD_STEP_SEC : length));
    return isOld
      ? { key, isSame: away <= OLD_STEP_SEC / 2 + OLD_TOLERANCE_SEC, away: away + SAME_LENGTH_SEC }
      : { key, isSame: away <= SAME_LENGTH_SEC, away };
  });
  return [...known.filter((e) => e.isSame).sort((a, b) => a.away - b.away), ...unknown].map((e) => e.key);
}

/** @returns {number} seconds, 0 when nothing is stored for this song */
function getOffset(offsets, track) {
  const [key] = keysOf(offsets, track);
  return key ? Number(offsets[key]) || 0 : 0;
}

/** The list with the timing of this song set to `sec`; 0 removes it. The song set last comes last. */
function withOffset(offsets, track, sec) {
  const keys = keysOf(offsets, track);
  const others = Object.fromEntries(Object.entries(offsets).filter(([key]) => !keys.includes(key)));
  if (sec === 0) return others;
  const key = track.duration > 0 ? `${titleKey(track)}${track.duration.toFixed(1)}s` : keys[0] || `${titleKey(track)}0`;
  return { ...others, [key]: sec };
}

module.exports = { getOffset, withOffset };
