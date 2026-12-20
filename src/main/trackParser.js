'use strict';

/**
 * Smart parser for cleaning messy YouTube / browser / GSMTC / media-control
 * titles into clean (artist, title) candidates for accurate lyrics lookup.
 */

const { cleanTitle, collapseSpaces, stripNoise, stripPlatformSuffix } = require('./titleCleaner');

const FEAT_RE = /\s*[(\[]?\s*\b(?:(?:feat|ft)\.\s*|(?:feat|ft|featuring|with)\s+)[^)\]]+[)\]]?/gi;

// Uploaders that are a label, a TV channel or a lyrics channel rather than the singer
const CHANNEL_NOISE_RE = /(?:records?|music|vevo|official|channel|entertainment|tv|studio|labels?|lyrics?|smtown|1thek|jyp|first take|sessions?|network|anime|movies?|vibes?|唱片|音樂|音乐|娛樂|娱乐|官方|頻道|频道|歌詞|歌词|華研|チャンネル|公式)/i;

// "| ..." parts that describe the video instead of naming the artist or the song
const NOISE_SEGMENT_RE = /\b(?:live|sessions?|first take|singer|lyrics?|songs?|official|subs?|vocal|version|classic|tribute|cover|ost|mango\s*tv)\b|大團誕生|翻唱|愛奇藝|爱奇艺|情歌|台劇|公視|公视|華語|华语|歌詞|歌词|女声|女聲|男声/i;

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
  const parts = [s];

  // CJK followed by Latin (with or without space): "艾怡良 Eve Ai" or "徐暐翔Vash Hsu"
  const cjkFirst = s.match(/^([\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af][\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af\s·]*?)\s*([A-Za-z][A-Za-z0-9\s.,:'&?!-]+)$/);
  if (cjkFirst) {
    const cjk = collapseSpaces(cjkFirst[1]);
    const latin = collapseSpaces(cjkFirst[2]);
    // A one-character name ("光 Light") needs the space, otherwise it is part of one word
    if ((cjk.length >= 2 || s.startsWith(`${cjk} `)) && latin.length >= 2) {
      parts.push(cjk);
      parts.push(latin);
    }
  }

  // Latin followed by CJK (with or without space): "Eve Ai 艾怡良" or "G.E.M.鄧紫棋"
  const latinFirst = s.match(/^([A-Za-z][A-Za-z0-9\s.'&-]+?)\s*([\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af][\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af\s·]*)$/);
  if (latinFirst) {
    const latin = collapseSpaces(latinFirst[1]);
    const cjk = collapseSpaces(latinFirst[2]);
    if (cjk.length >= 2 && latin.length >= 2) {
      parts.push(cjk);
      parts.push(latin);
    }
  }

  return [...new Set(parts)];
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

/** Singers joined by "&", "x", "、" are indexed under the first one in most databases. */
function artistVariants(text) {
  const all = nameVariants(text);
  const first = collapseSpaces(String(text || '').split(/\s*(?:&|、|,|×|\/|\s[xX]\s|\svs\.?\s|\s\+\s)\s*/)[0]);
  return first && first !== collapseSpaces(text) ? [...new Set([...nameVariants(first), ...all])] : all;
}

function splitArtistTitle(text) {
  const spaced = text.match(/^(.+?)\s+[-–—]\s*(.+)$/) || text.match(/^(.+?)\s*[-–—]\s+(.+)$/);
  // "蘇宥蓉-心若下車": without spaces only when a CJK name touches the dash, so "Jay-Z" stays whole
  const m = spaced || text.match(/^([^-–—]*[\u3400-\u9fff\u3040-\u30ff])[-–—]([^-–—]{2,})$/);
  if (!m) return null;
  const left = collapseSpaces(m[1]);
  const right = collapseSpaces(m[2]);
  return left && right ? { artist: left, title: right } : null;
}

// Marks that always name a song come first; 【】「」[] are also used for quotes and side notes.
const SONG_MARKS = [
  { strong: true, re: /《([^《》]+)》/g },
  { strong: true, re: /〈([^〈〉]+)〉/g },
  { strong: false, re: /(?:^|[\s)\]】|])"([^"]+)"/g },
  { strong: false, re: /(?:^|[\s)\]】|])'((?:[^']|'(?=[a-z]))+)'(?![a-z])/gi },
  { strong: false, re: /【([^【】]+)】/g },
  { strong: false, re: /「([^「」]+)」/g },
  { strong: false, re: /『([^『』]+)』/g },
  { strong: false, re: /\[([^\[\]]{2,})\]/g }
];

/** First marked song in `text`: { before, title, after, strong } or null. */
function findMarkedSong(text) {
  let opening = null;
  for (const { strong, re } of SONG_MARKS) {
    for (const m of text.matchAll(re)) {
      const title = collapseSpaces(m[1]);
      if (!title) continue;
      const open = text.indexOf(m[1], m.index);
      const found = { strong, title, before: collapseSpaces(text.slice(0, open - 1)), after: collapseSpaces(text.slice(open + m[1].length + 1)) };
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

/**
 * Possible readings of a cleaned title as { artist, title }, most likely first.
 * Every reading is only a search suggestion: the lyrics lookup verifies it against the title before using it.
 */
function readTitle(cleaned, channel, { trustArtist }) {
  const readings = [];
  const add = (artist, title) => { if (title) readings.push({ artist: artist || '', title }); };
  const singer = channel && !CHANNEL_NOISE_RE.test(channel) ? channel : '';

  if (trustArtist) add(channel, cleaned.replace(/\s*\|.*$/, ''));

  const all = cleaned.split('|').map(collapseSpaces).filter(Boolean);
  const isStrong = (seg) => Boolean((findMarkedSong(seg) || {}).strong);
  const names = (seg) => isStrong(seg) || Boolean(splitArtistTitle(seg) || (findMarkedSong(seg) || {}).before);
  const useful = all.filter((seg, i) => !(NOISE_SEGMENT_RE.test(seg) && all.length > 1) || names(seg) || (i === 0 && findMarkedSong(seg)));
  // "拍謝少年【噪音特區】演唱會 | 〈望時間會留〉": 《》〈〉 name the song wherever they are
  const segments = [...(useful.length > 0 ? useful : all)].sort((a, b) => isStrong(b) - isStrong(a));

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
    const dash = splitArtistTitle(dashSource);
    const addDash = () => {
      if (!dash) return;
      const flipped = Boolean(channel) && sameName(channel, dash.title) && !sameName(channel, dash.artist);
      if (flipped) add(dash.title, dash.artist);
      add(dash.artist, dash.title);
      if (!flipped) add(dash.title, dash.artist);
    };

    if (marked) {
      // "陳粒 - 果實『一句歌詞』": the text before a weak mark already is "Artist - Song", the mark is a quote
      if (dash && !marked.strong) addDash();
      const by = marked.before.replace(/\s*[-–—]$/, '').replace(/^(?:official|m\/?v|p\/?v|lyrics?|\s)+$/i, '');
      // "体面分手『既然你不回头 那我就不挽留』": a long phrase with pauses is a lyric quote, the song is in front of it
      const isQuote = !marked.strong && !dash && marked.title.length >= 10 && /[，。、？！]|[\u3400-\u9fff]\s+[\u3400-\u9fff]/.test(marked.title);
      if (isQuote && by) add(singer, by);
      if (dash && marked.strong) add(dash.artist, marked.title);
      add(by || singer || neighbour || marked.after, marked.title);
      if (!by && marked.after) add(marked.title, marked.after.replace(/["'《〈【「『\[].*$/, ''));
      if (dash && marked.strong) addDash();
      return;
    }
    if (dash) { addDash(); return; }

    const slash = segment.split(/\s+\/\s+|(?<=[\u3400-\u9fff\u3040-\u30ff])\/|\/(?=[\u3400-\u9fff\u3040-\u30ff])/).map(collapseSpaces).filter(Boolean);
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
  if (readings.length === 0) add(singer || channel, plain);
  const words = plain.split(' ');
  if (readings.length <= 1 && words.length === 2 && words.every((w) => CJK_RE.test(w))) {
    add(words[0], words[1]);
    add(words[1], words[0]);
  }
  if (singer && readings[0]) add(singer, readings[0].title);
  return readings;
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
  const cleaned = cleanTitle(rawTitle) || collapseSpaces(stripPlatformSuffix(rawTitle));
  const readings = readTitle(cleaned, channel, { trustArtist: (trustArtist || isTopic) && Boolean(channel) });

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
  isLikelyNonMusic,
  isMusicPlayer,
  MAX_MUSIC_DURATION_SEC
};
