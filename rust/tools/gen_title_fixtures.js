// What the JavaScript title functions answer, for tests/titles_diff.rs to compare with.
//   node rust/tools/gen_title_fixtures.js            -> tests/fixtures/titles_cases.json.gz (in the repository)
//   node rust/tools/gen_title_fixtures.js 200000     -> target/titles_big.json.gz (that many random titles, local only)
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const parser = require('../../src/main/trackParser');

const root = path.join(__dirname, '..', '..');
const read = (file) => fs.readFileSync(path.join(root, file), 'utf8');

let seed = 20261222;
const pick = (n) => {
  seed = (seed * 48271) % 2147483647;
  return seed % n;
};
const one = (list) => list[pick(list.length)];

const real = JSON.parse(read('test/data/titles.json')).map(([title, channel]) => [title, channel]);

/** Every quoted string of the tests that look at titles: titles, channels, singers, songs, noise. */
function testStrings() {
  const literal = /'((?:[^'\\\n]|\\.)*)'|"((?:[^"\\\n]|\\.)*)"|`((?:[^`\\]|\\.)*)`/g;
  const found = new Set();
  for (const file of ['test/titles.test.js', 'test/core.test.js']) {
    // Line by line, so that an apostrophe in a comment cannot put the rest of the file out of step
    for (const line of read(file).split('\n')) {
      for (const m of line.matchAll(literal)) found.add((m[1] ?? m[2] ?? m[3]).replace(/\\(.)/g, '$1'));
    }
  }
  return [...found];
}

const strings = testStrings();

/** The ways of writing "singer, song" that titles.test.js knows. */
function written() {
  const singers = ['陳粒', '老王樂隊', '周杰倫', '米津玄師', 'Hello Nico', 'IU', 'Taylor Swift', '9m88'];
  const songs = ['Just Dance', 'Lost in Translation', 'I Knew I Loved You', 'Live Forever', 'Piano Man', 'Break My Cover', '果實', '花', '群青', 'FOCUS'];
  const labels = ['黑市音樂', 'HYBE LABELS', 'THE FIRST TAKE', 'CST Music Channel'];
  const works = ['《棋魂》片尾曲', '(電影《太空潛航者》主題曲)', 'TVアニメ『ブルーロック』主題歌', '【三立八點檔『炮仔聲』片頭曲】'];
  const noise = ['', ' Official Music Video', '【動態歌詞Lyrics】', ' [Official MV]', ' 官方MV', ' M/V', '（官方完整版）', ' #翻唱 #新歌', ' 🎵', ' - YouTube'];
  const forms = [
    (a, s) => `${a} - ${s}`, (a, s) => `${a} – ${s}`, (a, s) => `${a}《${s}》`, (a, s) => `${a}〈${s}〉`, (a, s) => `${a}【${s}】`,
    (a, s) => `${a}「${s}」`, (a, s) => `${a} "${s}"`, (a, s) => `${a} '${s}'`, (a, s) => `${a}｜${s}`, (a, s) => `${a} _ ${s}`,
    (a, s) => `${a} l ${s}`, (a, s) => `${s} / ${a}`, (a, s) => `${a} - ${s}『一個人走在路上，想起了你』`, (a, s) => `(3) ${a} - ${s}`
  ];
  return Array.from({ length: 500 }, (_, i) => {
    const [singer, song] = [one(singers), one(songs)];
    const work = pick(4) === 0 ? ` ${one(works)}` : '';
    return [forms[i % forms.length](singer, song) + work + one(noise), pick(2) ? singer : one(labels)];
  });
}

// Real titles cut at their seams, and everything that has ever confused a pattern
const cuts = /(\s+|[()[\]【】《》〈〉「」『』（）|｜\-–—/:："'“”]|feat\.|official)/i;
const words = [...new Set([...real.map(([t]) => t), ...strings].flatMap((t) => t.split(cuts)).filter(Boolean))];
const odd = [
  '（', '）', '［', '］', '＜', '＞', '＆', '：', '“', '”', '＂', '‘', '’', '＇', '｜', '│', '丨', '〖', '〗', '／', '－', '♪', '♫', '★', '❤', '«', '»', '¦',
  ' ', ' ', ' ', '  ', '   ', '\t', '\n', '\r\n', '\u00a0', '\u3000', '\u3000\u3000\u3000', '\u200b', '\u2009', '\ufeff', '\u0085', '\u2028', '\u180e',
  '(', ')', '((', '))', '[', ']', '【', '】', '《', '》', '〈', '〉', '「', '」', '『', '』', '"', "'", '|', '||', '/', '-', ' - ', '–', '—', '_', ' _ ', ':', '、', ',', '×',
  ' x ', ' & ', ' + ', ' vs. ', ' l ', ' I ', '  I  ', '#', ' #', '@', ' @abc.d', '…', '!', '！', '。', '？', '?', '~', '.', '·', '•',
  '🎵', '🔥', '👨‍👩‍👧', '👍🏽', '🇹🇼', '©', '®', '™', '‼', '𝐎𝐟𝐟𝐢𝐜𝐢𝐚𝐥', '𝐌𝐕', '𠮷', '𡞱', '𠮷野家', '𐐨', '⿰钅监', '⿰', 'ｆｕｌｌ', 'Ａ', 'ﬁ', 'İ', 'ſ', 'K', 'é', 'e\u0301', 'Σ', 'ß',
  'MV', 'mv', 'M/V', 'Official', 'OFFICIAL', 'official ', ' Music Video', 'Lyrics', ' lyric video', 'HD', '4K', '320k', 'OST', 'O.S.T.', ' ost ', 'Cover', ' cover', 'cover by ', 'Covered by ',
  'feat.', ' ft. ', ' feat ', ' featuring ', ' w/ ', ' with ', '(with ', 'by ', ' by ', 'Live', ' Live at ', 'Remastered', ' - Remastered 2011', ' - Topic', ' - topic', 'from ', 'version', 'ver.', 'prod.',
  'TV Anime', 'TVアニメ', 'アニメ', 'Movie', '電影', '電視劇', '主題曲', '片尾曲', '主題歌', 'テーマ', '専輯', '專輯', '2002年', '2024', '我是歌手', 'Singer 2024', 'I AM A SINGER',
  '翻唱', '原唱', '原唱:', '经典', '演唱', '全新演绎', '合唱', '女声版', '纯享', '完整版', '官方', '動態歌詞', '歌詞版', '中英字幕', 'Opening', ' op ', ' ed ', 'theme',
  '陳', '王菲', '張韶涵', '高愷蔚', '樂團', '合唱團', '花', '光', 'Light', '晴天', 'Sunny Day', 'アイドル', 'ヤラララ', '그대', '시간의 바깥', '歌ってみた', '弾いてみた', 'Jay-Z', 'back number',
  '#SELFIE', 'Netflix', 'Spotify', 'Podcast', 'ep. 12', 'S05E01', '第 3 集', '開箱', 'trailer', "let's play", 'YouTube', ' - YouTube', ' | Spotify', '(12) ', '(99+) '
];

function spliced() {
  const length = 1 + pick(pick(4) === 0 ? 30 : 12);
  let title = '';
  for (let i = 0; i < length; i++) {
    const kind = pick(10);
    if (kind < 3) title += one(odd);
    else if (kind < 4) title += ' ';
    else title += one(words) + (pick(3) === 0 ? ' ' : '');
  }
  return title;
}

function channelFor(title) {
  const kind = pick(10);
  if (kind === 0) return '';
  if (kind === 1) return `${one(words)} - Topic`;
  if (kind === 2) return spliced().slice(0, 30).toWellFormed();
  if (kind === 3) return Array.from(title).slice(0, 1 + pick(8)).join('');
  if (kind === 4) return one(words) + one(['', ' Official', 'VEVO', ' Music', '官方頻道', ' Records', 'TV']);
  return one(real)[1];
}

/** Every word of every list the patterns know, in the places where it matters: random titles miss some of them. */
function keywords() {
  const list = (words) => words.split('|');
  const noise = list('official|music video|M/V|PV|lyrics|lyric|pinyin|jyutping|romanized|HD|4K|UHD|HQ|FLAC|visualizer|color coded|engsub|remastered|OST|cover by|covered by|english translation|audio|live|full ver.|short ver|ver.|version|sub|subs|eng|chn|chi|jpn|rom|han|cc|topic|explicit|clean|acoustic|piano|cover|bgm|theme|teaser|performance|prod.|超好聽|超好听|新歌|新版|首播|單曲|单曲|動態歌詞|动态歌词|拼音|純享|纯享|完整版|官方|高音質|高音质|無損|无损|中字|字幕|歌詞|歌词|翻唱|現場|现场|原唱|가사|歌ってみた|踊ってみた|弾いてみた|주제가');
  const trailing = list('chinese lyrics|english lyric video|歌詞 translation|official music video|lyric video|official dance video|dance practice video|official audio|official anime|full version|HD版|高清版|高畫質|高清音質|抖音版|320k|KTV|中英文字幕|經典情歌|经典情歌|歌詞版|歌词版|無損音樂|无损音质|純享版|纯享版|粵語版|粤语版|國語版|アニメ|主題曲|主题曲|英文翻唱歌曲|中日翻譯|翻译');
  const theme = list('主題曲|主题曲|片尾曲|片頭曲|片头曲|插曲|印象曲|推廣曲|推广曲|宣傳曲|宣传曲|寄意曲|分手曲|片頭|片尾|主題歌|挿入歌|テーマ|オープニング|エンディング|OST|O.S.T.');
  const work = list('電影|电影|電視劇|电视剧|連續劇|连续剧|劇集|剧集|影集|影視劇|影视剧|韓劇|韩剧|台劇|大戲|八點檔|動畫電影|アニメーション映画|アニメーション|動畫|动画|TVアニメ|TV アニメ|アニメ|映画|ドラマ|Movie|TV Anime|Anime|Drama');
  const channels = list('records|record|music|VEVO|official|channel|entertainment|TV|studio|label|labels|lyrics|SMTOWN|1theK|JYP|FIRST TAKE|session|network|anime|movie|vibes|唱片|音樂|音乐|娛樂|娱乐|官方|頻道|频道|歌詞|歌词|華研|チャンネル|公式');
  const segments = list('live at|live in|20 24 live|2024 live|sessions|first take|singer|lyrics|chinese song|theme songs|official|subs|vocal|version|classic|tribute|cover by|ost|mango tv|大團誕生|翻唱|愛奇藝|爱奇艺|經典情歌|台劇|公視|公视|華語|华语|歌詞|女声|女聲|男声');
  const nonMusic = list('podcast|vlog|unboxing|tutorial|walkthrough|gameplay|playthrough|lets play|let\'s play|livestream|trailer|teaser|review|reaction|episode|highlight|highlights|interview|documentary|lecture|webinar|course|breaking news|ep 3|ep.12|s05e01|開箱|教學|評測|實況|攻略|新聞|專訪|訪談|播客|精華|預告|影評|解說|劇透|紀錄片|演講|課程|直播|日常紀錄|第 3 集|第12話|第2期');
  const platforms = list('netflix|disney+|prime video|HBO|twitch|動畫瘋|愛奇藝|LINE TV|friday影音|catchplay');
  const surnames = '陳陈林李王張张劉刘蔡楊杨鄭郑謝谢郭洪邱曾廖賴赖徐周葉叶蘇苏莊庄呂吕羅罗蕭萧潘簡简朱鍾钟蔣蒋彭詹胡施沈余盧卢梁趙赵顏颜柯翁魏孫孙戴范宋鄧邓杜傅侯曹薛卓馮冯董姚鄒邹韓韩譚谭袁崔古';
  const rareSurnames = '高黃黄方江石夏白馬马金唐孔龔龚曲溫温';
  const cases = [];
  const add = (title, channel = 'Some Uploader') => cases.push([title, channel]);
  for (const w of [...noise, ...theme, ...work]) {
    add(`陳粒 - 果實【${w}】`);
    add(`果實 (${w}) - 陳粒`);
    add(`陳粒 ${w} - 果實`);
    add(`周杰倫《晴天》${w}`);
    add(`${w} | 晴天 / 周杰倫 ${w}`);
  }
  for (const w of trailing) {
    add(`周杰倫 晴天 ${w}`);
    add(`陳粒 - 果實 ${w}`);
  }
  for (const w of theme) add(`電影《太空潛航者》${w} 《晴天》${w}`);
  for (const w of work) add(`周杰倫 晴天 ${w}「太空潛航者」`);
  for (const w of channels) add('陳粒 - 果實', `Some ${w}`);
  for (const w of segments) add(`晴天 | ${w} | 周杰倫`);
  for (const w of nonMusic) add(`某某 ${w} 某某`);
  for (const w of platforms) add(`${w} 某某`);
  for (const c of surnames) add(`晴天下雨 - ${c}小明`);
  for (const c of rareSurnames) add(`Uh huh - Ape ${c}小明`);
  return cases;
}

const randoms = (count) => Array.from({ length: count }, () => {
  const title = spliced();
  return [title, channelFor(title)];
});

// Short pieces packed densely, like the "any text at all" property of titles.test.js
const marks = [...'《》〈〉【】「」『』[]()（）"\'“”‘’|/-–—_:!！。?？,，、&×#@♪…\n', ' ', '  ', '   ', ' - ', ' / ', ' | ', ' l ', ' I ', 'a', 'b', 'A', '花', '陳', '王', '高', 'ア', '이', '光',
  'MV', 'Official', ' official ', 'cover', 'Cover', 'by ', 'feat.', 'with ', 'ost', 'ver', 'live', 'from ', 'Topic', 'by', '主題曲', '片尾曲', '电影', 'TVアニメ', '翻唱', '经典', '演唱', '合唱', '原唱', '歌词', '纯享', '版', '樂團',
  '2024', '19', '\u200b', '\u3000', '\u00a0', '\ufeff', '\u0085', '🎵', '𝐌', '𠮷', 'İ', 'ſ', 'K', 'é'];
const soup = () => Array.from({ length: 1 + pick(40) }, () => one(marks)).join('');
const soups = (count) => Array.from({ length: count }, () => {
  const title = soup();
  return [title, pick(3) === 0 ? soup() : channelFor(title)];
});

const DURATIONS = [null, 0, 200, 720, 720.5, 3600, NaN];
const SOURCES = ['', 'Chrome', 'Spotify', 'YT Music', 'Edge'];

function answers([title, channel]) {
  const parsed = (trustArtist) => {
    const p = parser.parseTrackMetadata(title, channel, { trustArtist });
    return [p.title ?? '', p.artist ?? '', p.alternates.map((x) => [x.artist ?? '', x.title ?? ''])];
  };
  const nonMusic = SOURCES.flatMap((source) => DURATIONS.map((d) => (parser.isLikelyNonMusic(title, channel, d, source).nonMusic ? '1' : '0'))).join('');
  return [
    title, channel, parsed(false), parsed(true),
    parser.nameVariants(title), parser.artistVariants(channel), parser.artistVariants(title), parser.nameVariants(channel),
    parser.stripNoise(title), parser.stripNoise(channel),
    parser.isCoverTitle(title), parser.isLabelChannel(channel), parser.isMusicPlayer(channel), nonMusic
  ];
}

const big = Number(process.argv[2]) || 0;
let cases;
if (big) {
  seed = 7 + big;
  cases = [...randoms(big / 2), ...soups(big / 2)];
} else {
  const extra = [['', ''], [' ', ' '], ['-', '-'], ['()', '()'], ['【】', 'x - Topic'], ['', 'Some Singer - Topic'], ['Song', ' - Topic'], ['Spotify', 'Spotify']];
  const quoted = strings.map((s) => [s, one(['', one(real)[1], one(strings)])]);
  cases = [...real, ...quoted, ...written(), ...keywords(), ...extra, ...randoms(2400)];
}

const out = big ? path.join(root, 'rust', 'target', 'titles_big.json.gz') : path.join(__dirname, '..', 'tests', 'fixtures', 'titles_cases.json.gz');
fs.mkdirSync(path.dirname(out), { recursive: true });
// A pattern without the u flag can cut an emoji in half; Rust texts cannot hold half of one
const json = JSON.stringify(cases.map(answers), (_, v) => (typeof v === 'string' ? v.toWellFormed() : v));
const packed = zlib.gzipSync(json, { level: 9 });
packed[9] = 255;
fs.writeFileSync(out, packed);
console.log(`${cases.length} cases, ${json.length} -> ${packed.length} bytes: ${out}`);
