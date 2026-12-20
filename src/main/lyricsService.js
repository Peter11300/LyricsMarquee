'use strict';

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { splitBilingualParts } = require('./trackParser');
const { PROVIDERS, fetchProviderJson, stripCreditLines } = require('./lyricsProviders');

const LRCLIB_BASE = 'https://lrclib.net/api';
const USER_AGENT = `LyricsMarquee/${require('../../package.json').version} (https://github.com/Peter11300/LyricsMarquee)`;

// Fallback providers (see lyricsProviders.js) are tried in order when LRCLIB has no synced lyrics.
const FALLBACK_MIN_LINES = 5;
const FALLBACK_BUDGET_MS = 12000; // total time allowed for all fallback providers on one track
const FALLBACK_MAX_OVERRUN_SEC = 15; // synced lyrics may not run this much past the end of the track

let toTraditionalFn = (s) => s;
let toSimplifiedFn = (s) => s;

try {
  const OpenCC = require('opencc-js');
  toTraditionalFn = OpenCC.Converter({ from: 'cn', to: 'tw' });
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

function findActiveLineIndex(lines, currentSeconds) {
  if (!lines || lines.length === 0 || currentSeconds == null) return -1;
  let lo = 0;
  let hi = lines.length - 1;
  let ans = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].time <= currentSeconds + 0.08) {
      ans = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return ans;
}

function normalizeForCompare(str) {
  return toSimplified(String(str || ''))
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]+/gu, '');
}

function matchTextSimilarity(candidateStr, queryStr) {
  if (!candidateStr || !queryStr) return 0;
  const candParts = splitBilingualParts(candidateStr).map(normalizeForCompare).filter(Boolean);
  const queryParts = splitBilingualParts(queryStr).map(normalizeForCompare).filter(Boolean);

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

/**
 * Score LRCLIB search candidates strictly:
 * Rejects unrelated songs (title similarity == 0) so we never show wrong lyrics!
 */
function scoreCandidate(candidate, query) {
  const hasSynced = Boolean(candidate.syncedLyrics && candidate.syncedLyrics.trim());
  const hasPlain = Boolean(candidate.plainLyrics && candidate.plainLyrics.trim());
  if (!hasSynced && !hasPlain && !candidate.instrumental) {
    return -100;
  }

  const pairs = [{ title: query.title || '', artist: query.artist || '' }];
  if (Array.isArray(query.alternates)) {
    for (const alt of query.alternates) {
      if (alt && alt.title) {
        pairs.push({ title: alt.title, artist: alt.artist || '' });
      }
    }
  }

  let bestBaseScore = -100;
  for (const pair of pairs) {
    const titleSim = matchTextSimilarity(candidate.trackName, pair.title);
    if (titleSim < 0.5) continue;

    let baseScore = Math.round(titleSim * 50);
    const effectiveArtist = pair.artist || query.artist || '';
    if (effectiveArtist) {
      const artistSim = matchTextSimilarity(candidate.artistName, effectiveArtist);
      if (artistSim >= 0.9) baseScore += 35;
      else if (artistSim >= 0.5) baseScore += 20;
      else {
        // Artist didn't match at all — only allow if title is exact AND reasonably distinctive (>= 4 chars)
        const normTitle = normalizeForCompare(pair.title);
        if (titleSim < 0.95 || normTitle.length < 4) {
          baseScore = -50;
        } else {
          baseScore -= 15;
        }
      }
    }

    if (baseScore > bestBaseScore) {
      bestBaseScore = baseScore;
    }
  }

  // Hard gate: MUST match the song title meaningfully (and pass artist check)!
  if (bestBaseScore < 0) {
    return bestBaseScore;
  }

  let score = bestBaseScore;

  if (hasSynced) score += 30;
  else if (hasPlain) score += 12;

  if (typeof query.duration === 'number' && query.duration > 0 && typeof candidate.duration === 'number') {
    const diff = Math.abs(query.duration - candidate.duration);
    if (diff <= 4) score += 20;
    else if (diff <= 12) score += 10;
    else if (diff <= 30) score += 4;
    // Note: Do not heavily penalize >30s diff because YouTube Official MVs often have intros/outros!
  }

  return score;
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

class LyricsService {
  constructor(options = {}) {
    this.cacheDir = options.cacheDir || null;
    this.memoryCache = new Map();
    this.rateLimitUntil = 0;
    if (this.cacheDir) {
      try {
        fs.mkdirSync(this.cacheDir, { recursive: true });
      } catch (_) {}
    }
  }

  _cacheKey(track) {
    const raw = `v3::${(track.artist || '').toLowerCase()}::${(track.title || '').toLowerCase()}::${Math.round((track.duration || 0) / 10)}`;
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

    const res = await fetch(url, {
      headers: {
        'User-Agent': USER_AGENT,
        'Accept': 'application/json'
      },
      signal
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
    const pairs = [{ artist: query.artist, title: query.title }, ...(query.alternates || [])]
      .filter((pair) => pair && pair.title)
      .slice(0, 3);
    const seen = new Set();

    for (const pair of pairs) {
      if (Date.now() > deadline) return null;
      const keyword = toSimplified(`${pair.artist || ''} ${pair.title}`.trim());
      if (seen.has(keyword)) continue;
      seen.add(keyword);

      let best = null;
      for (const candidate of await provider.search(keyword, getJson)) {
        // Search results carry no lyrics yet; score title / artist / duration as a synced candidate
        // (scoreCandidate rejects lyric-less records) and verify the real lyrics after fetching them.
        const score = scoreCandidate({ ...candidate, syncedLyrics: '[pending]' }, query);
        if (score >= 30 && (!best || score > best.score)) best = { ...candidate, score };
      }
      if (!best) continue;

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
    return null;
  }

  async _fetchFallbackSynced(query, signal) {
    const deadline = Date.now() + FALLBACK_BUDGET_MS;
    for (const provider of PROVIDERS) {
      if (Date.now() > deadline) break;
      try {
        const record = await this._fetchProviderSynced(provider, query, signal, deadline);
        if (record) return record;
      } catch (err) {
        // The caller cancelled (track changed): propagate. Anything else (timeout, HTTP error,
        // changed API shape) just means this provider has no answer; try the next one.
        if (signal && signal.aborted) throw err;
      }
    }
    return null;
  }

  async fetchLyrics(track, { convertTraditional = true, bypassCache = false, signal } = {}) {
    const key = this._cacheKey(track);
    if (!bypassCache) {
      const cached = this._readCache(key);
      if (cached !== undefined) {
        return cached ? formatLyricsResult(cached, convertTraditional) : null;
      }
    }

    let bestRecord = null;
    const primaryQuery = {
      title: track.title || '',
      artist: track.artist || '',
      duration: track.duration || null,
      alternates: track.alternates || []
    };

    // Stage 1: Exact /api/get when both title & artist exist
    if (primaryQuery.title && primaryQuery.artist) {
      const params = new URLSearchParams({
        track_name: primaryQuery.title,
        artist_name: primaryQuery.artist
      });
      if (track.album) params.set('album_name', track.album);
      if (track.duration && track.duration > 0) params.set('duration', String(Math.round(track.duration)));

      try {
        const exact = await this._fetchJson(`${LRCLIB_BASE}/get?${params.toString()}`, signal);
        if (exact && (exact.syncedLyrics || exact.plainLyrics || exact.instrumental)) {
          if (exact.syncedLyrics) {
            this._writeCache(key, exact);
            return formatLyricsResult(exact, convertTraditional);
          }
          bestRecord = exact;
        }
      } catch (err) {
        if (err && err.name === 'AbortError') throw err;
        if (err && err.isRateLimit) return null;
      }
    }

    // Build prioritized search attempts
    const attempts = [];
    const seen = new Set();
    const pushAttempt = (paramsObj) => {
      const qs = new URLSearchParams(paramsObj).toString();
      if (!qs || seen.has(qs)) return;
      seen.add(qs);
      attempts.push(qs);
    };

    const addPairAttempts = (artist, title) => {
      if (title && artist) {
        pushAttempt({ track_name: title, artist_name: artist });
        pushAttempt({ q: `${artist} ${title}` });
      } else if (title) {
        pushAttempt({ q: title });
      }
      const sTitle = toSimplified(title);
      const sArtist = toSimplified(artist);
      if (sTitle !== title || sArtist !== artist) {
        if (sTitle && sArtist) {
          pushAttempt({ track_name: sTitle, artist_name: sArtist });
          pushAttempt({ q: `${sArtist} ${sTitle}` });
        } else if (sTitle) {
          pushAttempt({ q: sTitle });
        }
      }
    };

    addPairAttempts(primaryQuery.artist, primaryQuery.title);

    if (Array.isArray(track.alternates)) {
      for (const alt of track.alternates) {
        addPairAttempts(alt.artist || '', alt.title || '');
      }
    }

    // Fallback: search by track_name alone (still strictly gated by scoreCandidate!)
    if (primaryQuery.title) {
      pushAttempt({ track_name: primaryQuery.title });
      const sTitle = toSimplified(primaryQuery.title);
      if (sTitle !== primaryQuery.title) {
        pushAttempt({ track_name: sTitle });
      }
    }

    let bestScore = bestRecord ? scoreCandidate(bestRecord, primaryQuery) : -Infinity;

    for (const qs of attempts.slice(0, 16)) {
      try {
        const list = await this._fetchJson(`${LRCLIB_BASE}/search?${qs}`, signal);
        if (!Array.isArray(list) || list.length === 0) continue;

        for (const item of list) {
          const sc = scoreCandidate(item, primaryQuery);
          if (sc > bestScore) {
            bestScore = sc;
            bestRecord = item;
          }
        }
        // High-confidence synced hit -> stop early
        if (bestRecord && bestRecord.syncedLyrics && bestScore >= 95) {
          break;
        }
      } catch (err) {
        if (err && err.name === 'AbortError') throw err;
        if (err && err.isRateLimit) return null;
      }
    }

    const lrclibHit = bestRecord && bestScore >= 30 ? bestRecord : null;

    // LRCLIB has nothing, or only untimed text: try the fallback providers for a synced version before settling.
    if (!lrclibHit || (!lrclibHit.syncedLyrics && !lrclibHit.instrumental)) {
      const fallback = await this._fetchFallbackSynced(primaryQuery, signal);
      if (fallback) {
        this._writeCache(key, fallback);
        return formatLyricsResult(fallback, convertTraditional);
      }
    }

    if (lrclibHit) {
      this._writeCache(key, lrclibHit);
      return formatLyricsResult(lrclibHit, convertTraditional);
    }

    this.memoryCache.set(key, null);
    return null;
  }
}

module.exports = {
  LyricsService,
  parseLRC,
  findActiveLineIndex,
  scoreCandidate,
  matchTextSimilarity,
  formatLyricsResult,
  toTraditional,
  toSimplified
};
