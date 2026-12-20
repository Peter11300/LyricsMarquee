'use strict';

(() => {
  const els = {
    verTag: document.getElementById('verTag'),
    appTagline: document.getElementById('appTagline'),
    btnCheckUpdate: document.getElementById('btnCheckUpdate'),
    updateBanner: document.getElementById('updateBanner'),
    updateTitle: document.getElementById('updateTitle'),
    updateSub: document.getElementById('updateSub'),
    btnInstallUpdate: document.getElementById('btnInstallUpdate'),
    liveStatus: document.getElementById('liveStatus'),
    guideBanner: document.getElementById('guideBanner'),
    secLanguage: document.getElementById('secLanguage'),
    langRow: document.getElementById('langRow'),
    secLines: document.getElementById('secLines'),
    linesRow: document.getElementById('linesRow'),
    secStyle: document.getElementById('secStyle'),
    styleRow: document.getElementById('styleRow'),
    secPos: document.getElementById('secPos'),
    posRow: document.getElementById('posRow'),
    secFont: document.getElementById('secFont'),
    fontRow: document.getElementById('fontRow'),
    secToggles: document.getElementById('secToggles'),
    moreSettings: document.getElementById('moreSettings'),
    moreSummary: document.getElementById('moreSummary'),
    secEngine: document.getElementById('secEngine'),
    dragBtn: document.getElementById('dragBtn'),
    chkAutoLaunch: document.getElementById('chkAutoLaunch'),
    chkSmartHide: document.getElementById('chkSmartHide'),
    chkFullscreenHide: document.getElementById('chkFullscreenHide'),
    chkMvSync: document.getElementById('chkMvSync'),
    chkWordByWord: document.getElementById('chkWordByWord'),
    engineCard: document.getElementById('engineCard'),
    engineStatusText: document.getElementById('engineStatusText'),
    engineSubText: document.getElementById('engineSubText'),
    engineActionWrap: document.getElementById('engineActionWrap'),
    btnSearch: document.getElementById('btnSearch'),
    btnToggleVis: document.getElementById('btnToggleVis'),
    btnDone: document.getElementById('btnDone'),
    linkStar: document.getElementById('linkStar'),
    linkIssue: document.getElementById('linkIssue')
  };

  let latestState = null;
  let latestEngineStatus = null;
  let engineProgress = null; // 安裝中的最新進度 { key, vars }
  let engineError = '';
  // 首次啟動：只顯示必要內容，其餘設定收合（之後從工作列圖示開啟時則預設展開）
  const isFirstRun = new URLSearchParams(window.location.search).has('first');
  els.moreSettings.open = !isFirstRun;
  let isUpdatingApp = false;

  function tr(key, vars = null) {
    let str = (latestState && latestState.i18n && latestState.i18n[key]) || key;
    if (vars) {
      for (const [k, v] of Object.entries(vars)) {
        str = str.replace(new RegExp(`\\{${k}\\}`, 'g'), String(v));
      }
    }
    return str;
  }

  function markActive(container, val) {
    for (const btn of container.querySelectorAll('.pill-btn[data-val]')) {
      btn.classList.toggle('active', String(btn.dataset.val) === String(val));
    }
  }

  function applyTranslations(state) {
    if (!state || !state.i18n) return;
    document.title = tr('controlCenterTitle');
    els.appTagline.textContent = tr('appTagline');
    els.guideBanner.innerHTML = state.platform === 'darwin' ? tr('guideMac') : tr('guideWin');
    document.getElementById('shortcutWarning').textContent = state.shortcutTaken
      ? tr('shortcutTaken', { shortcut: state.shortcutTaken })
      : '';
    els.secLanguage.textContent = tr('secLanguage');
    els.secLines.textContent = tr('secLines');
    els.secStyle.textContent = tr('secStyle');
    els.secPos.textContent = tr('secPos');
    els.secFont.textContent = tr('secFont');
    els.secToggles.textContent = tr('secToggles');
    els.secEngine.textContent = tr('secEngine');

    for (const btn of document.querySelectorAll('[data-i18n]')) {
      btn.textContent = tr(btn.dataset.i18n);
    }
    const autoBtn = els.langRow.querySelector('[data-val="auto"]');
    if (autoBtn) autoBtn.textContent = tr('langAuto');

    els.moreSummary.textContent = tr('moreSettings');
    els.btnSearch.textContent = tr('btnManualSearch');
    els.btnDone.textContent = tr(isFirstRun ? 'btnStart' : 'btnMinimizeTray');
    if (els.linkStar) els.linkStar.textContent = tr('linkStarGitHub');
    if (els.linkIssue) els.linkIssue.textContent = tr('linkReportIssue');
    if (!els.btnCheckUpdate.disabled) {
      els.btnCheckUpdate.textContent = tr('btnCheckUpdate');
    }
  }

  function renderUpdateBanner(info) {
    if (!info || !info.ok || !info.hasUpdate) {
      els.updateBanner.classList.remove('visible');
      return;
    }
    els.updateBanner.classList.add('visible');
    if (!isUpdatingApp) {
      els.updateTitle.textContent = tr('updateBannerTitle', { version: info.latestVersion });
      els.updateSub.textContent = tr('updateBannerSub');
      els.btnInstallUpdate.disabled = false;
      const canAuto = Boolean(info.installerAsset?.isWindowsExe || info.installerAsset?.isMacDmg);
      els.btnInstallUpdate.textContent = canAuto ? tr('btnUpdateNow') : tr('btnDownloadRelease');
    }
  }

  function renderState(state) {
    if (!state || !state.settings) return;
    latestState = state;
    const s = state.settings;

    applyTranslations(state);

    if (state.appVersion) {
      els.verTag.textContent = `v${state.appVersion}`;
    }
    renderUpdateBanner(state.updateInfo);

    if (state.track) {
      const label = state.track.artist
        ? `♪ ${state.track.title} — ${state.track.artist}`
        : `♪ ${state.track.title}`;
      els.liveStatus.textContent = label;
    } else {
      els.liveStatus.textContent = tr('waitingShort');
    }

    markActive(els.langRow, s.language || 'auto');
    markActive(els.linesRow, s.visibleLines || 5);
    markActive(els.styleRow, s.visualStyle || 'frostedPill');
    markActive(els.posRow, s.position || 'bottom');
    markActive(els.fontRow, s.fontSize || 21);

    window.renderAppearanceSection(s, tr);

    els.dragBtn.classList.toggle('active', Boolean(state.isUnlockedForDrag));
    els.dragBtn.textContent = state.isUnlockedForDrag ? tr('pillLockDrag') : tr('pillDrag');

    els.chkAutoLaunch.checked = Boolean(state.autoLaunchEnabled);
    els.chkSmartHide.checked = Boolean(s.hideWhenNotFound && s.filterNonMusic);
    els.chkFullscreenHide.checked = Boolean(s.hideWhenFullscreen);
    els.chkMvSync.checked = Boolean(s.autoMvSync);
    els.chkWordByWord.checked = Boolean(s.wordByWord);
    els.btnToggleVis.textContent = s.isVisible ? tr('btnHideLyrics') : tr('btnShowLyrics');

    if (latestEngineStatus) {
      renderEngineStatus(latestEngineStatus);
    }
  }

  function renderEngineStatus(status) {
    if (!status) return;
    latestEngineStatus = status;
    els.engineActionWrap.innerHTML = '';

    if (status.ready) {
      els.engineStatusText.textContent = tr('engineReadyTitle');
      els.engineSubText.textContent = tr('engineReadyDesc');
      const badge = document.createElement('span');
      badge.className = 'badge-ok';
      badge.textContent = tr('engineReadyBadge');
      els.engineActionWrap.appendChild(badge);
      return;
    }

    if (status.installing) {
      els.engineStatusText.textContent = engineProgress
        ? tr(engineProgress.key, engineProgress.vars)
        : tr('engineInstallingTitle');
      els.engineSubText.textContent = tr('engineInstallingSub');
      return;
    }

    els.engineStatusText.textContent = tr('engineMissingTitle');
    const btn = document.createElement('button');
    btn.className = 'btn btn-primary';

    if (status.platform === 'darwin') {
      els.engineSubText.textContent = tr('engineMissingDescMac');
      btn.textContent = tr('btnCopyBrew');
      btn.addEventListener('click', async () => {
        try {
          await navigator.clipboard.writeText('brew install yt-dlp ffmpeg media-control');
          btn.textContent = tr('btnCopied');
          setTimeout(() => { btn.textContent = tr('btnCopyBrew'); }, 2500);
        } catch (_) {}
      });
    } else {
      els.engineSubText.textContent = engineError || tr('engineMissingDescWin');
      btn.textContent = engineError ? tr('btnReinstallEngine') : tr('btnInstallEngine');
      btn.addEventListener('click', () => {
        engineError = '';
        engineProgress = null;
        renderEngineStatus({ ...status, installing: true });
        // 結果由 engine:progress 的 done 事件統一處理（自動安裝與手動安裝走同一條路）
        window.lyricsAPI.installAudioEngine();
      });
    }
    els.engineActionWrap.appendChild(btn);
  }

  async function refreshEngineStatus() {
    const status = await window.lyricsAPI.getEngineStatus();
    renderEngineStatus(status);
  }

  els.langRow.addEventListener('click', (e) => {
    const btn = e.target.closest('.pill-btn[data-val]');
    if (!btn) return;
    window.lyricsAPI.updateSetting('language', btn.dataset.val, false);
  });

  els.linesRow.addEventListener('click', (e) => {
    const btn = e.target.closest('.pill-btn[data-val]');
    if (!btn) return;
    const raw = btn.dataset.val;
    const val = raw === 'fullscreen' ? 'fullscreen' : Number(raw);
    window.lyricsAPI.updateSetting('visibleLines', val, true);
  });

  els.styleRow.addEventListener('click', (e) => {
    const btn = e.target.closest('.pill-btn[data-val]');
    if (!btn) return;
    window.lyricsAPI.updateSetting('visualStyle', btn.dataset.val, true);
  });

  els.posRow.addEventListener('click', (e) => {
    const btn = e.target.closest('.pill-btn[data-val]');
    if (!btn) return;
    window.lyricsAPI.updateSetting('position', btn.dataset.val, true);
  });

  els.fontRow.addEventListener('click', (e) => {
    const btn = e.target.closest('.pill-btn[data-val]');
    if (!btn) return;
    window.lyricsAPI.updateSetting('fontSize', Number(btn.dataset.val), true);
  });

  els.dragBtn.addEventListener('click', () => {
    window.lyricsAPI.toggleUnlockDrag();
  });

  els.chkAutoLaunch.addEventListener('change', () => {
    window.lyricsAPI.setAutoLaunch(els.chkAutoLaunch.checked);
  });

  els.chkSmartHide.addEventListener('change', async () => {
    const enabled = els.chkSmartHide.checked;
    await window.lyricsAPI.updateSetting('hideWhenNotFound', enabled, false);
    await window.lyricsAPI.updateSetting('filterNonMusic', enabled, false);
  });

  els.chkFullscreenHide.addEventListener('change', () => {
    window.lyricsAPI.updateSetting('hideWhenFullscreen', els.chkFullscreenHide.checked, false);
  });

  els.chkMvSync.addEventListener('change', () => {
    window.lyricsAPI.updateSetting('autoMvSync', els.chkMvSync.checked, false);
  });

  els.chkWordByWord.addEventListener('change', () => {
    window.lyricsAPI.updateSetting('wordByWord', els.chkWordByWord.checked, false);
  });

  els.btnSearch.addEventListener('click', () => {
    window.lyricsAPI.openSearchWindow();
  });

  els.btnToggleVis.addEventListener('click', () => {
    window.lyricsAPI.toggleVisible();
  });

  els.btnDone.addEventListener('click', () => {
    window.lyricsAPI.closeWelcomeWindow();
  });

  if (els.linkStar) {
    els.linkStar.addEventListener('click', () => {
      window.lyricsAPI.openExternalUrl('https://github.com/Peter11300/LyricsMarquee');
    });
  }

  if (els.linkIssue) {
    els.linkIssue.addEventListener('click', () => {
      window.lyricsAPI.openExternalUrl('https://github.com/Peter11300/LyricsMarquee/issues/new/choose');
    });
  }

  els.btnCheckUpdate.addEventListener('click', async () => {
    els.btnCheckUpdate.disabled = true;
    els.btnCheckUpdate.textContent = tr('btnChecking');
    const info = await window.lyricsAPI.checkForUpdates();
    els.btnCheckUpdate.disabled = false;
    if (info && info.ok && info.hasUpdate) {
      els.btnCheckUpdate.textContent = tr('btnHasUpdate', { version: info.latestVersion });
      renderUpdateBanner(info);
    } else if (info && info.ok) {
      els.btnCheckUpdate.textContent = tr('btnUpToDate');
      setTimeout(() => { els.btnCheckUpdate.textContent = tr('btnCheckUpdate'); }, 3000);
    } else {
      els.btnCheckUpdate.textContent = tr('btnCheckFailed');
      setTimeout(() => { els.btnCheckUpdate.textContent = tr('btnCheckUpdate'); }, 3000);
    }
  });

  els.btnInstallUpdate.addEventListener('click', async () => {
    if (isUpdatingApp) return;
    isUpdatingApp = true;
    els.btnInstallUpdate.disabled = true;
    els.btnInstallUpdate.textContent = tr('btnDownloadingPct', { pct: 0 });
    const res = await window.lyricsAPI.installUpdate();
    if (!res || !res.ok) {
      isUpdatingApp = false;
      els.btnInstallUpdate.disabled = false;
      els.btnInstallUpdate.textContent = tr('btnRetryUpdate');
      if (res && res.message) {
        els.updateSub.textContent = res.message;
      }
    } else if (res.openedBrowser || res.openedDmg) {
      isUpdatingApp = false;
      els.btnInstallUpdate.disabled = false;
      els.btnInstallUpdate.textContent = tr('btnUpdateNow');
    }
  });

  window.lyricsAPI.onUpdateProgress((info) => {
    if (!info) return;
    if (info.text) els.updateSub.textContent = info.text;
    if (typeof info.pct === 'number' && info.state === 'downloading') {
      els.btnInstallUpdate.textContent = tr('btnDownloadingPct', { pct: info.pct });
    } else if (info.state === 'installing') {
      els.btnInstallUpdate.textContent = tr('btnInstalling');
    }
  });

  window.lyricsAPI.onStateUpdate(renderState);
  window.lyricsAPI.onEngineProgress((info) => {
    if (!info) return;
    if (info.done) {
      engineProgress = null;
      engineError = info.ok ? '' : (info.message || tr('dlgNetworkErrDetail'));
      // 先用已知結果立刻更新畫面，再向主程序確認實際狀態（確認要跑幾個指令，會慢幾秒）
      renderEngineStatus({ ...(latestEngineStatus || {}), ready: Boolean(info.ok), installing: false });
      refreshEngineStatus();
      return;
    }
    if (info.key) {
      engineProgress = { key: info.key, vars: info.vars || null };
      renderEngineStatus({ ...(latestEngineStatus || {}), ready: false, installing: true });
    }
  });

  // 視窗高度跟著內容走：收合時小小一塊，展開「更多設定」才變高
  new ResizeObserver(() => {
    window.lyricsAPI.fitWelcomeHeight(Math.ceil(document.body.getBoundingClientRect().height));
  }).observe(document.body);

  window.lyricsAPI.requestInitialState().then((initial) => {
    if (initial) renderState(initial);
    refreshEngineStatus();
  });
})();
