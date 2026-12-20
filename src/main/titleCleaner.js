'use strict';

/**
 * Turns a messy video title into plain text that only contains the artist / song part:
 * look-alike symbols are unified, then film / drama names, production noise and hashtags are removed.
 */

const PLATFORM_SUFFIX_RE = /\s*[-–—|•·]\s*(YouTube Music|YouTube|Spotify|SoundCloud|KKBOX|Apple Music|Bilibili|嗶哩嗶哩|哔哩哔哩)\s*$/i;
const NOTIFICATION_COUNT_RE = /^\(\d+\+?\)\s*/;

// \b only works next to Latin letters, so CJK keywords sit outside it (otherwise "【動態歌詞】" never matches).
const NOISE_WORD_RE = /\b(?:official|music\s*video|m\/?v|p\/?v|lyrics?|pinyin|jyutping|romanized|audio|live|hd|4k|uhd|hq|flac|full\s*ver\.?|short\s*ver\.?|ver\.?|version|visualizer|color\s*coded|subs?|eng|engsub|chn|chi|jpn|rom|han|cc|topic|remaster(?:ed)?|explicit|clean|acoustic|piano|cover|ost|bgm|theme|teaser|performance|prod\.?)\b|^\s*from\b|超好[聽听]|新歌|新版|首播|單曲|单曲|動態歌詞|动态歌词|拼音|純享|纯享|完整版|官方|高音質|高音质|無損|无损|中字|字幕|歌詞|歌词|翻唱|現場|现场|原唱|가사|歌ってみた|踊ってみた|弾いてみた|주제가/i;

// What kind of song it is within a film / drama. The name next to one of these is the work, not the song.
const THEME_WORDS = '(?:主題曲|主题曲|片尾曲|片頭曲|片头曲|插曲|印象曲|推廣曲|推广曲|宣傳曲|宣传曲|寄意曲|分手曲|片頭|片尾|主題歌|挿入歌|テーマ|オープニング|エンディング|OST|O\\.S\\.T\\.?)';
const WORK_WORDS = '(?:電影|电影|電視劇|电视剧|連續劇|连续剧|劇集|剧集|影集|韓劇|韩剧|台劇|大戲|八點檔|動畫電影|アニメーション映画|アニメーション|動畫|动画|TV\\s*アニメ|アニメ|映画|ドラマ|Movie|TV\\s*Anime|Anime|Drama)';
const THEME_RE = new RegExp(THEME_WORDS, 'i');
const WORK_RE = new RegExp(WORK_WORDS, 'i');

const QUOTED = '(?:《[^《》]*》|〈[^〈〉]*〉|「[^「」]*」|『[^『』]*』|"[^"]*"|\\[[^\\[\\]]*\\])';
// 電影《X》主題曲 / TVアニメ『X』第2クールED主題歌 / TV Anime "X"
const WORK_THEN_NAME_RE = new RegExp(`(?:(?<=[/|]\\s*)[\\u4e00-\\u9fff]{1,6}?|[×x]\\s*|\\s*)${WORK_WORDS}\\s*${QUOTED}(?:[^《〈「『"\\[|/]{0,24}?${THEME_WORDS}(?:曲|歌)?)*`, 'gi');
// 《X》片尾曲 / 《X》的主題曲 / 《X》電視劇主題曲/片尾曲
const NAME_THEN_THEME_RE = new RegExp(`${QUOTED}\\s*的?\\s*(?:${WORK_WORDS})?\\s*${THEME_WORDS}(?:\\s*[/、]?\\s*${THEME_WORDS})*`, 'gi');
// 《微微一笑很傾城片頭曲》: the theme word is inside the mark
const THEME_INSIDE_RE = new RegExp(`《[^《》]*${THEME_WORDS}》`, 'gi');
// 2002年《X》專輯
const ALBUM_RE = /(?:(?:19|20)\d\d\s*年?\s*)《[^《》]*》\s*(?:專輯|专辑)?|《[^《》]*》\s*(?:專輯|专辑)|【[^【】]*(?:專輯|专辑)】/g;
const SHOW_RE = /《?\s*(?:我是)?歌手\s*(?:20\d\d|\d)?\s*》|SINGER\s*20\d\d|I\s*AM\s*A\s*SINGER\s*\d*/gi;

const TRAILING_NOISE_RE = /[\s\-–—:,.~/&]*(?:\b(?:official|music\s*video|lyrics?\s*videos?|lyrics?|pinyin(?:\s*lyrics)?|jyutping|cantonese|mandarin|english|translation|cover|m\/?v|p\/?v|hd|4k|hq|flac|full\s*version|audio|video|visualizer|animation|performance|dance|anime|collaboration|topic)\b|官方|首播|完整版?|單曲|(?:HD|高清)版|高畫質|高清(?:音[質质])?|抖音版|\b\d{3}k\b|\bKTV\b|中英文?字幕|[經经]典情歌|動態歌詞|动态歌词|歌詞版?|歌词版?|字幕|拼音|無損音[樂质質]|无损音[乐质]|高音質|高音质|純享版?|纯享版?|粵語版?|粤语版?|國語版?|アニメ|가사|主題曲|主题曲|(?:中文|英文|日文)?翻唱(?:歌曲)?|(?:中英|中日|英文)?(?:翻譯|翻译))\s*$/i;
// "完整版——周传雄《...》", "... -華納official HQ官方版MV"
const LEADING_NOISE_RE = /^\s*(?:(?:完整版|官方|首播|新歌|抖音|MV|主題[一二三四五])\s*[-–—:|]+\s*)+/i;
const LABEL_TAIL_RE = /\s*[-–—]\s*[^\s|《》〈〉【】「」『』"'()[\]]{0,6}official\s.*$/i;
const PERFORMED_BY_RE = /\s+(?:(?:performed|cover(?:ed)?|sung)\s+by\s+|(?:歌|踊|弾)ってみた|in\s+the\s+live\s+lounge).*$/i;
// "Song - Remastered 2011", "Song - Live at Wembley": a version note, not a second name
const VERSION_SUFFIX_RE = /\s+[-–—]\s+(?:(?:\d{4}\s+)?remaster(?:ed)?(?:\s+\d{4})?(?:\s+version)?|live(?:\s+(?:at|in|from|on)\b.*)?|radio\s+edit|single\s+version|album\s+version|acoustic(?:\s+version)?|from\s+["“].*)\s*$/i;

const OPENERS = { '(': ')', '[': ']', '【': '】', '『': '』', '「': '」', '«': '»' };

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

/** Full-width / decorative look-alikes -> one form, emoji and hashtags out. */
function unifySymbols(text) {
  let s = String(text || '')
    .replace(/[\u200b-\u200f\u202a-\u202e\u2060\ufeff\ufe0e\ufe0f]/g, '')
    .replace(/（/g, '(').replace(/）/g, ')').replace(/［/g, '[').replace(/］/g, ']')
    .replace(/＜/g, '〈').replace(/＞/g, '〉').replace(/＆/g, '&').replace(/：/g, ':')
    .replace(/[“”＂]/g, '"').replace(/[‘’＇]/g, "'")
    .replace(/[｜│┃¦∣丨]/g, '|').replace(/〖/g, '【').replace(/〗/g, '】').replace(/《\s*#/g, '《').replace(/／/g, ' / ').replace(/－/g, '-')
    .replace(/(?<=[\p{L}\p{N}]\s*)[♪♫♬♩](?=\s*[\p{L}\p{N}])/gu, ' | ')
    .replace(/[\p{Extended_Pictographic}♪♫♬♩★☆❤]/gu, ' ')
    .replace(/(?<=\S)\s{3,}(?=\S)/g, ' | ') // a wide gap separates names: "王菲   容易受傷的女人"
    .replace(/\sl\s|\sI\s{2,}|\s{2,}I\s|\sI\s(?=(?:19|20)\d\d)/g, ' | ') // "l" / "I" typed as a vertical bar
    .replace(/\s_\s/g, ' - ')
    .replace(/(?<=[\u3400-\u9fff])MV(?=\s*[-–—])/g, '')
    .replace(/(^|\s)@[\w.]+/g, ' ');
  // "#李佳薇 《千年之恋》": a hashtag before the song mark is the singer; the ones after it are just tags
  if ((s.match(/\sI\s/g) || []).length > 1) s = s.replace(/\sI\s/g, ' | ');
  const mark = s.search(/《/);
  s = s.replace(/#([^\s#《》]+)/g, (whole, tag, at) => (mark >= 0 && at < mark ? `${tag} ` : ' '));
  return s;
}

/** Remove bracket groups (any nesting) whose content is noise or names a film / drama. */
function stripNoiseBrackets(text) {
  let out = '';
  for (let i = 0; i < text.length; i++) {
    const close = OPENERS[text[i]];
    if (!close) { out += text[i]; continue; }
    let depth = 0;
    let end = -1;
    for (let j = i; j < text.length; j++) {
      if (text[j] === text[i]) depth++;
      else if (text[j] === close && --depth === 0) { end = j; break; }
    }
    if (end < 0) { out += ' '; continue; } // unbalanced: drop the stray mark
    const inner = text.slice(i + 1, end);
    const isNoise = NOISE_WORD_RE.test(inner) || THEME_RE.test(inner) || (text[i] === '(' && WORK_RE.test(inner));
    out += isNoise ? ' ' : text[i] + stripNoiseBrackets(inner) + close;
    i = end;
  }
  return out;
}

function stripTrailingNoise(text) {
  let s = collapseSpaces(text).replace(LEADING_NOISE_RE, '').replace(PERFORMED_BY_RE, '').replace(VERSION_SUFFIX_RE, '');
  for (let i = 0; i < 8; i++) {
    const next = s.replace(TRAILING_NOISE_RE, '').trim();
    if (next === s || !next) break;
    s = next;
  }
  return s;
}

/** Everything that is not artist / song removed; "|" between segments is kept. */
function cleanTitle(rawTitle) {
  // Whole brackets first: "【三立八點檔『炮仔聲』片頭曲】" without the name inside would look like a song
  let s = stripNoiseBrackets(unifySymbols(stripPlatformSuffix(rawTitle))).replace(LABEL_TAIL_RE, '');
  const withoutWorks = [WORK_THEN_NAME_RE, NAME_THEN_THEME_RE, THEME_INSIDE_RE, ALBUM_RE, SHOW_RE]
    .reduce((acc, re) => acc.replace(re, ' '), s);
  // Only trust the removal when something song-like is left
  if (/[\p{L}\p{N}]{1,}/u.test(withoutWorks.replace(new RegExp(NOISE_WORD_RE.source, 'gi'), ''))) s = withoutWorks;
  s = stripNoiseBrackets(s).replace(/\(\s*\)|\[\s*\]|【\s*】|「\s*」|『\s*』/g, ' ');
  return s.split('|').map(stripTrailingNoise).map((x) => x.replace(/^[\s\-–—:,、/]+|[\s–—:,、/]+$|\s+-$/g, '')).filter(Boolean).join(' | ');
}

/** Single clean string without the "| ..." tail (kept for callers that only need noise removal). */
function stripNoise(text) {
  return collapseSpaces(cleanTitle(text).split('|')[0]);
}

module.exports = {
  NOISE_WORD_RE,
  THEME_RE,
  cleanTitle,
  collapseSpaces,
  stripNoise,
  stripPlatformSuffix,
  stripTrailingNoise
};
