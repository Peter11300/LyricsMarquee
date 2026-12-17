'use strict';

(() => {
  const els = {
    liveStatus: document.getElementById('liveStatus'),
    linesRow: document.getElementById('linesRow'),
    styleRow: document.getElementById('styleRow'),
    posRow: document.getElementById('posRow'),
    fontRow: document.getElementById('fontRow'),
    dragBtn: document.getElementById('dragBtn'),
    chkAutoLaunch: document.getElementById('chkAutoLaunch'),
    chkSmartHide: document.getElementById('chkSmartHide'),
    chkFullscreenHide: document.getElementById('chkFullscreenHide'),
    chkMvSync: document.getElementById('chkMvSync'),
    engineCard: document.getElementById('engineCard'),
    engineStatusText: document.getElementById('engineStatusText'),
    engineSubText: document.getElementById('engineSubText'),
    engineActionWrap: document.getElementById('engineActionWrap'),
    btnSearch: document.getElementById('btnSearch'),
    btnToggleVis: document.getElementById('btnToggleVis'),
    btnDone: document.getElementById('btnDone')
  };

  let isInstallingEngine = false;

  function markActive(container, val) {
    for (const btn of container.querySelectorAll('.pill-btn[data-val]')) {
      btn.classList.toggle('active', String(btn.dataset.val) === String(val));
    }
  }

  function renderState(state) {
    if (!state || !state.settings) return;
    const s = state.settings;

    if (state.track) {
      const label = state.track.artist
        ? `♪ ${state.track.title} — ${state.track.artist}`
        : `♪ ${state.track.title}`;
      els.liveStatus.textContent = label;
    } else {
      els.liveStatus.textContent = '等待播歌中…';
    }

    markActive(els.linesRow, s.visibleLines || 5);
    markActive(els.styleRow, s.visualStyle || 'frostedPill');
    markActive(els.posRow, s.position || 'bottom');
    markActive(els.fontRow, s.fontSize || 21);

    els.dragBtn.classList.toggle('active', Boolean(state.isUnlockedForDrag));
    els.dragBtn.textContent = state.isUnlockedForDrag ? '🔒 鎖定位置' : '自由拖曳';

    els.chkAutoLaunch.checked = Boolean(state.autoLaunchEnabled);
    els.chkSmartHide.checked = Boolean(s.hideWhenNotFound && s.filterNonMusic);
    els.chkFullscreenHide.checked = Boolean(s.hideWhenFullscreen);
    els.chkMvSync.checked = Boolean(s.autoMvSync);
    els.btnToggleVis.textContent = s.isVisible ? '暫時隱藏歌詞' : '顯示歌詞';
  }

  function renderEngineStatus(status) {
    if (!status) return;
    if (status.platform !== 'win32') {
      els.engineCard.style.display = 'none';
      return;
    }
    els.engineActionWrap.innerHTML = '';

    if (status.ready) {
      els.engineStatusText.textContent = '音訊自動對齊引擎已就緒';
      els.engineSubText.textContent = '冷門 MV 與中段劇情插播皆可自動對齊（無需任何手動設定）';
      const badge = document.createElement('span');
      badge.className = 'badge-ok';
      badge.textContent = '✓ 已啟用';
      els.engineActionWrap.appendChild(badge);
    } else {
      els.engineStatusText.textContent = '尚未安裝進階音訊對齊引擎';
      els.engineSubText.textContent = '一般熱門 MV 已內建 SponsorBlock 自動對齊；按右側一鍵下載即可支援冷門華語 MV';
      const btn = document.createElement('button');
      btn.className = 'btn btn-primary';
      btn.textContent = isInstallingEngine ? '下載安裝中…' : '一鍵自動安裝';
      btn.disabled = isInstallingEngine;
      btn.addEventListener('click', async () => {
        if (isInstallingEngine) return;
        isInstallingEngine = true;
        btn.disabled = true;
        btn.textContent = '準備下載…';
        const res = await window.lyricsAPI.installAudioEngine();
        isInstallingEngine = false;
        if (res && res.ok) {
          refreshEngineStatus();
        } else {
          els.engineStatusText.textContent = '下載未完成，請稍後再試';
          els.engineSubText.textContent = (res && res.message) || '請確認網路連線正常';
          btn.disabled = false;
          btn.textContent = '重新安裝';
        }
      });
      els.engineActionWrap.appendChild(btn);
    }
  }

  async function refreshEngineStatus() {
    const status = await window.lyricsAPI.getEngineStatus();
    renderEngineStatus(status);
  }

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

  els.btnSearch.addEventListener('click', () => {
    window.lyricsAPI.openSearchWindow();
  });

  els.btnToggleVis.addEventListener('click', () => {
    window.lyricsAPI.toggleVisible();
  });

  els.btnDone.addEventListener('click', () => {
    window.lyricsAPI.closeWelcomeWindow();
  });

  window.lyricsAPI.onStateUpdate(renderState);
  window.lyricsAPI.onEngineProgress((info) => {
    if (!info) return;
    if (info.statusText) els.engineStatusText.textContent = info.statusText;
    if (info.subText) els.engineSubText.textContent = info.subText;
  });

  window.lyricsAPI.requestInitialState().then(renderState);
  refreshEngineStatus();
})();
