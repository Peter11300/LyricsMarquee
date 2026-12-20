'use strict';

/**
 * Smart parser for cleaning messy YouTube / browser / GSMTC / media-control
 * titles into clean (artist, title) candidates for accurate lyrics lookup.
 */

const { NOISE_WORD_RE, THEME_RE, stripTrailingNoise, cleanPlayerTitle, cleanTitle, collapseSpaces, stripNoise, stripPlatformSuffix } = require('./titleCleaner');

// "with" only in brackets: "Stay With Me" is a song name
const FEAT_RE = /\s*[(\[]\s*with\s+[^)\]]+[)\]]|\s+w[./]\s+.*$|\s*[(\[]?\s*\b(?:(?:feat|ft)\.\s*|(?:feat|ft|featuring)\s+)[^)\]]+[)\]]?/gi;

// Uploaders that are a label, a TV channel or a lyrics channel rather than the singer
const CHANNEL_NOISE_RE = /(?:records?|music|vevo|official|channel|entertainment|tv|studio|labels?|lyrics?|smtown|1thek|jyp|first take|sessions?|network|anime|movies?|vibes?|唱片|音樂|音乐|娛樂|娱乐|官方|頻道|频道|歌詞|歌词|華研|チャンネル|公式)/i;

// "| ..." parts that describe the video instead of naming the artist or the song
const NOISE_SEGMENT_RE = /\b(?:live\s+(?:at|in|from|ver|video)|20\d\d\s+live|sessions?|first take|singer|lyrics?|(?:chinese|mandarin|theme)\s+songs?|official|subs?|vocal|version|classic|tribute|cover\s+by|ost|mango\s*tv)\b|大團誕生|翻唱|愛奇藝|爱奇艺|[經经]典情歌|台劇|公視|公视|華語|华语|歌詞|歌词|女声|女聲|男声/i;

// Parentheses that hold a version note, so their content is never another name of the song
const VERSION_NOTE_RE = /feat|ft\.|prod|from|ver|版|live|cover|remix|reloaded|mix|ost|part|\d{4}|^[國国粵粤台]$/i;

const DEDICATED_MUSIC_SOURCES_RE = /^(?:Spotify|Apple Music|KKBOX|SoundCloud|.*YT Music.*|.*Spotify Web.*)$/i;

const MUSIC_SIGNAL_RE = /(?:\bofficial\s*(?:music\s*)?video\b|\bofficial\s*audio\b|\blyric(?:s|\s*video)?\b|\bm\/?v\b|\bcover\b|\bost\b|-\s*topic\b|歌詞|歌词|純享|纯享|翻唱|主題曲|主题曲|片頭曲|片尾曲|插曲|主題歌|テーマ|歌ってみた|music\s*video)/i;

const VIDEO_PLATFORM_RE = /(?:\bnetflix\b|\bdisney\+|prime\s*video|\bhbo\b|\btwitch\b|動畫瘋|愛奇藝|line\s*tv|friday影音|catchplay)/i;

const NON_MUSIC_KEYWORD_RE = /(?:(?:\b(?:podcast|vlog|unboxing|tutorial|walkthrough|gameplay|playthrough|let'?s\s+play|livestream|trailer|teaser|review|reaction|episode|highlights?|interview|documentary|lecture|webinar|course|breaking\s+news)\b)|(?:\bep\.?\s*\d+\b|\bs\d{1,2}e\d{1,2}\b)|(?:開箱|教學|評測|實況|攻略|新聞|專訪|訪談|播客|精華|預告|影評|解說|劇透|紀錄片|演講|課程|直播|日常紀錄|第\s*\d+\s*[集話期]))/i;

const MAX_MUSIC_DURATION_SEC = 720; // 12 minutes

/** Players that supply a real artist tag, unlike a browser tab where it is the channel name. */
const isMusicPlayer = (source) => DEDICATED_MUSIC_SOURCES_RE.test(source || '');

/**
 * Heuristically detect non-music videos (podcasts, vlogs, tutorials, movies, livestreams)
 * on generic browser / video players so LyricsMarquee won't waste LRCLIB quota or block video subtitles.
 */
function isLikelyNonMusic(rawTitle = '', rawArtist = '', durationSec = null, source = '') {
  if (source && DEDICATED_MUSIC_SOURCES_RE.test(source)) {
    return { nonMusic: false, reason: null };
  }

  const combined = `${rawTitle || ''} ${rawArtist || ''}`;

  // A film's theme song uploaded by the platform itself is still music
  if (VIDEO_PLATFORM_RE.test(combined) && !MUSIC_SIGNAL_RE.test(rawTitle || '')) {
    return { nonMusic: true, reason: 'videoPlatform' };
  }

  if (typeof durationSec === 'number' && durationSec > MAX_MUSIC_DURATION_SEC) {
    return { nonMusic: true, reason: 'durationTooLong' };
  }

  // Only apply keyword heuristics when there are no explicit music markers
  if (!MUSIC_SIGNAL_RE.test(combined) && NON_MUSIC_KEYWORD_RE.test(rawTitle || '')) {
    return { nonMusic: true, reason: 'nonMusicKeyword' };
  }

  return { nonMusic: false, reason: null };
}

function unwrapOuterBrackets(text) {
  const s = collapseSpaces(text);
  const pairs = [
    ['《', '》'],
    ['【', '】'],
    ['「', '」'],
    ['『', '』'],
    ['"', '"'],
    ["'", "'"],
    ['“', '”'],
    ['‘', '’']
  ];
  for (const [open, close] of pairs) {
    if (s.startsWith(open) && s.endsWith(close) && s.length > 2) {
      return collapseSpaces(s.slice(1, -1));
    }
  }
  return s;
}

/**
 * Split a bilingual string like "艾怡良 Eve Ai" or "晴天 Sunny Day" or "Eve Ai 艾怡良"
 * into distinct language segments so matching works for either CJK or Latin names.
 */
function splitBilingualParts(text) {
  const s = collapseSpaces(text);
  if (!s) return [];
  // The other name may start with a sign or an accented letter: "?te 壞特", "Beyoncé 碧昂絲"
  const cjkFirst = s.match(/^([\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af][\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af\s·]*?)(\s*)([^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af\s()[\]][^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af()[\]]*)$/);
  const latinFirst = s.match(/^([^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af()[\]]*[^\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af()[\]\s])(\s*)([\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af][\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af\s·]*)$/);
  const [cjk, space, latin] = cjkFirst ? [cjkFirst[1], cjkFirst[2], cjkFirst[3]] : latinFirst ? [latinFirst[3], latinFirst[2], latinFirst[1]] : [];
  if (!cjk || !/\p{Script=Latin}/u.test(latin)) return [s];
  const [a, b] = [collapseSpaces(cjk), collapseSpaces(latin)];
  // A one-character name ("光 Light") needs the space, otherwise it is part of one word
  if (b.length < 2 || (a.length < 2 && !(space && cjkFirst))) return [s];
  return [...new Set([s, a, b])];
}

const HANGUL_RE = /[\uac00-\ud7af]/;
const CJK_RE = /[\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af]/;

/** Split parts, most useful for a lyrics search first: CJK name for Chinese / Japanese, Latin name for Korean. */
function languageVariants(text) {
  const [full, ...parts] = splitBilingualParts(text);
  if (!full) return [];
  const korean = parts.some((p) => HANGUL_RE.test(p));
  const ordered = [...parts].sort((a, b) => {
    const rank = (p) => (CJK_RE.test(p) === !korean ? 0 : 1);
    return rank(a) - rank(b);
  });
  return [...ordered, full];
}

function extractPrimaryLanguagePart(text) {
  return languageVariants(text)[0] || collapseSpaces(text);
}

/** "above the time(시간의 바깥)" -> every name that may appear in a lyrics database, best first. */
function nameVariants(text) {
  const clean = unwrapOuterBrackets(collapseSpaces(String(text || '').replace(FEAT_RE, ' ')).replace(/^[\s\-–—:,]+|[\s–—:,]+$/g, ''));
  if (!clean) return [];
  const outside = collapseSpaces(clean.replace(/[(\[][^()\[\]]*[)\]]/g, ' '));
  const inside = [...clean.matchAll(/[(\[]([^()\[\]]+)[)\]]/g)].map((m) => collapseSpaces(m[1])).filter((x) => x && !VERSION_NOTE_RE.test(x));
  const list = [...languageVariants(outside), ...inside.flatMap(languageVariants), outside ? '' : clean, clean].map(collapseSpaces).filter(Boolean);
  return [...new Set(list)];
}

// 3-character names that start with a surname which rarely starts a song title. Only a hint for which side of
// "A - B" is the singer; the lookup has the last word.
const PERSON_NAME_RE = /^[陳陈林李王張张劉刘蔡楊杨鄭郑謝谢郭洪邱曾廖賴赖徐周葉叶蘇苏莊庄呂吕羅罗蕭萧潘簡简朱鍾钟蔣蒋彭詹胡施沈余盧卢梁趙赵顏颜柯翁魏孫孙戴范宋鄧邓杜傅侯曹薛卓馮冯董姚鄒邹韓韩譚谭袁崔古][\u4e00-\u9fff]{2}$/;

function isPersonName(text) {
  return PERSON_NAME_RE.test(languageVariants(text)[0] || '');
}

/** "Uh huh - Ape 高愷蔚": a stage name with a three-character name behind it, next to a song without Chinese. */
function isNamedPerson(text, song) {
  return !CJK_RE.test(song) && /^[A-Za-z][\w.]*\s+[高黃黄方江石夏白馬马金唐孔龔龚曲溫温][\u4e00-\u9fff]{2}$/.test(text);
}

/** Singers joined by "&", "x", "、" are indexed under the first one in most databases. */
function artistVariants(text) {
  const all = nameVariants(text);
  const first = collapseSpaces(String(text || '').split(/\s*(?:&|、|,|×|(?<=[\u3400-\u9fff\u3040-\u30ff])\/|\s\/\s|\s[xX]\s|\svs\.?\s|\s\+\s)\s*/)[0]);
  return first && first !== collapseSpaces(text) ? [...new Set([...nameVariants(first), ...all])] : all;
}

function splitArtistTitle(text) {
  const spaced = text.match(/^(.+?)\s+[-–—]\s*(.+)$/) || text.match(/^(.+?)\s*[-–—]\s+(.+)$/);
  // "蘇宥蓉-心若下車": without spaces only when a CJK name touches the dash, so "Jay-Z" stays whole
  const m = spaced || text.match(/^([^-–—]*[\u3400-\u9fff\u3040-\u30ff])[-–—]([^-–—]{2,})$/) || text.match(/^([^-–—]{2,})[-–—]([\u3400-\u9fff\u3040-\u30ff][^-–—]*)$/);
  if (!m) return null;
  const left = stripTrailingNoise(m[1].replace(/^(?:\s*(?:【[^【】]*】|\[[^\[\]]*\]))+(?=\s*\S)/, '').replace(/\s+cover$/i, ''));
  const right = collapseSpaces(m[2].replace(/(?<=\S)\s*(?:『[^『』]{10,}』|「[^「」]{10,}」).*$/, '')); // a quoted line of the lyrics
  return left && right ? { artist: left, title: right } : null;
}

// Marks that always name a song come first; 【】「」[] are also used for quotes and side notes.
const SONG_MARKS = [
  { strong: true, re: /《([^《》]+)》/g },
  { strong: true, re: /〈([^〈〉]+)〉/g },
  { strong: false, re: /^「([^「」]+)」/g },
  { strong: false, re: /(?:^|[\s)\]】|])"([^"]+)"/g },
  { strong: false, re: /(?:^|[\s)\]】|])'((?:[^']|'(?=[a-z]))+)'(?![a-z])/gi },
  { strong: false, re: /【([^【】]+)】/g },
  { strong: false, re: /「([^「」]+)」/g },
  { strong: false, re: /『([^『』]+)』/g },
  { strong: false, re: /\[([^\[\]]{2,})\]/g }
];

/** Is position `at` inside an open bracket? "『Zhi guang(《Que gu》 ...)』" only explains the title before it. */
function isNested(text, at) {
  const before = text.slice(0, at);
  return ['()', '[]', '『』', '「」', '【】'].some(([open, close]) => before.lastIndexOf(open) > before.lastIndexOf(close));
}

/** First marked song in `text`: { before, title, after, strong } or null. */
function findMarkedSong(text) {
  let opening = null;
  for (const { strong, re } of SONG_MARKS) {
    for (const m of text.matchAll(re)) {
      const title = collapseSpaces(m[1]);
      if (!title) continue;
      const open = text.indexOf(m[1], m.index);
      if (strong && isNested(text, open - 1)) continue;
      const found = { strong, mark: text[open - 1], title, before: collapseSpaces(text.slice(0, open - 1)), after: collapseSpaces(text.slice(open + m[1].length + 1)) };
      // 「Song」singer: this mark opens a title only to name the song
      if (found.mark === '「' && !found.before && cleanSinger(found.after.replace(/["'《〈【「『\[(].*$/, ''))) return found;
      // "【爆音】[...] シェリル「ライオン」": a weak mark that opens the title is usually a tag, look further first
      if (strong || found.before) return found;
      opening = opening || found;
    }
  }
  return opening;
}

function extractBracketedSong(text) {
  const found = findMarkedSong(text);
  return found && found.before ? { artist: found.before.replace(/\s*[-–—]$/, ''), title: found.title } : null;
}

const sameName = (a, b) => {
  const [x, y] = [a, b].map((v) => v.toLowerCase().replace(/[\s\p{P}\p{S}]+/gu, ''));
  return Boolean(x && y) && (x === y || (Math.min(x.length, y.length) >= 2 && (x.includes(y) || y.includes(x))));
};

// Text in front of or behind the song that does not name anybody
const NOT_A_SINGER_RE = new RegExp(`^(?:official|m/?v|p/?v|lyrics?|ost|官方|抖音|新歌|熱門|热门|經典|经典|${THEME_RE.source}|\\s)+$`, 'i');

function cleanSinger(text) {
  const s = collapseSpaces(String(text || '')
    .replace(/[!！。\s]+$/, '')
    .replace(/^.*[!！。?？](?=.*[\u3400-\u9fff])/, '') // "撕心裂肺的痛！黄霄雲"
    .replace(/(?<=\S{2})(?:演唱|原唱)(?:(?:一首|19|20).*)?$/, '') // "悠禾演唱2026超火伤感情歌"
    .replace(/(?<=\S{2})\s*(?:全新|深情|高燃|傾情|倾情|温柔|溫柔)*(?:演绎|演繹|对唱|對唱|合唱|献唱|獻唱)$/, '')
    .replace(/^(?:\s*(?:【[^【】]*】|『[^『』]*』|\[[^\[\]]*\]))+/, '')
    .replace(/\s*[-–—]$/, ''));
  if (!s || s.length > 40 || /…/.test(s) || NOT_A_SINGER_RE.test(s) || (NOISE_SEGMENT_RE.test(s) && !/[\p{Script=Latin}]{2,}\s+[\p{Script=Latin}]{2,}/u.test(s))) return '';
  return s;
}

/** "Palagi (Live at ...) - TJ Monterde", "群青(ぐんじょう) - YOASOBI": a note in front of the dash belongs to a song. */
function isSongFirst(rawTitle) {
  const m = String(rawTitle || '').match(/^[^-–—]*[(（]([^()（）]*)[)）]\s*[-–—]\s*\S/);
  return Boolean(m) && (NOISE_WORD_RE.test(m[1]) || /^[\u3040-\u30ff\s]+$/.test(m[1]));
}

/**
 * Possible readings of a cleaned title as { artist, title }, most likely first.
 * Every reading is only a search suggestion: the lyrics lookup verifies it against the title before using it.
 */
function readTitle(cleaned, channel, { songFirst, songEnds }) {
  const readings = [];
  const add = (artist, title) => { if (title) readings.push({ artist: artist || '', title }); };
  const singer = channel && !CHANNEL_NOISE_RE.test(channel) ? channel : '';

  const all = cleaned.split('|').map(collapseSpaces).filter(Boolean);
  const isStrong = (seg) => Boolean((findMarkedSong(seg) || {}).strong);
  const names = (seg) => isStrong(seg) || Boolean(splitArtistTitle(seg) || (findMarkedSong(seg) || {}).before);
  const useful = all.filter((seg, i) => !(NOISE_SEGMENT_RE.test(seg) && all.length > 1) || names(seg) || (i === 0 && findMarkedSong(seg)));
  // "拍謝少年【噪音特區】演唱會 | 〈望時間會留〉": 《》〈〉 name the song wherever they are
  const onlyChannel = useful.length === 1 && Boolean(channel) && sameName(useful[0], channel);
  const segments = [...(useful.length > 0 && !onlyChannel ? useful : all)].sort((a, b) => isStrong(b) - isStrong(a));

  segments.forEach((segment, i) => {
    const neighbour = segments[i - 1] || segments[i + 1] || '';
    let marked = findMarkedSong(segment);
    // "【EL6】ブリキノダンス / Element Sicks", "ダーリン / 須田景凪【Gero】": the weak mark is a tag next to a full "song / singer"
    const untagged = marked && !marked.strong ? collapseSpaces(segment.replace(/【[^【】]*】|\[[^\[\]]*\]/g, ' ')) : '';
    if (untagged && untagged !== segment && /\S\s+\/\s+\S/.test(untagged)) {
      segment = untagged;
      marked = findMarkedSong(segment);
    }
    const dashSource = marked && marked.before ? marked.before.replace(/\s*[-–—]$/, '') : segment.split(/\s+\/\s+/)[0];
    // "back number-Blue Amber": without spaces only when the channel says where the singer ends
    const glued = channel && dashSource.toLowerCase().startsWith(`${channel.toLowerCase()}-`) ? { artist: channel, title: collapseSpaces(dashSource.slice(channel.length + 1)) } : null;
    const dash = glued || splitArtistTitle(dashSource);
    // "The Beatles - The Beatles - Let It Be"
    if (dash && dash.title.startsWith(`${dash.artist} - `)) dash.title = dash.title.slice(dash.artist.length + 3);
    const addDash = () => {
      if (!dash) return;
      // "... - Los! Los! Los! by 碧悠木"
      const credited = dash.title.match(/^(.{2,}?)\s+by\s+(\S.*)$/i);
      if (credited) add(credited[2], credited[1]);
      const byChannel = (name) => Boolean(channel) && sameName(channel, name);
      const flipped = !byChannel(dash.artist)
        && (byChannel(dash.title) || songFirst || (isPersonName(dash.title) && !isPersonName(dash.artist)) || isNamedPerson(dash.title, dash.artist));
      if (flipped) add(dash.title, dash.artist);
      add(dash.artist, dash.title);
      if (!flipped) add(dash.title, dash.artist);
    };

    if (marked) {
      const credited = cleanSinger((marked.after.match(/^by\s+([^()\[\]【】|]+)/i) || [])[1]); // "Opening FULL "Otonoke" by Creepy Nuts"
      if (credited) add(credited, marked.title);
      // "陳粒 - 果實『一句歌詞』": the text before a weak mark already is "Artist - Song", the mark is a quote
      // unless the dash only separates a series from its theme song: "... Opening FULL — Hitsujibungaku『Feel』"
      if (dash && !marked.strong && /\b(?:opening|ending|op|ed|ost|theme)\b/i.test(dash.artist)) add(dash.title, marked.title);
      if (dash && !marked.strong) addDash();
      const by = cleanSinger(marked.before);
      // "《烽月》劉宇寧", "《不得不爱》- Wilber Pan": the singer may follow the song
      const after = cleanSinger(marked.after.replace(/^[-–—\s]+/, '').replace(/["'《〈【「『\[(].*$/, ''));
      const follows = /^[-–—]/.test(marked.after) ? after : '';
      const tagged = by ? '' : cleanSinger((marked.before.match(/^[【\[]([^【】\[\]]+)[】\]]$/) || [])[1]); // "[Ado] \"Bad Apple!!\""
      // "体面分手『既然你不回头 那我就不挽留』": a long phrase with pauses is a lyric quote, the song is in front of it
      const isQuote = /[『「"]/.test(marked.mark) && !dash && marked.title.length >= 10 && /[，。、？！]|[\u3400-\u9fff]\s+[\u3400-\u9fff]/.test(marked.title);
      if (isQuote && by) add(singer, by);
      if (dash && marked.strong) add(dash.artist, marked.title);
      add(by || follows || tagged || singer || after || cleanSinger(neighbour), marked.title);
      if (!by && after) add(marked.title, after);
      if (dash && marked.strong) addDash();
      return;
    }
    if (dash) { addDash(); return; }

    const slash = segment.split(/\s+\/\s+|(?<=[\u3400-\u9fff\u3040-\u30ff])\/|\/(?=[\u3400-\u9fff\u3040-\u30ff])/).map(collapseSpaces).filter(Boolean);
    // "HOW THE WORLD GOES (Official MV) | A Message ...": a note ends the song, what follows is a description
    if (i === 0 && songEnds && singer && !segments.some((x) => sameName(x, channel))) { add(singer, segment); return; }
    const pair = slash.length > 1 ? slash : (i === 0 && segments.length > 1 && !findMarkedSong(segments[1]) ? segments : null);
    if (pair) {
      const channelIsFirst = Boolean(channel) && sameName(channel, pair[0]);
      const channelIsSecond = Boolean(channel) && sameName(channel, pair[1]);
      // "歌手｜歌名" is the usual order with "|", "歌名 / 歌手" with "/"
      const artistFirst = channelIsFirst || (!channelIsSecond && slash.length === 1);
      add(artistFirst ? pair[0] : pair[1], artistFirst ? pair[1] : pair[0]);
      add(artistFirst ? pair[1] : pair[0], artistFirst ? pair[0] : pair[1]);
    }
  });

  // No structure at all: the uploader is the singer, or the words are "歌手 歌名" / "歌名 歌手"
  const plain = segments[0] || cleaned;
  if (readings.length === 0) {
    const words = plain.split(' ');
    const twoNames = words.length === 2 && words.every((w) => CJK_RE.test(w));
    const band = twoNames && words.find((w) => /(?:樂團|乐团|樂隊|乐队|合唱團|合唱团)$/.test(w));
    if (band) add(band, words.find((w) => w !== band));
    const named = plain.match(/^(\S[^()]*)\(([^()]+)\)\s*(\S[^()]*)\(([^()]+)\)$/); // "정승환 (Jung Seung-Hwan) 너였다면 (If It Is You)"
    if (named) add(`${named[1]}(${named[2]})`, `${named[3]}(${named[4]})`);
    // A singer's own channel: the whole title is the song. Any other channel: the singer must be in the title.
    if (!twoNames || singer) add(singer || channel, plain);
    if (twoNames) {
      const [a, b] = isPersonName(words[1]) && !isPersonName(words[0]) ? [words[1], words[0]] : words;
      add(a, b);
      add(b, a);
    }
  }
  if (singer && readings[0]) add(singer, readings[0].title);
  return readings;
}

/** "Break My Cover" is a song, "(Cover by ...)", "『...』 Cover" and 翻唱 are not part of one. */
function isCoverTitle(rawTitle) {
  return /翻唱|歌ってみた|[女男][声聲]版|\bcover(?:ed)?\s*(?:by\b|[:：])|[(（[【][^)）\]】]*\bcover\b|["”'’」』》)\]】\u3040-\u9fff]\s*cover\b/i.test(String(rawTitle || ''));
}

// Covers usually name the original singer, whose lyrics are the ones that exist
const ORIGINAL_SINGER_RES = [
  /(?:原唱|original\s+(?:singer|artist)|originally\s+by|tribute\s+to)\s*[:：]?\s*([^()（）\[\]【】|｜#,，]{2,40})/i,
  /翻唱\s*([\u3400-\u9fff]{2,4}?)(?:经典|經典|的|《)/,
  /(?:^|[|｜\s])([\u3400-\u9fff]{2,4}?)(?:经典|經典)/
];

function findOriginalSinger(rawTitle) {
  for (const re of ORIGINAL_SINGER_RES) {
    const m = String(rawTitle || '').match(re);
    if (m) return collapseSpaces(m[1]);
  }
  return '';
}

const MAX_CANDIDATES = 10;

/**
 * Clean a raw artist + title pair (from Spotify / Apple Music / GSMTC / media-control / browser tab)
 * and return normalized { title, artist, alternates }; alternates are further readings, best first.
 * @param {{ trustArtist?: boolean }} options trustArtist: a music player supplied a real artist tag
 */
function parseTrackMetadata(rawTitle, rawArtist = '', { trustArtist = false } = {}) {
  const channel = collapseSpaces(String(rawArtist || '').replace(/\s*-\s*Topic$/i, ''));
  const isTopic = /-\s*Topic$/i.test(String(rawArtist || ''));
  if ((trustArtist || isTopic) && channel) {
    const names = nameVariants(cleanPlayerTitle(rawTitle));
    const singers = artistVariants(channel);
    const literal = collapseSpaces(stripPlatformSuffix(rawTitle));
    const pairs = [...singers.slice(0, 2).flatMap((artist) => names.slice(0, 3).map((title) => ({ artist, title }))), { artist: singers[0], title: literal }, { artist: channel, title: names[0] }];
    return { title: names[0], artist: singers[0], alternates: pairs.filter((x, n) => pairs.findIndex((y) => y.artist === x.artist && y.title === x.title) === n) };
  }
  let cleaned = cleanTitle(rawTitle) || collapseSpaces(stripPlatformSuffix(rawTitle));
  // Lyrics channels sign their titles: "楊丞琳 - 雨愛 歌詞 lyrics SMDlyrics"
  const signature = [channel, channel.replace(/\s+/g, '')].find((name) => name && cleaned.endsWith(` ${name}`));
  if (signature && CHANNEL_NOISE_RE.test(channel)) cleaned = stripTrailingNoise(cleaned.slice(0, -signature.length)).replace(/[\s/|]+$/, '');
  const readings = readTitle(cleaned, channel, { songFirst: isSongFirst(rawTitle), songEnds: /^[^|｜]*[(（][^()（）]*\b(?:official|mv|video|lyrics?)\b[^()（）]*[)）]\s*[|｜]/i.test(rawTitle) });

  const candidates = [];
  const push = (artist, title) => {
    if (!title || sameName(artist, title) && artist.length > 2 && title.length > 2 && artist.toLowerCase() === title.toLowerCase()) return;
    if (!candidates.some((c) => c.artist.toLowerCase() === artist.toLowerCase() && c.title.toLowerCase() === title.toLowerCase())) {
      candidates.push({ artist, title });
    }
  };
  const expanded = readings.map((r) => ({ artists: r.artist ? artistVariants(r.artist) : [''], titles: nameVariants(r.title) }));
  // Best names of every reading first, then the other-language names
  const original = findOriginalSinger(rawTitle);
  // A cover whose uploader also signs the title: "周传雄《寂寞沙洲冷》空灵女声版 #柯唯Chole" by "Chole (柯唯)"
  const isCover = isCoverTitle(rawTitle);
  const coverBy = (String(rawTitle || '').match(/^([^\s\-–—|｜《]{2,20})\s*翻唱/) || [])[1]; // "Lyra·雲音 翻唱 | 《再回首》"
  const coverSinger = coverBy || (isCover && channel && !CHANNEL_NOISE_RE.test(channel)
    ? artistVariants(channel).find((name) => name.length >= 2 && String(rawTitle).includes(name)) : '');
  if (coverSinger && expanded[0]) push(coverSinger, expanded[0].titles[0] || '');
  expanded.forEach((e, i) => {
    push(e.artists[0] || '', e.titles[0] || '');
    if (i === 0 && original) push(original, e.titles[0] || '');
  });
  for (const e of expanded) {
    for (const artist of e.artists.slice(0, 2)) for (const title of e.titles.slice(0, 2)) push(artist, title);
  }
  if (channel && expanded[0]) push(channel, expanded[0].titles[0] || '');

  const best = candidates[0] || { artist: channel, title: cleaned };
  return { title: best.title, artist: best.artist, alternates: candidates.slice(0, MAX_CANDIDATES) };
}

/**
 * Manually searched lyrics belong to the song that was playing when the user searched.
 * They stay while that song (or nothing: paused, tab closed) is detected, and are released as soon as
 * a different song starts, so the following songs are detected automatically again.
 * Keys are `artist::title` identity keys; '' means nothing is playing.
 */
function manualLockReleased(lockedKey, detectedKey) {
  return Boolean(detectedKey) && detectedKey !== lockedKey;
}

module.exports = {
  manualLockReleased,
  parseTrackMetadata,
  stripPlatformSuffix,
  stripNoise,
  extractBracketedSong,
  nameVariants,
  artistVariants,
  VERSION_NOTE_RE,
  extractPrimaryLanguagePart,
  splitBilingualParts,
  isCoverTitle,
  isLabelChannel: (name) => CHANNEL_NOISE_RE.test(name || ''),
  isLikelyNonMusic,
  isMusicPlayer,
  MAX_MUSIC_DURATION_SEC
};
