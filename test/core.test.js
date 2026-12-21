'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const { parseTrackMetadata, isLikelyNonMusic, stripNoise } = require('../src/main/trackParser');
const { LyricsService, parseLRC, scoreCandidate, toTraditional, toSimplified } = require('../src/main/lyricsService');
const { MvSyncService, buildRegionsFromChunks, computeTitleOverlap } = require('../src/main/mvSyncService');
const { findActiveLineIndex, mapMvElapsedToSongTime } = require('../src/shared/timeline');
const { isNewerVersion, pickInstallerAsset } = require('../src/main/updateService');
const { MESSAGES, detectSystemLanguage, resolveLanguage, t } = require('../src/shared/i18n');
const { createTrayIconPng } = require('../src/main/trayIcon');
const { TEST_PROVIDERS } = require('./support/providers');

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

test('Simplified lyrics become Taiwan wording, not just Traditional characters', () => {
  assert.equal(toTraditional('这里的信息和软件'), '這裡的資訊和軟體');
  assert.equal(toTraditional('一个视频 网络'), '一個影片 網路');
});

test('YouTube subtitles used as lyrics are converted like any other lyrics', async () => {
  const svc = new MvSyncService();
  svc.findYouTubeVideo = async () => ({ videoId: 'x', durSec: 200, title: 'v' });
  const lines = ['后来', '我们', '回忆', '头发', '软件'].map((text, i) => ({ time: i * 5, text }));
  svc.fetchManualCaptionLines = async () => ({ lang: 'zh-Hans', lines });
  const track = { title: 't', artist: 'a', duration: 200 };
  const conv = await svc.fetchYouTubeCaptionsFallback(track, { convert: toTraditional });
  assert.deepEqual(conv.syncedLines.map((l) => l.text), ['後來', '我們', '回憶', '頭髮', '軟體']);
  assert.deepEqual(conv.plainLines, ['後來', '我們', '回憶', '頭髮', '軟體']);
  const raw = await svc.fetchYouTubeCaptionsFallback(track);
  assert.equal(raw.syncedLines[0].text, '后来', 'left alone when conversion is off');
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

test('LyricsService stops asking LRCLIB after HTTP 429, asks the other sources, and does not remember "no lyrics"', async () => {
  const rateLimited = () => {
    const svc = new LyricsService();
    svc.lrclibCalls = 0;
    svc._fetchJson = async () => {
      svc.lrclibCalls++;
      throw Object.assign(new Error('LRCLIB HTTP 429'), { isRateLimit: true });
    };
    return svc;
  };
  const track = { title: 'Needed Me - Rihanna', artist: 'Scalez Pro', alternates: [{ artist: 'Rihanna', title: 'Needed Me' }] };

  const nothing = rateLimited();
  stubFallbackNetwork(nothing, {});
  await assert.rejects(nothing.fetchLyrics(track), (err) => err.name === 'LyricsUnavailableError');
  assert.equal(nothing.lrclibCalls, 1);
  assert.equal(nothing.memoryCache.size, 0);

  const helped = rateLimited();
  stubFallbackNetwork(helped, {
    'first.example': (url) => (url.includes('/search/get')
      ? { result: { songs: [{ id: 7, name: 'Needed Me', artists: [{ name: 'Rihanna' }], duration: 191000 }] } }
      : { lrc: { lyric: FALLBACK_FIXTURE_LRC } })
  });
  assert.equal((await helped.fetchLyrics(track)).hasSynced, true);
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

test('settings window only references i18n keys that exist, and every toggle explains both on and off', () => {
  const fs = require('node:fs');
  const path = require('node:path');
  const read = (rel) => fs.readFileSync(path.join(__dirname, '..', rel), 'utf8');
  const html = read('src/renderer/welcome.html');
  const used = new Set([
    ...[...html.matchAll(/data-i18n="(\w+)"/g)].map((m) => m[1]),
    ...[...read('src/renderer/welcome.js').matchAll(/\btr\(\s*'(\w+)'/g)].map((m) => m[1]),
    ...[...read('src/main/mvSyncService.js').matchAll(/onProgress\(\{ key: '(\w+)'/g)].map((m) => m[1])
  ]);
  assert.ok(used.size > 30, 'expected to find i18n keys in the settings window');
  for (const key of used) {
    assert.ok(key in MESSAGES['zh-TW'], `settings window uses missing i18n key: ${key}`);
  }
  const toggles = [...html.matchAll(/data-i18n="(toggle\w+)Title"/g)].map((m) => m[1]);
  assert.equal(toggles.length, (html.match(/<input[^>]*type="checkbox"/g) || []).length);
  for (const name of toggles) {
    assert.ok(html.includes(`data-i18n="${name}On"`), `${name} is missing its "when on" explanation`);
    assert.ok(html.includes(`data-i18n="${name}Off"`), `${name} is missing its "when off" explanation`);
  }
});

test('parseTrackMetadata treats 『lyric quote』 after "Artist - Song" as a quote, not the song title (lyric-video channels)', () => {
  const res = parseTrackMetadata(
    '陳粒 - 果實『一個一個拼湊簡單的詞語 一秒一秒穿過混亂的世紀』【動態歌詞】',
    'Music in the Air'
  );
  assert.equal(res.artist, '陳粒');
  assert.equal(res.title, '果實');
});

test('stripNoise removes CJK-only noise tags in brackets, so they are never mistaken for the song title', () => {
  assert.equal(stripNoise('果實【動態歌詞】'), '果實');
  assert.equal(stripNoise('果實（官方完整版）'), '果實');
  const res = parseTrackMetadata('果實【動態歌詞】', '陳粒');
  assert.equal(res.artist, '陳粒');
  assert.equal(res.title, '果實');
});

test('parseTrackMetadata still trusts 《》 as the song title even when a dash precedes it', () => {
  const res = parseTrackMetadata('杰威爾音樂 - 周杰倫《晴天》Official MV');
  assert.equal(res.title, '晴天');
});

// --- Fallback providers for synced lyrics (fixture lines are made up, not real lyrics) ---
const { stripCreditLines } = require('../src/main/lyricsProviders');

const FALLBACK_FIXTURE_LRC = [
  '[00:00.00]果实 - 陈粒',
  '[00:00.50] 作词 : 某人',
  '[00:01.00]制作人/编曲Produced &Music Arranged by：某人',
  '[00:04.50]第一句歌词',
  '[00:07.98]第二句歌词',
  '[00:11.49]他说：第三句歌词',
  '[00:13.26]第四句歌词',
  '[00:18.60]第五句歌词',
  '[04:21.14]混音制作Mixed by：某人',
  '[04:21.38] OP/SP/出品 : 某公司',
  '[04:21.62] ©️版权所有 未经许可请勿使用'
].join('\n');

const EXPECTED_FALLBACK_LINES = [
  [4.5, '第一句歌詞'], [7.98, '第二句歌詞'], [11.49, '他說：第三句歌詞'], [13.26, '第四句歌詞'], [18.6, '第五句歌詞']
];

function makePlainOnlyLrclibService() {
  const svc = new LyricsService();
  svc._fetchJson = async (url) => (url.includes('/get?')
    ? { trackName: '果实', artistName: '陈粒', duration: 262, plainLyrics: '纯文字一\n纯文字二', syncedLyrics: null }
    : []);
  return svc;
}

// Fake network: `routes` maps a host substring to a handler; any other provider answers "nothing found".
function stubFallbackNetwork(svc, routes) {
  svc.providers = TEST_PROVIDERS;
  const calls = [];
  svc._fetchFallbackJson = async (url) => {
    calls.push(url);
    for (const [host, handler] of Object.entries(routes)) {
      if (url.includes(host)) return handler(url);
    }
    return {};
  };
  return calls;
}

const QUERY_TRACK = { title: '果實', artist: '陳粒', duration: 265, alternates: [] };

test('stripCreditLines drops credit runs at both ends but keeps a mid-song lyric line containing a colon', () => {
  const kept = stripCreditLines(FALLBACK_FIXTURE_LRC, '果实').split('\n');
  assert.equal(kept.length, 5);
  assert.equal(kept[0], '[00:04.50]第一句歌词');
  assert.equal(kept[2], '[00:11.49]他说：第三句歌词');
  assert.equal(kept[4], '[00:18.60]第五句歌词');
});

test('LyricsService falls back to synced lyrics of another source when LRCLIB only has plain lyrics', async () => {
  const svc = makePlainOnlyLrclibService();
  const calls = stubFallbackNetwork(svc, {
    'first.example': (url) => (url.includes('/search/get')
      ? { result: { songs: [
        { id: 9, name: '果实', artists: [{ name: '别的歌手' }], duration: 262000 },
        { id: 7, name: '果实', artists: [{ name: '陈粒' }], duration: 262000 }
      ] } }
      : { lrc: { lyric: FALLBACK_FIXTURE_LRC } })
  });
  const res = await svc.fetchLyrics(QUERY_TRACK);
  assert.equal(res.hasSynced, true);
  assert.ok(calls[1].includes('id=7'), `should fetch lyrics of the artist-matching song, got ${calls[1]}`);
  assert.equal(calls.length, 2, 'must stop at the first provider that answers');
  assert.deepEqual(res.syncedLines.map((l) => [l.time, l.text]), EXPECTED_FALLBACK_LINES,
    'credit lines must be dropped and text converted to Traditional');
});

test('LyricsService moves on to the next source when one fails', async () => {
  const svc = makePlainOnlyLrclibService();
  const calls = stubFallbackNetwork(svc, {
    'first.example': () => { throw new Error('HTTP 500'); },
    'second.example': (url) => (url.includes('smartbox')
      ? { data: { song: { itemlist: [{ mid: 'abc123', name: '果实', singer: '陈粒' }] } } }
      : { retcode: 0, lyric: FALLBACK_FIXTURE_LRC })
  });
  const res = await svc.fetchLyrics(QUERY_TRACK);
  assert.equal(res.hasSynced, true);
  assert.ok(calls.some((u) => u.includes('songmid=abc123')), 'should fetch the lyrics by id');
  assert.deepEqual(res.syncedLines.map((l) => [l.time, l.text]), EXPECTED_FALLBACK_LINES);
});

test('LyricsService rejects fallback lyrics from another artist or longer than the track, and keeps LRCLIB plain lyrics', async () => {
  const wrongArtist = makePlainOnlyLrclibService();
  const wrongCalls = stubFallbackNetwork(wrongArtist, {
    'first.example': (url) => (url.includes('/search/get')
      ? { result: { songs: [{ id: 9, name: '果实', artists: [{ name: '别的歌手' }], duration: 262000 }] } }
      : { lrc: { lyric: FALLBACK_FIXTURE_LRC } })
  });
  const a = await wrongArtist.fetchLyrics(QUERY_TRACK);
  assert.equal(a.hasSynced, false);
  assert.equal(a.hasPlain, true);
  assert.ok(!wrongCalls.some((u) => u.includes('/song/lyric')), 'must not take synced lyrics from a different artist');

  // Same title and artist, but the lyric timeline runs far past the end of a 100 s track: a different recording.
  const tooLong = makePlainOnlyLrclibService();
  stubFallbackNetwork(tooLong, {
    'second.example': (url) => (url.includes('smartbox')
      ? { data: { song: { itemlist: [{ mid: 'abc123', name: '果实', singer: '陈粒' }] } } }
      : { retcode: 0, lyric: '[00:10.00]甲\n[00:50.00]乙\n[01:30.00]丙\n[02:10.00]丁\n[02:50.00]戊\n[03:30.00]己' })
  });
  const b = await tooLong.fetchLyrics({ ...QUERY_TRACK, duration: 100 });
  assert.equal(b.hasSynced, false);
  assert.equal(b.hasPlain, true);

  const broken = makePlainOnlyLrclibService();
  stubFallbackNetwork(broken, { 'first.example': () => { throw new Error('HTTP 500'); }, 'second.example': () => { throw new Error('HTTP 500'); } });
  const c = await broken.fetchLyrics(QUERY_TRACK);
  assert.equal(c.hasSynced, false);
  assert.equal(c.hasPlain, true);
});

test('LyricsService does not call any fallback provider when LRCLIB already has synced lyrics', async () => {
  const svc = new LyricsService();
  // /get misses, /search finds the synced record: exercises the same code path that decides on the fallback
  svc._fetchJson = async (url) => (url.includes('/get?')
    ? null
    : [{ trackName: '果实', artistName: '陈粒', duration: 262, syncedLyrics: '[00:01.00]甲\n[00:02.00]乙' }]);
  const calls = stubFallbackNetwork(svc, {});
  const res = await svc.fetchLyrics(QUERY_TRACK);
  assert.equal(res.hasSynced, true);
  assert.equal(calls.length, 0);
});

// --- Lyrics bar width (pulled by the side handles) ---
const { resizeFromEdge, clampOverlayWidth, MIN_OVERLAY_WIDTH } = require('../src/main/overlayGeometry');

test('resizeFromEdge moves only the pulled side for a custom-dragged bar', () => {
  const bounds = { x: 500, width: 1000 }; // right edge at 1500
  const opts = { keepCentered: false, areaWidth: 2560 };
  assert.deepEqual(resizeFromEdge(bounds, 'right', 1300, opts), { x: 500, width: 800 });
  assert.deepEqual(resizeFromEdge(bounds, 'left', 700, opts), { x: 700, width: 800 }, 'right edge must stay at 1500');
  // Pulled past the right edge: the width stops at the minimum and the right edge still must not move
  assert.deepEqual(resizeFromEdge(bounds, 'left', 1600, opts), { x: 1500 - MIN_OVERLAY_WIDTH, width: MIN_OVERLAY_WIDTH });
  assert.deepEqual(resizeFromEdge(bounds, 'right', 100, opts), { x: 500, width: MIN_OVERLAY_WIDTH });
});

test('resizeFromEdge keeps a preset-position bar centred and clamps to min / screen width', () => {
  const bounds = { x: 500, width: 1000 }; // centre at 1000
  const opts = { keepCentered: true, areaWidth: 2560 };
  assert.deepEqual(resizeFromEdge(bounds, 'right', 1400, opts), { x: 600, width: 800 });
  assert.deepEqual(resizeFromEdge(bounds, 'left', 400, opts), { x: 400, width: 1200 });
  // Pulled past the other side / far outside the screen: never narrower than the minimum, never wider than the screen
  assert.equal(resizeFromEdge(bounds, 'right', 1001, opts).width, MIN_OVERLAY_WIDTH);
  assert.equal(resizeFromEdge(bounds, 'left', 1600, { keepCentered: false, areaWidth: 2560 }).width, MIN_OVERLAY_WIDTH);
  assert.equal(resizeFromEdge(bounds, 'right', 99999, { keepCentered: false, areaWidth: 1920 }).width, 1920);
  assert.equal(clampOverlayWidth(Number('800.4'), 1920), 800);
});

// --- Manual search lock ---
const { manualLockReleased } = require('../src/main/trackParser');

test('manual search lock is kept for the same song or silence, and released when another song starts', () => {
  assert.equal(manualLockReleased('陳粒::果實', '陳粒::果實'), false, 'same song keeps the manual lyrics');
  assert.equal(manualLockReleased('陳粒::果實', ''), false, 'paused / nothing detected keeps the manual lyrics');
  assert.equal(manualLockReleased('陳粒::果實', '周杰倫::晴天'), true, 'a different song goes back to automatic detection');
  assert.equal(manualLockReleased('', '周杰倫::晴天'), true, 'searched with nothing playing: the first detected song takes over');
  assert.equal(manualLockReleased('', ''), false);
});

// --- Every text key the app asks for must exist (a missing key shows the raw key name or an English fallback) ---
test('every i18n key used by the main process and the windows exists in all languages', () => {
  const read = (rel) => require('node:fs').readFileSync(require('node:path').join(__dirname, '..', 'src', rel), 'utf8');
  const keysIn = (rel, pattern) => [...read(rel).matchAll(pattern)].map((m) => m[1]);
  const used = [...new Set([
    ...keysIn('main/index.js', /this\._t\('([A-Za-z0-9_]+)'/g),
    ...['renderer/marquee.js', 'renderer/welcome.js', 'renderer/search.js'].flatMap((rel) => keysIn(rel, /\btr\('([A-Za-z0-9_]+)'/g))
  ])];
  assert.ok(used.length > 80, `expected to find many keys, found ${used.length}`);
  for (const lang of ['zh-TW', 'zh-CN', 'en', 'ja']) {
    const missing = used.filter((key) => typeof MESSAGES[lang][key] !== 'string' || MESSAGES[lang][key] === '');
    assert.deepEqual(missing, [], `${lang} is missing keys used by the app`);
  }
});

// --- Custom appearance ---
test('appearance: anything unusable in the stored settings falls back to the default, never reaching CSS', () => {
  const { DEFAULT_APPEARANCE, sanitizeAppearance } = require('../src/shared/appearance');
  assert.deepEqual(sanitizeAppearance(null), DEFAULT_APPEARANCE);
  assert.deepEqual(sanitizeAppearance('x'), DEFAULT_APPEARANCE);
  const dirty = sanitizeAppearance({
    activeColor: 'red; background: url(https://evil.example)', textColor: '#12345', bgColor: '#ABCDEF',
    radius: 9999, weight: '800', fontFamily: 'Arial"; } body { display:none', extra: 1
  });
  assert.equal(dirty.activeColor, DEFAULT_APPEARANCE.activeColor);
  assert.equal(dirty.textColor, DEFAULT_APPEARANCE.textColor);
  assert.equal(dirty.bgColor, '#abcdef');
  assert.equal(dirty.radius, 40);
  assert.equal(dirty.weight, 800);
  assert.ok(!/["';{}]/.test(dirty.fontFamily), dirty.fontFamily);
  assert.equal('extra' in dirty, false);
  assert.equal(sanitizeAppearance({ radius: NaN, weight: 5 }).radius, DEFAULT_APPEARANCE.radius);
  assert.equal(sanitizeAppearance({ fontFamily: '思源黑體 TC' }).fontFamily, '思源黑體 TC');
});

test('appearance: every preset is readable and the outline follows the lyric colour', () => {
  const { PRESETS, sanitizeAppearance, contrastRatio, appearanceVars } = require('../src/shared/appearance');
  assert.ok(PRESETS.length >= 5);
  for (const preset of PRESETS) {
    const look = sanitizeAppearance(preset.colors);
    assert.deepEqual({ ...look, ...preset.colors }, look, `${preset.id} has a colour the sanitizer rejects`);
    assert.ok(contrastRatio(look.activeColor, look.bgColor) >= 7, `${preset.id}: current line contrast`);
    assert.ok(contrastRatio(look.textColor, look.bgColor) >= 7, `${preset.id}: other lines contrast`);
    for (const lang of ['zh-TW', 'zh-CN', 'en', 'ja']) assert.ok(MESSAGES[lang][preset.nameKey], `${lang} ${preset.nameKey}`);
  }
  assert.ok(Math.abs(contrastRatio('#ffffff', '#000000') - 21) < 0.01);
  // A dark outline under dark text would turn the lyrics into a smudge
  assert.equal(appearanceVars(sanitizeAppearance({ activeColor: '#ffffff' }), 0.8)['--outline'], '0 0 0');
  assert.equal(appearanceVars(sanitizeAppearance({ activeColor: '#222222' }), 0.8)['--outline'], '255 255 255');
});

// --- Real YouTube title formats (title, channel -> singer, song) ---
test('parseTrackMetadata reads the title formats that real music uploads use', () => {
  const cases = [
    ['Hello Nico〈花〉MV', '黑市音樂', 'Hello Nico', '花'],
    ['Hello Nico【光 Light】Official MV', 'Hello Nico', 'Hello Nico', '光'],
    ["aespa 에스파 'Dirty Work' MV", 'SMTOWN', 'aespa', 'Dirty Work'],
    ["ILLIT (아일릿) 'NOT CUTE ANYMORE’ Official MV", 'HYBE LABELS', 'ILLIT', 'NOT CUTE ANYMORE'],
    ['Beyoncé 碧昂絲 - Déjà Vu 似曾相識 (Official Video)', 'Beyoncé', '碧昂絲', '似曾相識'],
    ['ITZY "TUNNEL VISION" M/V', 'JYP Entertainment', 'ITZY', 'TUNNEL VISION'],
    ['[MV] IU(아이유) _ above the time(시간의 바깥)', '1theK (원더케이)', 'IU', 'above the time'],
    ['老王樂隊｜安九 Enjoy (Official Music Video)', '老王樂隊', '老王樂隊', '安九'],
    ['deca joins | 海浪【Official Music Video】', 'deca joins', 'deca joins', '海浪'],
    ['Hoshimachi Suisei – BIBBIDIBA / THE FIRST TAKE', 'THE FIRST TAKE', 'Hoshimachi Suisei', 'BIBBIDIBA'],
    ['劣等上等 ／ 天月＆96猫 【歌ってみた】', '天月-あまつき-YouTube Official Channel', '天月', '劣等上等'],
    ['DIOR大穎 l 節約用愛【高音質 動態歌詞 Lyrics】', 'Vibes 華語精選', '大穎', '節約用愛'],
    ['蘇宥蓉-心若下車 (官方完整版MV) HD 【三立八點檔『炮仔聲』片頭金曲MV】', '禧多影音 HITO record & video', '蘇宥蓉', '心若下車'],
    ['拍謝少年【噪音特區 Noise Zone】高流演唱會｜〈望時間會留〉Live Session', 'Sorry Youth', 'Sorry Youth', '望時間會留'],
    ['HEBE TIEN 田馥甄[不醉不会Learning From Drunk ] Official MV HD', '華研國際', '田馥甄', '不醉不会'],
    ['【超好聽新歌】🎶 体面分手『既然你不回头 那我就不挽留』【高音質|動態歌詞Lyrics】#翻唱', 'Earnest  Music', '', '体面分手'],
    ['黃妃 Feat.周星杰《綴我飛》官方MV (三立八點檔百味人生片尾曲)', '華特音樂', '黃妃', '綴我飛'],
    ['TVアニメ『SPY×FAMILY』第2クールED主題歌yama「色彩」アニメMV', 'TOHO animation チャンネル', 'yama', '色彩'],
    ['G.E.M.【光年之外 LIGHT YEARS AWAY 】MV (電影《太空潛航者 Passengers》中文主題曲) [HD] 鄧紫棋', 'GEM鄧紫棋', 'G.E.M.', '光年之外'],
    ['汪蘇瀧 - 一笑傾城《微微一笑很傾城片頭曲》【動態歌詞Lyrics】', 'Music Lyrics', '汪蘇瀧', '一笑傾城'],
    ['【#歌手2025 纯享】#李佳薇 《千年之恋》用极具穿透力的撕裂式高音｜《歌手2025》SINGER 2025｜MangoTV', '湖南卫视芒果TV官方频道', '李佳薇', '千年之恋']
  ];
  const wrong = cases
    .map(([title, channel, artist, song]) => ({ title, got: parseTrackMetadata(title, channel), artist, song }))
    .filter(({ got, artist, song }) => got.artist !== artist || got.title !== song)
    .map(({ title, got, artist, song }) => `${title} → ${got.artist} / ${got.title}，應為 ${artist} / ${song}`);
  assert.deepEqual(wrong, []);
});

test('parseTrackMetadata trusts the artist tag of a music player over dashes inside the song name', () => {
  const tagged = parseTrackMetadata('Lost - In Space', 'Some Band', { trustArtist: true });
  assert.equal(tagged.artist, 'Some Band');
  assert.equal(tagged.title, 'Lost - In Space');
});

test('isLikelyNonMusic keeps theme songs uploaded by a video platform or tagged 第2期', () => {
  assert.equal(isLikelyNonMusic('《後來的我們》的主題曲「我們」', 'Netflix Malaysia', 284, 'Chrome').nonMusic, false);
  assert.equal(isLikelyNonMusic('あたらよ-「僕は...」/TVアニメ「僕の心のヤバイやつ」第2期OPテーマ', 'あたらよ - Atarayo', 240, 'Chrome').nonMusic, false);
});

test('scoreCandidate rejects a same-title song of another singer, unless the video is a cover of equal length', () => {
  const context = (text) => toSimplified(text).normalize('NFKC').toLowerCase().replace(/[\s\p{P}\p{S}]+/gu, '');
  const synced = '[00:01.00]甲';
  const song = { trackName: '祝你幸福', artistName: '李榮浩', duration: 278, syncedLyrics: synced };
  const query = { title: '祝你幸福', artist: '蔡恩雨', duration: 350, context: context('蔡恩雨《祝你幸福》官方MV') };
  assert.ok(scoreCandidate(song, query) < 0, 'different singer, different length');
  assert.ok(scoreCandidate({ ...song, duration: 349 }, query) >= 30, 'same title and length is the same recording');

  const cover = { title: '我不難過', artist: 'en', duration: 291, context: context('en - 我不難過 翻唱歌曲 (原唱:孫燕姿)') };
  assert.ok(scoreCandidate({ trackName: '我不難過', artistName: '孫燕姿', duration: 320, syncedLyrics: synced }, cover) >= 30, 'the original singer is named in the title');

  const part = { title: '我們', artist: '五月天', duration: 250, context: context('五月天 - 我們') };
  assert.ok(scoreCandidate({ trackName: '如果我們不曾相遇', artistName: '五月天', duration: 230, syncedLyrics: synced }, part) < 0, 'another song that merely contains the title');
});

test('a singer is recognised whatever the order of the two names and whatever sign they start with', () => {
  const title = 'Santé - ?te 壞特｜Official Lyric Video';
  const context = toSimplified(title).normalize('NFKC').toLowerCase().replace(/[\s\p{P}\p{S}]+/gu, '');
  const query = { ...parseTrackMetadata(title, 'ChynaHouse'), duration: 215, context };
  const hit = (artistName) => scoreCandidate({ trackName: 'Santé', artistName, duration: 213, syncedLyrics: '[00:01.00]a' }, query);
  for (const name of ['坏特 ?te', '?te 壞特', '?te壞特', '壞特']) assert.ok(hit(name) >= 95, `${name}: ${hit(name)}`);
  assert.ok(scoreCandidate({ trackName: 'You Say Goodbye Easily', artistName: '坏特 ?te', duration: 189, syncedLyrics: '[00:01.00]a' }, query) < 0);
});

test('manual search with only a song name accepts any singer', async () => {
  const svc = new LyricsService();
  svc._fetchJson = async (url) => (url.includes('/search')
    ? [{ trackName: '晴天', artistName: '周杰倫', duration: 269, syncedLyrics: '[00:01.00]甲\n[00:02.00]乙' }]
    : null);
  stubFallbackNetwork(svc, {});
  const res = await svc.fetchLyrics({ ...parseTrackMetadata('晴天', '', { trustArtist: true }), rawTitle: '晴天', rawArtist: '', isManual: true });
  assert.equal(res && res.artistName, '周杰倫');
});

test('LyricsService asks the fallback providers after two LRCLIB readings, not after every reading', async () => {
  const svc = new LyricsService();
  let lrclib = 0;
  let before = -1;
  svc._fetchJson = async (url) => { lrclib++; return url.includes('/get?') ? null : []; };
  stubFallbackNetwork(svc, {
    'first.example': (url) => {
      if (before < 0) before = lrclib;
      return url.includes('/search/get')
        ? { result: { songs: [{ id: 7, name: '果实', artists: [{ name: '陈粒' }], duration: 262000 }] } }
        : { lrc: { lyric: FALLBACK_FIXTURE_LRC } };
    }
  });
  const alternates = ['甲', '乙', '丙', '丁', '戊'].map((artist) => ({ artist, title: '果實' }));
  const res = await svc.fetchLyrics({ ...QUERY_TRACK, alternates });
  assert.equal(res.hasSynced, true);
  assert.ok(before <= 7, `waited for ${before} LRCLIB requests before trying the next source`);
  assert.equal(lrclib, before, 'no further LRCLIB requests once a fallback answered');
});

test('scoreCandidate never takes a song by the singer whose name was misread as the song title', () => {
  const misread = { title: '田馥甄', artist: '華研國際', duration: 231, context: 'hebetien田馥甄华研国际' };
  assert.ok(scoreCandidate({ trackName: '獨善其身-田馥甄', artistName: '田馥甄', duration: 227, syncedLyrics: '[00:01.00]甲' }, misread) < 0);
  const selfTitled = { title: '草東沒有派對', artist: '草東沒有派對', duration: 200, context: '草东没有派对' };
  assert.ok(scoreCandidate({ trackName: '草東沒有派對', artistName: '草東沒有派對', duration: 200, syncedLyrics: '[00:01.00]甲' }, selfTitled) >= 30);
});

test('a cover prefers its own recording over the original singer\'s lyrics of another length', async () => {
  const make = () => {
    const svc = new LyricsService();
    svc._fetchJson = async (url) => (url.includes('/get?') ? null : [{ trackName: '我不难过', artistName: '孙燕姿', duration: 320, syncedLyrics: '[00:01.00]甲\n[00:02.00]乙' }]);
    return svc;
  };
  const title = 'en(王翊恩) - 我不難過【動態歌詞Lyrics】翻唱歌曲 (原唱:孫燕姿)';
  const track = { ...parseTrackMetadata(title, '4K Music Make'), rawTitle: title, rawArtist: '4K Music Make', duration: 291 };
  const own = make();
  stubFallbackNetwork(own, {
    'first.example': (url) => (url.includes('/search/get')
      ? { result: { songs: [{ id: 5, name: '我不难过', artists: [{ name: 'en（王翊恩）' }], duration: 290000 }] } }
      : { lrc: { lyric: FALLBACK_FIXTURE_LRC } })
  });
  assert.equal((await own.fetchLyrics(track)).duration, 290);
  const none = make();
  stubFallbackNetwork(none, {});
  assert.equal((await none.fetchLyrics(track)).duration, 320, 'the original is still better than nothing');
});

test('no lyrics source is asked whose terms do not allow it', () => {
  // NetEase Cloud Music and QQ Music were removed in 1.4.0: their terms do not allow third-party software to use the
  // service or to copy whole lyrics. A new source must be checked first, then added to this list.
  const ALLOWED = [];
  const { PROVIDERS } = require('../src/main/lyricsProviders');
  assert.deepEqual(PROVIDERS.map((p) => p.name), ALLOWED);
  const code = ['lyricsService', 'lyricsProviders', 'index', 'mvSyncService'].map((f) => require('node:fs').readFileSync(require('node:path').join(__dirname, '..', 'src', 'main', `${f}.js`), 'utf8')).join('\n');
  assert.doesNotMatch(code, /163\.com|qq\.com|kugou|kuwo/i);
  // Word-by-word lyrics. AMLL: contributions are CC0. LRCLIB: open. Unison: open-source apps, with the credit shown.
  const words = require('node:fs').readFileSync(require('node:path').join(__dirname, '..', 'src', 'main', 'wordLyrics.js'), 'utf8');
  assert.deepEqual([...new Set([...words.matchAll(/https:\/\/([\w.-]+)/g)].map((m) => m[1]))].sort(), ['lrclib.net', 'raw.githubusercontent.com', 'unison.betterlyrics.org']);
});

test('play / pause goes to the player whose song is on screen', () => {
  const { MediaMonitor } = require('../src/main/mediaMonitor');
  const win = new MediaMonitor();
  win.platform = 'win32';
  assert.equal(win.togglePlayPause(), false, 'nothing to talk to yet');
  const sent = [];
  win.winProc = { stdin: { writable: true, write: (s) => sent.push(s) } };
  assert.equal(win.togglePlayPause(), true);
  assert.deepEqual(sent, ['toggle\n'], 'the Windows worker toggles the session it reports');

  const mac = new MediaMonitor();
  mac.platform = 'darwin';
  const runs = [];
  mac._run = (cmd, args) => runs.push([cmd, ...args]);
  mac.lastTrack = { source: 'Apple Music' };
  mac.mediaControlPath = null;
  assert.equal(mac.togglePlayPause(), true);
  assert.deepEqual(runs.pop(), ['/usr/bin/osascript', '-e', 'tell application "Music" to playpause']);
  mac.lastTrack = { source: 'Chrome' };
  assert.equal(mac.togglePlayPause(), false, 'a browser cannot be told without media-control');
  mac.mediaControlPath = '/opt/homebrew/bin/media-control';
  assert.equal(mac.togglePlayPause(), true);
  assert.deepEqual(runs.pop(), ['/opt/homebrew/bin/media-control', 'toggle-play-pause']);
});

test('pressing play / pause twice brings back what was playing, also with a second player running (Windows worker)', { skip: process.platform !== 'win32' }, async () => {
  const { execFile } = require('node:child_process');
  const { join } = require('node:path');
  const press = (...args) => new Promise((resolve, reject) => {
    execFile('powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', join(__dirname, 'support', 'fakePlayers.ps1'),
      '-Source', join(__dirname, '..', 'src', 'main', 'windowsGsmtc.ps1'), ...args], { timeout: 30_000 },
    (err, stdout) => (err ? reject(err) : resolve(stdout.trim().split(/\r?\n/).at(-1))));
  });
  const [once, twice, later, alone] = await Promise.all([
    press('-Presses', '1', '-UndoSeconds', '10'),
    press('-Presses', '2', '-UndoSeconds', '10'),
    press('-Presses', '2', '-UndoSeconds', '0'),
    press('-Presses', '2', '-UndoSeconds', '10', '-Chrome', 'Paused')
  ]);
  assert.equal(once, 'Spotify=Paused Chrome=Playing');
  assert.equal(twice, 'Spotify=Playing Chrome=Playing');
  assert.equal(later, 'Spotify=Paused Chrome=Paused', 'long after, it is about the player on the lyrics bar');
  assert.equal(alone, 'Spotify=Playing Chrome=Paused');
});

test('pressing play / pause twice brings back what was playing, also with a second player running (macOS)', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: 1_000_000 });
  const { MediaMonitor } = require('../src/main/mediaMonitor');
  const press = (waitMs) => {
    const mac = new MediaMonitor();
    mac.platform = 'darwin';
    mac.mediaControlPath = null;
    const told = [];
    mac._run = (_cmd, args) => told.push(/application "(\w+)"/.exec(args[1])[1]);
    mac.lastTrack = { source: 'Spotify', isPlaying: true };
    mac.togglePlayPause();
    mac.lastTrack = { source: 'Apple Music', isPlaying: true }; // still playing, so it is on the bar now
    t.mock.timers.tick(waitMs);
    mac.togglePlayPause();
    return told;
  };
  assert.deepEqual(press(2000), ['Spotify', 'Spotify']);
  assert.deepEqual(press(60_000), ['Spotify', 'Music']);
});
