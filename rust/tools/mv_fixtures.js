'use strict';

// Records what the JavaScript MV sync computes, for rust/tests/mv_sync_diff.rs. Run: node rust/tools/mv_fixtures.js
const fs = require('node:fs');
const path = require('node:path');
const Module = require('node:module');

const source = path.join(__dirname, '..', '..', 'src', 'main', 'mvSyncService.js');
const hidden = new Module(source, module);
hidden.filename = source;
hidden.paths = Module._nodeModulePaths(path.dirname(source));
hidden._compile(`${fs.readFileSync(source, 'utf8')}
Object.assign(module.exports, { extractSpectralFlux, alignChunkSpectral, parseDurationText });`, source);
const { MvSyncService, buildRegionsFromChunks, computeTitleOverlap, extractSpectralFlux, alignChunkSpectral } = hidden.exports;

/** mulberry32 as raw 32-bit values; the Rust tests have the same one. */
function rng(seed) {
  let a = seed >>> 0;
  const raw = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return (t ^ (t >>> 14)) >>> 0;
  };
  const next = () => raw() / 4294967296;
  return { raw, next, int: (lo, hi) => lo + Math.floor(next() * (hi - lo + 1)), pick: (list) => list[Math.floor(next() * list.length)] };
}

/** Noise whose loudness changes every 400 samples, so there is something to line up. */
function song(seed, count) {
  const r = rng(seed);
  const out = new Float32Array(count);
  let level = 0;
  for (let i = 0; i < count; i++) {
    if (i % 400 === 0) level = (r.raw() % 16) / 16;
    out[i] = ((r.raw() >>> 8) / 16777216 - 0.5) * level;
  }
  return out;
}

/** The song with an intro, and optionally a story scene cut in at `cutAt` (all in samples). */
function video({ seed, count, intro, cutAt, cut }) {
  const st = song(seed, count);
  const scene = song(seed + 1000, Math.max(intro, cut));
  const parts = [scene.subarray(0, intro), st.subarray(0, cutAt || count)];
  if (cut) parts.push(scene.subarray(0, cut), st.subarray(cutAt));
  const out = new Float32Array(parts.reduce((n, p) => n + p.length, 0));
  parts.reduce((at, p) => { out.set(p, at); return at + p.length; }, 0);
  return out;
}

const audio = [
  { seed: 1, count: 4000 * 60, intro: 4000 * 8, cutAt: 0, cut: 0 },
  { seed: 2, count: 4000 * 80, intro: 4000 * 5 + 77, cutAt: 4000 * 50, cut: 4000 * 9 },
  { seed: 3, count: 4000 * 40, intro: 1234, cutAt: 0, cut: 0 },
  { seed: 4, count: 1855, intro: 0, cutAt: 0, cut: 0 },
  { seed: 5, count: 1856, intro: 0, cutAt: 0, cut: 0 }
].map((spec) => {
  const flux = (samples) => extractSpectralFlux(Buffer.from(samples.buffer));
  const st = flux(song(spec.seed, spec.count));
  const mv = flux(video(spec));
  const chunks = [];
  for (let start = 0; start * 4000 < spec.count; start += 12.5) chunks.push(alignChunkSpectral(mv, st, start, 25, -12, 45));
  const sample = (f) => ({ frames: f.frames, values: Array.from(f.data).filter((_, i) => i % 211 === 0).map((v) => +v.toFixed(5)) });
  return { ...spec, st: sample(st), mv: sample(mv), chunks, regions: buildRegionsFromChunks(chunks) };
});

const regions = Array.from({ length: 300 }, (_, seed) => {
  const r = rng(seed + 1);
  const offsets = [r.int(-10, 60), r.int(-10, 90), r.int(-10, 110)];
  const chunks = Array.from({ length: r.int(0, 8) }, () => ({
    stStartSec: r.int(0, 7) * 25,
    offsetSec: Math.round((r.pick(offsets) + r.int(-60, 60) / 100) * 100) / 100,
    mvStartSec: 0,
    correlation: r.int(300, 800) / 1000,
    zScore: r.int(400, 900) / 100
  }));
  return { chunks, regions: buildRegionsFromChunks(chunks) };
});

const PIECES = ['周杰倫', '晴天', '小步舞曲', 'Love', 'Story', 'a', 'B', ' ', '　', '\ufeff', '【', '】', '《', '》', '-', '|', '(', ')', '♪', '🎵', '𠮷', 'Official', 'MV', 'é', 'İ', 'ΟΔΟΣ', '+', '~', '！', '。'];
const titles = Array.from({ length: 600 }, (_, seed) => {
  const r = rng(seed + 1);
  const make = () => Array.from({ length: r.int(0, 7) }, () => r.pick(PIECES)).join('');
  const a = make();
  const b = r.int(0, 3) === 0 ? a + make() : make();
  return [a, b, computeTitleOverlap(a, b)];
});

const service = new MvSyncService();
const cacheKeys = [['A - T (Official Music Video)', 260.5], ['周杰倫【晴天】MV', 269.49], ['İSTANBUL ΟΔΟΣ', 0]].map(([rawTitle, duration]) =>
  ({ rawTitle, duration, key: service._cacheKey({ rawTitle, duration }) }));

const target = path.join(__dirname, '..', 'tests', 'fixtures', 'mv_sync.json');
fs.writeFileSync(target, `${JSON.stringify({ audio, regions, titles, cacheKeys })}\n`);
console.log(`${target}: ${fs.statSync(target).size} bytes`);
