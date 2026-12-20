'use strict';

/**
 * Smart parser for cleaning messy YouTube / browser / GSMTC / media-control
 * titles into clean (artist, title) candidates for accurate lyrics lookup.
 */

const PLATFORM_SUFFIX_RE = /\s*[-–—|•·]\s*(YouTube Music|YouTube|Spotify|SoundCloud|KKBOX|Apple Music|Bilibili|嗶哩嗶哩|哔哩哔哩)\s*$/i;
const NOTIFICATION_COUNT_RE = /^\(\d+\+?\)\s*/;

// Noise tags commonly found in MV / lyric video titles.
// \b only works next to Latin letters, so CJK keywords sit outside it (otherwise "【動態歌詞】" never matches).
const NOISE_BRACKET_RE = /[\(\[（【](?:[^()\[\]（）【】]*?(?:\b(?:official|music\s*video|m\/?v|lyric\s*video|lyrics?|audio|live|hd|4k|uhd|hq|full\s*ver\.?|short\s*ver\.?|ver\.?|version|visualizer|color\s*coded|sub|eng|chn|jpn|rom|han|cc|topic|remaster(?:ed)?|explicit|clean|acoustic|piano|cover|ost|bgm|theme)|動態歌詞|純享版?|完整版|官方|高音質|無損|中字|歌詞版?|翻唱|現場)[^()\[\]（）【】]*?)[\)\]）】]/gi;

const TRAILING_NOISE_RE = /\s*(?:official\s*(?:music\s*)?video|official\s*audio|lyric\s*video|official\s*m\/?v|\bm\/?v\b|\bhd\b|\b4k\b|歌詞版?|動態歌詞|完整版|官方版?|高音質)\s*$/gi;

const FEAT_RE = /\s*[\(\[（]?\s*(?:feat\.?|ft\.?|featuring)\s+[^)\]）]+[\)\]）]?/gi;

const CHANNEL_NOISE_RE = /(?:records?|music|vevo|official|channel|entertainment|tv|studio|唱片|音樂|音乐|娛樂|娱乐|官方|頻道|频道)/i;

const DEDICATED_MUSIC_SOURCES_RE = /^(?:Spotify|Apple Music|KKBOX|SoundCloud|.*YT Music.*|.*Spotify Web.*)$/i;

const MUSIC_SIGNAL_RE = /(?:\bofficial\s*(?:music\s*)?video\b|\bofficial\s*audio\b|\blyric(?:s|\s*video)?\b|\bm\/?v\b|\bcover\b|\bost\b|-\s*topic\b|歌詞|動態歌詞|純享|翻唱|主題曲|片頭曲|片尾曲|插曲)/i;

const VIDEO_PLATFORM_RE = /(?:\bnetflix\b|\bdisney\+|prime\s*video|\bhbo\b|\btwitch\b|動畫瘋|愛奇藝|line\s*tv|friday影音|catchplay)/i;

const NON_MUSIC_KEYWORD_RE = /(?:(?:\b(?:podcast|vlog|unboxing|tutorial|walkthrough|gameplay|playthrough|let'?s\s+play|livestream|trailer|teaser|review|reaction|episode|highlights?|interview|documentary|lecture|webinar|course|breaking\s+news)\b)|(?:\bep\.?\s*\d+\b|\bs\d{1,2}e\d{1,2}\b)|(?:開箱|教學|評測|實況|攻略|新聞|專訪|訪談|播客|精華|預告|影評|解說|劇透|紀錄片|演講|課程|直播|日常紀錄|第\s*\d+\s*[集話期]))/i;

const MAX_MUSIC_DURATION_SEC = 720; // 12 minutes

/**
 * Heuristically detect non-music videos (podcasts, vlogs, tutorials, movies, livestreams)
 * on generic browser / video players so LyricsMarquee won't waste LRCLIB quota or block video subtitles.
 */
function isLikelyNonMusic(rawTitle = '', rawArtist = '', durationSec = null, source = '') {
  if (source && DEDICATED_MUSIC_SOURCES_RE.test(source)) {
    return { nonMusic: false, reason: null };
  }

  const combined = `${rawTitle || ''} ${rawArtist || ''}`;

  if (VIDEO_PLATFORM_RE.test(combined)) {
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

function collapseSpaces(str) {
  return (str || '').replace(/\s+/g, ' ').trim();
}

function stripPlatformSuffix(rawTitle) {
  let s = String(rawTitle || '').trim();
  s = s.replace(NOTIFICATION_COUNT_RE, '');
  for (let i = 0; i < 2; i++) {
    s = s.replace(PLATFORM_SUFFIX_RE, '').trim();
  }
  return s;
}

function stripNoise(text) {
  let s = String(text || '');
  for (let i = 0; i < 3; i++) {
    const next = s.replace(NOISE_BRACKET_RE, ' ');
    if (next === s) break;
    s = next;
  }
  s = s.replace(TRAILING_NOISE_RE, ' ');
  s = s.replace(/\s*[|｜]\s*.*$/, '');
  return collapseSpaces(s);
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
  const cjkFirst = s.match(/^([\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af][\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af\s·]*?)\s*([A-Za-z][A-Za-z0-9\s.'&-]+)$/);
  if (cjkFirst) {
    const cjk = collapseSpaces(cjkFirst[1]);
    const latin = collapseSpaces(cjkFirst[2]);
    if (cjk.length >= 2 && latin.length >= 2) {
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

function extractPrimaryLanguagePart(text) {
  const parts = splitBilingualParts(text);
  // Prefer CJK segment when bilingual CJK + English appears in the same field
  const cjkPart = parts.find((p, i) => i > 0 && /[\u4e00-\u9fff\u3040-\u30ff\uac00-\ud7af]/.test(p));
  return cjkPart || parts[0] || collapseSpaces(text);
}

function splitArtistTitle(text) {
  const m = text.match(/^(.+?)\s+[-–—]\s+(.+)$/);
  if (!m) return null;
  const left = collapseSpaces(m[1]);
  const right = collapseSpaces(m[2]);
  if (!left || !right) return null;
  return { artist: left, title: right };
}

function extractBracketedSong(text) {
  // Matches: Artist《Song》, Artist【Song】, Artist「Song」, Artist『Song』, Artist [ Song ]
  const patterns = [
    /^(.+?)\s*《([^《》]+)》/,
    /^(.+?)\s*【([^【】]+)】/,
    /^(.+?)\s*「([^「」]+)」/,
    /^(.+?)\s*『([^『』]+)』/,
    /^(.+?)\s*\[\s*([^\[\]]{2,})\s*\]/
  ];
  for (const re of patterns) {
    const m = text.match(re);
    if (m) {
      const artist = collapseSpaces(m[1]);
      const title = collapseSpaces(m[2]);
      if (artist && title) {
        return { artist, title };
      }
    }
  }
  return null;
}

function pushUniqueAlt(list, artist, title) {
  const a = collapseSpaces(artist);
  const t = collapseSpaces(title);
  if (!t) return;
  if (!list.some((x) => x.artist.toLowerCase() === a.toLowerCase() && x.title.toLowerCase() === t.toLowerCase())) {
    list.push({ artist: a, title: t });
  }
}

/**
 * Clean a raw artist + title pair (from Spotify / Apple Music / GSMTC / media-control / browser tab)
 * and return normalized { title, artist, alternates }.
 */
function parseTrackMetadata(rawTitle, rawArtist = '') {
  const cleanedRawTitle = stripPlatformSuffix(rawTitle);
  const stripped = stripNoise(cleanedRawTitle);
  const cleanedArtist = collapseSpaces(String(rawArtist || '').replace(/\s*-\s*Topic$/i, ''));

  const alternates = [];

  // Step A: Detect embedded CJK bracketed song pattern EVEN WHEN rawArtist is present!
  // (Crucial for YouTube via media-control / Windows GSMTC, where title is
  // "艾怡良 Eve Ai《給朱利安》Official Music Video" and artist is "艾怡良 Eve Ai" or "杰威爾音樂 JVR Music")
  let bracketMatch = extractBracketedSong(stripped);
  let titleText = stripped;
  // Lyric-video channels write "陳粒 - 果實『一句歌詞』": the part before the bracket is already a full
  // "Artist - Song", so the bracket is a lyric quote. 《》 is a real title mark and is always trusted.
  if (bracketMatch && !/《[^《》]+》/.test(stripped) && splitArtistTitle(bracketMatch.artist)) {
    titleText = bracketMatch.artist;
    bracketMatch = null;
  }
  if (bracketMatch) {
    const primaryArtist = extractPrimaryLanguagePart(bracketMatch.artist);
    const primaryTitle = extractPrimaryLanguagePart(bracketMatch.title);

    // Build alternates in priority order
    if (primaryArtist !== bracketMatch.artist || primaryTitle !== bracketMatch.title) {
      pushUniqueAlt(alternates, primaryArtist, primaryTitle);
    }
    pushUniqueAlt(alternates, bracketMatch.artist, bracketMatch.title);
    if (cleanedArtist && !CHANNEL_NOISE_RE.test(cleanedArtist)) {
      pushUniqueAlt(alternates, extractPrimaryLanguagePart(cleanedArtist), primaryTitle);
    }
    pushUniqueAlt(alternates, '', primaryTitle);

    return {
      title: primaryTitle,
      artist: primaryArtist,
      alternates
    };
  }

  // Step B: Detect embedded "Artist - Song" or "Song - Artist" inside title
  const dashSplit = splitArtistTitle(titleText);
  if (dashSplit) {
    const rawLeft = unwrapOuterBrackets(dashSplit.artist);
    const rawRight = unwrapOuterBrackets(dashSplit.title);
    const leftCleanFeat = collapseSpaces(rawLeft.replace(FEAT_RE, ' '));
    const rightCleanFeat = collapseSpaces(rawRight.replace(FEAT_RE, ' '));

    const leftPart = extractPrimaryLanguagePart(leftCleanFeat || rawLeft);
    const rightPart = extractPrimaryLanguagePart(rightCleanFeat || rawRight);
    const leftNoFeat = collapseSpaces(leftPart.replace(FEAT_RE, ' '));
    const rightNoFeat = collapseSpaces(rightPart.replace(FEAT_RE, ' '));

    const pushBilingualCrossAlts = (artistRaw, titleRaw, extraArtist = '') => {
      // Put single-language split segments BEFORE the full bilingual combined string for faster LRCLIB hits
      const splitPreferSingle = (raw) => {
        const parts = splitBilingualParts(raw);
        return parts.length > 1 ? [...parts.slice(1), parts[0]] : parts;
      };
      const aParts = splitPreferSingle(artistRaw);
      if (extraArtist && !aParts.some((x) => x.toLowerCase() === extraArtist.toLowerCase())) {
        aParts.unshift(extraArtist);
      }
      const tParts = splitPreferSingle(collapseSpaces(titleRaw.replace(FEAT_RE, ' ')) || titleRaw);
      for (const a of aParts) {
        for (const t of tParts) {
          pushUniqueAlt(alternates, a, t);
        }
      }
    };

    const artistMatchesLeft =
      Boolean(cleanedArtist) &&
      (cleanedArtist.toLowerCase().includes(rawLeft.toLowerCase()) ||
        rawLeft.toLowerCase().includes(cleanedArtist.toLowerCase()));

    const artistMatchesRight =
      Boolean(cleanedArtist) &&
      !artistMatchesLeft &&
      (cleanedArtist.toLowerCase().includes(rawRight.toLowerCase()) ||
        rawRight.toLowerCase().includes(cleanedArtist.toLowerCase()));

    // Case B1: rawArtist matches the right side -> title is "Song - Artist"
    if (artistMatchesRight) {
      // Prefer cleanedArtist (exact channel/artist tag, e.g. "Kimberley Chen") alongside bilingual CJK/Latin variants
      pushBilingualCrossAlts(rawRight, rawLeft, cleanedArtist);
      if (leftNoFeat && leftNoFeat !== leftPart) {
        pushUniqueAlt(alternates, rightPart, leftNoFeat);
        pushUniqueAlt(alternates, cleanedArtist, leftNoFeat);
      }
      pushUniqueAlt(alternates, leftPart, rightPart);

      return {
        title: leftPart,
        artist: rightPart,
        alternates
      };
    }

    // Case B2: Decide whether dashSplit overrides rawArtist (true when rawArtist is empty, matches left, or looks like a YouTube channel/label)
    const shouldUseDash =
      !cleanedArtist ||
      artistMatchesLeft ||
      CHANNEL_NOISE_RE.test(cleanedArtist);

    if (shouldUseDash) {
      pushBilingualCrossAlts(rawLeft, rawRight, artistMatchesLeft ? cleanedArtist : '');
      if (rightNoFeat && rightNoFeat !== rightPart) {
        pushUniqueAlt(alternates, leftPart, rightNoFeat);
      }
      if (cleanedArtist && cleanedArtist.toLowerCase() !== leftPart.toLowerCase()) {
        pushUniqueAlt(alternates, cleanedArtist, rightPart);
      }
      // Some YouTube videos use "Song - Artist" order
      pushUniqueAlt(alternates, rightPart, leftPart);
      if (leftNoFeat && leftNoFeat !== leftPart) {
        pushUniqueAlt(alternates, rightPart, leftNoFeat);
      }

      return {
        title: rightPart,
        artist: leftPart,
        alternates
      };
    }

    // Case B3: Unrecognized uploader channel (e.g. "Scalez Pro", "7clouds") OR legit "Song - Subtitle".
    // Keep standard metadata as primary, and include dash-split candidates as alternates.
    const primaryArtist = extractPrimaryLanguagePart(cleanedArtist);
    pushUniqueAlt(alternates, primaryArtist, leftPart);
    if (leftNoFeat && leftNoFeat !== leftPart) {
      pushUniqueAlt(alternates, primaryArtist, leftNoFeat);
    }
    pushBilingualCrossAlts(rawLeft, rawRight);
    pushBilingualCrossAlts(rawRight, rawLeft);
  }

  // Step C: Standard metadata (Spotify, Apple Music, YouTube Music, or clean title)
  const unwrappedTitle = unwrapOuterBrackets(titleText || cleanedRawTitle);
  const primaryTitle = extractPrimaryLanguagePart(unwrappedTitle);
  const primaryArtist = cleanedArtist ? extractPrimaryLanguagePart(cleanedArtist) : '';
  const titleNoFeat = collapseSpaces(primaryTitle.replace(FEAT_RE, ' '));

  if (titleNoFeat && titleNoFeat !== primaryTitle) {
    pushUniqueAlt(alternates, primaryArtist, titleNoFeat);
  }
  if (unwrappedTitle !== primaryTitle || cleanedArtist !== primaryArtist) {
    pushUniqueAlt(alternates, cleanedArtist, unwrappedTitle);
  }

  return {
    title: primaryTitle || unwrappedTitle || cleanedRawTitle,
    artist: primaryArtist,
    alternates
  };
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
  extractPrimaryLanguagePart,
  splitBilingualParts,
  isLikelyNonMusic,
  MAX_MUSIC_DURATION_SEC
};
