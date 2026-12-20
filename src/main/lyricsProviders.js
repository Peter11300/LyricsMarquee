'use strict';

/**
 * Fallback sources for time-synced lyrics, used only when LRCLIB has no synced version
 * (very common for Mandarin songs).
 *
 * ponytail: these are unofficial public endpoints and may change without notice. Every failure simply
 * means "no result" and the caller moves on to the next provider. HTTPS-only on purpose: Kugou / Kuwo
 * also work but only over plain http, which would leak what the user is listening to. Add them here
 * (same search/lyric shape) if that trade-off is ever accepted.
 */

const PROVIDER_TIMEOUT_MS = 6000;

async function fetchProviderJson(url, { headers = {}, signal } = {}) {
  const timeout = AbortSignal.timeout(PROVIDER_TIMEOUT_MS);
  const res = await fetch(url, {
    headers: { 'User-Agent': 'Mozilla/5.0', ...headers },
    signal: signal ? AbortSignal.any([signal, timeout]) : timeout
  });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

const query = (params) => new URLSearchParams(params).toString();
/** Both services refuse with HTTP 200 and an error code in the body. */
function checkCode(data, okCode) {
  if (data && data.code !== undefined && data.code !== okCode) throw new Error(`Refused with code ${data.code}`);
  return data;
}

const text = (value) => (typeof value === 'string' ? value : '');

/**
 * Each provider:
 *   search(keyword, getJson) -> [{ id, trackName, artistName, duration (seconds or null) }]
 *   lyric(candidate, getJson) -> raw LRC string ('' when none)
 * `getJson(url, headers)` is injected so tests never touch the network.
 */
const PROVIDERS = [
  {
    name: 'netease',
    async search(keyword, getJson) {
      const data = checkCode(await getJson(
        `https://music.163.com/api/search/get?${query({ s: keyword, type: '1', limit: '8' })}`,
        { Referer: 'https://music.163.com/' }
      ), 200);
      const songs = Array.isArray(data?.result?.songs) ? data.result.songs : [];
      return songs.filter((song) => song && song.id).map((song) => ({
        id: String(song.id),
        trackName: text(song.name),
        artistName: Array.isArray(song.artists) ? song.artists.map((a) => text(a && a.name)).join(' ').trim() : '',
        duration: Number.isFinite(song.duration) ? song.duration / 1000 : null
      }));
    },
    async lyric(candidate, getJson) {
      const data = await getJson(
        `https://music.163.com/api/song/lyric?${query({ id: candidate.id, lv: '1', kv: '1', tv: '-1' })}`,
        { Referer: 'https://music.163.com/' }
      );
      return text(data?.lrc?.lyric);
    }
  },
  {
    name: 'qq',
    async search(keyword, getJson) {
      const data = checkCode(await getJson(
        `https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg?${query({ format: 'json', key: keyword })}`,
        { Referer: 'https://y.qq.com/' }
      ), 0);
      const items = Array.isArray(data?.data?.song?.itemlist) ? data.data.song.itemlist : [];
      // This endpoint returns no duration; the caller checks the lyric length against the track instead.
      return items.filter((item) => item && item.mid).map((item) => ({
        id: String(item.mid),
        trackName: text(item.name),
        artistName: text(item.singer),
        duration: null
      }));
    },
    async lyric(candidate, getJson) {
      const data = await getJson(
        `https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?${query({ songmid: candidate.id, format: 'json', nobase64: '1' })}`,
        { Referer: 'https://y.qq.com/' }
      );
      return text(data?.lyric);
    }
  }
];

const isCreditText = (line) => !line || /[:：]/.test(line) || /^[©℗]/.test(line);

/**
 * These services pad the LRC with production credits ("作词 : xxx", "混音制作Mixed by：xxx", "©️…")
 * at the start and the end, and sometimes a "歌名 - 歌手" title line first. Strip those runs only at
 * the two ends, so a real lyric line that happens to contain a colon mid-song is kept.
 */
function stripCreditLines(rawLrc, trackName = '') {
  const lines = String(rawLrc || '')
    .split(/\r?\n/)
    .filter((line) => /^\[\d{1,3}:\d{2}/.test(line));
  const body = lines.map((line) => line.replace(/\[[^\]]*\]/g, '').trim());

  let start = 0;
  let end = lines.length;
  if (trackName && body[0] && body[0].includes(trackName) && /\s-\s/.test(body[0])) start = 1;
  while (start < end && isCreditText(body[start])) start++;
  while (end > start && isCreditText(body[end - 1])) end--;
  return lines.slice(start, end).join('\n');
}

module.exports = {
  PROVIDERS,
  fetchProviderJson,
  stripCreditLines
};
