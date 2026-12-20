'use strict';

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { nameVariants, artistVariants, stripNoise, isCoverTitle, isLabelChannel } = require('./trackParser');
const { PROVIDERS, fetchProviderJson, stripCreditLines } = require('./lyricsProviders');

const LRCLIB_BASE = 'https://lrclib.net/api';
const USER_AGENT = `LyricsMarquee/${require('../../package.json').version} (https://github.com/Peter11300/LyricsMarquee)`;

// Fallback providers (see lyricsProviders.js) are tried in order when LRCLIB has no synced lyrics.
const LRCLIB_TIMEOUT_MS = 10000;
const MAX_LRCLIB_FAILURES = 2; // then it is treated as down for this song
const LRCLIB_AT_ONCE = 4; // for the last resort, when the song is probably nowhere
const MAX_LRCLIB_SEARCHES = 12;
const QUICK_PAIRS = 2; // readings of the title tried on LRCLIB before asking the fallback providers
const CONFIDENT_SCORE = 95;
const GOOD_SCORE = 70;
const MIN_SCORE = 30;
const FALLBACK_KEYWORDS = 5;
const FALLBACK_MIN_LINES = 5;
const FALLBACK_BUDGET_MS = 12000; // total time allowed for all fallback providers on one track
const FALLBACK_MAX_OVERRUN_SEC = 15; // synced lyrics may not run this much past the end of the track

let toTraditionalFn = (s) => s;
let toTraditionalCharsFn = (s) => s;
let toSimplifiedFn = (s) => s;

try {
  const OpenCC = require('opencc-js');
  toTraditionalFn = OpenCC.Converter({ from: 'cn', to: 'twp' }); // Taiwan wording too: 信息 → 資訊, 视频 → 影片
  toTraditionalCharsFn = OpenCC.Converter({ from: 'cn', to: 'tw' }); // characters only: how a title is written on LRCLIB
  toSimplifiedFn = OpenCC.Converter({ from: 'tw', to: 'cn' });
} catch (_) {
  // opencc-js optional fallback
}

function toTraditional(text) {
  if (!text) return text;
  try {
    return toTraditionalFn(text);
  } catch (_) {
    return text;
  }
}

function toTraditionalChars(text) {
  if (!text) return text;
  try {
    return toTraditionalCharsFn(text);
  } catch (_) {
    return text;
  }
}

function toSimplified(text) {
  if (!text) return text;
  try {
    return toSimplifiedFn(text);
  } catch (_) {
    return text;
  }
}

/**
 * Parse LRC formatted synced lyrics into sorted [{ time, text }] entries.
 */
function parseLRC(lrcText) {
  if (!lrcText || typeof lrcText !== 'string') return [];
  const entries = [];
  const timeTagRe = /\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]/g;

  for (const rawLine of lrcText.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;

    const times = [];
    let match;
    timeTagRe.lastIndex = 0;
    while ((match = timeTagRe.exec(line)) !== null) {
      const minutes = parseInt(match[1], 10);
      const seconds = parseInt(match[2], 10);
      let frac = 0;
      if (match[3]) {
        const fracStr = match[3];
        frac = parseInt(fracStr, 10) / Math.pow(10, fracStr.length);
      }
      times.push(minutes * 60 + seconds + frac);
    }

    if (times.length === 0) continue;

    const text = line
      .replace(timeTagRe, '')
      .replace(/<\d{1,3}:\d{2}(?:[.:]\d{1,3})?>/g, '')
      .trim();

    for (const time of times) {
      entries.push({ time, text });
    }
  }

  entries.sort((a, b) => a.time - b.time);

  const cleaned = [];
  for (const item of entries) {
    if (!item.text && cleaned.length > 0 && !cleaned[cleaned.length - 1].text) {
      continue;
    }
    cleaned.push(item);
  }
  return cleaned;
}

function normalizeForCompare(str) {
  return toSimplified(String(str || ''))
    .normalize('NFKC')
    .toLowerCase()
    .replace(/妳/g, '你')
    .replace(/[\s\p{P}\p{S}]+/gu, '');
}

function bestSimilarity(candParts, queryParts) {
  let best = 0;
  for (const cp of candParts) {
    for (const qp of queryParts) {
      if (cp === qp) return 1.0;
      if (cp.length >= 2 && qp.length >= 2 && (cp.includes(qp) || qp.includes(cp))) {
        const ratio = Math.min(cp.length, qp.length) / Math.max(cp.length, qp.length);
        best = Math.max(best, 0.55 + ratio * 0.35);
      }
    }
  }
  return best;
}

const normalizeAll = (names) => [...new Set(names.map(normalizeForCompare).filter(Boolean))];

function matchTextSimilarity(candidateStr, queryStr) {
  return bestSimilarity(normalizeAll(nameVariants(candidateStr)), normalizeAll(nameVariants(queryStr)));
}

function matchArtistSimilarity(candidateStr, queryStr) {
  return bestSimilarity(normalizeAll(artistVariants(candidateStr)), normalizeAll(artistVariants(queryStr)));
}

// Long enough to be meaningful when found inside a longer text
const isDistinctive = (norm) => norm.length >= (/[^\x00-\x7f]/.test(norm) ? 2 : 4);

/** Is this singer / song written somewhere in the video title or channel name? */
function isInContext(names, context) {
  return Boolean(context) && normalizeAll(names).some((n) => isDistinctive(n) && context.includes(n));
}

const SAME_RECORDING_SEC = 4;
const COVER_TOLERANCE_SEC = 12; // a cover keeps the song but rarely the exact length
const OTHER_VERSION_RE = /live|remix|instrumental|karaoke|伴奏|现场|現場|纯音乐|純音樂|dj\s|sped\s*up|slowed|acoustic/i;

/**
 * Score LRCLIB / fallback candidates strictly: a wrong lyric is worse than none.
 * The title must match one of the readings of the video title, and the singer must match that reading, be written in
 * the video title / channel (query.context), or the recording must be equally long (a cover uploaded by someone else).
 */
function scoreCandidate(candidate, query) {
  const hasSynced = Boolean(candidate.syncedLyrics && candidate.syncedLyrics.trim());
  const hasPlain = Boolean(candidate.plainLyrics && candidate.plainLyrics.trim());
  if (!hasSynced && !hasPlain && !candidate.instrumental) {
    return -100;
  }

  const pairs = [{ title: query.title || '', artist: query.artist || '' }, ...(query.alternates || [])]
    .filter((pair) => pair && pair.title);
  const context = query.context || '';
  const durationDiff = query.duration > 0 && candidate.duration > 0 ? Math.abs(query.duration - candidate.duration) : null;
  const artistInContext = isInContext(artistVariants(candidate.artistName), context);

  let base = -100;
  for (const pair of pairs) {
    const titleSim = matchTextSimilarity(candidate.trackName, pair.title);
    if (titleSim < 0.5) continue;
    // The "title" is this singer's name: we misread the video title, so any of their songs would seem to match
    if (matchArtistSimilarity(candidate.artistName, pair.title) >= 0.9
      && normalizeForCompare(candidate.trackName) !== normalizeForCompare(candidate.artistName)) continue;
    // "我們" inside "如果我們不曾相遇" is another song unless the length says otherwise
    if (titleSim < 0.73 && (durationDiff === null || durationDiff > SAME_RECORDING_SEC)) continue;

    let score = Math.round(titleSim * 50);
    const effectiveArtist = pair.artist || query.artist || '';
    const artistSim = effectiveArtist ? matchArtistSimilarity(candidate.artistName, effectiveArtist) : 0;
    if (artistSim >= 0.9 || artistInContext) score += 35;
    else if (artistSim >= 0.5) score += 20;
    else if (effectiveArtist || context) {
      // Another singer: only the same, distinctive title with the same length (or an unknown one)
      const titleIsASinger = pairs.some((p) => p.artist && matchArtistSimilarity(p.artist, pair.title) >= 0.9);
      const sameLength = durationDiff === null ? !(query.duration > 0) : durationDiff <= (query.isCover ? COVER_TOLERANCE_SEC : SAME_RECORDING_SEC);
      if (titleSim < 0.95 || normalizeForCompare(pair.title).length < 4 || titleIsASinger || !sameLength) score = -50;
      else score -= 15;
    }
    base = Math.max(base, score);
  }

  // Titles we could not take apart: both names are written in the title, in whatever order
  if (base < 0 && artistInContext && isInContext([candidate.trackName], context)
    && matchArtistSimilarity(candidate.artistName, candidate.trackName) < 0.5) {
    base = 70;
  }

  // Hard gate: MUST match the song title meaningfully (and pass artist check)!
  if (base < 0) return base;

  let score = base;
  if (hasSynced) score += 30;
  else if (hasPlain) score += 12;

  const versionNote = String(candidate.trackName || '').match(OTHER_VERSION_RE);
  if (versionNote && context && !context.includes(normalizeForCompare(versionNote[0]))) score -= 12;

  if (durationDiff !== null) {
    if (durationDiff <= 4) score += 20;
    else if (durationDiff <= 12) score += 10;
    else if (durationDiff <= 30) score += 4;
    // Note: Do not heavily penalize >30s diff because YouTube Official MVs often have intros/outros!
  }

  return score;
}

/**
 * "A - B" does not say which one is the singer, and some titles cannot be taken apart at all, but the record that was
 * found knows both names.
 * @returns {{ artist: string, title: string } | null} the right names when the first reading was not, else null
 */
function correctReading(record, query, convert) {
  // Some records are copied from a video title themselves: "RADWIMPS - KANATAHALUKA [Official Music Video]"
  const found = stripNoise(record.trackName) || record.trackName;
  const song = found.includes(' - ') && isInContext([found.split(' - ')[0]], normalizeForCompare(record.artistName)) ? found.slice(found.indexOf(' - ') + 3) : found;
  const titleFits = (title) => Math.max(matchTextSimilarity(song, title), matchTextSimilarity(record.trackName, title), matchTextSimilarity(song.split(/\s+-\s+/)[0], title)) >= 0.9;
  const allSingers = normalizeForCompare(record.artistName);
  const singerFits = (artist) => matchArtistSimilarity(record.artistName, artist) >= 0.9 || isInContext(artistVariants(artist || ''), allSingers);
  const sameSinger = singerFits(query.artist);
  if (titleFits(query.title) && sameSinger) return null;

  // Another singer but the right song is a cover, unless the "singer" is only the label that uploaded it
  const uploader = normalizeForCompare(query.artist) === normalizeForCompare(query.uploader) && isLabelChannel(query.uploader);
  const namedInTitle = isInContext(artistVariants(record.artistName), query.context);
  if (titleFits(query.title) && query.artist && !uploader && (query.isCover || !namedInTitle)) return null;

  // As written in the video title when one of the other readings fits, otherwise as the database writes it
  const right = (query.alternates || []).find((pair) => pair.artist && titleFits(pair.title) && singerFits(pair.artist));
  if (right) return { artist: right.artist, title: right.title };
  // "《動畫名》 AIZO 中文翻唱 Cover by 計畫通行": the uploader sings, the record knows which words are the song
  if (!sameSinger && !namedInTitle) return query.isCover && query.artist && isInContext([song], query.context) ? { artist: query.artist, title: convert(song) } : null;
  const names = nameVariants(song);
  const written = names.find((name) => isInContext([name], query.context)) || names[0];
  return {
    artist: sameSinger ? query.artist : convert(record.artistName),
    title: titleFits(query.title) ? query.title : convert(written)
  };
}

function formatLyricsResult(record, convertTraditional) {
  const conv = convertTraditional ? toTraditional : (s) => s;
  const rawSynced = record.syncedLyrics ? conv(record.syncedLyrics) : null;
  const rawPlain = record.plainLyrics ? conv(record.plainLyrics) : null;

  const syncedLines = rawSynced ? parseLRC(rawSynced) : [];
  const plainLines = rawPlain
    ? rawPlain.split(/\r?\n/).map((l) => l.trim()).filter(Boolean)
    : [];

  return {
    trackName: conv(record.trackName || ''),
    artistName: conv(record.artistName || ''),
    duration: record.duration || null,
    instrumental: Boolean(record.instrumental),
    syncedLyrics: rawSynced,
    plainLyrics: rawPlain,
    syncedLines,
    plainLines,
    hasSynced: syncedLines.length > 0,
    hasPlain: plainLines.length > 0
  };
}

/** What a lookup knows about the track, as scoreCandidate wants it. */
function buildQuery(track) {
  return {
    title: track.title || '',
    artist: track.artist || '',
    duration: track.duration || null,
    alternates: track.alternates || [],
    // What the video itself says, to check candidates against
    // (a manual search is the user's own words: typing only the song name must accept any singer)
    context: track.rawTitle && !track.isManual ? normalizeForCompare(`${track.rawTitle} ${track.rawArtist || ''}`) : '',
    searchText: track.rawTitle ? stripNoise(track.rawTitle).slice(0, 60) : '',
    isCover: isCoverTitle(track.rawTitle),
    uploader: track.isManual ? '' : track.rawArtist || ''
  };
}

function throwIfAborted(signal) {
  if (signal && signal.aborted) throw Object.assign(new Error('Aborted'), { name: 'AbortError' });
}

/** Nothing was found, but a source could not be asked, so this is not "the song has no lyrics". */
class LyricsUnavailableError extends Error {
  constructor() {
    super('A lyrics source could not be reached');
    this.name = 'LyricsUnavailableError';
  }
}

class LyricsService {
  constructor(options = {}) {
    this.cacheDir = options.cacheDir || null;
    this.providers = options.providers || PROVIDERS;
    this.memoryCache = new Map();
    this.rateLimitUntil = 0;
    if (this.cacheDir) {
      try {
        fs.mkdirSync(this.cacheDir, { recursive: true });
      } catch (_) {}
    }
  }

  _cacheKey(track) {
    const raw = `v4::${(track.artist || '').toLowerCase()}::${(track.title || '').toLowerCase()}::${Math.round((track.duration || 0) / 10)}`;
    return crypto.createHash('sha1').update(raw).digest('hex');
  }

  _readCache(key) {
    if (this.memoryCache.has(key)) {
      return this.memoryCache.get(key);
    }
    if (!this.cacheDir) return undefined;
    const file = path.join(this.cacheDir, `${key}.json`);
    if (!fs.existsSync(file)) return undefined;
    try {
      const data = JSON.parse(fs.readFileSync(file, 'utf8'));
      this.memoryCache.set(key, data);
      return data;
    } catch (_) {
      return undefined;
    }
  }

  _writeCache(key, record) {
    this.memoryCache.set(key, record);
    if (!this.cacheDir) return;
    try {
      const file = path.join(this.cacheDir, `${key}.json`);
      fs.writeFileSync(file, JSON.stringify(record), 'utf8');
    } catch (_) {}
  }

  clearMemoryCache() {
    this.memoryCache.clear();
  }

  async _fetchJson(url, signal) {
    if (Date.now() < this.rateLimitUntil) {
      const err = new Error('LRCLIB rate limited (cooldown active)');
      err.isRateLimit = true;
      throw err;
    }

    const timeout = AbortSignal.timeout(LRCLIB_TIMEOUT_MS);
    const res = await fetch(url, {
      headers: {
        'User-Agent': USER_AGENT,
        'Accept': 'application/json'
      },
      signal: signal ? AbortSignal.any([signal, timeout]) : timeout
    });
    if (res.status === 404) return null;
    if (res.status === 429) {
      const retryAfterHeader = res.headers && typeof res.headers.get === 'function'
        ? res.headers.get('retry-after')
        : null;
      const retryAfterSec = Math.min(60, Math.max(5, parseInt(retryAfterHeader || '15', 10) || 15));
      this.rateLimitUntil = Date.now() + retryAfterSec * 1000;
      const err = new Error(`LRCLIB HTTP 429 (Retry-After: ${retryAfterSec}s)`);
      err.isRateLimit = true;
      throw err;
    }
    if (!res.ok) {
      throw new Error(`LRCLIB HTTP ${res.status}`);
    }
    return res.json();
  }

  // Seam for tests: every fallback-provider request goes through here.
  _fetchFallbackJson(url, options) {
    return fetchProviderJson(url, options);
  }

  /**
   * Ask one fallback provider for synced lyrics. Returns an LRCLIB-shaped record or null.
   * Candidates pass the same scoreCandidate gate as LRCLIB (a same-title song by another artist is rejected),
   * then the fetched lyrics themselves are checked: enough timed lines, and not longer than the track.
   */
  async _fetchProviderSynced(provider, query, signal, deadline) {
    const getJson = (url, headers) => this._fetchFallbackJson(url, { headers, signal });
    const pairs = [{ artist: query.artist, title: query.title }, ...(query.alternates || [])].filter((pair) => pair && pair.title);
    const keywords = [...new Set([...pairs.map((pair) => `${pair.artist || ''} ${pair.title}`.trim()), query.searchText || '']
      .filter(Boolean).map(toSimplified))];
    // Search engines rank by popularity, so word order does not matter: "歌名 歌手" repeats "歌手 歌名"
    const distinct = keywords.filter((k, i) => keywords.findIndex((o) => [...o].sort().join('') === [...k].sort().join('')) === i);
    const tried = new Set();

    for (const keyword of distinct.slice(0, FALLBACK_KEYWORDS)) {
      if (Date.now() > deadline) return null;
      // Search results carry no lyrics yet; score title / artist / duration as a synced candidate
      // (scoreCandidate rejects lyric-less records) and verify the real lyrics after fetching them.
      const ranked = (await provider.search(keyword, getJson))
        .map((candidate) => ({ ...candidate, score: scoreCandidate({ ...candidate, syncedLyrics: '[pending]' }, query) }))
        .filter((candidate) => candidate.score >= MIN_SCORE && !tried.has(candidate.id))
        .sort((x, y) => y.score - x.score);

      for (const best of ranked.slice(0, 2)) {
        tried.add(best.id);
        const syncedLyrics = stripCreditLines(await provider.lyric(best, getJson), best.trackName);
        const parsed = parseLRC(syncedLyrics);
        if (parsed.length < FALLBACK_MIN_LINES) continue;
        const lastTime = parsed[parsed.length - 1].time;
        if (query.duration && lastTime > query.duration + FALLBACK_MAX_OVERRUN_SEC) continue;

        return {
          trackName: best.trackName,
          artistName: best.artistName,
          duration: best.duration,
          instrumental: false,
          syncedLyrics,
          plainLyrics: null
        };
      }
    }
    return null;
  }

  /** @returns {Promise<{ record: object | null, complete: boolean }>} complete: every provider really answered */
  async _fetchFallbackSynced(query, signal) {
    const deadline = Date.now() + FALLBACK_BUDGET_MS;
    let complete = true;
    for (const provider of this.providers) {
      try {
        const record = await this._fetchProviderSynced(provider, query, signal, deadline);
        if (record) return { record, complete };
      } catch (err) {
        // The caller cancelled (track changed): propagate. Anything else (timeout, HTTP error,
        // changed API shape) just means this provider has no answer; try the next one.
        throwIfAborted(signal);
        complete = false;
      }
      if (Date.now() > deadline) return { record: null, complete: false };
    }
    return { record: null, complete };
  }

  /**
   * @returns lyrics, or null when every source answered and none has the song
   * @throws {LyricsUnavailableError} nothing found, but a source was down or refused: worth asking again later
   */
  async fetchLyrics(track, { convertTraditional = true, bypassCache = false, signal } = {}) {
    let bestRecord = null;
    let complete = true; // false once a source could not be asked
    let lrclibReachable = true;
    let lrclibFailures = 0;
    const noteLrclibFailure = (err) => {
      throwIfAborted(signal);
      complete = false;
      lrclibFailures++;
      if ((err && err.isRateLimit) || lrclibFailures >= MAX_LRCLIB_FAILURES) lrclibReachable = false;
    };
    const primaryQuery = buildQuery(track);
    const present = (record) => ({ ...formatLyricsResult(record, convertTraditional), reading: correctReading(record, primaryQuery, convertTraditional ? toTraditional : (x) => x) });

    const key = this._cacheKey(track);
    if (!bypassCache) {
      const cached = this._readCache(key);
      if (cached !== undefined) return cached ? present(cached) : null;
    }

    // One search per reading of the title, in both scripts (LRCLIB does not match 簡體 with 繁體)
    const seen = new Set();
    const attemptsFor = (pairs) => pairs.flatMap(({ artist, title }) => {
      if (!title) return [];
      const text = `${artist || ''} ${title}`.trim();
      return [text, toSimplified(text), toTraditionalChars(text)];
    }).filter((q) => q && !seen.has(q) && seen.add(q));

    let bestScore = -Infinity;
    const consider = (record, bonus = 0) => {
      const score = scoreCandidate(record, primaryQuery) + bonus;
      if (score > bestScore) {
        bestScore = score;
        bestRecord = record;
      }
    };
    let searches = 0;
    const searchLrclib = async (texts, goodEnough, atOnce) => {
      for (let i = 0; i < texts.length && lrclibReachable && searches < MAX_LRCLIB_SEARCHES; i += atOnce) {
        const batch = texts.slice(i, i + Math.min(atOnce, MAX_LRCLIB_SEARCHES - searches));
        searches += batch.length;
        const answers = await Promise.allSettled(batch.map((q) => this._fetchJson(`${LRCLIB_BASE}/search?${new URLSearchParams({ q })}`, signal)));
        for (const { reason, value } of answers) {
          if (reason) noteLrclibFailure(reason);
          const items = Array.isArray(value) ? value : [];
          // Same name and length, different singers: the singer most records agree on
          const agreeing = (item) => items.filter((other) => normalizeForCompare(other.artistName) === normalizeForCompare(item.artistName)
            && normalizeForCompare(other.trackName) === normalizeForCompare(item.trackName)).length;
          for (const item of items) {
            consider(item, Math.min(agreeing(item), 5) / 10);
          }
        }
        if (bestRecord && bestRecord.syncedLyrics && bestScore >= goodEnough) break;
      }
    };
    // Remembered for good only when it is certain: every source answered, or it is synced and of the right length
    const finish = (record) => {
      const isRightLength = !(primaryQuery.duration > 0 && record.duration > 0) || Math.abs(primaryQuery.duration - record.duration) <= COVER_TOLERANCE_SEC;
      if (complete || (record.syncedLyrics && isRightLength)) this._writeCache(key, record);
      return present(record);
    };

    const pairs = [{ artist: primaryQuery.artist, title: primaryQuery.title }, ...primaryQuery.alternates].filter((p) => p && p.title);
    const distinctPairs = pairs.filter((p, i) => pairs.findIndex((o) => `${o.artist}|${o.title}` === `${p.artist}|${p.title}`) === i);

    const quick = attemptsFor(distinctPairs.slice(0, QUICK_PAIRS));
    // "A - B" may be read either way, and some records have the two names swapped: then the exact lookup alone is not
    // trusted, and the first search goes out together with it so that it costs no extra waiting
    const eitherWay = normalizeForCompare(primaryQuery.artist) !== normalizeForCompare(primaryQuery.uploader)
      && primaryQuery.alternates.some((alt) => alt.artist === primaryQuery.title && alt.title === primaryQuery.artist);
    const lookUpExact = async () => {
      const params = new URLSearchParams({ track_name: primaryQuery.title, artist_name: primaryQuery.artist });
      if (track.album) params.set('album_name', track.album);
      if (track.duration > 0) params.set('duration', String(Math.round(track.duration)));
      try {
        return await this._fetchJson(`${LRCLIB_BASE}/get?${params}`, signal);
      } catch (err) {
        noteLrclibFailure(err);
        return null;
      }
    };
    if (primaryQuery.title && primaryQuery.artist) {
      const [exact] = await Promise.all([lookUpExact(), eitherWay ? searchLrclib(quick.splice(0, 1), CONFIDENT_SCORE, 1) : null]);
      if (exact && exact.syncedLyrics && !eitherWay) return finish(exact);
      if (exact && (exact.syncedLyrics || exact.plainLyrics || exact.instrumental)) consider(exact);
    }
    if (!(bestRecord && bestRecord.syncedLyrics && bestScore >= CONFIDENT_SCORE)) await searchLrclib(quick, CONFIDENT_SCORE, 1);
    const settled = Boolean(bestRecord && bestScore >= GOOD_SCORE && (bestRecord.syncedLyrics || bestRecord.instrumental));
    // A cover found under the original singer has the right words but the wrong timing
    const isOtherRecording = settled && primaryQuery.isCover && primaryQuery.duration > 0 && bestRecord.duration > 0
      && Math.abs(primaryQuery.duration - bestRecord.duration) > COVER_TOLERANCE_SEC;
    if (settled && !isOtherRecording) return finish(bestRecord);

    // LRCLIB has nothing good, or only untimed text: the fallback providers know most Mandarin songs
    const { record: fallback, complete: fallbackComplete } = await this._fetchFallbackSynced(primaryQuery, signal);
    complete = complete && fallbackComplete;
    if (fallback && (!settled || scoreCandidate(fallback, primaryQuery) > bestScore)) return finish(fallback);
    if (settled) return finish(bestRecord);

    await searchLrclib(attemptsFor([
      ...distinctPairs.slice(QUICK_PAIRS),
      { artist: '', title: primaryQuery.title },
      { artist: '', title: primaryQuery.searchText }
    ]), GOOD_SCORE, LRCLIB_AT_ONCE);
    if (bestRecord && bestScore >= MIN_SCORE) return finish(bestRecord);
    if (!complete) throw new LyricsUnavailableError();

    this.memoryCache.set(key, null);
    return null;
  }
}

module.exports = {
  LyricsService,
  LyricsUnavailableError,
  USER_AGENT,
  buildQuery,
  normalizeForCompare,
  parseLRC,
  scoreCandidate,
  matchTextSimilarity,
  formatLyricsResult,
  toTraditional,
  toSimplified
};
