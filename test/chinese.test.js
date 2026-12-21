'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const OpenCC = require('opencc-js');
const { toTraditional, toTraditionalChars, toSimplified } = require('../src/main/chineseConversion');

// Every word in the dictionaries, both spellings
const words = [...new Set(fs.readFileSync(require.resolve('opencc-js'), 'utf8').match(/\p{Script=Han}+/gu))];

/** Words run together, where they can be cut in more than one way, with some Latin text in between. */
function sentences(count) {
  let seed = 20261221;
  const pick = (n) => {
    seed = (seed * 48271) % 2147483647;
    return seed % n;
  };
  const glue = ['', '', '', ' ', 'Love ', '，'];
  return Array.from({ length: count }, () => Array.from({ length: 3 }, () => words[pick(words.length)] + glue[pick(glue.length)]).join(''));
}

for (const [name, ours, to] of [['Taiwan wording', toTraditional, 'twp'], ['characters only', toTraditionalChars, 'tw']]) {
  test(`Simplified -> Traditional (${name}) gives exactly what OpenCC gives`, () => {
    assert.ok(words.length > 50000, `only ${words.length} words found in the dictionary`);
    const official = OpenCC.Converter({ from: 'cn', to });
    const samples = [...words, ...sentences(100000)];
    const wrong = samples.filter((s) => ours(s) !== official(s));
    assert.deepEqual(wrong.slice(0, 5).map((s) => [s, ours(s), official(s)]), [], `${wrong.length} of ${samples.length} differ`);
  });
}

test('text that is already Traditional is not cut in the middle of a word', () => {
  assert.equal(toTraditional('拋出去'), '拋出去'); // not 丟擲去
  assert.equal(toTraditional('導出去'), '導出去'); // not 匯出去
});

test('nothing to convert is returned as it is', () => {
  for (const convert of [toTraditional, toTraditionalChars, toSimplified]) {
    assert.equal(convert(''), '');
    assert.equal(convert(null), null);
    assert.equal(convert('Hello 123 ♪'), 'Hello 123 ♪');
  }
});
