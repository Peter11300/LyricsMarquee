'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const { parseTrackMetadata, isLikelyNonMusic } = require('../src/main/trackParser');
const { LyricsService, parseLRC, findActiveLineIndex, scoreCandidate, toTraditional, toSimplified } = require('../src/main/lyricsService');
const { MvSyncService, buildRegionsFromChunks, mapMvElapsedToSongTime, computeTitleOverlap } = require('../src/main/mvSyncService');
const { isNewerVersion, pickInstallerAsset } = require('../src/main/updateService');
const { MESSAGES, detectSystemLanguage, resolveLanguage, t } = require('../src/shared/i18n');
const { createTrayIconPng } = require('../src/main/trayIcon');

test('parseTrackMetadata parses YouTube CJK bracketed MV titles (tab title only)', () => {
  const res = parseTrackMetadata('周杰倫 Jay Chou【晴天 Sunny Day】Official Music Video - YouTube');
  assert.equal(res.artist, '周杰倫');
  assert.equal(res.title, '晴天');
});

test('parseTrackMetadata parses YouTube CJK bracketed MV titles when media-control/GSMTC also passes artist', () => {
  const res = parseTrackMetadata('艾怡良 Eve Ai《給朱利安》Official Music Video', '艾怡良 Eve Ai');
  assert.equal(res.artist, '艾怡良');
  assert.equal(res.title, '給朱利安');
});

test('parseTrackMetadata overrides record-label channel artist on YouTube MV', () => {
  const res = parseTrackMetadata('周杰倫 Jay Chou【告白氣球 Love Confession】Official MV', '杰威爾音樂 JVR Music');
  assert.equal(res.artist, '周杰倫');
  assert.equal(res.title, '告白氣球');
});

test('parseTrackMetadata parses YouTube English Artist - Song MV titles', () => {
  const res = parseTrackMetadata('(3) Ed Sheeran - Shape of You (Official Music Video) - YouTube');
  assert.equal(res.artist, 'Ed Sheeran');
  assert.equal(res.title, 'Shape of You');
});

test('parseTrackMetadata parses Japanese 「」 quoted titles', () => {
  const res = parseTrackMetadata('YOASOBI「アイドル」 Official Music Video - YouTube');
  assert.equal(res.artist, 'YOASOBI');
  assert.equal(res.title, 'アイドル');
});

test('parseTrackMetadata cleans Spotify metadata with artist provided', () => {
  const res = parseTrackMetadata('Blinding Lights (Official Audio)', 'The Weeknd - Topic');
  assert.equal(res.artist, 'The Weeknd');
  assert.equal(res.title, 'Blinding Lights');
});

test('parseTrackMetadata includes dash-split alternates for unofficial YouTube channels (Song - Artist)', () => {
  const res = parseTrackMetadata('Needed Me - Rihanna', 'Scalez Pro');
  assert.ok(
    res.alternates.some((a) => a.artist === 'Rihanna' && a.title === 'Needed Me'),
    `expected Rihanna / Needed Me in alternates, got ${JSON.stringify(res.alternates)}`
  );
});

test('parseTrackMetadata flips Song - Artist when rawArtist matches right side', () => {
  const res = parseTrackMetadata('Needed Me - Rihanna', 'Rihanna');
  assert.equal(res.artist, 'Rihanna');
  assert.equal(res.title, 'Needed Me');
});

test('parseTrackMetadata handles full-width pipe, feat., and bilingual Song - Artist MV titles', () => {
  const res = parseTrackMetadata(
    '沒什麼大不了 no biggie (feat. 茄子蛋阿斌) - Kimberley Chen 陳芳語｜Official Music Video',
    'Kimberley Chen'
  );
  assert.equal(res.title, '沒什麼大不了');
  assert.equal(res.artist, '陳芳語');
  assert.ok(
    res.alternates.some((a) => a.artist === 'Kimberley Chen' && a.title === '沒什麼大不了'),
    `expected Kimberley Chen / 沒什麼大不了 in alternates, got ${JSON.stringify(res.alternates)}`
  );
});

test('parseTrackMetadata handles single-quoted bilingual title and spaceless CJK+Latin artist', () => {
  const res = parseTrackMetadata(
    "徐暐翔Vash Hsu - '我們到底算什麼 Distrustful Love' Official Music Video",
    '徐暐翔Vash Hsu'
  );
  assert.equal(res.artist, '徐暐翔');
  assert.equal(res.title, '我們到底算什麼');
});

test('parseTrackMetadata keeps artist for Song - Remastered subtitle and adds clean title alternate', () => {
  const res = parseTrackMetadata('Bohemian Rhapsody - Remastered 2011', 'Queen');
  assert.equal(res.artist, 'Queen');
  assert.ok(
    res.alternates.some((a) => a.artist === 'Queen' && a.title === 'Bohemian Rhapsody'),
    `expected Queen / Bohemian Rhapsody in alternates, got ${JSON.stringify(res.alternates)}`
  );
});

test('parseLRC parses single & multi-timestamp lines in chronological order', () => {
  const lrc = [
    '[00:05.50]First line',
    '[00:12.00][01:02.25]Chorus line',
    '[00:20.100]Second verse'
  ].join('\n');

  const lines = parseLRC(lrc);
  assert.equal(lines.length, 4);
  assert.deepEqual(lines.map((l) => l.text), ['First line', 'Chorus line', 'Second verse', 'Chorus line']);
  assert.ok(Math.abs(lines[0].time - 5.5) < 0.001);
  assert.ok(Math.abs(lines[3].time - 62.25) < 0.001);
});

test('findActiveLineIndex locates exact active lyric line', () => {
  const lines = [
    { time: 10, text: 'Line 1' },
    { time: 20, text: 'Line 2' },
    { time: 35.5, text: 'Line 3' }
  ];
  assert.equal(findActiveLineIndex(lines, 5), -1);
  assert.equal(findActiveLineIndex(lines, 10), 0);
  assert.equal(findActiveLineIndex(lines, 19.5), 0);
  assert.equal(findActiveLineIndex(lines, 20.1), 1);
  assert.equal(findActiveLineIndex(lines, 40), 2);
});

test('scoreCandidate prefers synced lyrics and rejects unrelated songs', () => {
  const query = { title: '晴天', artist: '周杰倫', duration: 269 };
  const syncedGood = { trackName: '晴天', artistName: '周杰伦', duration: 269, syncedLyrics: '[00:01.00]故事的小黄花' };
  const plainOnly = { trackName: '晴天', artistName: '周杰伦', duration: 269, plainLyrics: '故事的小黄花' };
  const totallyWrong = { trackName: '稻香', artistName: '周杰伦', duration: 220, syncedLyrics: '[00:01.00]对这个世界如果你有太多的抱怨' };

  assert.ok(scoreCandidate(syncedGood, query) > scoreCandidate(plainOnly, query));
  assert.ok(scoreCandidate(totallyWrong, query) < 0);
});

test('createTrayIconPng produces valid PNG header', () => {
  const png = createTrayIconPng(true);
  assert.ok(Buffer.isBuffer(png));
  assert.equal(png.subarray(0, 8).toString('hex'), '89504e470d0a1a0a');
});

test('OpenCC converts Simplified <-> Traditional Chinese accurately', () => {
  assert.equal(toTraditional('周杰伦 故事的小黄花'), '周杰倫 故事的小黃花');
  assert.equal(toSimplified('周杰倫 告白氣球'), '周杰伦 告白气球');
});

test('isLikelyNonMusic flags long browser videos, video platforms, and non-music keywords', () => {
  assert.equal(isLikelyNonMusic('2小時深度訪談', '某頻道', 3600, 'Edge').nonMusic, true);
  assert.equal(isLikelyNonMusic('【開箱】最新筆電評測', '3C頻道', 420, 'Chrome').nonMusic, true);
  assert.equal(isLikelyNonMusic('How to build an app - Tutorial', 'DevChannel', 500, 'Edge').nonMusic, true);
  assert.equal(isLikelyNonMusic('Stranger Things S05E01', 'Netflix', 3000, 'Edge').nonMusic, true);
});

test('isLikelyNonMusic never blocks dedicated music players or explicit music videos', () => {
  assert.equal(isLikelyNonMusic('Long Classical Symphony', 'Orchestra', 1800, 'Spotify').nonMusic, false);
  assert.equal(isLikelyNonMusic('Needed Me - Rihanna', 'Scalez Pro', 192, 'Edge').nonMusic, false);
  assert.equal(isLikelyNonMusic('Podcast Theme Song (Official Music Video)', 'Band', 210, 'Edge').nonMusic, false);
});

test('LyricsService stops fallback queries immediately on HTTP 429 without poisoning cache', async () => {
  const svc = new LyricsService();
  let calls = 0;
  svc._fetchJson = async () => {
    calls++;
    const err = new Error('LRCLIB HTTP 429');
    err.isRateLimit = true;
    throw err;
  };
  const res = await svc.fetchLyrics({
    title: 'Needed Me - Rihanna',
    artist: 'Scalez Pro',
    alternates: [{ artist: 'Rihanna', title: 'Needed Me' }]
  });
  assert.equal(res, null);
  assert.equal(calls, 1);
  assert.equal(svc.memoryCache.size, 0);
});

test('mapMvElapsedToSongTime subtracts SponsorBlock intro and mid-song segments accurately', () => {
  const map = {
    kind: 'sponsorblock',
    segments: [[0, 20], [100, 115]]
  };
  assert.deepEqual(mapMvElapsedToSongTime(10, map), { songSec: 0, inOfftopic: true });
  assert.deepEqual(mapMvElapsedToSongTime(50, map), { songSec: 30, inOfftopic: false });
  assert.deepEqual(mapMvElapsedToSongTime(108, map), { songSec: 80, inOfftopic: true });
  assert.deepEqual(mapMvElapsedToSongTime(135, map), { songSec: 100, inOfftopic: false });
});

test('buildRegionsFromChunks clusters multi-chunk anchors and detects mid-song skits while filtering outliers', () => {
  const chunks = [
    { stStartSec: 0, offsetSec: 38.96, mvStartSec: 38.96, correlation: 0.23, zScore: 4.9 }, // weak outlier
    { stStartSec: 25, offsetSec: 10.88, mvStartSec: 35.88, correlation: 0.58, zScore: 4.5 },
    { stStartSec: 50, offsetSec: 10.88, mvStartSec: 60.88, correlation: 0.49, zScore: 4.8 },
    { stStartSec: 75, offsetSec: 10.88, mvStartSec: 85.88, correlation: 0.43, zScore: 5.8 },
    { stStartSec: 100, offsetSec: 22.08, mvStartSec: 122.08, correlation: 0.67, zScore: 8.5 }
  ];
  const regions = buildRegionsFromChunks(chunks);
  assert.equal(regions.length, 2);
  assert.equal(regions[0].fromMvSec, 0);
  assert.equal(regions[0].offsetSec, 10.88);
  assert.equal(regions[1].fromMvSec, 122.08);
  assert.equal(regions[1].offsetSec, 22.08);

  const map = { kind: 'regions', regions };
  assert.equal(mapMvElapsedToSongTime(5, map).inOfftopic, true);
  assert.ok(Math.abs(mapMvElapsedToSongTime(40, map).songSec - 29.12) < 0.01);
  assert.ok(Math.abs(mapMvElapsedToSongTime(130, map).songSec - 107.92) < 0.01);
});

test('MvSyncService.shouldAnalyze skips dedicated audio players and triggers on YouTube MVs', () => {
  const svc = new MvSyncService();
  assert.equal(
    svc.shouldAnalyze({ source: 'Spotify', duration: 200, hasAccurateTimestamp: true, rawTitle: 'Song' }, { hasSynced: true, duration: 200 }),
    false
  );
  assert.equal(
    svc.shouldAnalyze({ source: 'Edge', duration: 270, hasAccurateTimestamp: true, rawTitle: 'Song Official Music Video' }, { hasSynced: true, duration: 254 }),
    true
  );
});

test('computeTitleOverlap distinguishes same-artist different songs with identical duration', () => {
  const query = '陳綺貞 Cheer Chen【小步舞曲 A little step】電影「藍色大門」主題曲 Official Music Video';
  const rightSong = '陳綺貞 Cheer Chen【小步舞曲 A little step】Official Music Video';
  const wrongSong = '陳綺貞 Cheer Chen【太聰明 Too smart】Official Music Video';
  assert.ok(computeTitleOverlap(rightSong, query) > computeTitleOverlap(wrongSong, query));
  assert.ok(computeTitleOverlap(rightSong, query) >= 0.5);
});

test('isNewerVersion compares semantic versions accurately', () => {
  assert.equal(isNewerVersion('v1.2.0', '1.1.0'), true);
  assert.equal(isNewerVersion('1.1.1', '1.1.0'), true);
  assert.equal(isNewerVersion('2.0.0', '1.9.9'), true);
  assert.equal(isNewerVersion('v1.2.0', '1.2.0'), false);
  assert.equal(isNewerVersion('1.1.0', '1.2.0'), false);
});

test('pickInstallerAsset prefers Setup EXE on Windows and architecture-matched DMG on macOS', () => {
  const assets = [
    { name: 'LyricsMarquee-1.2.0-win.zip', browser_download_url: 'https://example.com/win.zip' },
    { name: 'LyricsMarquee-Setup-1.2.0.exe', browser_download_url: 'https://example.com/setup.exe' },
    { name: 'LyricsMarquee-1.2.0-arm64.dmg', browser_download_url: 'https://example.com/arm64.dmg' },
    { name: 'LyricsMarquee-1.2.0-x64.dmg', browser_download_url: 'https://example.com/x64.dmg' }
  ];
  assert.equal(pickInstallerAsset(assets, 'win32', 'x64').name, 'LyricsMarquee-Setup-1.2.0.exe');
  assert.equal(pickInstallerAsset(assets, 'darwin', 'arm64').name, 'LyricsMarquee-1.2.0-arm64.dmg');
  assert.equal(pickInstallerAsset(assets, 'darwin', 'x64').name, 'LyricsMarquee-1.2.0-x64.dmg');
});

test('i18n dictionaries have 100% key parity across zh-TW, zh-CN, en, and ja', () => {
  const baseKeys = Object.keys(MESSAGES['zh-TW']).sort();
  for (const lang of ['zh-CN', 'en', 'ja']) {
    const keys = Object.keys(MESSAGES[lang]).sort();
    assert.deepEqual(keys, baseKeys, `Missing or extra i18n keys in ${lang}`);
  }
});

test('i18n detects system locale and formats placeholders accurately', () => {
  assert.equal(detectSystemLanguage('zh-TW'), 'zh-TW');
  assert.equal(detectSystemLanguage('zh-HK'), 'zh-TW');
  assert.equal(detectSystemLanguage('zh-CN'), 'zh-CN');
  assert.equal(detectSystemLanguage('ja-JP'), 'ja');
  assert.equal(detectSystemLanguage('en-US'), 'en');
  assert.equal(resolveLanguage('ja', 'zh-TW'), 'ja');
  assert.equal(resolveLanguage('auto', 'en-GB'), 'en');
  assert.equal(t('en', 'trayCheckUpdate', { version: '1.2.0' }), 'Check for Updates (v1.2.0)');
});
