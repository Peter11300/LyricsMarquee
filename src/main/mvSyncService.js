'use strict';

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { execFile } = require('child_process');

const BROWSER_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36';
const DEDICATED_AUDIO_SOURCES_RE = /^(?:Spotify|Apple Music|KKBOX|SoundCloud|.*YT Music.*|.*Spotify Web.*)$/i;
const MV_HINT_RE = /(?:\bofficial\s*(?:music\s*)?video\b|\bofficial\s*m\/?v\b|\bm\/?v\b|\bmusic\s*video\b)/i;

// =========================================================================
// Pure-JS 256-point Radix-2 FFT + 8-band Log-Spectral Flux Feature Extractor
// =========================================================================
const FFT_SIZE = 256;
const SAMPLE_RATE = 4000;
const HOP_SIZE = 160; // 40ms -> 25 fps
const FPS = SAMPLE_RATE / HOP_SIZE;

const HANN_WIN = new Float32Array(FFT_SIZE);
for (let i = 0; i < FFT_SIZE; i++) {
  HANN_WIN[i] = 0.5 * (1 - Math.cos((2 * Math.PI * i) / (FFT_SIZE - 1)));
}

// 8 log-spaced frequency bands for 4000 Hz / 256 FFT (15.625 Hz/bin)
const FREQ_BANDS = [
  [4, 7],
  [7, 11],
  [11, 17],
  [17, 26],
  [26, 40],
  [40, 62],
  [62, 92],
  [92, 127]
];
const NUM_BANDS = FREQ_BANDS.length;

function fftMagSq256(re, im) {
  const N = FFT_SIZE;
  for (let i = 1, j = 0; i < N; i++) {
    let bit = N >> 1;
    for (; j & bit; bit >>= 1) j ^= bit;
    j ^= bit;
    if (i < j) {
      let t = re[i]; re[i] = re[j]; re[j] = t;
      t = im[i]; im[i] = im[j]; im[j] = t;
    }
  }
  for (let len = 2; len <= N; len <<= 1) {
    const ang = (-2 * Math.PI) / len;
    const wlenRe = Math.cos(ang);
    const wlenIm = Math.sin(ang);
    const half = len >> 1;
    for (let i = 0; i < N; i += len) {
      let wRe = 1;
      let wIm = 0;
      for (let j = 0; j < half; j++) {
        const uRe = re[i + j];
        const uIm = im[i + j];
        const vRe = re[i + j + half] * wRe - im[i + j + half] * wIm;
        const vIm = re[i + j + half] * wIm + im[i + j + half] * wRe;
        re[i + j] = uRe + vRe;
        im[i + j] = uIm + vIm;
        re[i + j + half] = uRe - vRe;
        im[i + j + half] = uIm - vIm;
        const nextWRe = wRe * wlenRe - wIm * wlenIm;
        wIm = wRe * wlenIm + wIm * wlenRe;
        wRe = nextWRe;
      }
    }
  }
  const out = new Float32Array(N >> 1);
  for (let k = 0; k < out.length; k++) {
    out[k] = re[k] * re[k] + im[k] * im[k];
  }
  return out;
}

function extractSpectralFlux(pcmBuf) {
  const sampleCount = Math.floor(pcmBuf.byteLength / 4);
  if (sampleCount < FFT_SIZE + HOP_SIZE * 10) {
    return { data: new Float32Array(0), frames: 0, fps: FPS };
  }
  const samples = new Float32Array(pcmBuf.buffer, pcmBuf.byteOffset, sampleCount);
  const nFrames = Math.floor((sampleCount - FFT_SIZE) / HOP_SIZE);
  const raw = new Float32Array(nFrames * NUM_BANDS);
  const re = new Float32Array(FFT_SIZE);
  const im = new Float32Array(FFT_SIZE);

  for (let f = 0; f < nFrames; f++) {
    const start = f * HOP_SIZE;
    for (let i = 0; i < FFT_SIZE; i++) {
      re[i] = samples[start + i] * HANN_WIN[i];
      im[i] = 0;
    }
    const mag = fftMagSq256(re, im);
    const row = f * NUM_BANDS;
    for (let b = 0; b < NUM_BANDS; b++) {
      let sum = 0;
      for (let k = FREQ_BANDS[b][0]; k < FREQ_BANDS[b][1]; k++) {
        sum += mag[k];
      }
      raw[row + b] = Math.log1p(sum * 100);
    }
  }

  const nf = Math.max(0, nFrames - 1);
  const flux = new Float32Array(nf * NUM_BANDS);
  for (let f = 1; f < nFrames; f++) {
    const prevRow = (f - 1) * NUM_BANDS;
    const currRow = f * NUM_BANDS;
    for (let b = 0; b < NUM_BANDS; b++) {
      flux[prevRow + b] = raw[currRow + b] - raw[prevRow + b];
    }
  }

  // Zero-mean, unit-variance per band
  for (let b = 0; b < NUM_BANDS; b++) {
    let mean = 0;
    for (let f = 0; f < nf; f++) mean += flux[f * NUM_BANDS + b];
    mean /= (nf || 1);
    let varSum = 0;
    for (let f = 0; f < nf; f++) {
      const d = flux[f * NUM_BANDS + b] - mean;
      varSum += d * d;
    }
    const std = Math.sqrt(varSum / (nf || 1)) || 1;
    for (let f = 0; f < nf; f++) {
      flux[f * NUM_BANDS + b] = (flux[f * NUM_BANDS + b] - mean) / std;
    }
  }

  return { data: flux, frames: nf, fps: FPS };
}

function alignChunkSpectral(mvFeat, stFeat, stStartSec, stDurSec, minLagSec, maxLagSec) {
  const s0 = Math.max(0, Math.round(stStartSec * stFeat.fps));
  const s1 = Math.min(stFeat.frames, Math.round((stStartSec + stDurSec) * stFeat.fps));
  if (s1 - s0 < 150) return null;

  const minLag = Math.round(minLagSec * mvFeat.fps);
  const maxLag = Math.round(maxLagSec * mvFeat.fps);

  const scoreAtLag = (lag) => {
    const a = Math.max(s0, -lag);
    const b = Math.min(s1, mvFeat.frames - lag);
    const count = b - a;
    if (count < 150) return -Infinity;
    let dot = 0;
    for (let f = a; f < b; f++) {
      const mOff = (f + lag) * NUM_BANDS;
      const sOff = f * NUM_BANDS;
      for (let k = 0; k < NUM_BANDS; k++) {
        dot += mvFeat.data[mOff + k] * stFeat.data[sOff + k];
      }
    }
    return dot / (count * NUM_BANDS);
  };

  let bestLag = 0;
  let bestScore = -Infinity;
  const coarseScores = [];

  for (let lag = minLag; lag <= maxLag; lag += 2) {
    const sc = scoreAtLag(lag);
    if (sc > -Infinity) {
      coarseScores.push(sc);
      if (sc > bestScore) {
        bestScore = sc;
        bestLag = lag;
      }
    }
  }

  if (coarseScores.length < 10 || bestScore === -Infinity) return null;

  for (let lag = bestLag - 4; lag <= bestLag + 4; lag++) {
    const sc = scoreAtLag(lag);
    if (sc > bestScore) {
      bestScore = sc;
      bestLag = lag;
    }
  }

  const mean = coarseScores.reduce((a, b) => a + b, 0) / coarseScores.length;
  const variance = coarseScores.reduce((a, b) => a + (b - mean) * (b - mean), 0) / coarseScores.length;
  const std = Math.sqrt(variance) || 1e-6;
  const zScore = (bestScore - mean) / std;

  return {
    stStartSec,
    offsetSec: Math.round((bestLag / mvFeat.fps) * 100) / 100,
    mvStartSec: Math.round((stStartSec + bestLag / mvFeat.fps) * 100) / 100,
    correlation: Math.round(bestScore * 1000) / 1000,
    zScore: Math.round(zScore * 100) / 100
  };
}

/**
 * Convert multi-chunk alignment anchors into piecewise-constant MV offset regions:
 * [{ fromMvSec, offsetSec }]
 * Handles both intro skits AND mid-song dialogue cuts cleanly while rejecting noise.
 */
function buildRegionsFromChunks(chunks) {
  // Keep high-confidence chunks only
  const good = (chunks || []).filter((c) => c && c.zScore >= 4.4 && c.correlation >= 0.34);
  if (good.length === 0) return null;

  // Sort chronologically by studio time
  good.sort((a, b) => a.stStartSec - b.stStartSec);

  // Cluster consecutive chunks with offsets within +-0.45s
  const clusters = [];
  for (const c of good) {
    const last = clusters[clusters.length - 1];
    if (last && Math.abs(c.offsetSec - last.avgOffset) <= 0.45) {
      last.items.push(c);
      const sum = last.items.reduce((acc, x) => acc + x.offsetSec, 0);
      last.avgOffset = sum / last.items.length;
      last.maxCorr = Math.max(last.maxCorr, c.correlation);
      last.maxZ = Math.max(last.maxZ, c.zScore);
    } else {
      clusters.push({
        items: [c],
        avgOffset: c.offsetSec,
        maxCorr: c.correlation,
        maxZ: c.zScore
      });
    }
  }

  // Filter out weak single-chunk outliers (require either >=2 supporting chunks or very strong match)
  const solid = clusters.filter((cl) => cl.items.length >= 2 || (cl.maxZ >= 6.5 && cl.maxCorr >= 0.45));
  if (solid.length === 0) return null;

  // Enforce monotonic non-decreasing offset across mid-song cuts (MV skits only add time, rarely cut time;
  // allow small negative jitter <= 1s, ignore bogus backward jumps)
  const regions = [];
  for (let i = 0; i < solid.length; i++) {
    const cl = solid[i];
    const offsetSec = Math.round(cl.avgOffset * 100) / 100;
    const firstItem = cl.items[0];
    if (regions.length === 0) {
      regions.push({ fromMvSec: 0, offsetSec });
    } else {
      const prev = regions[regions.length - 1];
      if (Math.abs(offsetSec - prev.offsetSec) <= 0.6) {
        continue;
      }
      // Mid-song cut: transition starts where the new region's first matched MV timestamp begins
      regions.push({
        fromMvSec: Math.max(0, Math.round(firstItem.mvStartSec * 100) / 100),
        offsetSec
      });
    }
  }

  return regions;
}

/**
 * Pure timeline mapper shared conceptually with renderer marquee.js:
 * Maps raw MV elapsed seconds -> { songSec, inOfftopic }.
 */
function mapMvElapsedToSongTime(mvSec, syncMap) {
  if (mvSec == null || !syncMap) {
    return { songSec: mvSec, inOfftopic: false };
  }

  // 1. SponsorBlock non-music segments
  if (syncMap.kind === 'sponsorblock' && Array.isArray(syncMap.segments) && syncMap.segments.length > 0) {
    let subtracted = 0;
    let inOfftopic = false;
    for (const seg of syncMap.segments) {
      const start = Number(seg[0]);
      const end = Number(seg[1]);
      if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) continue;
      if (mvSec >= end) {
        subtracted += (end - start);
      } else if (mvSec >= start && mvSec < end) {
        subtracted += (mvSec - start);
        inOfftopic = true;
        break;
      } else {
        break;
      }
    }
    return { songSec: Math.max(0, mvSec - subtracted), inOfftopic };
  }

  // 2. Piecewise regions (from multi-chunk audio alignment or CC alignment)
  if (Array.isArray(syncMap.regions) && syncMap.regions.length > 0) {
    let activeIdx = 0;
    for (let i = 0; i < syncMap.regions.length; i++) {
      if (mvSec >= syncMap.regions[i].fromMvSec) {
        activeIdx = i;
      } else {
        break;
      }
    }
    const curr = syncMap.regions[activeIdx];
    const songSec = Math.max(0, mvSec - curr.offsetSec);
    // Check if we're in an intro before song starts (songSec == 0 while mvSec < curr.offsetSec - 1)
    const inIntro = activeIdx === 0 && curr.offsetSec > 2.5 && mvSec < curr.offsetSec - 0.5;
    return { songSec, inOfftopic: inIntro };
  }

  return { songSec: mvSec, inOfftopic: false };
}

function parseDurationText(durText) {
  if (!durText) return null;
  const parts = String(durText).trim().split(':').map(Number);
  if (parts.some((n) => Number.isNaN(n))) return null;
  if (parts.length === 2) return parts[0] * 60 + parts[1];
  if (parts.length === 3) return parts[0] * 3600 + parts[1] * 60 + parts[2];
  return null;
}

function normalizeForMatch(str) {
  return String(str || '')
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]+/gu, '');
}

function computeTitleOverlap(candTitle, queryTitle) {
  const a = normalizeForMatch(candTitle);
  const b = normalizeForMatch(queryTitle);
  if (!a || !b) return 0;
  if (a === b) return 1.0;
  if (a.includes(b) || b.includes(a)) {
    const ratio = Math.min(a.length, b.length) / Math.max(a.length, b.length);
    return 0.7 + ratio * 0.25;
  }
  // Character bigram Jaccard similarity (works cleanly for CJK + English without tokenization issues)
  const bigrams = (s) => {
    const set = new Set();
    for (let i = 0; i < s.length - 1; i++) set.add(s.slice(i, i + 2));
    return set;
  };
  const sa = bigrams(a);
  const sb = bigrams(b);
  if (sa.size === 0 || sb.size === 0) return 0;
  let inter = 0;
  for (const g of sa) if (sb.has(g)) inter++;
  return (2 * inter) / (sa.size + sb.size);
}

function execFileBuf(cmd, args, { timeoutMs = 25000, signal } = {}) {
  return new Promise((resolve, reject) => {
    const child = execFile(
      cmd,
      args,
      { encoding: 'buffer', maxBuffer: 30 * 1024 * 1024, timeout: timeoutMs, windowsHide: true },
      (err, stdout) => {
        if (err) return reject(err);
        resolve(stdout);
      }
    );
    if (signal) {
      if (signal.aborted) {
        try { child.kill(); } catch (_) {}
        return reject(Object.assign(new Error('Aborted'), { name: 'AbortError' }));
      }
      signal.addEventListener('abort', () => {
        try { child.kill(); } catch (_) {}
      }, { once: true });
    }
  });
}

function execFileText(cmd, args, { timeoutMs = 20000, signal } = {}) {
  return new Promise((resolve, reject) => {
    const child = execFile(
      cmd,
      args,
      { encoding: 'utf8', maxBuffer: 15 * 1024 * 1024, timeout: timeoutMs, windowsHide: true },
      (err, stdout) => {
        if (err) return reject(err);
        resolve((stdout || '').trim());
      }
    );
    if (signal) {
      if (signal.aborted) {
        try { child.kill(); } catch (_) {}
        return reject(Object.assign(new Error('Aborted'), { name: 'AbortError' }));
      }
      signal.addEventListener('abort', () => {
        try { child.kill(); } catch (_) {}
      }, { once: true });
    }
  });
}

class MvSyncService {
  constructor(options = {}) {
    this.cacheDir = options.cacheDir || null;
    this.binDir = options.binDir || null;
    this.memoryCache = new Map();
    if (this.cacheDir) {
      try {
        fs.mkdirSync(this.cacheDir, { recursive: true });
      } catch (_) {}
    }
    if (this.binDir) {
      try {
        fs.mkdirSync(this.binDir, { recursive: true });
      } catch (_) {}
    }
  }

  _localBinPath(name) {
    if (!this.binDir) return null;
    const candidate = path.join(this.binDir, process.platform === 'win32' ? `${name}.exe` : name);
    return fs.existsSync(candidate) ? candidate : null;
  }

  async _checkCmdWorks(cmd, args) {
    try {
      await execFileText(cmd, args, { timeoutMs: 4000 });
      return true;
    } catch (_) {
      return false;
    }
  }

  _findMacBrewBin(name) {
    if (process.platform !== 'darwin') return null;
    for (const dir of ['/opt/homebrew/bin', '/usr/local/bin', '/usr/bin']) {
      const p = path.join(dir, name);
      if (fs.existsSync(p)) return p;
    }
    return null;
  }

  async _getFfmpegCmd() {
    const local = this._localBinPath('ffmpeg');
    if (local) return local;
    const macBin = this._findMacBrewBin('ffmpeg');
    if (macBin) return macBin;
    return 'ffmpeg';
  }

  _getYtDlpCandidates(extraArgs) {
    const list = [];
    const local = this._localBinPath('yt-dlp');
    if (local) list.push([local, extraArgs]);
    const macBin = this._findMacBrewBin('yt-dlp');
    if (macBin) list.push([macBin, extraArgs]);
    list.push(['yt-dlp', extraArgs]);
    list.push(['python', ['-m', 'yt_dlp', ...extraArgs]]);
    list.push(['python3', ['-m', 'yt_dlp', ...extraArgs]]);
    return list;
  }

  async checkAudioEngineStatus() {
    const localFfmpeg = this._localBinPath('ffmpeg') || this._findMacBrewBin('ffmpeg');
    const localYtDlp = this._localBinPath('yt-dlp') || this._findMacBrewBin('yt-dlp');

    const hasFfmpeg = Boolean(localFfmpeg) || await this._checkCmdWorks('ffmpeg', ['-version']);
    let hasYtDlp = Boolean(localYtDlp);
    if (!hasYtDlp) {
      hasYtDlp = await this._checkCmdWorks('yt-dlp', ['--version']);
    }
    if (!hasYtDlp) {
      hasYtDlp = await this._checkCmdWorks('python', ['-m', 'yt_dlp', '--version']);
    }
    if (!hasYtDlp && process.platform !== 'win32') {
      hasYtDlp = await this._checkCmdWorks('python3', ['-m', 'yt_dlp', '--version']);
    }

    return {
      platform: process.platform,
      hasFfmpeg,
      hasYtDlp,
      ready: hasFfmpeg && hasYtDlp
    };
  }

  async _downloadToFile(url, destPath, onProgress) {
    const res = await fetch(url, { headers: { 'User-Agent': BROWSER_UA }, redirect: 'follow' });
    if (!res.ok) throw new Error(`Download failed (HTTP ${res.status})`);
    const total = Number(res.headers.get('content-length') || 0);
    const reader = res.body.getReader();
    const out = fs.createWriteStream(destPath);
    let received = 0;
    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        out.write(Buffer.from(value));
        received += value.byteLength;
        if (onProgress && total > 0) {
          const pct = Math.min(99, Math.round((received / total) * 100));
          onProgress(pct, received, total);
        }
      }
      await new Promise((resolve, reject) => {
        out.on('finish', resolve);
        out.on('error', reject);
        out.end();
      });
    } catch (err) {
      out.destroy();
      try { fs.unlinkSync(destPath); } catch (_) {}
      throw err;
    }
  }

  async installWindowsAudioEngine(onProgress = () => {}) {
    if (process.platform !== 'win32' || !this.binDir) {
      return { ok: false, message: '目前僅支援 Windows 自動安裝' };
    }
    fs.mkdirSync(this.binDir, { recursive: true });
    const status = await this.checkAudioEngineStatus();

    try {
      if (!status.hasYtDlp) {
        onProgress({ statusText: '正在下載 yt-dlp (1/2)…', subText: '從官方 GitHub Release 下載約 17 MB' });
        const ytDest = path.join(this.binDir, 'yt-dlp.exe');
        await this._downloadToFile(
          'https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe',
          ytDest,
          (pct) => onProgress({ statusText: `正在下載 yt-dlp… ${pct}%`, subText: '無須任何手動操作，完成後會自動啟用' })
        );
      }

      if (!status.hasFfmpeg) {
        onProgress({ statusText: '正在下載 ffmpeg (2/2)…', subText: '從官方精簡包下載中，約需 15～30 秒' });
        const tmpZip = path.join(this.binDir, 'ffmpeg-tmp.zip');
        const ffDest = path.join(this.binDir, 'ffmpeg.exe');
        await this._downloadToFile(
          'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip',
          tmpZip,
          (pct) => onProgress({ statusText: `正在下載 ffmpeg… ${pct}%`, subText: '下載完成後會自動擷取執行檔並清理暫存檔' })
        );
        onProgress({ statusText: '正在解壓縮 ffmpeg.exe…', subText: '即將完成！' });
        const psExtract = `
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::OpenRead('${tmpZip.replace(/'/g, "''")}')
try {
  $entry = $zip.Entries | Where-Object { $_.Name -eq 'ffmpeg.exe' } | Select-Object -First 1
  if (-not $entry) { throw 'ffmpeg.exe not found in archive' }
  [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, '${ffDest.replace(/'/g, "''")}', $true)
} finally {
  $zip.Dispose()
}
`;
        await execFileText('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', psExtract], { timeoutMs: 30000 });
        try { fs.unlinkSync(tmpZip); } catch (_) {}
      }

      const finalStatus = await this.checkAudioEngineStatus();
      if (finalStatus.ready) {
        onProgress({ statusText: '音訊自動對齊引擎已就緒', subText: '之後播放冷門 MV 都會自動對齊！' });
        return { ok: true };
      }
      return { ok: false, message: '安裝完成但無法執行，請確認防毒軟體未攔截' };
    } catch (err) {
      return { ok: false, message: err ? err.message : '下載失敗' };
    }
  }

  shouldAnalyze(track, lyricsData) {
    if (!track || !lyricsData || !lyricsData.hasSynced) return false;
    if (!track.hasAccurateTimestamp || !track.duration) return false;
    if (track.source && DEDICATED_AUDIO_SOURCES_RE.test(track.source)) return false;

    const lrcDur = Number(lyricsData.duration || 0);
    const durDiff = lrcDur > 0 ? Math.abs(track.duration - lrcDur) : 0;
    const looksLikeMv = MV_HINT_RE.test(track.rawTitle || '');

    // Analyze if duration differs noticeably (>= 3s) OR explicitly titled Official MV
    return durDiff >= 3 || looksLikeMv;
  }

  _cacheKey(track) {
    const raw = `mv-sync-v1::${(track.rawTitle || track.title || '').toLowerCase()}::${Math.round(track.duration || 0)}`;
    return crypto.createHash('sha1').update(raw).digest('hex');
  }

  _readCache(key) {
    if (this.memoryCache.has(key)) return this.memoryCache.get(key);
    if (!this.cacheDir) return undefined;
    const file = path.join(this.cacheDir, `${key}.json`);
    if (!fs.existsSync(file)) return undefined;
    try {
      const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
      this.memoryCache.set(key, parsed);
      return parsed;
    } catch (_) {
      return undefined;
    }
  }

  _writeCache(key, data) {
    this.memoryCache.set(key, data);
    if (!this.cacheDir) return;
    try {
      fs.writeFileSync(path.join(this.cacheDir, `${key}.json`), JSON.stringify(data), 'utf8');
    } catch (_) {}
  }

  async findYouTubeVideo(rawTitle, rawArtist, targetDurSec, signal) {
    const query = rawArtist && !String(rawTitle || '').toLowerCase().includes(String(rawArtist).toLowerCase())
      ? `${rawTitle} ${rawArtist}`
      : String(rawTitle || '');
    if (!query.trim()) return null;

    const res = await fetch(`https://www.youtube.com/results?search_query=${encodeURIComponent(query)}`, {
      headers: { 'User-Agent': BROWSER_UA, 'Accept-Language': 'en-US,en;q=0.9' },
      signal
    });
    if (!res.ok) return null;
    const html = await res.text();
    const m = html.match(/var ytInitialData = (\{.+?\});<\/script>/);
    if (!m) return null;

    let data;
    try {
      data = JSON.parse(m[1]);
    } catch (_) {
      return null;
    }

    const sections = data?.contents?.twoColumnSearchResultsRenderer?.primaryContents?.sectionListRenderer?.contents || [];
    const results = [];
    for (const sec of sections) {
      for (const item of (sec?.itemSectionRenderer?.contents || [])) {
        const v = item.videoRenderer;
        if (!v || !v.videoId) continue;
        const durSec = parseDurationText(v.lengthText?.simpleText);
        const title = (v.title?.runs || []).map((r) => r.text).join('');
        results.push({ videoId: v.videoId, title, durSec });
      }
    }

    if (results.length === 0) return null;

    // Score by BOTH title similarity AND duration closeness so same-duration songs by the same artist never collide!
    const scored = results
      .map((r) => {
        const titleSim = computeTitleOverlap(r.title, rawTitle);
        const durDiff = (targetDurSec && r.durSec != null) ? Math.abs(r.durSec - targetDurSec) : 0;
        return { ...r, titleSim, durDiff, score: titleSim * 100 - durDiff * 5 };
      })
      .filter((r) => r.titleSim >= 0.4 && (!targetDurSec || r.durSec == null || r.durDiff <= 5));

    if (scored.length === 0) return null;
    scored.sort((a, b) => b.score - a.score);
    const best = scored[0];
    return { videoId: best.videoId, title: best.title, durSec: best.durSec };
  }

  async findStudioTrackOnYTM(trackName, artistName, targetDurSec, signal) {
    const query = `${trackName || ''} ${artistName || ''}`.trim();
    if (!query) return null;

    const res = await fetch('https://music.youtube.com/youtubei/v1/search?prettyPrint=false', {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'User-Agent': BROWSER_UA,
        'Origin': 'https://music.youtube.com'
      },
      body: JSON.stringify({
        query,
        params: 'EgWKAQIIAWoMEAMQBBAJEAoQBRAV', // Songs filter
        context: {
          client: {
            clientName: 'WEB_REMIX',
            clientVersion: '1.20240701.01.00',
            hl: 'zh-TW'
          }
        }
      }),
      signal
    });
    if (!res.ok) return null;
    const data = await res.json();

    const items = [];
    const walk = (node) => {
      if (!node || typeof node !== 'object') return;
      if (node.musicResponsiveListItemRenderer) {
        const r = node.musicResponsiveListItemRenderer;
        const vid =
          r.playlistItemData?.videoId ||
          r.overlay?.musicItemThumbnailOverlayRenderer?.content?.musicPlayButtonRenderer?.playNavigationEndpoint?.watchEndpoint?.videoId;
        const texts = (r.flexColumns || []).map((c) =>
          (c.musicResponsiveListItemFlexColumnRenderer?.text?.runs || []).map((x) => x.text).join('')
        );
        if (vid) {
          const joined = texts.join(' • ');
          const durMatch = joined.match(/\b(\d{1,2}:\d{2}(?::\d{2})?)\b/);
          const durSec = durMatch ? parseDurationText(durMatch[1]) : null;
          items.push({ videoId: vid, title: texts[0] || '', meta: texts[1] || '', durSec });
        }
      }
      for (const val of Object.values(node)) {
        if (val && typeof val === 'object') walk(val);
      }
    };
    walk(data);

    if (items.length === 0) return null;

    const scored = items
      .map((r) => {
        const titleSim = computeTitleOverlap(r.title, trackName);
        const durDiff = (targetDurSec && r.durSec != null) ? Math.abs(r.durSec - targetDurSec) : 0;
        return { ...r, titleSim, durDiff, score: titleSim * 100 - durDiff * 5 };
      })
      .filter((r) => r.titleSim >= 0.35 && (!targetDurSec || r.durSec == null || r.durDiff <= 5));

    if (scored.length === 0) return null;
    scored.sort((a, b) => b.score - a.score);
    const best = scored[0];
    return { videoId: best.videoId, title: best.title, meta: best.meta, durSec: best.durSec };
  }

  async fetchSponsorBlockOfftopic(videoId, signal) {
    const url = `https://sponsor.ajay.app/api/skipSegments?videoID=${encodeURIComponent(videoId)}&category=music_offtopic`;
    const res = await fetch(url, { signal });
    if (res.status === 404) return [];
    if (!res.ok) return [];
    const arr = await res.json();
    if (!Array.isArray(arr)) return [];
    return arr
      .map((s) => s && s.segment)
      .filter((seg) => Array.isArray(seg) && seg.length === 2 && seg[1] > seg[0])
      .sort((a, b) => a[0] - b[0]);
  }

  async _fetchYtDlpMetadata(videoId, signal) {
    const args = ['--skip-download', '--dump-single-json', '--no-warnings', `https://www.youtube.com/watch?v=${videoId}`];
    for (const [cmd, cmdArgs] of this._getYtDlpCandidates(args)) {
      try {
        const out = await execFileText(cmd, cmdArgs, { timeoutMs: 20000, signal });
        if (out && out.startsWith('{')) {
          return JSON.parse(out);
        }
      } catch (err) {
        if (err && err.name === 'AbortError') throw err;
      }
    }
    return null;
  }

  async fetchManualCaptionLines(videoId, { preferLangs = ['zh-Hant', 'zh-TW', 'zh', 'zh-Hans', 'en', 'ja', 'ko'], signal } = {}) {
    try {
      const info = await this._fetchYtDlpMetadata(videoId, signal);
      const subtitles = info && info.subtitles ? info.subtitles : {};
      const langs = Object.keys(subtitles).filter((k) => k !== 'live_chat');
      if (langs.length === 0) return null;

      // Pick best matching language
      let chosenLang = null;
      for (const pref of preferLangs) {
        chosenLang = langs.find((l) => l.toLowerCase() === pref.toLowerCase() || l.toLowerCase().startsWith(pref.toLowerCase() + '-'));
        if (chosenLang) break;
      }
      if (!chosenLang) chosenLang = langs[0];

      const formats = Array.isArray(subtitles[chosenLang]) ? subtitles[chosenLang] : [];
      const json3Fmt = formats.find((f) => f && f.ext === 'json3' && f.url);
      if (!json3Fmt) return null;

      const capRes = await fetch(json3Fmt.url, { signal });
      if (!capRes.ok) return null;
      const cap = await capRes.json();
      const lines = (cap.events || [])
        .map((e) => ({
          time: Math.round(((e.tStartMs || 0) / 1000) * 100) / 100,
          text: (e.segs || []).map((s) => s.utf8 || '').join('').replace(/\s+/g, ' ').trim()
        }))
        .filter((x) => x.text);

      return lines.length >= 3 ? { lang: chosenLang, lines } : null;
    } catch (err) {
      if (err && err.name === 'AbortError') throw err;
      return null;
    }
  }

  async alignViaYouTubeManualCaptions(videoId, syncedLines, signal) {
    if (!Array.isArray(syncedLines) || syncedLines.length < 3) return null;
    try {
      const cc = await this.fetchManualCaptionLines(videoId, { signal });
      if (!cc || cc.lines.length < 3) return null;

      const capLines = cc.lines
        .map((c) => ({ time: c.time, norm: normalizeForMatch(c.text) }))
        .filter((x) => x.norm.length >= 4);

      if (capLines.length < 3) return null;

      // Compare first 20 non-empty LRC lines against manual CC lines to find consistent offset median
      const diffs = [];
      const lrcSample = syncedLines
        .map((l) => ({ time: l.time, norm: normalizeForMatch(l.text) }))
        .filter((x) => x.norm.length >= 4)
        .slice(0, 20);

      for (const lrc of lrcSample) {
        const hit = capLines.find((c) => c.norm === lrc.norm || (c.norm.length >= 6 && lrc.norm.length >= 6 && (c.norm.includes(lrc.norm) || lrc.norm.includes(c.norm))));
        if (hit) {
          const d = hit.time - lrc.time;
          if (d >= -15 && d <= 90) diffs.push(d);
        }
      }

      if (diffs.length < 3) return null;
      diffs.sort((a, b) => a - b);
      const median = diffs[Math.floor(diffs.length / 2)];
      const agreeing = diffs.filter((d) => Math.abs(d - median) <= 1.2);
      if (agreeing.length < 3) return null;

      const avg = agreeing.reduce((a, b) => a + b, 0) / agreeing.length;
      const offsetSec = Math.round(avg * 100) / 100;
      return {
        kind: 'regions',
        method: 'youtube-cc',
        videoId,
        regions: [{ fromMvSec: 0, offsetSec }],
        summaryOffsetSec: offsetSec
      };
    } catch (err) {
      if (err && err.name === 'AbortError') throw err;
      return null;
    }
  }

  /**
   * Fallback lyrics source when LRCLIB has no match at all for a YouTube MV:
   * returns the MV's own manual CC subtitles formatted identically to LyricsService output!
   */
  async fetchYouTubeCaptionsFallback(track, { signal } = {}) {
    if (!track || !track.duration) return null;
    if (track.source && DEDICATED_AUDIO_SOURCES_RE.test(track.source)) return null;
    try {
      const yt = await this.findYouTubeVideo(track.rawTitle || track.title, track.rawArtist || track.artist, track.duration, signal);
      if (!yt) return null;
      const cc = await this.fetchManualCaptionLines(yt.videoId, { signal });
      if (!cc || cc.lines.length < 5) return null;
      return {
        trackName: track.title || yt.title,
        artistName: track.artist || '',
        duration: yt.durSec || track.duration,
        instrumental: false,
        syncedLyrics: null,
        plainLyrics: null,
        syncedLines: cc.lines,
        plainLines: cc.lines.map((l) => l.text),
        hasSynced: true,
        hasPlain: true,
        fromYouTubeCC: true,
        ccLang: cc.lang
      };
    } catch (err) {
      if (err && err.name === 'AbortError') throw err;
      return null;
    }
  }

  async _resolveAudioUrls(mvId, studioId, signal) {
    const urlsArgs = [
      '-f', 'bestaudio[ext=m4a]/bestaudio',
      '-g', '--no-warnings',
      `https://www.youtube.com/watch?v=${mvId}`,
      `https://www.youtube.com/watch?v=${studioId}`
    ];

    for (const [cmd, args] of this._getYtDlpCandidates(urlsArgs)) {
      try {
        const out = await execFileText(cmd, args, { timeoutMs: 20000, signal });
        const lines = out.split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
        if (lines.length >= 2) {
          return { mvUrl: lines[0], studioUrl: lines[1] };
        }
      } catch (err) {
        if (err && err.name === 'AbortError') throw err;
      }
    }
    return null;
  }

  async alignViaAudioSpectral(mvVideoId, studioVideoId, mvDuration, studioDuration, signal) {
    const urls = await this._resolveAudioUrls(mvVideoId, studioVideoId, signal);
    if (!urls) return null;

    const ffmpegCmd = await this._getFfmpegCmd();
    const maxIntroGuess = Math.max(45, Math.min(110, Math.round((mvDuration - studioDuration) + 35)));
    const stDecodeSec = Math.min(Math.round(studioDuration || 180), 155);
    const mvDecodeSec = Math.min(Math.round(mvDuration || 240), stDecodeSec + maxIntroGuess);

    const [mvPcm, stPcm] = await Promise.all([
      execFileBuf(ffmpegCmd, [
        '-nostdin', '-loglevel', 'error',
        '-t', String(mvDecodeSec),
        '-i', urls.mvUrl,
        '-ac', '1', '-ar', String(SAMPLE_RATE),
        '-f', 'f32le', 'pipe:1'
      ], { timeoutMs: 25000, signal }),
      execFileBuf(ffmpegCmd, [
        '-nostdin', '-loglevel', 'error',
        '-t', String(stDecodeSec),
        '-i', urls.studioUrl,
        '-ac', '1', '-ar', String(SAMPLE_RATE),
        '-f', 'f32le', 'pipe:1'
      ], { timeoutMs: 25000, signal })
    ]);

    const mvFeat = extractSpectralFlux(mvPcm);
    const stFeat = extractSpectralFlux(stPcm);
    if (mvFeat.frames < 250 || stFeat.frames < 250) return null;

    // Evaluate overlapping 25-second studio chunks across the song so we detect both intro skits & mid-song dialogue cuts!
    const chunks = [];
    for (let stStart = 0; stStart + 25 <= stDecodeSec; stStart += 25) {
      const aligned = alignChunkSpectral(mvFeat, stFeat, stStart, 25, -12, maxIntroGuess);
      if (aligned) chunks.push(aligned);
    }

    const regions = buildRegionsFromChunks(chunks);
    if (!regions || regions.length === 0) return null;

    return {
      kind: 'regions',
      method: 'audio-spectral',
      videoId: mvVideoId,
      studioVideoId,
      regions,
      summaryOffsetSec: regions[0].offsetSec,
      hasMidCut: regions.length > 1
    };
  }

  /**
   * Resolve an automatic MV timeline sync map using a 3-layer cascade:
   * 1. SponsorBlock `music_offtopic` segments (instant, handles intro/mid/outro)
   * 2. YouTube manual CC subtitle alignment (fast, great for Asian MVs with official CC)
   * 3. Multi-chunk audio spectral alignment against YouTube Music studio track (universal!)
   */
  async resolveSyncMap(track, lyricsData, { signal, bypassCache = false } = {}) {
    if (!this.shouldAnalyze(track, lyricsData)) return null;

    const key = this._cacheKey(track);
    if (!bypassCache) {
      const cached = this._readCache(key);
      if (cached !== undefined) return cached;
    }

    try {
      // Step 1: Identify exact YouTube Video ID
      const ytVideo = await this.findYouTubeVideo(
        track.rawTitle || track.title,
        track.rawArtist || track.artist,
        track.duration,
        signal
      );
      if (!ytVideo) {
        this._writeCache(key, null);
        return null;
      }

      const lrcDur = Number(lyricsData.duration || 0);
      const durDiff = lrcDur > 0 ? Math.abs(track.duration - lrcDur) : 0;

      // Layer 1: SponsorBlock music_offtopic
      let sbFallback = null;
      const sbSegments = await this.fetchSponsorBlockOfftopic(ytVideo.videoId, signal);
      if (sbSegments.length > 0) {
        const introSeg = sbSegments.find((s) => s[0] <= 2.0);
        const sbResult = {
          kind: 'sponsorblock',
          method: 'sponsorblock',
          videoId: ytVideo.videoId,
          segments: sbSegments,
          summaryOffsetSec: introSeg ? Math.round((introSeg[1] - introSeg[0]) * 100) / 100 : 0
        };

        const sbTotal = sbSegments.reduce((acc, s) => acc + (s[1] - s[0]), 0);
        // Trust SponsorBlock immediately when its total duration closely explains the MV/studio difference
        if (durDiff < 8 || Math.abs(sbTotal - durDiff) <= 12) {
          this._writeCache(key, sbResult);
          return sbResult;
        }
        sbFallback = sbResult;
      }

      // Layer 2: YouTube Manual CC Subtitle Alignment
      const ccResult = await this.alignViaYouTubeManualCaptions(ytVideo.videoId, lyricsData.syncedLines, signal);
      if (ccResult) {
        this._writeCache(key, ccResult);
        return ccResult;
      }

      // Layer 3: Multi-Chunk Audio Spectral Alignment against YouTube Music Studio Master
      if (durDiff >= 3 || MV_HINT_RE.test(track.rawTitle || '')) {
        try {
          const studioTrack = await this.findStudioTrackOnYTM(
            lyricsData.trackName || track.title,
            lyricsData.artistName || track.artist,
            lrcDur || track.duration,
            signal
          );
          if (studioTrack && studioTrack.videoId !== ytVideo.videoId) {
            const audioResult = await this.alignViaAudioSpectral(
              ytVideo.videoId,
              studioTrack.videoId,
              track.duration,
              studioTrack.durSec || lrcDur,
              signal
            );
            if (audioResult) {
              this._writeCache(key, audioResult);
              return audioResult;
            }
          }
        } catch (err) {
          if (err && err.name === 'AbortError') throw err;
          // Fall through cleanly to sbFallback if audio alignment encounters a transient error
        }
      }

      if (sbFallback) {
        this._writeCache(key, sbFallback);
        return sbFallback;
      }

      this._writeCache(key, null);
      return null;
    } catch (err) {
      if (err && err.name === 'AbortError') throw err;
      return null;
    }
  }
}

module.exports = {
  MvSyncService,
  extractSpectralFlux,
  alignChunkSpectral,
  buildRegionsFromChunks,
  mapMvElapsedToSongTime,
  computeTitleOverlap
};
