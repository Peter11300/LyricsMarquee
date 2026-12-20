'use strict';

// Every title bug so far had the same shape: a singer and a song were written in a way we did not expect.
// So: write known names in every known way, with every known kind of noise, and read them back.

const test = require('node:test');
const assert = require('node:assert/strict');

const { forAll } = require('./support/forAll');
const { parseTrackMetadata, isLikelyNonMusic, stripNoise, nameVariants, artistVariants } = require('../src/main/trackParser');
const { LyricsService, scoreCandidate, parseLRC, toSimplified } = require('../src/main/lyricsService');
const { computeTitleOverlap } = require('../src/main/mvSyncService');
const { sanitizeAppearance } = require('../src/shared/appearance');
const { isNewerVersion } = require('../src/main/updateService');

const SINGERS = ['陳粒', '老王樂隊', '周杰倫', '拍謝少年', '米津玄師', 'Hello Nico', 'deca joins', 'YOASOBI', 'IU', 'Taylor Swift', '9m88'];
// The second line: real songs whose names contain the very words we remove as noise
const SONGS = ['Just Dance', 'Lost in Translation', 'The Last Performance', 'I Knew I Loved You', 'Live Forever', 'Video Games', 'Piano Man', 'Break My Cover',
  'Stay With Me', '果實', '花', '安九', '群青', '那些失眠的夜', '望時間會留', 'Shape of You', 'Love Story', 'above the time', 'FOCUS'];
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

test('property: what a music player or the user typed is taken literally', () => {
  forAll((r) => {
    const [singer, song] = [r.pick(SINGERS), r.pick([...SONGS, '#SELFIE', 'Clean', 'Cover Me', 'Lyrics', 'Audio', '(Everything I Do) I Do It For You', 'Lost - In Space', 'HD'])];
    const read = parseTrackMetadata(song, singer, { trustArtist: true });
    const names = [read, ...read.alternates].map((x) => x.title);
    assert.ok(names.includes(song), `"${song}" became ${names.join(' / ')}`);
    assert.equal(read.artist, singer);
  });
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
    ['米津玄師-IRIS OUT 中文翻唱 Cover by 計畫通行', '計畫通行', '計畫通行', 'IRIS OUT'],
    ['麋先生MIXER【廢廢Veg Out】Official Music Video / 公視迷你劇集《大債時代》片尾曲', '麋先生MIXER', '麋先生', '廢廢'],
    ['楊丞琳 Rainie Yang - 雨愛 歌詞 lyrics SMDlyrics', 'SMD lyrics', '楊丞琳', '雨愛'],
    ['[또 오해영 (Another Miss Oh) OST Part 5] 정승환 (Jung Seung-Hwan) 너였다면 (If It Is You) MV', 'STONE MUSIC', '정승환', '너였다면'],
    ['OST | 片尾曲MV《落墨》 钟汉良深情献唱！【锦心似玉 The Sword and The Brocade】', '腾讯视频 - Get the WeTV APP', '钟汉良', '落墨'],
    ['王心凌 -《一點點》Official Lyrics Video【高音質 動態歌詞 Lyrics】', 'CST Music Channel', '王心凌', '一點點'],
    ['生命氣息樂團  生命邊緣人', 'J Stone (J.S)', '生命氣息樂團', '生命邊緣人'],
    ['【顏社】Leo王 - 拖油瓶 (Music Video)', '顏社 KAO!INC.', 'Leo王', '拖油瓶'],
    ['The Beatles - The Beatles - Let It Be (Official Music Video) [Remastered 2015]', 'The Beatles', 'The Beatles', 'Let It Be'],
    ['back number-Blue Amber', 'back number', 'back number', 'Blue Amber'],
    ['玖壹壹(Nine one one) - LOCAL 官方MV首播', '玖壹壹', '玖壹壹', 'LOCAL'],
    ['Angela 張韶涵 - That Girl官方完整HD版MV [That Girl Official HD MV]', '張韶涵Angela Zhang', '張韶涵', 'That Girl'],
    ['完整版——周传雄《寂寞沙洲冷》空灵女声版 ，【动态歌词lyrics】#治愈女声', 'Some Uploader', '周传雄', '寂寞沙洲冷'],
    ['完整版——周传雄《寂寞沙洲冷》空灵女声版 ，【动态歌词lyrics】#治愈女声 #柯唯Chole #经典老歌', 'Chole (柯唯)', 'Chole', '寂寞沙洲冷'],
    ['Dandadan - Opening FULL "Otonoke" by Creepy Nuts (Lyrics)', 'Jamong', 'Creepy Nuts', 'Otonoke'],
    ['Secrets of the Silent Witch Opening FULL — Hitsujibungaku『Feel』Lyrics (KAN/ROM/ENG)', 'MAFUYU', 'Hitsujibungaku', 'Feel'],
    ['幼女戦記 Full ED 歌詞 - Los! Los! Los! by 碧悠木', 'The Soul of Wind', '碧悠木', 'Los! Los! Los!'],
    ['Lewis Capaldi - Still Into You (Paramore cover) in the Live Lounge', 'BBCRadio1VEVO', 'Lewis Capaldi', 'Still Into You'],
    ['Post Malone - I Like You (A Happier Song) w. Doja Cat [Official Music Video]', 'Post Malone', 'Post Malone', 'I Like You'],
    ['Canfree | 安樂活 LIVE GOOD (Official Music Video) feat. Trout Fresh/呂士軒', 'Canfree', 'Canfree', '安樂活'],
    ['Uh huh - Ape 高愷蔚｜Official Music Visual (HD)', 'ChynaHouse', '高愷蔚', 'Uh huh'],
    ['「カーテンコール」優里 "ヒロアカ" スペシャルミュージックビデオ／『僕のヒーローアカデミア』7期第2クールOPテーマ アニメMV', 'TOHO animation チャンネル', '優里', 'カーテンコール'],
    ['M2M ♪ The Day You Went Away 320k 經典情歌 中英文字幕 動態歌詞 Lyrics ♬ 高音質 KTV Aina Music', 'Aina Music', 'M2M', 'The Day You Went Away'],
    ['蕭敬騰 複製人 完整版MV -華納official HQ官方版MV', '華納音樂 Warner Music Taiwan', '蕭敬騰', '複製人'],
    ['【歌手·单曲纯享】#YELLOW #黄宣《#独上C楼》标志性的形象搭配独特的音乐风格 #OneTake | Singer 2024 EP2 | MangoTV', '湖南卫视芒果TV官方频道', '黄宣', '独上C楼'],
    ['林必媜 Gean Lim丨舞女(闽南语版)【情深深雨濛濛 专辑】官方4k MV首播｜Official 4K Music Video', 'Metro Muzik Chinese 樂都唱片', '林必媜', '舞女'],
    ['陶喆 David Tao - 愛很簡單 (I Love You)【字幕歌詞】 Chinese Pinyin Lyrics I 1997 年《David Tao》專輯。', 'NKstudio73', '陶喆', '愛很簡單'],
    ['郭力原唱一首伤感情歌《对你犯了错》，歌词走心，歌声动听而深情', "小宝音悦丨Bao's Music Joy", '郭力', '对你犯了错'],
    ['悠禾演唱2026超火伤感情歌《爱已入了心情已入了骨》#伤感音乐 ', '小宇音乐Xiaoyu Music', '悠禾', '爱已入了心情已入了骨'],
    ['【纯享版】张碧晨侯明昊全新演绎《甲乙丙丁(你我怎么两清)》 把爱情里的拉扯唱到极致！#天赐的声音7', '浙江卫视音乐频道', '张碧晨侯明昊', '甲乙丙丁'],
    ['[60fps] 張韶涵 Angela Zhang - 昔漣 Ripples of Past Reverie [Official Music Video] 官方完整版MV（《崩壞：星穹鐵道》中文單曲）', 'Mainland China CPOP MV 2', '張韶涵', '昔漣'],
    ['HOW THE WORLD GOES (Official MV) | A Message to the World', 'Supa Fantastic', 'Supa Fantastic', 'HOW THE WORLD GOES'],
    ['The Chainsmokers - #SELFIE (Official Music Video)', 'TheChainsmokersVEVO', 'The Chainsmokers', 'SELFIE'],
    ["David Bowie - Let's Dance (Official Video)", 'David Bowie', 'David Bowie', "Let's Dance"],
    ["Bryan Adams - (Everything I Do) I Do It For You", 'BryanAdamsVEVO', 'Bryan Adams', 'I Do It For You'],
    ['Things I Wish I Knew', 'Some Singer - Topic', 'Some Singer', 'Things I Wish I Knew'],
    ['纯享：康姆士《你要如何我们就如何》独特口音唱出专属浪漫 | 乐队的夏天2 | iQiyi综艺精选', 'iQIYI 潮综艺', '康姆士', '你要如何我们就如何'],
    ['【影視劇ost】劉宇寧 | 折月亮《折月亮》影視劇主題曲 When I Meet The Moon OST #林一 #盧昱曉', '剧好听', '劉宇寧', '折月亮'],
    ['于冬然 - 座位『你身邊的那位代替了我的座位，他的手捧著玫瑰承諾餘生都奉陪。』【動態歌詞 | Pinyin Lyrics】【PENGUIN MUSIC】', 'Pen Q Music', '于冬然', '座位'],
    ['Lyra·雲音 翻唱 超好聽 | 《再回首》 | 女聲版1 |  原唱:姜育恆 |再回首,我心依舊', '好聽歌曲(Good songs)', 'Lyra·雲音', '再回首'],
    ['[Ado]  "Bad Apple!!" Cover ', 'Ado Fan', 'Ado', 'Bad Apple!!'],
    ['Santé - ?te 壞特｜Official Lyric Video', 'ChynaHouse', 'Santé', '壞特']
  ];
  const wrong = cases.map(([title, channel, artist, song]) => ({ title, got: parseTrackMetadata(title, channel), artist, song }))
    .filter(({ got, artist, song }) => got.artist !== artist || got.title !== song)
    .map(({ title, got, artist, song }) => `${title} → ${got.artist} / ${got.title}，應為 ${artist} / ${song}`);
  assert.deepEqual(wrong, []);
});

test('a record with singer and song swapped does not win over the correct ones', async () => {
  const svc = new LyricsService();
  const lrc = '[00:01.00]a\n[00:02.00]b';
  const swapped = { trackName: 'OneRepublic', artistName: 'If I Lose Myself', duration: 242, syncedLyrics: lrc };
  const correct = { trackName: 'If I Lose Myself', artistName: 'OneRepublic', duration: 242, syncedLyrics: lrc };
  svc._fetchJson = async (url) => (url.includes('/get?') ? swapped : [swapped, correct, correct, correct]);
  svc._fetchFallbackJson = async () => ({});
  const title = 'If I Lose Myself - OneRepublic (Lyrics) 🎵';
  // The second look must not cost a second wait
  let open = 0;
  let waits = 0;
  const answer = svc._fetchJson;
  svc._fetchJson = async (url) => {
    if (open++ === 0) waits++;
    await new Promise((resolve) => setImmediate(resolve));
    open--;
    return answer(url);
  };
  const found = await svc.fetchLyrics({ ...parseTrackMetadata(title, 'Pillow'), rawTitle: title, rawArtist: 'Pillow', duration: 242 });
  assert.equal(found.trackName, 'If I Lose Myself');
  assert.equal(waits, 1);
  assert.deepEqual(found.reading, { artist: 'OneRepublic', title: 'If I Lose Myself' });
});

test('of several singers with the same song name and length, the one most records agree on is used', async () => {
  const svc = new LyricsService();
  const record = (artistName) => ({ trackName: 'Golden', artistName, duration: 199, syncedLyrics: '[00:01.00]a\n[00:02.00]b' });
  svc._fetchJson = async (url) => (url.includes('/get?') ? null : [record('Mt. Wolf'), record('HUNTR/X'), record('HUNTR/X'), record('HUNTR/X')]);
  svc._fetchFallbackJson = async () => ({});
  const title = '‘Golden’ Lyric Video | KPop Demon Hunters | Netflix Family';
  const found = await svc.fetchLyrics({ ...parseTrackMetadata(title, 'Netflix Family'), rawTitle: title, rawArtist: 'Netflix Family', duration: 199 });
  assert.equal(found.artistName, 'HUNTR/X');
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
  // The song was found although the title could not be taken apart: its own names are used
  assert.deepEqual(await look('伍佰&China Blue 我們註定在一起 HD 官方 MV', 'UNIVERSAL MUSIC TAIWAN 環球音樂', { trackName: '我們註定在一起', artistName: '伍佰 & China Blue', duration: 299 }), { artist: '伍佰 & China Blue', title: '我們註定在一起' });
  assert.deepEqual(await look('英皇娛樂 許靖韻 Angela Hui《連自己都不夠快樂》(People Pleaser) [Official MV]', '許靖韻「小背心」Angela Hui', { trackName: '連自己都不夠快樂 (Live)', artistName: '許靖韻', duration: 215 }), { artist: '許靖韻', title: '連自己都不夠快樂' });
  // Records can be as messy as titles
  assert.equal(await look('RADWIMPS - KANATAHALUKA [Official Music Video]', 'RADWIMPS', { trackName: 'RADWIMPS - KANATAHALUKA [Official Music Video]', artistName: 'RADWIMPS', duration: 397 }), null);
  assert.deepEqual(await look('伍佰   浪人情歌 無損音樂FLAC 歌詞LYRICS 純享', 'MusicDelta', { trackName: '伍佰 - 浪人情歌', artistName: '伍佰 - 浪人情歌', duration: 269 }), null);
  assert.deepEqual(await look('always be my always - Kimberley Chen 陳芳語 ｜official music video', 'Kimberley Chen', { trackName: 'always be my always - Chinese', artistName: 'Kimberley Chen', duration: 262 }), { artist: 'Kimberley Chen', title: 'always be my always' });
  // Several singers: naming one of them is right, and the other order is still recognised
  assert.deepEqual(await look("LISA / 和你在一起 When I'm With You (feat. 泰拉 Tyla) (中字MV)", '台灣索尼音樂 Sony Music Taiwan', { trackName: "When I'm With You", artistName: 'LISA Tyla', duration: 173 }), { artist: 'LISA', title: "When I'm With You" });
  assert.equal(await look('Bii畢書盡 & 徐暐翔Vash Hsu《想要保護的 As Long As》Official Music Video', '台灣索尼音樂', { trackName: '想要保護的', artistName: '畢書盡 徐暐翔', duration: 256 }), null);
  // Of the names in the database, the one the video uses
  assert.equal((await look('(G)I-DLE /. Queencard 美麗女王【MV 韓繁中字 Chinese Lyrics】', 'JT的翻譯小窩', { trackName: '퀸카 (Queencard)', artistName: '(G)I-DLE', duration: 161 })).title, 'Queencard');
  // Already right, and a cover under the original singer's lyrics: no change
  assert.equal(await look('陳粒 - 果實', '黑市音樂', { trackName: '果實', artistName: '陳粒', duration: 262 }), null);
  assert.equal(await look('完整版——张惠妹《趁早》空灵女声版，【动态歌词lyrics】#柯唯Chole', 'Chole (柯唯)', { trackName: '趁早', artistName: '張惠妹', duration: 322 }), null);
  assert.equal(await look('趙乃吉 - 多想留在你身邊【動態歌詞】翻唱歌曲 (原唱:劉增瞳)', '4K Music Make', { trackName: '多想留在你身邊', artistName: '劉增瞳', duration: 213 }), null);
});

test('real titles: the first reading is not worse than before (test/data/titles.json)', () => {
  // [title, channel, accepted singers, accepted songs], labelled independently of this program. Raise the number when
  // it gets better. Titles that do not say who sings are corrected later by the lyrics that are found.
  const AT_LEAST = 591;
  const rows = require('./data/titles.json');
  const norm = (s) => toSimplified(String(s)).normalize('NFKC').toLowerCase().replace(/妳/g, '你').replace(/[\s\p{P}\p{S}]+/gu, '');
  const matches = (variants, got, accepted) => {
    const names = variants(got).map(norm);
    if (accepted.some((x) => variants(x).map(norm).some((y) => y && names.includes(y)))) return true;
    // Several accepted names written together: "黄霄雲 刘端端", "一九四五 1945"
    return norm(got) !== '' && [...accepted].map(norm).filter(Boolean).sort((a, b) => b.length - a.length).reduce((rest, x) => rest.split(x).join(''), norm(got)) === '';
  };
  const right = rows.filter(([title, channel, singers, songs]) => {
    const read = parseTrackMetadata(title, channel);
    return matches(nameVariants, read.title, songs) && (singers.length === 0 || matches(artistVariants, read.artist, singers));
  }).length;
  assert.ok(right >= AT_LEAST, `${right} of ${rows.length} read correctly, was ${AT_LEAST}`);
  assert.ok(AT_LEAST >= right - 5, `${right} of ${rows.length} now: raise AT_LEAST`);
});
