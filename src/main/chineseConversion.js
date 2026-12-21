'use strict';

// Simplified <-> Traditional Chinese. Same results as OpenCC.Converter (test/chinese.test.js compares every word of the
// dictionary), but that one loads the 20 MB phrase dictionary twice for each direction: four copies for the two used here.
const identity = (s) => s;
let toTraditionalFn = identity;
let toTraditionalCharsFn = identity;
let toSimplifiedFn = identity;

/** Simplified -> Traditional converters for several OpenCC configs, all on one copy of the phrase dictionary. */
function buildFromSimplified(OpenCC, names) {
  const configs = names.map((name) => OpenCC.Locale.configs[name]);
  const { normalizationChain, segmentation, conversionChain } = configs[0];
  const phrases = new OpenCC.Trie();
  phrases.loadDictGroup(segmentation);
  // The first conversion step is the phrases followed by the single characters
  const convertChars = OpenCC.ConverterFactory(conversionChain[0].slice(segmentation.length));
  const normalize = OpenCC.ConverterFactory(...normalizationChain);

  return configs.map((config) => {
    const localize = OpenCC.ConverterFactory(...config.conversionChain.slice(1));
    // Piece by piece, as OpenCC does: a regional word must not match across two words
    return (text) => phrases.segment(normalize(text)).map((piece) => {
      const phrase = phrases.matchPrefix(piece, 0);
      return localize(phrase ? phrase.value : convertChars(piece));
    }).join('');
  });
}

try {
  const OpenCC = require('opencc-js');
  // twp = Taiwan wording too: 信息 → 資訊, 视频 → 影片. tw = characters only: how a title is written on LRCLIB
  [toTraditionalFn, toTraditionalCharsFn] = buildFromSimplified(OpenCC, ['s2twp', 's2tw']);
  toSimplifiedFn = OpenCC.Converter({ from: 'tw', to: 'cn' });
} catch (_) {
  // opencc-js optional fallback
}

const safely = (convert) => (text) => {
  if (!text) return text;
  try {
    return convert(text);
  } catch (_) {
    return text;
  }
};

module.exports = {
  toTraditional: safely((s) => toTraditionalFn(s)),
  toTraditionalChars: safely((s) => toTraditionalCharsFn(s)),
  toSimplified: safely((s) => toSimplifiedFn(s))
};
