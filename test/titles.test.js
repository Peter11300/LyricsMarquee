'use strict';

// Every title bug so far had the same shape: a singer and a song were written in a way we did not expect.
// So: write known names in every known way, with every known kind of noise, and read them back.

const test = require('node:test');
const assert = require('node:assert/strict');

const { forAll } = require('./support/forAll');
const { parseTrackMetadata, isLikelyNonMusic, stripNoise } = require('../src/main/trackParser');
const { LyricsService, scoreCandidate, parseLRC } = require('../src/main/lyricsService');
const { computeTitleOverlap } = require('../src/main/mvSyncService');
const { sanitizeAppearance } = require('../src/shared/appearance');
const { isNewerVersion } = require('../src/main/updateService');

const SINGERS = ['陳粒', '老王樂隊', '周杰倫', '拍謝少年', '米津玄師', 'Hello Nico', 'deca joins', 'YOASOBI', 'IU', 'Taylor Swift', '9m88'];
const SONGS = ['果實', '花', '安九', '群青', '那些失眠的夜', '望時間會留', 'Shape of You', 'Love Story', 'above the time', 'FOCUS'];
const LABELS = ['黑市音樂', '華研國際', 'HYBE LABELS', 'JYP Entertainment', 'THE FIRST TAKE', 'CST Music Channel'];
const WORKS = ['《棋魂》片尾曲', '(電影《太空潛航者》主題曲)', 'TVアニメ『ブルーロック』主題歌', '【三立八點檔『炮仔聲』片頭曲】'];
const NOISE = ['', ' Official Music Video', ' (Official Music Video)', '【動態歌詞Lyrics】', '【高音質 動態歌詞 Lyrics】', ' [Official MV]', ' 官方MV', ' M/V', '（官方完整版）', ' #翻唱 #新歌', ' 🎵', ' - YouTube'];

// [how the title is written, does the song name come out even when the channel is a label]
const WRITTEN = [
  (a, s) => `${a} - ${s}`,
  (a, s) => `${a} – ${s}`,
  (a, s) => `${a}《${s}》`,
  (a, s) => `${a}〈${s}〉`,
  (a, s) => `${a}【${s}】`,
  (a, s) => `${a}「${s}」`,
  (a, s) => `${a} "${s}"`,
  (a, s) => `${a} '${s}'`,
  (a, s) => `${a}｜${s}`,
  (a, s) => `${a} _ ${s}`,
  (a, s) => `${a} l ${s}`,
  (a, s) => `${s} / ${a}`,
  (a, s) => `${a} - ${s}『一個人走在路上，想起了你』`,
  (a, s) => `(3) ${a} - ${s}`
];

test('property: a singer and a song written in any known way are read back', () => {
  const seen = new Set();
  forAll((r) => {
    const [singer, song, how] = [r.pick(SINGERS), r.pick(SONGS), r.int(0, WRITTEN.length - 1)];
    const channel = r.pick([singer, ...LABELS]);
    const work = r.int(0, 3) === 0 ? ` ${r.pick(WORKS)}` : '';
    const title = WRITTEN[how](singer, song) + work + r.pick(NOISE);
    seen.add(how);
    const { artist, title: read } = parseTrackMetadata(title, channel);
    assert.deepEqual({ artist, song: read }, { artist: singer, song }, `"${title}" by ${channel}`);
    assert.equal(stripNoise(stripNoise(title)), stripNoise(title), `cleaning "${title}" twice gives something else`);
  }, 3000);
  assert.equal(seen.size, WRITTEN.length);
});

test('property: any text at all is read quickly and without failing', () => {
  const pieces = [...'《》〈〉【】「」『』[]()"\'|/-–_ l I #@♪', ' ', '  ', 'a', '花', 'ア', '이', 'MV', 'Official', '主題曲', 'feat.', 'TVアニメ', '\u200b', '🎵', '(((((', '『『『', '- - -', 'x'.repeat(60)];
  let slowest = 0;
  forAll((r) => {
    const title = Array.from({ length: r.int(0, 60) }, () => r.pick(pieces)).join('');
    const channel = r.pick(['', '頻道', title.slice(0, 20)]);
    const started = process.hrtime.bigint();
    const read = parseTrackMetadata(title, channel);
    slowest = Math.max(slowest, Number(process.hrtime.bigint() - started) / 1e6);
    assert.equal(typeof read.title, 'string');
    assert.equal(typeof read.artist, 'string');
    assert.ok(read.alternates.length <= 10);
    if (/[\p{L}\p{N}]/u.test(title)) assert.ok(read.title.trim(), `nothing left of "${title}"`);
    isLikelyNonMusic(title, channel, r.pick([null, 200, NaN]), 'Chrome');
  }, 3000);
  assert.ok(slowest < 250, `one title took ${slowest.toFixed(0)} ms; it is read every second`);
});

test('property: lyrics of another singer are never used for a song of a different length', () => {
  forAll((r) => {
    const [singer, other, song] = [r.pick(SINGERS.slice(0, 5)), r.pick(['李榮浩', '鄧紫棋', 'Adele']), r.pick(SONGS)];
    const duration = r.int(120, 300);
    const query = { title: song, artist: singer, duration, context: `${singer}${song}`.toLowerCase().replace(/\s/g, '') };
    const candidate = (artistName, length) => ({ trackName: song, artistName, duration: length, syncedLyrics: '[00:01.00]a' });
    assert.ok(scoreCandidate(candidate(other, duration + r.int(5, 90)), query) < 0, `${song} by ${other} taken for ${singer}`);
    const exact = scoreCandidate(candidate(singer, duration), query);
    assert.ok(exact >= 95, `${song} by ${singer} itself scored ${exact}`);
    assert.ok(exact >= scoreCandidate(candidate(singer, duration + r.int(1, 90)), query), 'a worse length must not score higher');
  });
});

test('property: among videos of one singer the right title always wins, however alike the lengths are', () => {
  forAll((r) => {
    const singer = r.pick(SINGERS);
    const [right, wrong] = [...SONGS].sort(() => r.next() - 0.5);
    const query = `${singer} - ${right} Official Music Video`;
    assert.ok(computeTitleOverlap(`${singer}《${right}》Official MV`, query) > computeTitleOverlap(`${singer}《${wrong}》Official MV`, query), `${right} / ${wrong}`);
  });
});

test('property: timed lyrics come out in order, complete, and with the times that were written', () => {
  forAll((r) => {
    const times = [...new Set(Array.from({ length: r.int(1, 40) }, () => r.int(0, 59999)))]; // hundredths of a second
    const tag = (t) => `[${String(Math.floor(t / 6000)).padStart(2, '0')}:${String(Math.floor(t / 100) % 60).padStart(2, '0')}.${String(t % 100).padStart(2, '0')}]`;
    const lines = parseLRC(times.map((t) => `${tag(t)}${r.pick(['line', '一句歌詞'])} ${t}`).join(r.pick(['\n', '\r\n'])));
    assert.deepEqual(lines.map((l) => Math.round(l.time * 100)), [...times].sort((a, b) => a - b));
    for (const line of lines) assert.ok(line.text.endsWith(String(Math.round(line.time * 100))), 'text belongs to another time');
  });
});

test('property: stored looks are always usable and stay what they are', () => {
  const junk = [null, undefined, '', 0, NaN, -1, 1e9, '#fff', '#12345g', 'red;}', {}, [], '<b>', '思源黑體', true];
  forAll((r) => {
    const raw = Object.fromEntries(['activeColor', 'textColor', 'accentColor', 'bgColor', 'radius', 'weight', 'fontFamily'].map((k) => [k, r.pick(junk)]));
    const look = sanitizeAppearance(raw);
    for (const key of ['activeColor', 'textColor', 'accentColor', 'bgColor']) assert.match(look[key], /^#[0-9a-f]{6}$/);
    assert.ok(look.radius >= 0 && look.radius <= 40 && [400, 600, 800].includes(look.weight));
    assert.doesNotMatch(look.fontFamily, /["';{}<>]/);
    assert.deepEqual(sanitizeAppearance(look), look);
  });
});

test('property: of two versions exactly one is newer, unless they are the same', () => {
  forAll((r) => {
    const version = () => [r.int(0, 3), r.int(0, 12), r.int(0, 12)].join('.');
    const [a, b] = [version(), version()];
    assert.equal(isNewerVersion(a, b) !== isNewerVersion(`v${b}`, a), a !== b, `${a} / ${b}`);
  });
});

test('titles that name the song first, or the singer after it, are read the right way round', () => {
  const cases = [
    ['隱形的翅膀 - 張韶涵『我終於 我知道』【動態歌詞Lyrics】', 'GE Music', '張韶涵', '隱形的翅膀'],
    ['我年輕過 - 劉德華', 'Focus Music Official', '劉德華', '我年輕過'],
    ['她说 Ta Shuo - 林俊杰 JJ Lin Chinese+Pinyin Lyrics video', 'mylyricsvideo', '林俊杰', '她说'],
    ['黃昏 - 周傳雄 - 『超高无损音質』【動態歌詞Lyrics】', 'POP MusicChannel', '周傳雄', '黃昏'],
    ['Palagi (Live at The Cozy Cove) - TJ Monterde', 'Nine Degrees North', 'TJ Monterde', 'Palagi'],
    ['Bleeding Love (Lyrics) - Ni/Co｜中英雙語歌詞 || 全网热播BGM', '念念英文NNEnglish', 'Ni/Co', 'Bleeding Love'],
    ['群青(ぐんじょう) -  YOASOBI - Lyrics Video【中文日文羅馬拼音歌詞字幕】', '小茶杯TeaCup_030', 'YOASOBI', '群青'],
    ['必杀技 古巨基 (歌词版)', 'GM Lyric', '古巨基', '必杀技'],
    ['王菲   容易受傷的女人 粵語 無損音樂FLAC 歌詞LYRICS 純享', 'MusicDelta', '王菲', '容易受傷的女人'],
    ['《烽月》劉宇寧（電視劇《折腰》情感主題曲/片尾曲） | 官方MV [4K 60HZ超高清畫質]｜騰訊音樂發行頻道', '腾讯音乐发行', '劉宇寧', '烽月'],
    ['[lyrics/pinyin/engsub]《不得不爱》- Wilber Pan & 弦子 [bu de bu ai]', 'subthepp', 'Wilber Pan', '不得不爱'],
    ['抖音《側臉》于果【動態歌詞Lyrics】', 'LuLu Qun Music Channel', '于果', '側臉'],
    ['盧巧音 Candy Lo - 好心分手【字幕歌詞】Cantonese Jyutping Lyrics  I  2002年《赏味人间》專輯', 'NKstudio73', '盧巧音', '好心分手'],
    ['溫室雜草 Easy Weeds【在這個年代，找不到浪漫】Official Live Video', 'WiFi Music 放飛音樂', '溫室雜草', '在這個年代，找不到浪漫'],
    ['Sweety-櫻花草『La…… 恋人手中樱花草』【動態歌詞Lyrics】', 'Share & Enjoy Music', 'Sweety', '櫻花草'],
    ['【新版】F*yy Cover - 萬有引力【原唱:汪蘇瀧】【動態歌詞】♪', 'Angelic Music World', 'F*yy', '萬有引力'],
    ['米津玄師-IRIS OUT 中文翻唱 Cover by 計畫通行', '計畫通行', '米津玄師', 'IRIS OUT'],
    ['麋先生MIXER【廢廢Veg Out】Official Music Video / 公視迷你劇集《大債時代》片尾曲', '麋先生MIXER', '麋先生', '廢廢'],
    ['楊丞琳 Rainie Yang - 雨愛 歌詞 lyrics SMDlyrics', 'SMD lyrics', '楊丞琳', '雨愛'],
    ['[또 오해영 (Another Miss Oh) OST Part 5] 정승환 (Jung Seung-Hwan) 너였다면 (If It Is You) MV', 'STONE MUSIC', '정승환', '너였다면'],
    ['OST | 片尾曲MV《落墨》 钟汉良深情献唱！【锦心似玉 The Sword and The Brocade】', '腾讯视频 - Get the WeTV APP', '钟汉良深情献唱', '落墨'],
    ['[Ado]  "Bad Apple!!" Cover ', 'Ado Fan', 'Ado', 'Bad Apple!!'],
    ['Santé - ?te 壞特｜Official Lyric Video', 'ChynaHouse', 'Santé', '壞特']
  ];
  const wrong = cases.map(([title, channel, artist, song]) => ({ title, got: parseTrackMetadata(title, channel), artist, song }))
    .filter(({ got, artist, song }) => got.artist !== artist || got.title !== song)
    .map(({ title, got, artist, song }) => `${title} → ${got.artist} / ${got.title}，應為 ${artist} / ${song}`);
  assert.deepEqual(wrong, []);
});

test('what was found corrects the names on the badge, but a cover keeps its own singer', async () => {
  const look = async (title, channel, record) => {
    const svc = new LyricsService();
    svc._fetchJson = async (url) => (url.includes('/get?') ? null : [{ syncedLyrics: '[00:01.00]a\n[00:02.00]b', ...record }]);
    svc._fetchFallbackJson = async () => ({});
    const found = await svc.fetchLyrics({ ...parseTrackMetadata(title, channel), rawTitle: title, rawArtist: channel, duration: record.duration });
    const again = await svc.fetchLyrics({ ...parseTrackMetadata(title, channel), rawTitle: title, rawArtist: channel, duration: record.duration });
    assert.deepEqual(again.reading, found.reading, 'the same from the cache');
    return found.reading;
  };
  // Nothing in this title says which one is the singer
  assert.deepEqual(await look('Santé - ?te 壞特｜Official Lyric Video', 'ChynaHouse', { trackName: 'Santé', artistName: '坏特 ?te', duration: 214 }), { artist: '壞特', title: 'Santé' });
  assert.deepEqual(await look('雨爱 (Rainie Love) - Rainie Yang [Ch/Pinyin/Eng Lyrics]', 'Exzelyon', { trackName: '雨愛', artistName: 'Rainie Yang', duration: 260 }), { artist: 'Rainie Yang', title: '雨爱' });
  // Already right, and a cover under the original singer's lyrics: no change
  assert.equal(await look('陳粒 - 果實', '黑市音樂', { trackName: '果實', artistName: '陳粒', duration: 262 }), null);
  assert.equal(await look('趙乃吉 - 多想留在你身邊【動態歌詞】翻唱歌曲 (原唱:劉增瞳)', '4K Music Make', { trackName: '多想留在你身邊', artistName: '劉增瞳', duration: 213 }), null);
});
