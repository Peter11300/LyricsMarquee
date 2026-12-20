'use strict';

// Lyrics timing used by the main process (require) and the lyrics bar (<script>): one copy, so both always agree.
(() => {
  /** Index of the line being sung at `currentSec`, -1 before the first one. `lines` are sorted by time. */
  function findActiveLineIndex(lines, currentSec) {
    if (!lines || lines.length === 0 || currentSec == null) return -1;
    let lo = 0;
    let hi = lines.length - 1;
    let ans = -1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (lines[mid].time <= currentSec + 0.08) {
        ans = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    return ans;
  }

  /** Position in the music video -> position in the song. The result never goes back while the video plays on. */
  function mapMvElapsedToSongTime(mvSec, syncMap) {
    if (mvSec == null || !syncMap) return { songSec: mvSec, inOfftopic: false };

    // 1. SponsorBlock non-music segments, sorted by start; overlapping parts count once
    if (syncMap.kind === 'sponsorblock' && Array.isArray(syncMap.segments) && syncMap.segments.length > 0) {
      let removed = 0;
      let coveredUntil = 0;
      let inOfftopic = false;
      for (const seg of syncMap.segments) {
        const start = Math.max(Number(seg[0]), coveredUntil);
        const end = Number(seg[1]);
        if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) continue;
        if (mvSec < start) break;
        removed += Math.min(mvSec, end) - start;
        coveredUntil = end;
        if (mvSec < end) {
          inOfftopic = true;
          break;
        }
      }
      return { songSec: Math.max(0, mvSec - removed), inOfftopic };
    }

    // 2. Piecewise offsets (audio or caption alignment)
    if (Array.isArray(syncMap.regions) && syncMap.regions.length > 0) {
      let active = 0;
      while (active + 1 < syncMap.regions.length && mvSec >= syncMap.regions[active + 1].fromMvSec) active++;
      const { offsetSec } = syncMap.regions[active];
      const songSec = Math.max(0, mvSec - offsetSec);
      // The next part of the song starts later in the video: everything past that point here is the story in between
      const next = syncMap.regions[active + 1];
      const resumeAt = next ? Math.max(0, next.fromMvSec - next.offsetSec) : Infinity;
      if (songSec > resumeAt) return { songSec: resumeAt, inOfftopic: true };
      return { songSec, inOfftopic: active === 0 && offsetSec > 2.5 && mvSec < offsetSec - 0.5 };
    }

    return { songSec: mvSec, inOfftopic: false };
  }

  /** How much of a line has been sung: 2.5 = two words and half of the third. Never goes back while the time goes on. */
  function sungPosition(words, currentSec) {
    let pos = 0;
    for (let i = 0; i < words.length && currentSec >= words[i].time; i++) {
      const { time, end } = words[i];
      pos = i + (currentSec >= end ? 1 : (currentSec - time) / (end - time));
    }
    return pos;
  }

  const api = { findActiveLineIndex, mapMvElapsedToSongTime, sungPosition };
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  else window.LyricsTimeline = api;
})();
