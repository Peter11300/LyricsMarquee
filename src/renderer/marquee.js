'use strict';

(() => {
  const SPEED_MAP = {
    slow: 46,
    medium: 78,
    fast: 122
  };

  const els = {
    root: document.getElementById('root'),
    dragBanner: document.getElementById('dragBanner'),
    lockBtn: document.getElementById('lockBtn'),
    notice: document.getElementById('notice'),
    trackBadge: document.getElementById('trackBadge'),
    eqIcon: document.getElementById('eqIcon'),
    trackTitle: document.getElementById('trackTitle'),
    trackSub: document.getElementById('trackSub'),
    syncedView: document.getElementById('syncedView'),
    currentLineClip: document.getElementById('currentLineClip'),
    currentLineText: document.getElementById('currentLineText'),
    nextLineText: document.getElementById('nextLineText'),
    multiLineView: document.getElementById('multiLineView'),
    multiLineList: document.getElementById('multiLineList'),
    tickerView: document.getElementById('tickerView'),
    tickerTrack: document.getElementById('tickerTrack'),
    tickerCopyA: document.getElementById('tickerCopyA'),
    tickerCopyB: document.getElementById('tickerCopyB')
  };

  let appState = null;

  // Animation state
  let lastFrameTs = performance.now();
  let tickerOffset = 0;
  let tickerCopyWidth = 0;
  let lastTickerSignature = '';

  // Synced 1-2 line overflow marquee state
  let activeSyncedIndex = -2;
  let syncedLineScrollOffset = 0;
  let syncedLinePauseTimer = 0;
  let syncedOverflowDist = 0;
  let lastRenderedLineKey = '';

  // Multi-line / full-screen state
  let lastMultiSignature = '';
  let multiLineModeKind = 'none'; // 'none' | 'synced' | 'plain' | 'status'
  let multiActiveIndex = -2;
  let multiPlainScrollY = 0;

  els.lockBtn.addEventListener('click', () => {
    window.lyricsAPI.lockPosition();
  });

  // Pull either side handle to change the width. Pointer capture keeps the moves coming even when the
  // cursor leaves the (shrinking) window; the main process reads the real cursor position itself.
  for (const handle of document.querySelectorAll('.resize-handle')) {
    const finish = (e) => {
      if (!handle.hasPointerCapture(e.pointerId)) return;
      handle.releasePointerCapture(e.pointerId);
      window.lyricsAPI.endOverlayResize();
    };
    handle.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      handle.setPointerCapture(e.pointerId);
      window.lyricsAPI.startOverlayResize(handle.dataset.edge);
    });
    handle.addEventListener('pointermove', (e) => {
      if (handle.hasPointerCapture(e.pointerId)) window.lyricsAPI.moveOverlayResize();
    });
    handle.addEventListener('pointerup', finish);
    handle.addEventListener('pointercancel', finish);
    handle.addEventListener('dblclick', () => window.lyricsAPI.resetOverlayWidth());
  }

  window.addEventListener('resize', () => {
    if (multiLineModeKind === 'synced') {
      requestAnimationFrame(() => updateMultiLineActive(multiActiveIndex, true));
    }
  });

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

  function mapMvElapsedToSongTime(mvSec, syncMap) {
    if (mvSec == null || !syncMap) {
      return { songSec: mvSec, inOfftopic: false };
    }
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
    if (Array.isArray(syncMap.regions) && syncMap.regions.length > 0) {
      let activeIdx = 0;
      for (let i = 0; i < syncMap.regions.length; i++) {
        if (mvSec >= syncMap.regions[i].fromMvSec) activeIdx = i;
        else break;
      }
      const curr = syncMap.regions[activeIdx];
      const songSec = Math.max(0, mvSec - curr.offsetSec);
      const inIntro = activeIdx === 0 && curr.offsetSec > 2.5 && mvSec < curr.offsetSec - 0.5;
      return { songSec, inOfftopic: inIntro };
    }
    return { songSec: mvSec, inOfftopic: false };
  }

  function computeLiveElapsedInfo(track, settings, state) {
    if (!track || track.elapsedTime == null) return { songSec: null, inOfftopic: false };
    const manualOffset = state && typeof state.effectiveManualOffsetSec === 'number'
      ? state.effectiveManualOffsetSec
      : Number(settings?.lyricOffsetSec || 0);

    let rawPos;
    if (!track.isPlaying || !track.playbackRate) {
      rawPos = Math.max(0, track.elapsedTime);
    } else {
      const deltaSec = Math.max(0, (Date.now() - track.capturedAt) / 1000);
      rawPos = track.elapsedTime + deltaSec * track.playbackRate;
      if (track.duration && track.duration > 0) {
        rawPos = Math.min(rawPos, track.duration);
      }
      rawPos = Math.max(0, rawPos);
    }

    const mapped = mapMvElapsedToSongTime(rawPos, state?.mvSyncMap);
    return {
      songSec: Math.max(0, mapped.songSec + manualOffset),
      inOfftopic: mapped.inOfftopic
    };
  }

  function computeLiveElapsed(track, settings, state) {
    return computeLiveElapsedInfo(track, settings, state).songSec;
  }

  function isMultiLineSetting(settings) {
    if (!settings) return false;
    return settings.visibleLines === 'fullscreen' || Number(settings.visibleLines) >= 3;
  }

  function shouldUseTickerMode(state) {
    if (!state || !state.track) return false;
    const { settings, lyricsStatus, lyricsData, track } = state;

    if (settings.displayMode === 'continuousTicker') {
      if (lyricsStatus === 'plain' || (lyricsStatus === 'synced' && lyricsData?.hasSynced)) {
        return true;
      }
    }

    // In multi-line / full-screen mode, prefer vertical multi-line view over 1-line horizontal ticker
    if (isMultiLineSetting(settings)) {
      return false;
    }

    if (lyricsStatus === 'plain') {
      // Plain lyrics have no timestamps -> continuous horizontal marquee!
      return true;
    }

    if (lyricsStatus === 'synced' && lyricsData?.hasSynced) {
      // Browser tab without JS time permission or manual preview -> fall back cleanly to ticker
      if (!track.hasAccurateTimestamp) {
        return true;
      }
      return false;
    }

    return false;
  }

  function shouldUseMultiLineMode(state) {
    if (!state || !state.settings) return false;
    return !shouldUseTickerMode(state) && isMultiLineSetting(state.settings);
  }

  function buildTickerText(state) {
    const { track, lyricsData } = state;
    const header = track.artist
      ? `♪ ${track.title} — ${track.artist}`
      : `♪ ${track.title}`;

    let lines = [];
    if (lyricsData?.syncedLines?.length > 0) {
      lines = lyricsData.syncedLines.map((l) => l.text).filter(Boolean);
    } else if (lyricsData?.plainLines?.length > 0) {
      lines = lyricsData.plainLines.filter(Boolean);
    }

    if (lines.length === 0) return header;
    return `${header}     ✦     ${lines.join('     ✦     ')}`;
  }

  function renderMultiLineItems(lines, kind, signature) {
    if (signature === lastMultiSignature && multiLineModeKind === kind) return;
    lastMultiSignature = signature;
    multiLineModeKind = kind;
    multiActiveIndex = -2;
    multiPlainScrollY = 0;

    els.multiLineList.classList.add('no-transition');
    els.multiLineList.innerHTML = '';

    const frag = document.createDocumentFragment();
    for (const lineText of lines) {
      const div = document.createElement('div');
      div.className = kind === 'plain'
        ? 'multi-line-item is-plain'
        : kind === 'status'
          ? 'multi-line-item is-status'
          : 'multi-line-item is-far';
      div.textContent = lineText || '·  ·  ·';
      frag.appendChild(div);
    }
    els.multiLineList.appendChild(frag);

    if (kind === 'status') {
      requestAnimationFrame(() => {
        const viewH = els.multiLineView.clientHeight || 0;
        const listH = els.multiLineList.scrollHeight || 0;
        const y = Math.round(Math.max(0, (viewH - listH) / 2));
        els.multiLineList.style.transform = `translate3d(0, ${y}px, 0)`;
      });
    } else if (kind === 'plain') {
      els.multiLineList.style.transform = 'translate3d(0, 18px, 0)';
    }
  }

  function updateMultiLineActive(idx, instant = false) {
    const items = els.multiLineList.children;
    if (!items || items.length === 0) return;

    multiActiveIndex = idx;
    const focusIdx = idx >= 0 ? Math.min(idx, items.length - 1) : 0;

    for (let i = 0; i < items.length; i++) {
      const el = items[i];
      if (idx < 0) {
        const d = i;
        el.className = d === 0
          ? 'multi-line-item is-near'
          : d === 1
            ? 'multi-line-item is-mid'
            : 'multi-line-item is-far';
      } else {
        const dist = Math.abs(i - focusIdx);
        let cls = 'multi-line-item ';
        if (dist === 0) cls += 'is-active';
        else if (dist === 1) cls += 'is-near';
        else if (dist === 2) cls += 'is-mid';
        else cls += 'is-far';
        if (i < focusIdx) cls += ' is-past';
        el.className = cls;
      }
    }

    const applyCenter = () => {
      const targetEl = items[focusIdx];
      if (!targetEl) return;
      const viewH = els.multiLineView.clientHeight;
      if (!viewH) return;
      const elCenter = targetEl.offsetTop + targetEl.offsetHeight / 2;
      const translateY = Math.round(viewH / 2 - elCenter);

      if (instant) {
        els.multiLineList.classList.add('no-transition');
        els.multiLineList.style.transform = `translate3d(0, ${translateY}px, 0)`;
        void els.multiLineList.offsetHeight;
        els.multiLineList.classList.remove('no-transition');
      } else {
        els.multiLineList.classList.remove('no-transition');
        els.multiLineList.style.transform = `translate3d(0, ${translateY}px, 0)`;
      }
    };

    requestAnimationFrame(applyCenter);
  }

  function tr(key, fallback = '', vars = null) {
    let str = (appState && appState.i18n && appState.i18n[key]) || fallback || key;
    if (vars) {
      for (const [k, v] of Object.entries(vars)) {
        str = str.replace(new RegExp(`\\{${k}\\}`, 'g'), String(v));
      }
    }
    return str;
  }

  function applyStaticUI(state) {
    const { settings, track, lyricsStatus, lyricsData, isUnlockedForDrag } = state;
    const useTicker = shouldUseTickerMode(state);
    const useMultiLine = shouldUseMultiLineMode(state);
    const isFullscreenLyrics = useMultiLine && settings.visibleLines === 'fullscreen';

    // Visual theme & CSS vars
    const shellClasses = [`marquee-shell`, `style-${settings.visualStyle}`];
    if (isUnlockedForDrag) shellClasses.push('unlocked');
    if (useMultiLine) shellClasses.push('is-multiline');
    if (isFullscreenLyrics) shellClasses.push('is-fullscreen');
    els.root.className = shellClasses.join(' ');

    document.documentElement.style.setProperty('--lyric-size', `${settings.fontSize}px`);
    window.LyricsAppearance.applyAppearance(document.documentElement, settings.appearance, settings.opacity);

    els.dragBanner.classList.toggle('hidden', !isUnlockedForDrag);
    const dragHintEl = els.dragBanner.querySelector('span');
    if (dragHintEl) dragHintEl.textContent = tr('dragHint', '✋ Drag to move');
    els.lockBtn.textContent = tr('lockBtn', '🔒 Lock');
    els.trackBadge.classList.toggle('hidden', !settings.showTrackBadge);

    // Track badge metadata
    if (!track) {
      els.trackTitle.textContent = tr('waitingShort', 'Waiting for music…');
      els.trackSub.textContent = tr('waitingSub', 'Spotify / YouTube');
      els.eqIcon.classList.add('paused');
    } else {
      els.trackTitle.textContent = track.title || tr('unknownSong', 'Unknown Track');
      const subParts = [];
      if (track.artist) subParts.push(track.artist);
      if (track.source) subParts.push(track.source === '系統播放' ? tr('sourceSystem') : track.source);
      // Say why the lyrics are not following the music instead of leaving the user guessing
      const syncNote = lyricsStatus === 'plain'
        ? tr('notePlainLyrics', 'Plain lyrics · not time-synced')
        : (lyricsStatus === 'synced' && !track.hasAccurateTimestamp ? tr('noteNoTimeline', 'No timeline · scrolling all lyrics') : '');
      els.trackSub.textContent = syncNote || subParts.join(' · ') || tr('playingLabel', 'Playing');
      els.eqIcon.classList.toggle('paused', !track.isPlaying);
    }

    els.syncedView.classList.toggle('hidden', useTicker || useMultiLine);
    els.multiLineView.classList.toggle('hidden', !useMultiLine);
    els.tickerView.classList.toggle('hidden', !useTicker);

    if (useTicker) {
      const text = buildTickerText(state);
      const sig = `${text}::${settings.fontSize}`;
      if (sig !== lastTickerSignature) {
        lastTickerSignature = sig;
        els.tickerCopyA.textContent = text;
        els.tickerCopyB.textContent = text;
        tickerOffset = 0;
        requestAnimationFrame(() => {
          tickerCopyWidth = els.tickerCopyA.getBoundingClientRect().width;
        });
      }
      return;
    }

    const locKey = state.locale || 'en';
    if (useMultiLine) {
      if (!track) {
        renderMultiLineItems([tr('waitingMultiOverlay', 'Play any song to display lyrics')], 'status', `idle::${settings.fontSize}::${locKey}`);
      } else if (lyricsStatus === 'searching') {
        renderMultiLineItems([tr('searchingLyricsFor', 'Searching…', { title: track.title }), track.artist || ''].filter(Boolean), 'status', `search::${track.title}::${settings.fontSize}::${locKey}`);
      } else if (lyricsStatus === 'instrumental') {
        renderMultiLineItems([tr('instrumentalPlaying', '♪ Instrumental ♪'), track.artist ? `${track.title} — ${track.artist}` : track.title], 'status', `inst::${track.title}::${settings.fontSize}::${locKey}`);
      } else if (lyricsStatus === 'notFound') {
        const label = track.artist ? `${track.title} — ${track.artist}` : track.title;
        renderMultiLineItems([`♪ ${label}`, tr('notFoundHint', 'Lyrics not found')], 'status', `nf::${label}::${settings.fontSize}::${locKey}`);
      } else if (lyricsStatus === 'synced' && lyricsData?.syncedLines?.length > 0 && track.hasAccurateTimestamp) {
        const lines = lyricsData.syncedLines.map((l) => l.text);
        const sig = `synced::${track.artist}::${track.title}::${lines.length}::${settings.fontSize}::${settings.visibleLines}`;
        renderMultiLineItems(lines, 'synced', sig);
      } else {
        const lines = lyricsData?.plainLines?.length > 0
          ? lyricsData.plainLines
          : (lyricsData?.syncedLines || []).map((l) => l.text).filter(Boolean);
        const displayLines = lines.length > 0 ? lines : [`♪ ${track.title}`];
        const sig = `plain::${track.artist}::${track.title}::${displayLines.length}::${settings.fontSize}::${settings.visibleLines}`;
        renderMultiLineItems(displayLines, 'plain', sig);
      }
      return;
    }

    // Compact 1-2 line static states
    if (!track) {
      setSyncedDisplay(tr('waitingOverlay', 'Play any song to display lyrics'), '', true, `idle::${locKey}`);
    } else if (lyricsStatus === 'searching') {
      setSyncedDisplay(tr('searchingLyricsFor', 'Searching…', { title: track.title }), track.artist || '', true, `search::${track.title}::${locKey}`);
    } else if (lyricsStatus === 'instrumental') {
      setSyncedDisplay(tr('instrumentalPlaying', '♪ Instrumental ♪'), track.artist ? `${track.title} — ${track.artist}` : track.title, true, `inst::${track.title}::${locKey}`);
    } else if (lyricsStatus === 'notFound') {
      const label = track.artist ? `${track.title} — ${track.artist}` : track.title;
      setSyncedDisplay(`♪ ${label}`, tr('notFoundHint', 'Lyrics not found'), true, `nf::${label}::${locKey}`);
    }
  }

  function setSyncedDisplay(mainText, nextText, isMuted, lineKey) {
    if (lineKey === lastRenderedLineKey) return;
    lastRenderedLineKey = lineKey;

    els.currentLineText.textContent = mainText || '♪';
    els.currentLineText.classList.toggle('muted', Boolean(isMuted));

    // Trigger subtle entrance animation
    els.currentLineText.classList.remove('pop-in');
    void els.currentLineText.offsetWidth;
    els.currentLineText.classList.add('pop-in');

    els.nextLineText.textContent = nextText || '';
    els.nextLineText.classList.toggle('hidden', !nextText);

    // Reset horizontal overflow scroll for new line
    syncedLineScrollOffset = 0;
    syncedLinePauseTimer = 0.65;
    els.currentLineText.style.transform = 'translate3d(0, 0, 0)';

    requestAnimationFrame(() => {
      const clipWidth = els.currentLineClip.clientWidth;
      const textWidth = els.currentLineText.scrollWidth;
      syncedOverflowDist = Math.max(0, textWidth - clipWidth + 16);
      els.currentLineClip.classList.toggle('overflowing', syncedOverflowDist > 4);
    });
  }

  function tick(now) {
    const dt = Math.min(0.05, Math.max(0, (now - lastFrameTs) / 1000));
    lastFrameTs = now;

    if (appState && appState.track) {
      const { settings, track, lyricsStatus, lyricsData } = appState;
      const speedPx = SPEED_MAP[settings.marqueeSpeed] || SPEED_MAP.medium;
      const useTicker = shouldUseTickerMode(appState);
      const useMultiLine = shouldUseMultiLineMode(appState);

      if (useTicker) {
        if (tickerCopyWidth <= 0) {
          tickerCopyWidth = els.tickerCopyA.getBoundingClientRect().width;
        }
        if (track.isPlaying && tickerCopyWidth > 0) {
          tickerOffset += speedPx * dt;
          if (tickerOffset >= tickerCopyWidth) {
            tickerOffset -= tickerCopyWidth;
          }
          els.tickerTrack.style.transform = `translate3d(${-tickerOffset}px, 0, 0)`;
        }
      } else if (useMultiLine) {
        if (multiLineModeKind === 'synced' && lyricsData?.syncedLines?.length > 0) {
          const { songSec: elapsed } = computeLiveElapsedInfo(track, settings, appState);
          const idx = findActiveLineIndex(lyricsData.syncedLines, elapsed);
          if (idx !== multiActiveIndex) {
            const isFirstSnap = multiActiveIndex === -2;
            updateMultiLineActive(idx, isFirstSnap);
          }
        } else if (multiLineModeKind === 'plain') {
          const viewH = els.multiLineView.clientHeight;
          const listH = els.multiLineList.scrollHeight;
          const maxScroll = Math.max(0, listH - viewH + 36);
          if (maxScroll > 0 && track.isPlaying) {
            const elapsed = computeLiveElapsed(track, settings, appState);
            if (elapsed != null && track.duration && track.duration > 10) {
              const progress = Math.min(1, Math.max(0, elapsed / track.duration));
              multiPlainScrollY = progress * maxScroll;
            } else {
              multiPlainScrollY += speedPx * 0.28 * dt;
              if (multiPlainScrollY > maxScroll + 40) {
                multiPlainScrollY = 0;
              }
            }
            els.multiLineList.classList.add('no-transition');
            els.multiLineList.style.transform = `translate3d(0, ${Math.round(18 - Math.min(multiPlainScrollY, maxScroll))}px, 0)`;
          }
        }
      } else if (lyricsStatus === 'synced' && lyricsData?.syncedLines?.length > 0) {
        const { songSec: elapsed, inOfftopic } = computeLiveElapsedInfo(track, settings, appState);
        const lines = lyricsData.syncedLines;
        const idx = findActiveLineIndex(lines, elapsed);
        const allowNextLine = Boolean(settings.showNextLine) && Number(settings.visibleLines || 2) > 1;

        if (inOfftopic) {
          const upcoming = lines.find((l, i) => i > idx && l.text)?.text || '';
          setSyncedDisplay(
            tr('mvInterlude', '♪ MV Interlude ♪'),
            allowNextLine ? upcoming : '',
            true,
            `offtopic::${idx}::${allowNextLine}::${appState.locale || ''}`
          );
          activeSyncedIndex = -3;
        } else if (idx !== activeSyncedIndex || lastRenderedLineKey.endsWith(`::${!allowNextLine}`)) {
          activeSyncedIndex = idx;
          if (idx < 0) {
            const firstLine = lines.find((l) => l.text)?.text || '';
            setSyncedDisplay(
              `♪ ${track.title}${track.artist ? ' — ' + track.artist : ''}`,
              allowNextLine ? firstLine : '',
              false,
              `intro::${track.title}::${allowNextLine}`
            );
          } else {
            const curr = lines[idx];
            let nextText = '';
            if (allowNextLine) {
              for (let j = idx + 1; j < lines.length; j++) {
                if (lines[j].text) {
                  nextText = lines[j].text;
                  break;
                }
              }
            }
            setSyncedDisplay(
              curr.text || '♪  ·  ·  ·  ♪',
              nextText,
              !curr.text,
              `line::${idx}::${curr.text}::${allowNextLine}`
            );
          }
        }

        // Smoothly scroll current synced line if it's wider than the bar
        if (syncedOverflowDist > 4 && track.isPlaying) {
          if (syncedLinePauseTimer > 0) {
            syncedLinePauseTimer -= dt;
          } else {
            syncedLineScrollOffset += speedPx * 0.72 * dt;
            if (syncedLineScrollOffset >= syncedOverflowDist) {
              syncedLineScrollOffset = syncedOverflowDist;
            }
            els.currentLineText.style.transform = `translate3d(${-syncedLineScrollOffset}px, 0, 0)`;
          }
        }
      }
    }

    requestAnimationFrame(tick);
  }

  function handleStateUpdate(state) {
    const prevKey = appState?.track ? `${appState.track.artist}::${appState.track.title}` : '';
    const nextKey = state?.track ? `${state.track.artist}::${state.track.title}` : '';
    const prevLines = appState?.settings?.visibleLines;
    const nextLines = state?.settings?.visibleLines;
    if (
      prevKey !== nextKey ||
      appState?.lyricsStatus !== state?.lyricsStatus ||
      prevLines !== nextLines
    ) {
      activeSyncedIndex = -2;
      lastRenderedLineKey = '';
      multiActiveIndex = -2;
    }
    appState = state;
    applyStaticUI(state);
  }

  let noticeTimer = null;
  window.lyricsAPI.onOverlayNotice((text) => {
    els.notice.textContent = text;
    els.notice.classList.add('visible');
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => els.notice.classList.remove('visible'), 1800);
  });

  window.lyricsAPI.onStateUpdate(handleStateUpdate);
  window.lyricsAPI.requestInitialState().then((initial) => {
    if (initial) handleStateUpdate(initial);
  });

  requestAnimationFrame(tick);
})();
