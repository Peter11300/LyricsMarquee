'use strict';

(() => {
  const { findActiveLineIndex, mapMvElapsedToSongTime, sungPosition } = window.LyricsTimeline;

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

  // Word-by-word colouring of the current line
  let wordEdges = null; // where each word ends, in px from the start of the line; null = measure again
  let isColouring = false;

  // Multi-line / full-screen state
  let lastMultiSignature = '';
  let multiLineModeKind = 'none'; // 'none' | 'synced' | 'plain' | 'status'
  let multiActiveIndex = -2;
  let multiPlainScrollY = 0;
  let multiWordItem = null; // the active line, split into one box per word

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
    multiWordItem = null;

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
      const sig = `${text}::${settings.fontSize}::${settings.appearance.weight}::${settings.appearance.fontFamily}`; // all that decides the width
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
    wordEdges = null;
    els.currentLineText.classList.remove('word-by-word');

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

  function measureWordEdges(words) {
    const node = els.currentLineText.firstChild;
    const range = document.createRange();
    range.setStart(node, 0);
    let at = 0;
    return [0, ...words.map((w) => {
      at = Math.min(node.length, at + w.text.length);
      range.setEnd(node, at);
      return range.getBoundingClientRect().width;
    })];
  }

  /**
   * Colour the current line up to the word being sung.
   * ponytail: left to right on one row; right-to-left scripts and wrapped lines need one box per word.
   * @returns px coloured, or null when this line has no word timing
   */
  function updateWordColour(line, elapsed) {
    const words = appState.settings.wordByWord && line && line.words;
    els.currentLineText.classList.toggle('word-by-word', Boolean(words));
    if (!words) return null;
    if (!wordEdges) {
      wordEdges = measureWordEdges(words);
      els.currentLineText.dataset.text = line.text;
    }
    const pos = sungPosition(words, elapsed);
    const i = Math.min(Math.floor(pos), words.length - 1);
    const px = wordEdges[i] + (pos - i) * (wordEdges[i + 1] - wordEdges[i]);
    const sung = `${px.toFixed(1)}px`;
    if (els.currentLineText.style.getPropertyValue('--sung') !== sung) els.currentLineText.style.setProperty('--sung', sung);
    isColouring = elapsed < words[words.length - 1].end;
    return px;
  }

  function restoreMultiWordItem() {
    if (!multiWordItem) return;
    multiWordItem.textContent = multiWordItem.dataset.text;
    multiWordItem = null;
  }

  /**
   * Colour the active line of the multi-line view. One box per word, so a line that wraps works too.
   * The word being sung gets a copy in the full colour on top, uncovered up to where the singer is.
   */
  function updateMultiWordColour(item, line, elapsed) {
    const words = appState.settings.wordByWord && line && line.words;
    const usable = Boolean(item && words && words.map((w) => w.text).join('') === line.text);
    if (!usable || item !== multiWordItem) restoreMultiWordItem();
    if (!usable) return;
    if (!multiWordItem) {
      item.dataset.text = item.textContent;
      item.replaceChildren(...words.map((w) => {
        const span = document.createElement('span');
        span.textContent = w.text;
        span.dataset.text = w.text;
        return span;
      }));
      multiWordItem = item;
    }
    const pos = sungPosition(words, elapsed);
    const now = Math.min(Math.floor(pos), words.length - 1);
    [...item.children].forEach((span, j) => {
      const cls = j < now ? 'w sung' : j === now ? 'w now' : 'w';
      if (span.className !== cls) span.className = cls;
    });
    const p = `${((pos - now) * 100).toFixed(1)}%`;
    if (item.children[now].style.getPropertyValue('--p') !== p) item.children[now].style.setProperty('--p', p);
    isColouring = elapsed < words[words.length - 1].end;
  }

  // Text that moves needs every frame. Everything else only changes when the next line starts, and asking for frames
  // anyway keeps the graphics card busy all the time (171 times a second on a fast screen).
  const IDLE_CHECK_MS = 50;
  const COLOUR_STEP_MS = 33; // smooth enough for a colour edge, at a fraction of the cost of every frame

  function isTextMoving() {
    if (!appState || !appState.track || !appState.track.isPlaying) return false;
    if (shouldUseTickerMode(appState)) return true;
    if (shouldUseMultiLineMode(appState)) return multiLineModeKind === 'plain';
    return appState.lyricsStatus === 'synced' && syncedOverflowDist > 4 && syncedLineScrollOffset < syncedOverflowDist;
  }

  // The equalizer icon moves 8 times a second from here. As an endless CSS animation it redrew the window on every
  // screen refresh, which cost more than everything else together.
  const EQ_STEP_MS = 125;
  const eqBars = [...els.eqIcon.children];
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
  let lastEqTs = 0;

  function updateEqualizer(now) {
    if (now - lastEqTs < EQ_STEP_MS) return;
    lastEqTs = now;
    const moving = Boolean(appState?.track?.isPlaying && appState.settings.showTrackBadge) && !reducedMotion.matches;
    eqBars.forEach((bar, i) => {
      const height = moving ? 0.3 + 0.7 * Math.abs(Math.sin(now / 300 + i * 1.3)) : 0.3;
      const transform = `scaleY(${height.toFixed(2)})`;
      if (bar.style.transform !== transform) bar.style.transform = transform;
    });
  }

  function scheduleTick() {
    if (isColouring && appState?.track?.isPlaying) setTimeout(() => tick(performance.now()), COLOUR_STEP_MS);
    else if (isTextMoving()) requestAnimationFrame(tick);
    else setTimeout(() => tick(performance.now()), IDLE_CHECK_MS);
  }

  function tick(now) {
    const dt = Math.min(0.05, Math.max(0, (now - lastFrameTs) / 1000));
    lastFrameTs = now;
    isColouring = false;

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
          updateMultiWordColour(els.multiLineList.children[idx], lyricsData.syncedLines[idx], elapsed);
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

        const sungPx = updateWordColour(inOfftopic ? null : lines[idx], elapsed);

        // Smoothly scroll current synced line if it's wider than the bar
        if (syncedOverflowDist > 4 && sungPx !== null) {
          // With word timing the line follows the singer instead of running at a fixed speed
          syncedLineScrollOffset = Math.min(syncedOverflowDist, Math.max(0, sungPx - els.currentLineClip.clientWidth * 0.45));
          els.currentLineText.style.transform = `translate3d(${-syncedLineScrollOffset}px, 0, 0)`;
        } else if (syncedOverflowDist > 4 && track.isPlaying) {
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

    updateEqualizer(now);
    scheduleTick();
  }

  function handleStateUpdate(state) {
    const prevKey = appState?.track ? `${appState.track.artist}::${appState.track.title}` : '';
    const nextKey = state?.track ? `${state.track.artist}::${state.track.title}` : '';
    const prevLines = appState?.settings?.visibleLines;
    const nextLines = state?.settings?.visibleLines;
    wordEdges = null; // font or size may have changed
    // Word-by-word lyrics arrive a moment later and may cut the lines differently
    const hasWords = (s) => s?.lyricsData?.wordCredit !== undefined;
    if (hasWords(appState) !== hasWords(state)) {
      activeSyncedIndex = -2;
      lastMultiSignature = '';
    }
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

  scheduleTick();
})();
