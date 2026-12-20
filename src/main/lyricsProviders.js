'use strict';

/**
 * Extra sources for time-synced lyrics, asked only when LRCLIB has no synced version.
 *
 * Empty on purpose: NetEase Cloud Music and QQ Music were used up to 1.3.0, but their terms do not allow third-party
 * software to use the service or to copy whole lyrics. Only add a source whose terms allow this use.
 *
 * Each source:
 *   search(keyword, getJson) -> [{ id, trackName, artistName, duration (seconds or null) }]
 *   lyric(candidate, getJson) -> raw LRC string ('' when none)
 * `getJson(url, headers)` is injected so tests never touch the network.
 */
const PROVIDERS = [];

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

const isCreditText = (line) => !line || /[:：]/.test(line) || /^[©℗]/.test(line);

/**
 * Lyrics services pad the LRC with production credits ("作词 : xxx", "混音制作Mixed by：xxx", "©️…")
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
