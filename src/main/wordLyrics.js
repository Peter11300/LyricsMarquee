'use strict';

/**
 * Lyrics that say when every single word is sung, for colouring them one after another.
 *
 * Sources, in this order (all three allow use by an open-source app; see SECURITY.md):
 *   amll    github.com/amll-dev/amll-ttml-db   the index is downloaded and searched on this computer
 *   lrclib  lrclib.net                         `lyricsfile` of records marked hasWordSync
 *   unison  unison.betterlyrics.org            must be credited together with the submitter
 *
 * A line is { time, end, text, words }, `words` being [{ time, end, text }] whose texts add up to the line, or null.
 */

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { nameVariants } = require('./trackParser');
const { LyricsUnavailableError, USER_AGENT, buildQuery, normalizeForCompare, scoreCandidate } = require('./lyricsService');

const AMLL_BASE = 'https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main';
const UNISON_BASE = 'https://unison.betterlyrics.org';
const TIMEOUT_MS = 10000;
const INDEX_MAX_AGE_MS = 24 * 3600 * 1000;
const INDEX_RETRY_MS = 15 * 60 * 1000; // when it could not be downloaded
const INDEX_MAX_BYTES = 20 * 1024 * 1024; // 2 MB in 2026
const LYRICS_MAX_BYTES = 1024 * 1024; // the longest seen are 0.1 MB
const LOOKUP_BUDGET_MS = 12000; // all sources together
const CACHE_MAX_AGE_MS = 7 * 24 * 3600 * 1000; // corrections and removals at the sources must reach us
const MIN_SCORE = 70;
const MAX_TRIES = 3; // versions of one song looked at per source
const MIN_LINES = 5;
const MAX_LINES = 1000;
const MAX_UNITS_PER_WORD = 1.5; // above this, only whole phrases are timed
const MIN_UNITS_PER_WORD = 0.5; // below this, a script whose words we cannot count
const MIN_WORD_LINES = 0.8;
const MAX_OVERRUN_SEC = 5;

// --- Reading the files ---

const ENTITIES = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };
const decode = (text) => text.replace(/&(?:#(\d+)|#x([0-9a-f]+)|(\w+));/gi, (all, dec, hex, name) => {
  if (name) return ENTITIES[name] || all;
  const code = dec ? Number(dec) : parseInt(hex, 16);
  return code <= 0x10ffff ? String.fromCodePoint(code) : all;
});

/** "1:02:03.25", "02:03.25", "3.25" or "3.25s" in seconds, NaN when it is something else. */
function parseClock(value) {
  if (!/^(?:\d+:){0,2}\d+(?:\.\d+)?s?$/.test(value || '')) return NaN;
  return value.replace('s', '').split(':').reduce((sum, part) => sum * 60 + Number(part), 0);
}

const attribute = (tag, name) => (tag.match(new RegExp(`\\s${name}="([^"]*)"`)) || [])[1];

/** Words without surrounding spaces at both ends of the line; null when their times make no sense. */
function makeLine(time, end, rawText, rawWords) {
  let words = rawWords.filter((w) => w.text);
  if (words.length) {
    words = words.map((w, i) => {
      const text = i === 0 ? w.text.trimStart() : w.text;
      return { ...w, text: i === words.length - 1 ? text.trimEnd() : text };
    }).filter((w) => w.text);
  }
  const usable = words.length > 0 && words.every((w, i) => Number.isFinite(w.time) && w.end >= w.time && (i === 0 || w.time >= words[i - 1].time));
  const text = words.length ? words.map((w) => w.text).join('') : rawText.trim();
  const start = usable ? words[0].time : time;
  return { time: start, end: end >= start ? end : usable ? words.at(-1).end : start + 3, text, words: usable ? words : null };
}

const sortLines = (lines) => lines.filter((l) => Number.isFinite(l.time) && l.text).sort((a, b) => a.time - b.time);

/**
 * TTML as written by AMLL and Unison. Translations, romanisation and background vocals are left out.
 * Anybody can submit these files: every step takes time in proportion to the length, whatever is in them.
 */
function parseTtml(ttml) {
  if (typeof ttml !== 'string') return [];
  const lines = [];
  for (const piece of ttml.split('</p>').slice(0, -1)) {
    const from = Math.max(piece.lastIndexOf('<p '), piece.lastIndexOf('<p\n'));
    const to = piece.indexOf('>', from);
    if (from < 0 || to < 0) continue;
    if (lines.length >= MAX_LINES) return [];
    const tag = piece.slice(from + 2, to);
    const inner = piece.slice(to + 1);
    const words = [];
    let plain = '';
    const open = []; // spans we are inside of
    for (const [, closing, attrs, chars] of inner.matchAll(/<(\/?)span\b([^<>]*)>|([^<]+)/g)) {
      if (chars === undefined) {
        if (closing) open.pop();
        else if (!attrs.endsWith('/')) open.push({ role: attribute(attrs, 'ttm:role'), time: parseClock(attribute(attrs, 'begin')), end: parseClock(attribute(attrs, 'end')) });
        continue;
      }
      if (open.some((span) => span.role)) continue;
      const text = decode(chars);
      const isLayout = !text.trim() && text.includes('\n'); // line breaks between the tags of a formatted file
      if (isLayout) continue;
      plain += text;
      const span = open.at(-1);
      const last = words.at(-1);
      if (span && Number.isFinite(span.time) && Number.isFinite(span.end)) words.push({ time: span.time, end: span.end, text });
      else if (last) words[words.length - 1] = { ...last, text: last.text + text };
    }
    lines.push(makeLine(parseClock(attribute(tag, 'begin')), parseClock(attribute(tag, 'end')), plain, words));
  }
  return sortLines(lines);
}

/** A YAML text on one line; undefined for notations LRCLIB does not write (blocks, escapes). */
function yamlText(value) {
  if (/^'(?:[^']|'')*'$/.test(value)) return value.slice(1, -1).replace(/''/g, "'");
  return /^["'|>&*!]/.test(value) ? undefined : value;
}

/**
 * LRCLIB's `lyricsfile`.
 * ponytail: reads exactly the YAML that LRCLIB writes and refuses the file otherwise; take a YAML package if it varies.
 */
function parseLyricsfile(yaml) {
  if (typeof yaml !== 'string') return [];
  const entries = [];
  let inLines = false;
  for (const row of yaml.split(/\r?\n/)) {
    if (/^\S/.test(row) && !row.startsWith('- ')) {
      inLines = row === 'lines:';
      continue;
    }
    if (!inLines || !row.trim()) continue;
    const item = row.match(/^(\s*)- text: ?(.*)$/);
    if (item) {
      const text = yamlText(item[2]);
      if (text === undefined || entries.length > MAX_LINES) return [];
      if (!item[1]) entries.push({ text, words: [] });
      else if (entries.length) entries.at(-1).words.push({ text });
      else return [];
      continue;
    }
    const number = row.match(/^(\s+)(start_ms|end_ms): (\d+)$/);
    if (number && entries.length) {
      const target = number[1].length > 2 ? entries.at(-1).words.at(-1) : entries.at(-1);
      if (!target) return [];
      target[number[2]] = Number(number[3]) / 1000;
    } else if (!/^\s+words:/.test(row)) {
      return [];
    }
  }
  return sortLines(entries.map((line, i) => {
    const lastStart = line.words.length ? line.words.at(-1).start_ms : line.start_ms;
    const end = line.end_ms ?? entries[i + 1]?.start_ms ?? lastStart + 1;
    const words = line.words.map((w, j) => ({ time: w.start_ms, end: w.end_ms ?? line.words[j + 1]?.start_ms ?? Math.max(end, w.start_ms), text: w.text }));
    return makeLine(line.start_ms, end, line.text, words);
  }));
}

// --- Judging them ---

/** Chinese and Japanese are sung by the character, everything else by the word. Scripts without spaces cannot be counted. */
const countUnits = (text) => (text.match(/[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]|(?:(?![\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}])[\p{L}\p{M}\p{N}'’])+/gu) || []).length;

/** Many files are labelled word-by-word although each "word" is half a sentence. */
function isWordLevel(lines) {
  const timed = lines.filter((l) => l.words);
  if (timed.length < MIN_LINES || timed.length < lines.length * MIN_WORD_LINES) return false;
  const words = timed.flatMap((l) => l.words);
  const average = words.reduce((sum, w) => sum + countUnits(w.text), 0) / words.length;
  return average >= MIN_UNITS_PER_WORD && average <= MAX_UNITS_PER_WORD;
}

const MAX_OFFSET_SEC = 60;
const SAME_OFFSET_SEC = 1;
const MIN_FITTING = 0.4;
const MAX_MISSES_IN_A_ROW = 3; // single lines differ between any two sources, a whole verse does not
const IGNORED_OFFSET_SEC = 0.7; // line times are often this inaccurate themselves

/** How the line starts: sources cut the same lyrics into lines of different length. */
function lineStart(text) {
  const norm = normalizeForCompare(text);
  return norm.slice(0, /[^\x00-\x7f]/.test(norm) ? 4 : 10);
}

/** How many `true` stand next to each other at most. */
function longestRun(flags) {
  let longest = 0;
  let run = 0;
  for (const flag of flags) {
    run = flag ? run + 1 : 0;
    longest = Math.max(longest, run);
  }
  return longest;
}

/** Seconds to add to `lines` so that they run together with `base`, null when they are not the same recording. */
function findOffset(lines, base) {
  const starts = new Map();
  for (const line of base) {
    const key = lineStart(line.text);
    if (key) starts.set(key, [...(starts.get(key) || []), line.time]);
  }
  const timesOf = lines.map((line) => starts.get(lineStart(line.text)) || []);
  // Every pair of equal lines votes for an offset; repeated choruses vote for wrong ones too, but never as often
  const votes = lines.flatMap((line, i) => timesOf[i].map((time) => ({ i, diff: time - line.time })))
    .filter((v) => Math.abs(v.diff) <= MAX_OFFSET_SEC)
    .sort((a, b) => a.diff - b.diff);
  let best = [];
  let bestCount = 0;
  for (let from = 0, to = 0; from < votes.length; from++) {
    while (to < votes.length && votes[to].diff - votes[from].diff <= SAME_OFFSET_SEC) to++;
    const group = votes.slice(from, to);
    const count = new Set(group.map((v) => v.i)).size;
    if (count > bestCount) {
      best = group;
      bestCount = count;
    }
  }
  const sung = base.filter((l) => l.text && !/[:：]/.test(l.text)); // "作詞：…" is not sung
  if (bestCount < Math.max(4, Math.min(lines.length, sung.length) * MIN_FITTING)) return null;
  const offset = best[Math.floor(best.length / 2)].diff;

  // Another arrangement: some verse is at another time. Only a part of the song: some verse is missing.
  const elsewhere = lines.map((line, i) => ({ line, times: timesOf[i] })).filter(({ times }) => times.length)
    .map(({ line, times }) => !times.some((time) => Math.abs(time - line.time - offset) <= 2 * SAME_OFFSET_SEC));
  const missing = sung.map(({ time }) => !lines.some((l) => l.time + offset - 2 <= time && time <= l.end + offset + 2));
  return longestRun(elsewhere) <= MAX_MISSES_IN_A_ROW && longestRun(missing) <= MAX_MISSES_IN_A_ROW ? offset : null;
}

const shiftLines = (lines, sec) => (sec === 0 ? lines : lines.map((l) => ({
  ...l, time: l.time + sec, end: l.end + sec, words: l.words && l.words.map((w) => ({ ...w, time: w.time + sec, end: w.end + sec }))
})));

/** The words of `line` in its converted `text` of another length. Words that became one ("互联" + "网") stay together. */
function cutLikeBefore(line, text, convert) {
  const words = [];
  let start = 0; // where the next word begins in the converted text
  let from = 0; // the first word not in the result yet
  let read = 0;
  line.words.forEach((word, i) => {
    read += word.text.length;
    const before = convert(line.text.slice(0, read));
    const isCut = before.length > start && before + convert(line.text.slice(read)) === text;
    if (!isCut) return;
    words.push({ ...line.words[from], end: word.end, text: text.slice(start, before.length) });
    start = before.length;
    from = i + 1;
  });
  return words;
}

/** Convert the script of a line as a whole (the right character depends on its neighbours) and cut it up again. */
function convertLine(line, convert) {
  const text = convert(line.text);
  if (!line.words) return { ...line, text };
  if (text.length !== line.text.length) return { ...line, text, words: cutLikeBefore(line, text, convert) };
  let at = 0;
  return { ...line, text, words: line.words.map((w) => ({ ...w, text: text.slice(at, (at += w.text.length)) })) };
}

/** The lines as they fit the recording that is playing, or null. `base` = line lyrics already known to be right. */
function fitLines(lines, base, duration) {
  if (!isWordLevel(lines)) return null;
  const known = base && base.syncedLines && base.syncedLines.length ? base.syncedLines : null;
  if (!known) return duration > 0 && lines.at(-1).time > duration + MAX_OVERRUN_SEC ? null : lines;
  const offset = findOffset(lines, known);
  if (offset === null) return null;
  return shiftLines(lines, Math.abs(offset) <= IGNORED_OFFSET_SEC ? 0 : offset);
}

const BREAK_SEC = 5;

/** Empty lines for the parts without singing, as line lyrics have them; the last line would stay on screen otherwise. */
const withBreaks = (lines) => lines.flatMap((line, i) => {
  const next = lines[i + 1];
  const end = line.words ? line.words.at(-1).end : line.end;
  return next && next.time - end > BREAK_SEC ? [line, { time: end + 1, end: next.time, text: '', words: null }] : [line];
});

// --- The sources ---

/** The body as text, or an error as soon as it is longer than anything we expect. */
async function readLimited(res, maxBytes) {
  const chunks = [];
  let size = 0;
  for await (const chunk of res.body) {
    size += chunk.length;
    if (size > maxBytes) throw new Error('Answer too large');
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString('utf8');
}

/** [file, names, artists] of one row of the AMLL song list, null when it is not one. */
function readIndexRow(row) {
  try {
    const { metadata, rawLyricFile } = JSON.parse(row);
    const { musicName, artists } = Object.fromEntries(metadata);
    const areTexts = (list) => Array.isArray(list) && list.length > 0 && list.every((x) => typeof x === 'string');
    return /^[\w-]+\.ttml$/.test(rawLyricFile) && areTexts(musicName) && areTexts(artists) ? [rawLyricFile, musicName, artists] : null;
  } catch (_) {
    return null; // one unreadable entry does not spoil the list
  }
}

const sha1 = (text) => crypto.createHash('sha1').update(text).digest('hex');

function abortError() {
  return Object.assign(new Error('Aborted'), { name: 'AbortError' });
}

class WordLyricsService {
  /** @param {{ cacheDir?: string, fetchLrclib: (url: string, signal?: AbortSignal) => Promise<any> }} options */
  constructor({ cacheDir = null, fetchLrclib }) {
    this.cacheDir = cacheDir;
    this.fetchLrclib = fetchLrclib;
    this.index = null; // { checkedAt, byName }
    this.indexLoading = null;
    this.indexFailedAt = -Infinity;
  }

  // Seam for tests: everything except LRCLIB goes through here.
  async _fetch(url, { signal, etag, maxBytes = LYRICS_MAX_BYTES } = {}) {
    const timeout = AbortSignal.timeout(TIMEOUT_MS);
    const res = await fetch(url, {
      headers: { 'User-Agent': USER_AGENT, ...(etag ? { 'If-None-Match': etag } : {}) },
      signal: signal ? AbortSignal.any([signal, timeout]) : timeout
    });
    if (!res.ok && res.status !== 404 && res.status !== 304) throw new Error(`HTTP ${res.status}`);
    return { status: res.status, text: res.ok ? await readLimited(res, maxBytes) : '', etag: res.headers.get('etag') || '' };
  }

  _readJson(name) {
    if (!this.cacheDir) return null;
    try {
      return JSON.parse(fs.readFileSync(path.join(this.cacheDir, name), 'utf8'));
    } catch (_) {
      return null; // not there yet, or damaged: downloaded again
    }
  }

  _writeJson(name, value) {
    if (!this.cacheDir) return;
    try {
      fs.mkdirSync(this.cacheDir, { recursive: true });
      fs.writeFileSync(path.join(this.cacheDir, name), JSON.stringify(value), 'utf8');
    } catch (_) {} // only a cache
  }

  /** The list of all AMLL songs, about a day old. Not tied to one song, so changing the song does not cancel it. */
  _loadIndex() {
    const isFresh = this.index && Date.now() - this.index.checkedAt < INDEX_MAX_AGE_MS;
    const failedLately = Date.now() - this.indexFailedAt < INDEX_RETRY_MS;
    if (isFresh || (this.index && failedLately)) return Promise.resolve(this.index);
    if (failedLately) return Promise.reject(new Error('The AMLL song list could not be downloaded'));
    this.indexLoading ??= this._refreshIndex().finally(() => { this.indexLoading = null; });
    return this.indexLoading;
  }

  async _refreshIndex() {
    const stored = this._readJson('amll-index.json');
    const old = stored && Array.isArray(stored.songs) && stored.songs.length ? stored : null;
    if (old && Date.now() - old.checkedAt < INDEX_MAX_AGE_MS) return this._useIndex(old);
    try {
      const res = await this._fetch(`${AMLL_BASE}/metadata/raw-lyrics-index.jsonl`, { etag: old ? old.etag : '', maxBytes: INDEX_MAX_BYTES });
      const songs = res.status === 304 && old ? old.songs : res.text.split('\n').map(readIndexRow).filter(Boolean);
      // A login page, an error page or half a file
      if (!songs.length || (old && songs.length < old.songs.length / 2)) throw new Error('Not the AMLL song list');
      const fresh = { checkedAt: Date.now(), etag: res.status === 304 ? old.etag : res.etag, songs };
      const index = this._useIndex(fresh);
      this._writeJson('amll-index.json', fresh);
      return index;
    } catch (err) {
      this.indexFailedAt = Date.now();
      if (!old) throw err;
      return this._useIndex(old); // an older list is better than none
    }
  }

  _useIndex({ checkedAt, songs }) {
    const byName = new Map();
    for (const song of songs) {
      for (const name of new Set(song[1].flatMap(nameVariants).map(normalizeForCompare).filter(Boolean))) {
        byName.set(name, [...(byName.get(name) || []), song]);
      }
    }
    this.index = { checkedAt, byName };
    return this.index;
  }

  async _fromAmll(query, signal) {
    const { byName } = await this._loadIndex();
    if (signal && signal.aborted) throw abortError();
    const titles = [query.title, ...query.alternates.map((a) => a.title)];
    const songs = new Set(titles.flatMap(nameVariants).map(normalizeForCompare).flatMap((name) => byName.get(name) || []));
    const ranked = [...songs].map(([file, names, artists]) => ({
      file,
      score: Math.max(...names.flatMap((trackName) => artists.map((artistName) => scoreCandidate({ trackName, artistName, syncedLyrics: '[words]' }, query))))
    })).filter((c) => c.score >= MIN_SCORE).sort((a, b) => b.score - a.score || parseInt(b.file, 10) - parseInt(a.file, 10));
    const files = await Promise.all(ranked.slice(0, MAX_TRIES).map((c) => this._fetch(`${AMLL_BASE}/raw-lyrics/${c.file}`, { signal })));
    return files.map((res) => ({ lines: parseTtml(res.text), credit: null }));
  }

  async _fromLrclib(query, signal) {
    const params = new URLSearchParams({ track_name: query.title, artist_name: query.artist });
    const records = await this.fetchLrclib(`https://lrclib.net/api/search?${params}`, signal);
    return (Array.isArray(records) ? records : [])
      .filter((r) => r && r.hasWordSync && scoreCandidate({ ...r, syncedLyrics: '[words]' }, query) >= MIN_SCORE)
      .map((r) => ({ lines: parseLyricsfile(r.lyricsfile), credit: null }));
  }

  async _fromUnison(query, signal) {
    const res = await this._fetch(`${UNISON_BASE}/lyrics?${new URLSearchParams({ song: query.title, artist: query.artist })}`, { signal });
    if (res.status === 404) return [];
    const { data } = JSON.parse(res.text);
    if (!data || data.format !== 'ttml' || scoreCandidate({ trackName: data.song, artistName: data.artist, syncedLyrics: '[words]' }, query) < MIN_SCORE) return [];
    const { displayName, keyId } = data.submitter || {};
    // Wording and links as their terms ask for
    const credit = {
      text: `Lyrics from Unison${displayName ? ` · submitted by ${displayName}` : ''}`,
      url: `${UNISON_BASE}/song/${encodeURIComponent(data.videoId || '')}`,
      submitterUrl: keyId ? `${UNISON_BASE}/curator/${encodeURIComponent(keyId)}` : ''
    };
    return [{ lines: parseTtml(data.lyrics), credit }];
  }

  /**
   * @param base the line lyrics that were found (formatLyricsResult), or null when there are none
   * @returns {Promise<{ lines, credit: { text, url, submitterUrl } | null, source: string } | null>} null = no source has them
   * @throws {LyricsUnavailableError} none found, but a source could not be asked
   */
  async find(track, base, { signal, bypassCache = false, convert = (s) => s } = {}) {
    const ownQuery = buildQuery(track);
    const query = base && base.trackName && !ownQuery.alternates.some((a) => a.title === base.trackName && a.artist === base.artistName)
      ? { ...ownQuery, alternates: [...ownQuery.alternates, { title: base.trackName, artist: base.artistName }] }
      : ownQuery;
    if (!query.title || !query.artist) return null;

    const present = ({ lines, credit, source }) => {
      const fitting = fitLines(lines, base, query.duration);
      if (!fitting) return null;
      const converted = withBreaks(fitting).map((l) => convertLine(l, convert));
      const { end } = converted.at(-1);
      return { source, credit, lines: credit ? [...converted, { time: end + 0.5, end: end + 5, text: credit.text, words: null }] : converted };
    };

    const id = `${query.artist}::${query.title}::${Math.round((query.duration || 0) / 10)}`.toLowerCase();
    const cacheName = `words-v1-${sha1(id)}.json`;
    // "None" may only mean that nothing fits these line lyrics; with better ones it is worth asking again
    const checkedWith = sha1(JSON.stringify((base && base.syncedLines) || []));
    const cached = bypassCache ? null : this._readJson(cacheName);
    if (cached && Date.now() - cached.savedAt < CACHE_MAX_AGE_MS) {
      if (!cached.found && cached.checkedWith === checkedWith) return null;
      if (cached.found) try {
        const shown = present(cached.found);
        if (shown) return shown;
      } catch (_) {} // written by another version, or damaged: asked for again
    }

    const budget = AbortSignal.timeout(LOOKUP_BUDGET_MS);
    const limit = signal ? AbortSignal.any([signal, budget]) : budget;
    let complete = true;
    for (const [source, ask] of [['amll', this._fromAmll], ['lrclib', this._fromLrclib], ['unison', this._fromUnison]]) {
      try {
        for (const candidate of await ask.call(this, query, limit)) {
          const found = { ...candidate, source };
          const shown = present(found);
          if (!shown) continue;
          this._writeJson(cacheName, { savedAt: Date.now(), found });
          return shown;
        }
      } catch (err) {
        if (signal && signal.aborted) throw abortError();
        complete = false; // a source that is down only means: ask the next one
      }
      if (signal && signal.aborted) throw abortError();
    }
    if (!complete) throw new LyricsUnavailableError();
    this._writeJson(cacheName, { savedAt: Date.now(), found: null, checkedWith });
    return null;
  }
}

module.exports = { WordLyricsService, parseTtml, parseLyricsfile, isWordLevel, findOffset, convertLine };
