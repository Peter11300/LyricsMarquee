'use strict';

const {
  app,
  BrowserWindow,
  Tray,
  Menu,
  nativeImage,
  screen,
  ipcMain,
  globalShortcut,
  shell
} = require('electron');
const path = require('path');
const fs = require('fs');

const { MediaMonitor } = require('./mediaMonitor');
const { LyricsService } = require('./lyricsService');
const { MvSyncService } = require('./mvSyncService');
const { parseTrackMetadata, isLikelyNonMusic } = require('./trackParser');
const { createTrayIconPng } = require('./trayIcon');

// Ensure single instance
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
}

const DEFAULT_SETTINGS = {
  isVisible: true,
  displayMode: 'synced',          // 'synced' | 'continuousTicker'
  visualStyle: 'frostedPill',     // 'frostedPill' | 'fullWidthBar' | 'transparentText'
  position: 'bottom',             // 'bottom' | 'center' | 'top' | 'custom'
  visibleLines: 5,                // 1 | 2 | 3 | 5 | 7 | 11 | 'fullscreen'
  fontSize: 21,
  opacity: 0.84,
  marqueeSpeed: 'medium',         // 'slow' | 'medium' | 'fast'
  convertTraditional: true,
  showTrackBadge: true,
  showNextLine: true,
  hideWhenPaused: false,
  hideWhenNotFound: true,
  hideWhenFullscreen: true,
  filterNonMusic: true,
  autoMvSync: true,
  hasSeenWelcome: false,
  ignoredSources: [],
  lyricOffsetSec: 0,
  customBounds: null              // { x, y }
};

const KNOWN_SOURCES = ['Spotify', 'Edge', 'Chrome', 'Firefox', 'VLC', 'Apple Music', 'Safari', 'Arc', 'Brave'];

class LyricsMarqueeApp {
  constructor() {
    this.settingsPath = path.join(app.getPath('userData'), 'settings.json');
    this.trackOffsetsPath = path.join(app.getPath('userData'), 'track-offsets.json');
    this.settings = this._loadSettings();
    this.trackOffsets = this._loadTrackOffsets();
    this.isUnlockedForDrag = false;

    this.overlayWindow = null;
    this.searchWindow = null;
    this.welcomeWindow = null;
    this.tray = null;

    this.monitor = new MediaMonitor({
      pollIntervalMs: 1000,
      scriptsDir: __dirname
    });
    this.lyricsService = new LyricsService({
      cacheDir: path.join(app.getPath('userData'), 'lyrics-cache')
    });
    this.mvSyncService = new MvSyncService({
      cacheDir: path.join(app.getPath('userData'), 'mv-sync-cache'),
      binDir: path.join(app.getPath('userData'), 'bin')
    });

    this.currentTrack = null;
    this.manualTrack = null;
    this.currentTrackKey = '';
    this.lyricsStatus = 'idle'; // 'idle' | 'searching' | 'synced' | 'plain' | 'instrumental' | 'notFound'
    this.lyricsData = null;
    this.activeFetchController = null;
    this.mvSyncStatus = 'none'; // 'none' | 'analyzing' | 'active'
    this.mvSyncMap = null;
    this.activeMvSyncController = null;
    this.pauseHideTimer = null;
    this.isFullscreen = false;
    this.skippedReason = null; // null | 'ignoredSource' | 'nonMusic' | 'hidden'
  }

  _loadTrackOffsets() {
    try {
      if (fs.existsSync(this.trackOffsetsPath)) {
        const parsed = JSON.parse(fs.readFileSync(this.trackOffsetsPath, 'utf8'));
        if (parsed && typeof parsed === 'object') return parsed;
      }
    } catch (_) {}
    return {};
  }

  _saveTrackOffsets() {
    try {
      fs.mkdirSync(path.dirname(this.trackOffsetsPath), { recursive: true });
      const entries = Object.entries(this.trackOffsets);
      const trimmed = entries.length > 500 ? Object.fromEntries(entries.slice(-500)) : this.trackOffsets;
      this.trackOffsets = trimmed;
      fs.writeFileSync(this.trackOffsetsPath, JSON.stringify(trimmed, null, 2), 'utf8');
    } catch (_) {}
  }

  _trackOffsetKey(track) {
    if (!track) return '';
    return `${(track.rawTitle || track.title || '').toLowerCase()}::${Math.round((track.duration || 0) / 5)}`;
  }

  _getCurrentTrackManualOffset() {
    const track = this._getEffectiveTrack();
    if (!track) return Number(this.settings.lyricOffsetSec || 0);
    const key = this._trackOffsetKey(track);
    if (key && Object.prototype.hasOwnProperty.call(this.trackOffsets, key)) {
      return Number(this.trackOffsets[key] || 0);
    }
    return 0;
  }

  _loadSettings() {
    try {
      if (fs.existsSync(this.settingsPath)) {
        const parsed = JSON.parse(fs.readFileSync(this.settingsPath, 'utf8'));
        return { ...DEFAULT_SETTINGS, ...parsed };
      }
    } catch (_) {}
    return { ...DEFAULT_SETTINGS };
  }

  _saveSettings() {
    try {
      fs.mkdirSync(path.dirname(this.settingsPath), { recursive: true });
      fs.writeFileSync(this.settingsPath, JSON.stringify(this.settings, null, 2), 'utf8');
    } catch (_) {}
  }

  init() {
    // Hide macOS dock icon so it stays a clean menu bar utility
    if (process.platform === 'darwin' && app.dock) {
      app.dock.hide();
    }

    this._createOverlayWindow();
    this._createTray();
    this._registerIpc();
    this._registerShortcuts();

    screen.on('display-metrics-changed', () => this._applyWindowLayout());
    screen.on('display-added', () => this._applyWindowLayout());
    screen.on('display-removed', () => this._applyWindowLayout());

    this.monitor.on('track', (track) => this._handleDetectedTrack(track));
    this.monitor.on('fullscreen', (isFs) => {
      this.isFullscreen = Boolean(isFs);
      this._updateVisibility();
    });
    this.monitor.start();

    this._broadcastState();

    // First-time user onboarding: open the friendly Quick Control Center automatically once!
    if (!this.settings.hasSeenWelcome) {
      this.settings.hasSeenWelcome = true;
      this._saveSettings();
      this._openWelcomeWindow();
    }
  }

  _getAutoLaunchEnabled() {
    try {
      if (process.platform === 'win32' || process.platform === 'darwin') {
        return Boolean(app.getLoginItemSettings().openAtLogin);
      }
    } catch (_) {}
    return false;
  }

  _setAutoLaunchEnabled(enabled) {
    try {
      if (process.platform === 'win32' || process.platform === 'darwin') {
        app.setLoginItemSettings({ openAtLogin: Boolean(enabled) });
      }
    } catch (_) {}
    this._rebuildTrayMenu();
    this._broadcastState();
  }

  _computeWindowBounds() {
    const primary = screen.getPrimaryDisplay();
    const area = primary.workArea;
    const isFullWidth = this.settings.visualStyle === 'fullWidthBar';
    const visibleLines = this.settings.visibleLines;
    const isFullscreenLyrics = visibleLines === 'fullscreen';

    if (isFullscreenLyrics) {
      return {
        x: area.x,
        y: area.y,
        width: area.width,
        height: area.height
      };
    }

    const lineCount = Math.max(1, Number(visibleLines) || 2);
    const fontSize = Number(this.settings.fontSize) || 21;

    let height;
    if (lineCount === 1) {
      height = fontSize >= 32 ? 84 : fontSize >= 26 ? 74 : 62;
    } else if (lineCount === 2) {
      height = fontSize >= 32 ? 116 : fontSize >= 26 ? 98 : 82;
    } else {
      // Multi-line vertical lyrics view (3, 5, 7, 11 lines)
      const lineStep = Math.round(fontSize * 1.72);
      const headerHeight = this.settings.showTrackBadge ? 38 : 12;
      const verticalPad = 36;
      height = Math.min(area.height - 24, headerHeight + verticalPad + lineCount * lineStep);
    }

    const width = isFullWidth
      ? area.width
      : lineCount >= 3
        ? Math.min(Math.round(area.width * 0.76), 1080)
        : Math.min(Math.round(area.width * 0.72), 980);

    let x = Math.round(area.x + (area.width - width) / 2);
    let y;

    if (this.settings.position === 'top') {
      y = area.y + (isFullWidth ? 0 : 12);
    } else if (this.settings.position === 'center') {
      y = area.y + Math.round((area.height - height) / 2);
    } else if (this.settings.position === 'custom' && this.settings.customBounds) {
      x = Math.round(this.settings.customBounds.x);
      y = Math.round(this.settings.customBounds.y);
      // Keep window within virtual desktop bounds
      const targetDisplay = screen.getDisplayNearestPoint({ x, y }) || primary;
      const dArea = targetDisplay.workArea;
      x = Math.max(dArea.x - width + 120, Math.min(x, dArea.x + dArea.width - 120));
      y = Math.max(dArea.y, Math.min(y, dArea.y + dArea.height - height));
    } else {
      // Bottom
      y = area.y + area.height - height - (isFullWidth ? 0 : 14);
    }

    return { x, y, width, height };
  }

  _createOverlayWindow() {
    const bounds = this._computeWindowBounds();

    this.overlayWindow = new BrowserWindow({
      x: bounds.x,
      y: bounds.y,
      width: bounds.width,
      height: bounds.height,
      transparent: true,
      frame: false,
      resizable: false,
      movable: true,
      minimizable: false,
      maximizable: false,
      fullscreenable: false,
      hasShadow: false,
      skipTaskbar: true,
      alwaysOnTop: true,
      focusable: false,
      ...(process.platform === 'win32' ? { type: 'toolbar' } : {}),
      show: this.settings.isVisible && !this.settings.hideWhenPaused && !this.settings.hideWhenNotFound,
      backgroundColor: '#00000000',
      webPreferences: {
        preload: path.join(__dirname, '..', 'preload', 'preload.js'),
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: false
      }
    });

    this._applyOverlayBehavior(true);

    this.overlayWindow.loadFile(path.join(__dirname, '..', 'renderer', 'index.html'));

    this.overlayWindow.on('moved', () => {
      if (!this.isUnlockedForDrag || !this.overlayWindow) return;
      const [x, y] = this.overlayWindow.getPosition();
      this.settings.position = 'custom';
      this.settings.customBounds = { x, y };
      this._saveSettings();
      this._rebuildTrayMenu();
    });

    this.overlayWindow.webContents.on('did-finish-load', () => {
      this._broadcastState();
    });

    // Auto-recover if Chromium renderer/GPU process ever hiccups on Windows transparent window
    this.overlayWindow.webContents.on('render-process-gone', (_event, details) => {
      logFatalError('render-process-gone', JSON.stringify(details));
      if (this.overlayWindow && !this.overlayWindow.isDestroyed()) {
        this.overlayWindow.loadFile(path.join(__dirname, '..', 'renderer', 'index.html'));
      }
    });
  }

  _applyOverlayBehavior(force = false) {
    if (!this.overlayWindow || this.overlayWindow.isDestroyed()) return;

    if (process.platform === 'darwin') {
      if (force || !this.overlayWindow.isAlwaysOnTop()) {
        this.overlayWindow.setAlwaysOnTop(true, 'floating', 1);
      }
      this.overlayWindow.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
    } else if (force || !this.overlayWindow.isAlwaysOnTop()) {
      this.overlayWindow.setAlwaysOnTop(true, 'screen-saver');
    }

    if (this.isUnlockedForDrag) {
      this.overlayWindow.setIgnoreMouseEvents(false);
      if (!this.overlayWindow.isFocusable()) {
        this.overlayWindow.setFocusable(true);
      }
    } else {
      // On Windows, avoid { forward: true } (installs WH_MOUSE_LL hook) when locked,
      // and avoid redundant setFocusable(false) calls which trigger Win32 SWP_FRAMECHANGED / IME disruption.
      if (process.platform === 'win32') {
        this.overlayWindow.setIgnoreMouseEvents(true);
      } else {
        this.overlayWindow.setIgnoreMouseEvents(true, { forward: true });
      }
      if (this.overlayWindow.isFocusable()) {
        this.overlayWindow.setFocusable(false);
      }
    }
  }

  _applyWindowLayout() {
    if (!this.overlayWindow || this.overlayWindow.isDestroyed()) return;
    const bounds = this._computeWindowBounds();
    this.overlayWindow.setBounds(bounds, false);
    this._applyOverlayBehavior(true);
  }

  _normalizeSourceKey(source) {
    if (!source) return '';
    return String(source).replace(/\s*\([^)]*\)\s*$/, '').trim();
  }

  _isSourceIgnored(source) {
    const ignored = Array.isArray(this.settings.ignoredSources) ? this.settings.ignoredSources : [];
    if (ignored.length === 0 || !source) return false;
    const base = this._normalizeSourceKey(source);
    return ignored.includes(source) || ignored.includes(base);
  }

  _toggleIgnoredSource(sourceName) {
    const current = Array.isArray(this.settings.ignoredSources) ? [...this.settings.ignoredSources] : [];
    const idx = current.indexOf(sourceName);
    if (idx >= 0) {
      current.splice(idx, 1);
    } else {
      current.push(sourceName);
    }
    this.settings.ignoredSources = current;
    this._saveSettings();
    this.currentTrackKey = '';
    this.skippedReason = null;
    if (this.currentTrack && !this.manualTrack) {
      this._handleDetectedTrack(this.currentTrack);
    } else {
      this._updateVisibility();
      this._rebuildTrayMenu();
      this._broadcastState();
    }
  }

  _updateVisibility() {
    if (!this.overlayWindow || this.overlayWindow.isDestroyed()) return;
    const activeTrack = this._getEffectiveTrack();
    const isActivelyPlaying = Boolean(activeTrack && activeTrack.isPlaying);

    // Always show when user explicitly unlocked drag positioning
    if (this.isUnlockedForDrag && this.settings.isVisible) {
      this._clearPauseHideTimer();
      if (!this.overlayWindow.isVisible()) {
        this.overlayWindow.showInactive();
        this._applyOverlayBehavior(true);
      }
      return;
    }

    if (!this.settings.isVisible) {
      this._clearPauseHideTimer();
      if (this.overlayWindow.isVisible()) {
        this.overlayWindow.hide();
      }
      return;
    }

    // Hide cleanly when foreground app is fullscreen (movies, YouTube fullscreen, games)
    if (this.settings.hideWhenFullscreen && this.isFullscreen) {
      this._clearPauseHideTimer();
      if (this.overlayWindow.isVisible()) {
        this.overlayWindow.hide();
      }
      return;
    }

    // Hide cleanly when current source is ignored or detected as a non-music video
    if (!this.manualTrack && (this.skippedReason === 'ignoredSource' || this.skippedReason === 'nonMusic')) {
      this._clearPauseHideTimer();
      if (this.overlayWindow.isVisible()) {
        this.overlayWindow.hide();
      }
      return;
    }

    if (this.settings.hideWhenPaused && !isActivelyPlaying) {
      // Short 1.2s grace period avoids brief flicker between consecutive tracks,
      // then hides cleanly whenever music is paused or stopped.
      if (!this.pauseHideTimer && this.overlayWindow.isVisible()) {
        this.pauseHideTimer = setTimeout(() => {
          this.pauseHideTimer = null;
          if (this.overlayWindow && !this.overlayWindow.isDestroyed()) {
            const latest = this._getEffectiveTrack();
            const playingNow = Boolean(latest && latest.isPlaying);
            if (this.settings.hideWhenPaused && !playingNow && !this.isUnlockedForDrag) {
              this.overlayWindow.hide();
            }
          }
        }, 1200);
      } else if (!activeTrack && this.overlayWindow.isVisible() && !this.pauseHideTimer) {
        this.overlayWindow.hide();
      }
      return;
    }

    // Hide when no lyrics exist (prevents blocking video subtitles on YouTube / browsers)
    if (this.settings.hideWhenNotFound && !this.manualTrack) {
      if (this.lyricsStatus === 'notFound' || this.lyricsStatus === 'idle') {
        this._clearPauseHideTimer();
        if (this.overlayWindow.isVisible()) {
          this.overlayWindow.hide();
        }
        return;
      }
      if (this.lyricsStatus === 'searching' && !this.overlayWindow.isVisible()) {
        // Stay hidden while searching so watching a new video never flashes the overlay
        return;
      }
    }

    // Playing (or hideWhenPaused disabled) -> show immediately without re-calling Win32 styles every poll tick!
    this._clearPauseHideTimer();
    if (!this.overlayWindow.isVisible()) {
      this.overlayWindow.showInactive();
      this._applyOverlayBehavior(true);
    }
  }

  _clearPauseHideTimer() {
    if (this.pauseHideTimer) {
      clearTimeout(this.pauseHideTimer);
      this.pauseHideTimer = null;
    }
  }

  _createTray() {
    const pngBuf = createTrayIconPng(process.platform === 'darwin');
    const icon = nativeImage.createFromBuffer(pngBuf).resize({ width: 18, height: 18 });
    if (process.platform === 'darwin') {
      icon.setTemplateImage(true);
    }

    this.tray = new Tray(icon);
    this.tray.setToolTip('LyricsMarquee 歌詞跑馬燈');
    this._rebuildTrayMenu();

    // On Windows, left-clicking the tray opens the menu smoothly
    if (process.platform === 'win32') {
      this.tray.on('click', () => {
        this.tray.popUpContextMenu();
      });
    }
  }

  _getEffectiveTrack() {
    return this.manualTrack || this.currentTrack;
  }

  _statusLabel() {
    const track = this._getEffectiveTrack();
    if (!track) return '目前未偵測到音樂播放';
    const titleStr = track.artist ? `${track.title} — ${track.artist}` : track.title;
    const truncated = titleStr.length > 34 ? `${titleStr.slice(0, 33)}…` : titleStr;
    return `♪ ${truncated}`;
  }

  _lyricsBadgeLabel() {
    const track = this._getEffectiveTrack();
    const sourceText = track ? `來源：${track.source}` : '支援 Spotify / 瀏覽器 / 系統播放';
    if (!this.manualTrack) {
      if (this.skippedReason === 'ignoredSource') return `${sourceText} ｜ 已忽略此來源`;
      if (this.skippedReason === 'nonMusic') return `${sourceText} ｜ 已略過非音樂影片`;
      if (this.skippedReason === 'hidden') return `${sourceText} ｜ 隱藏中（暫停抓詞）`;
    }
    let syncSuffix = '';
    if (this.lyricsStatus === 'synced') {
      if (this.mvSyncStatus === 'analyzing') {
        syncSuffix = '（MV 自動對時中…）';
      } else if (this.mvSyncStatus === 'active' && this.mvSyncMap) {
        if (this.mvSyncMap.method === 'sponsorblock') syncSuffix = '（MV 對時：劇情段扣除）';
        else if (this.mvSyncMap.method === 'youtube-cc') syncSuffix = '（MV 對時：CC 字幕）';
        else if (this.mvSyncMap.method === 'audio-spectral') {
          const mid = this.mvSyncMap.hasMidCut ? '・含中段劇情' : '';
          syncSuffix = `（MV 對時：音訊對齊${mid}）`;
        }
      }
    }
    switch (this.lyricsStatus) {
      case 'searching': return `${sourceText} ｜ 搜尋歌詞中…`;
      case 'synced': return `${sourceText} ｜ 已載入同步歌詞${syncSuffix}`;
      case 'plain': return `${sourceText} ｜ 已載入純文字歌詞`;
      case 'instrumental': return `${sourceText} ｜ 純音樂曲目`;
      case 'notFound': return `${sourceText} ｜ 找不到對應歌詞`;
      default: return sourceText;
    }
  }

  _rebuildTrayMenu() {
    if (!this.tray) return;
    const s = this.settings;
    const shortcutHint = process.platform === 'darwin' ? '⌘⇧L' : 'Ctrl+Shift+L';
    const currentOffset = this._getCurrentTrackManualOffset();
    const offsetStr = currentOffset === 0
      ? '0.0s'
      : `${currentOffset > 0 ? '+' : ''}${currentOffset.toFixed(1)}s`;

    const template = [
      { label: this._statusLabel(), enabled: false },
      { label: this._lyricsBadgeLabel(), enabled: false },
      { type: 'separator' },
      {
        label: '⚙️ 開啟快速設定中心…',
        click: () => this._openWelcomeWindow()
      },
      {
        label: s.isVisible ? `隱藏歌詞跑馬燈 (${shortcutHint})` : `顯示歌詞跑馬燈 (${shortcutHint})`,
        click: () => this._toggleVisible()
      },
      {
        label: this.isUnlockedForDrag ? '🔒 鎖定位置（恢復滑鼠穿透）' : '✋ 解鎖拖曳位置（自由移動）',
        click: () => this._toggleUnlockDrag()
      },
      { type: 'separator' },
      {
        label: `歌詞顯示行數 (${s.visibleLines === 'fullscreen' ? '全螢幕' : `${s.visibleLines || 5} 行`})`,
        submenu: [
          { label: '單行精簡 (1 行)', type: 'radio', checked: s.visibleLines === 1, click: () => this._updateSetting('visibleLines', 1, true) },
          { label: '雙行經典 (2 行，目前＋下一句)', type: 'radio', checked: s.visibleLines === 2, click: () => this._updateSetting('visibleLines', 2, true) },
          { label: '三行預覽 (3 行)', type: 'radio', checked: s.visibleLines === 3, click: () => this._updateSetting('visibleLines', 3, true) },
          { label: '多行歌詞 (5 行)', type: 'radio', checked: s.visibleLines === 5 || !s.visibleLines, click: () => this._updateSetting('visibleLines', 5, true) },
          { label: '長篇歌詞 (7 行)', type: 'radio', checked: s.visibleLines === 7, click: () => this._updateSetting('visibleLines', 7, true) },
          { label: '沉浸多行 (11 行)', type: 'radio', checked: s.visibleLines === 11, click: () => this._updateSetting('visibleLines', 11, true) },
          { type: 'separator' },
          { label: '全螢幕歌詞（滿版捲動）', type: 'radio', checked: s.visibleLines === 'fullscreen', click: () => this._updateSetting('visibleLines', 'fullscreen', true) }
        ]
      },
      {
        label: '顯示模式',
        submenu: [
          {
            label: '同步歌詞（超長自動捲動）',
            type: 'radio',
            checked: s.displayMode === 'synced',
            click: () => this._updateSetting('displayMode', 'synced')
          },
          {
            label: '連續橫向跑馬燈（經典滾動）',
            type: 'radio',
            checked: s.displayMode === 'continuousTicker',
            click: () => this._updateSetting('displayMode', 'continuousTicker')
          }
        ]
      },
      {
        label: '外觀風格',
        submenu: [
          {
            label: '毛玻璃膠囊',
            type: 'radio',
            checked: s.visualStyle === 'frostedPill',
            click: () => this._updateSetting('visualStyle', 'frostedPill', true)
          },
          {
            label: '全寬跑馬燈條',
            type: 'radio',
            checked: s.visualStyle === 'fullWidthBar',
            click: () => this._updateSetting('visualStyle', 'fullWidthBar', true)
          },
          {
            label: '純透明浮動文字',
            type: 'radio',
            checked: s.visualStyle === 'transparentText',
            click: () => this._updateSetting('visualStyle', 'transparentText', true)
          }
        ]
      },
      {
        label: '顯示位置',
        submenu: [
          {
            label: '螢幕底部',
            type: 'radio',
            checked: s.position === 'bottom',
            click: () => this._updateSetting('position', 'bottom', true)
          },
          {
            label: '螢幕中央',
            type: 'radio',
            checked: s.position === 'center',
            click: () => this._updateSetting('position', 'center', true)
          },
          {
            label: '螢幕頂部',
            type: 'radio',
            checked: s.position === 'top',
            click: () => this._updateSetting('position', 'top', true)
          },
          {
            label: '自訂拖曳位置',
            type: 'radio',
            enabled: Boolean(s.customBounds),
            checked: s.position === 'custom',
            click: () => this._updateSetting('position', 'custom', true)
          }
        ]
      },
      {
        label: '字體大小',
        submenu: [
          { label: '小 (17px)', type: 'radio', checked: s.fontSize === 17, click: () => this._updateSetting('fontSize', 17, true) },
          { label: '中 (21px)', type: 'radio', checked: s.fontSize === 21, click: () => this._updateSetting('fontSize', 21, true) },
          { label: '大 (26px)', type: 'radio', checked: s.fontSize === 26, click: () => this._updateSetting('fontSize', 26, true) },
          { label: '特大 (32px)', type: 'radio', checked: s.fontSize === 32, click: () => this._updateSetting('fontSize', 32, true) },
          { label: '超大 (40px，適合全螢幕)', type: 'radio', checked: s.fontSize === 40, click: () => this._updateSetting('fontSize', 40, true) }
        ]
      },
      {
        label: '背景透明度',
        submenu: [
          { label: '輕透 (55%)', type: 'radio', checked: s.opacity === 0.55, click: () => this._updateSetting('opacity', 0.55) },
          { label: '適中 (84%)', type: 'radio', checked: s.opacity === 0.84, click: () => this._updateSetting('opacity', 0.84) },
          { label: '清晰 (95%)', type: 'radio', checked: s.opacity === 0.95, click: () => this._updateSetting('opacity', 0.95) }
        ]
      },
      {
        label: '跑馬燈速度',
        submenu: [
          { label: '慢速', type: 'radio', checked: s.marqueeSpeed === 'slow', click: () => this._updateSetting('marqueeSpeed', 'slow') },
          { label: '適中', type: 'radio', checked: s.marqueeSpeed === 'medium', click: () => this._updateSetting('marqueeSpeed', 'medium') },
          { label: '快速', type: 'radio', checked: s.marqueeSpeed === 'fast', click: () => this._updateSetting('marqueeSpeed', 'fast') }
        ]
      },
      {
        label: `歌詞時間微調 (${offsetStr})`,
        submenu: [
          { label: '提早 0.5 秒 (+0.5s)', click: () => this._adjustOffset(0.5) },
          { label: '提早 1.0 秒 (+1.0s)', click: () => this._adjustOffset(1.0) },
          { label: '延後 0.5 秒 (-0.5s)', click: () => this._adjustOffset(-0.5) },
          { label: '延後 1.0 秒 (-1.0s)', click: () => this._adjustOffset(-1.0) },
          { type: 'separator' },
          { label: '重設此曲為 0.0 秒', click: () => this._resetOffset() }
        ]
      },
      { type: 'separator' },
      {
        label: '顯示偏好設定',
        submenu: [
          {
            label: '自動轉為繁體中文歌詞',
            type: 'checkbox',
            checked: s.convertTraditional,
            click: () => {
              this._updateSetting('convertTraditional', !s.convertTraditional);
              this._refetchCurrentLyrics(false);
            }
          },
          {
            label: '顯示左側／頂部歌名與來源標籤',
            type: 'checkbox',
            checked: s.showTrackBadge,
            click: () => this._updateSetting('showTrackBadge', !s.showTrackBadge, true)
          },
          {
            label: '同步模式顯示下一句預告',
            type: 'checkbox',
            checked: s.showNextLine,
            click: () => this._updateSetting('showNextLine', !s.showNextLine)
          },
          {
            label: '暫停播歌時自動隱藏跑馬燈',
            type: 'checkbox',
            checked: s.hideWhenPaused,
            click: () => {
              this._updateSetting('hideWhenPaused', !s.hideWhenPaused);
              this._updateVisibility();
            }
          },
          {
            label: '找不到歌詞時自動隱藏（看影片不擋字幕）',
            type: 'checkbox',
            checked: s.hideWhenNotFound,
            click: () => {
              this._updateSetting('hideWhenNotFound', !s.hideWhenNotFound);
              this._updateVisibility();
            }
          },
          {
            label: '自動略過非音樂／長影片（>12分不查詞）',
            type: 'checkbox',
            checked: s.filterNonMusic,
            click: () => {
              this._updateSetting('filterNonMusic', !s.filterNonMusic);
              this.currentTrackKey = '';
              this.skippedReason = null;
              if (this.currentTrack && !this.manualTrack) {
                this._handleDetectedTrack(this.currentTrack);
              }
            }
          },
          {
            label: '全螢幕時自動隱藏（看片／遊戲不干擾）',
            type: 'checkbox',
            checked: s.hideWhenFullscreen,
            click: () => {
              this._updateSetting('hideWhenFullscreen', !s.hideWhenFullscreen);
              this._updateVisibility();
            }
          },
          {
            label: 'YouTube MV 自動對時（劇情段／音訊對齊）',
            type: 'checkbox',
            checked: s.autoMvSync,
            click: () => {
              this._updateSetting('autoMvSync', !s.autoMvSync);
              if (this.settings.autoMvSync && this.currentTrack && this.lyricsData?.hasSynced && !this.manualTrack) {
                this._resolveMvSync(this.currentTrack, this.lyricsData, false);
              } else if (!this.settings.autoMvSync) {
                this._cancelMvSync();
                this._rebuildTrayMenu();
                this._broadcastState();
              }
            }
          },
          { type: 'separator' },
          {
            label: '開機時自動啟動 LyricsMarquee',
            type: 'checkbox',
            checked: this._getAutoLaunchEnabled(),
            click: () => this._setAutoLaunchEnabled(!this._getAutoLaunchEnabled())
          }
        ]
      },
      {
        label: '偵測來源篩選',
        submenu: (() => {
          const baseSources = process.platform === 'win32'
            ? ['Spotify', 'Edge', 'Chrome', 'Firefox', 'VLC', 'Apple Music', '系統播放']
            : KNOWN_SOURCES;
          const activeSource = this.currentTrack ? this._normalizeSourceKey(this.currentTrack.source) : '';
          const list = activeSource && !baseSources.includes(activeSource)
            ? [...baseSources, activeSource]
            : baseSources;
          return list.map((src) => ({
            label: src,
            type: 'checkbox',
            checked: !this._isSourceIgnored(src),
            click: () => this._toggleIgnoredSource(src)
          }));
        })()
      },
      { type: 'separator' },
      {
        label: '手動搜尋 / 預覽歌詞…',
        click: () => this._openSearchWindow()
      },
      ...(this.manualTrack ? [{
        label: '取消手動鎖定（回到自動偵測）',
        click: () => this._clearManualOverride()
      }] : []),
      {
        label: '重新搜尋目前歌曲歌詞',
        enabled: Boolean(this._getEffectiveTrack()),
        click: () => this._refetchCurrentLyrics(true)
      }
    ];

    if (process.platform === 'darwin') {
      template.push({ type: 'separator' });
      const hasMc = this.monitor.hasMediaControl();
      template.push({
        label: hasMc
          ? '✓ macOS media-control 已啟用（全系統精準對時）'
          : '提示：安裝 media-control 可啟用瀏覽器精準對時',
        enabled: !hasMc,
        click: () => {
          shell.openExternal('https://github.com/ungive/media-control');
        }
      });
    }

    template.push(
      { type: 'separator' },
      {
        label: '結束 LyricsMarquee',
        click: () => app.quit()
      }
    );

    this.tray.setContextMenu(Menu.buildFromTemplate(template));
  }

  _updateSetting(key, value, relayout = false) {
    this.settings[key] = value;
    this._saveSettings();
    if (relayout) {
      this._applyWindowLayout();
    }
    this._rebuildTrayMenu();
    this._broadcastState();
  }

  _adjustOffset(delta) {
    const track = this._getEffectiveTrack();
    const next = Math.round((this._getCurrentTrackManualOffset() + delta) * 10) / 10;
    if (track) {
      const key = this._trackOffsetKey(track);
      if (key) {
        if (next === 0) delete this.trackOffsets[key];
        else this.trackOffsets[key] = next;
        this._saveTrackOffsets();
      }
      this._rebuildTrayMenu();
      this._broadcastState();
    } else {
      this._updateSetting('lyricOffsetSec', next);
    }
  }

  _resetOffset() {
    const track = this._getEffectiveTrack();
    if (track) {
      const key = this._trackOffsetKey(track);
      if (key && Object.prototype.hasOwnProperty.call(this.trackOffsets, key)) {
        delete this.trackOffsets[key];
        this._saveTrackOffsets();
      }
      this._rebuildTrayMenu();
      this._broadcastState();
    } else {
      this._updateSetting('lyricOffsetSec', 0);
    }
  }

  _cancelMvSync() {
    if (this.activeMvSyncController) {
      this.activeMvSyncController.abort();
      this.activeMvSyncController = null;
    }
    this.mvSyncStatus = 'none';
    this.mvSyncMap = null;
  }

  async _resolveMvSync(track, lyricsData, bypassCache = false) {
    this._cancelMvSync();
    if (!this.settings.autoMvSync || this.manualTrack) return;
    if (!this.mvSyncService.shouldAnalyze(track, lyricsData)) return;

    const controller = new AbortController();
    this.activeMvSyncController = controller;
    this.mvSyncStatus = 'analyzing';
    this._rebuildTrayMenu();

    try {
      const map = await this.mvSyncService.resolveSyncMap(track, lyricsData, {
        signal: controller.signal,
        bypassCache
      });
      if (controller.signal.aborted) return;

      if (map) {
        this.mvSyncMap = map;
        this.mvSyncStatus = 'active';
      } else {
        this.mvSyncMap = null;
        this.mvSyncStatus = 'none';
      }
    } catch (err) {
      if (err && err.name === 'AbortError') return;
      this.mvSyncMap = null;
      this.mvSyncStatus = 'none';
    }

    this._rebuildTrayMenu();
    this._broadcastState();
  }

  _toggleVisible() {
    this.settings.isVisible = !this.settings.isVisible;
    this._saveSettings();
    if (!this.settings.isVisible) {
      if (this.activeFetchController) {
        this.activeFetchController.abort();
        this.activeFetchController = null;
      }
      if (!this.manualTrack && this.currentTrack && this.lyricsStatus === 'searching') {
        this.currentTrackKey = '';
        this.lyricsStatus = 'idle';
        this.skippedReason = 'hidden';
      }
    } else if (!this.manualTrack && this.currentTrack && this.skippedReason === 'hidden') {
      this.skippedReason = null;
      this.currentTrackKey = '';
      this._handleDetectedTrack(this.currentTrack);
      return;
    }
    this._updateVisibility();
    this._rebuildTrayMenu();
    this._broadcastState();
  }

  _toggleUnlockDrag() {
    this.isUnlockedForDrag = !this.isUnlockedForDrag;
    if (this.isUnlockedForDrag && !this.settings.isVisible) {
      this.settings.isVisible = true;
      this._saveSettings();
    }
    this._updateVisibility();
    this._applyOverlayBehavior(true);
    this._rebuildTrayMenu();
    this._broadcastState();
  }

  _registerShortcuts() {
    try {
      globalShortcut.register('CommandOrControl+Shift+L', () => {
        this._toggleVisible();
      });
    } catch (_) {}
  }

  _registerIpc() {
    ipcMain.handle('state:get', () => this._buildPayload());

    ipcMain.on('window:lock', () => {
      if (this.isUnlockedForDrag) {
        this._toggleUnlockDrag();
      }
    });

    ipcMain.handle('lyrics:manualSearch', async (_event, { title, artist }) => {
      const parsed = parseTrackMetadata(title || '', artist || '');
      if (!parsed.title) return { ok: false, message: '請輸入歌名' };

      const manual = {
        rawTitle: title || '',
        rawArtist: artist || '',
        title: parsed.title,
        artist: parsed.artist,
        alternates: parsed.alternates,
        album: '',
        duration: null,
        elapsedTime: 0,
        isPlaying: true,
        playbackRate: 1,
        source: '手動搜尋',
        capturedAt: Date.now(),
        hasAccurateTimestamp: false
      };

      this.manualTrack = manual;
      this.currentTrackKey = `manual::${manual.artist}::${manual.title}`;
      this.settings.isVisible = true;
      this._saveSettings();
      this._updateVisibility();
      await this._loadLyricsForTrack(manual, true);
      return { ok: true, status: this.lyricsStatus };
    });

    ipcMain.on('lyrics:clearManual', () => this._clearManualOverride());

    ipcMain.on('search:close', () => {
      if (this.searchWindow && !this.searchWindow.isDestroyed()) {
        this.searchWindow.close();
      }
    });

    ipcMain.handle('settings:set', (_event, { key, value, relayout }) => {
      if (Object.prototype.hasOwnProperty.call(DEFAULT_SETTINGS, key)) {
        this._updateSetting(key, value, Boolean(relayout));
        if (key === 'hideWhenNotFound' || key === 'hideWhenFullscreen' || key === 'hideWhenPaused') {
          this._updateVisibility();
        } else if (key === 'filterNonMusic') {
          this.currentTrackKey = '';
          this.skippedReason = null;
          if (this.currentTrack && !this.manualTrack) {
            this._handleDetectedTrack(this.currentTrack);
          }
        } else if (key === 'autoMvSync') {
          if (value && this.currentTrack && this.lyricsData?.hasSynced && !this.manualTrack) {
            this._resolveMvSync(this.currentTrack, this.lyricsData, false);
          } else if (!value) {
            this._cancelMvSync();
            this._rebuildTrayMenu();
            this._broadcastState();
          }
        }
      }
      return this._buildPayload();
    });

    ipcMain.handle('action:toggleVisible', () => {
      this._toggleVisible();
      return this._buildPayload();
    });

    ipcMain.handle('action:toggleUnlockDrag', () => {
      this._toggleUnlockDrag();
      return this._buildPayload();
    });

    ipcMain.handle('action:openSearch', () => {
      this._openSearchWindow();
      return { ok: true };
    });

    ipcMain.handle('system:setAutoLaunch', (_event, enabled) => {
      this._setAutoLaunchEnabled(Boolean(enabled));
      return { ok: true, enabled: this._getAutoLaunchEnabled() };
    });

    ipcMain.handle('engine:status', () => this.mvSyncService.checkAudioEngineStatus());

    ipcMain.handle('engine:install', async () => {
      const res = await this.mvSyncService.installWindowsAudioEngine((progress) => {
        if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
          this.welcomeWindow.webContents.send('engine:progress', progress);
        }
      });
      if (res && res.ok && this.currentTrack && this.lyricsData?.hasSynced && !this.manualTrack) {
        this._resolveMvSync(this.currentTrack, this.lyricsData, true);
      }
      return res;
    });

    ipcMain.on('welcome:close', () => {
      if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
        this.welcomeWindow.close();
      }
    });
  }

  _openWelcomeWindow() {
    if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
      this.welcomeWindow.show();
      this.welcomeWindow.focus();
      return;
    }

    const iconPath = path.join(__dirname, '..', '..', 'assets', 'icon.png');
    this.welcomeWindow = new BrowserWindow({
      width: 560,
      height: 675,
      resizable: false,
      minimizable: true,
      maximizable: false,
      title: 'LyricsMarquee — 快速設定中心',
      backgroundColor: '#0f141e',
      ...(fs.existsSync(iconPath) ? { icon: iconPath } : {}),
      webPreferences: {
        preload: path.join(__dirname, '..', 'preload', 'preload.js'),
        contextIsolation: true,
        nodeIntegration: false
      }
    });

    this.welcomeWindow.setMenuBarVisibility(false);
    this.welcomeWindow.loadFile(path.join(__dirname, '..', 'renderer', 'welcome.html'));
    this.welcomeWindow.webContents.on('did-finish-load', () => {
      this._broadcastState();
    });
    this.welcomeWindow.on('closed', () => {
      this.welcomeWindow = null;
    });
  }

  _clearManualOverride() {
    this.manualTrack = null;
    this.currentTrackKey = '';
    if (this.currentTrack) {
      this._handleDetectedTrack(this.currentTrack);
    } else {
      this.lyricsStatus = 'idle';
      this.lyricsData = null;
      this._rebuildTrayMenu();
      this._broadcastState();
    }
  }

  _openSearchWindow() {
    if (this.searchWindow && !this.searchWindow.isDestroyed()) {
      this.searchWindow.focus();
      return;
    }

    this.searchWindow = new BrowserWindow({
      width: 440,
      height: 255,
      resizable: false,
      minimizable: false,
      maximizable: false,
      title: '手動搜尋歌詞 — LyricsMarquee',
      alwaysOnTop: true,
      backgroundColor: '#14171f',
      webPreferences: {
        preload: path.join(__dirname, '..', 'preload', 'preload.js'),
        contextIsolation: true,
        nodeIntegration: false
      }
    });

    this.searchWindow.setMenuBarVisibility(false);
    this.searchWindow.loadFile(path.join(__dirname, '..', 'renderer', 'search.html'));
    this.searchWindow.on('closed', () => {
      this.searchWindow = null;
    });
  }

  _trackIdentityKey(track) {
    if (!track) return '';
    return `${(track.artist || '').toLowerCase()}::${(track.title || '').toLowerCase()}`;
  }

  _handleDetectedTrack(track) {
    this.currentTrack = track;
    if (this.manualTrack) {
      // Keep manual override active until user clears it
      return;
    }

    const newKey = this._trackIdentityKey(track);

    if (!track) {
      if (this.currentTrackKey !== '' || this.skippedReason !== null) {
        this.currentTrackKey = '';
        this.skippedReason = null;
        this.lyricsStatus = 'idle';
        this.lyricsData = null;
        this._updateVisibility();
        this._rebuildTrayMenu();
        this._broadcastState();
      }
      return;
    }

    // 1. Source filter (e.g. user disabled Edge/Chrome/VLC in tray menu)
    if (this._isSourceIgnored(track.source)) {
      if (this.activeFetchController) {
        this.activeFetchController.abort();
        this.activeFetchController = null;
      }
      const changed = this.skippedReason !== 'ignoredSource' || this.currentTrackKey !== newKey;
      this.currentTrackKey = newKey;
      this.skippedReason = 'ignoredSource';
      this.lyricsStatus = 'idle';
      this.lyricsData = null;
      this._updateVisibility();
      if (changed) {
        this._rebuildTrayMenu();
        this._broadcastState();
      }
      return;
    }

    // 2. Non-music / long video heuristic filter (saves LRCLIB quota & avoids blocking subtitles)
    if (this.settings.filterNonMusic) {
      const check = isLikelyNonMusic(
        track.rawTitle || track.title,
        track.rawArtist || track.artist,
        track.duration,
        track.source
      );
      if (check.nonMusic) {
        if (this.activeFetchController) {
          this.activeFetchController.abort();
          this.activeFetchController = null;
        }
        const changed = this.skippedReason !== 'nonMusic' || this.currentTrackKey !== newKey;
        this.currentTrackKey = newKey;
        this.skippedReason = 'nonMusic';
        this.lyricsStatus = 'idle';
        this.lyricsData = null;
        this._updateVisibility();
        if (changed) {
          this._rebuildTrayMenu();
          this._broadcastState();
        }
        return;
      }
    }

    // 3. Pause LRCLIB lookups while user manually hid the overlay (Ctrl+Shift+L)
    if (!this.settings.isVisible) {
      if (newKey !== this.currentTrackKey || this.skippedReason !== 'hidden') {
        if (this.activeFetchController) {
          this.activeFetchController.abort();
          this.activeFetchController = null;
        }
        this.currentTrackKey = '';
        this.skippedReason = 'hidden';
        this.lyricsStatus = 'idle';
        this.lyricsData = null;
        this._rebuildTrayMenu();
      }
      return;
    }

    const trackChanged = newKey !== this.currentTrackKey || this.skippedReason !== null;
    this.skippedReason = null;

    if (trackChanged) {
      this.currentTrackKey = newKey;
      this._loadLyricsForTrack(track, false);
    } else {
      // Same track: push updated elapsedTime / play state to renderer smoothly
      this._updateVisibility();
      this._broadcastState();
    }
  }

  async _refetchCurrentLyrics(bypassCache) {
    const track = this._getEffectiveTrack();
    if (!track) return;
    // Allow user to force-fetch even if a track was auto-skipped as non-music
    this.skippedReason = null;
    this.currentTrackKey = this._trackIdentityKey(track);
    await this._loadLyricsForTrack(track, bypassCache);
  }

  async _loadLyricsForTrack(track, bypassCache) {
    if (this.activeFetchController) {
      this.activeFetchController.abort();
    }
    this._cancelMvSync();
    const controller = new AbortController();
    this.activeFetchController = controller;

    this.lyricsStatus = 'searching';
    this.lyricsData = null;
    this._updateVisibility();
    this._rebuildTrayMenu();
    this._broadcastState();

    try {
      let result = await this.lyricsService.fetchLyrics(track, {
        convertTraditional: this.settings.convertTraditional,
        bypassCache,
        signal: controller.signal
      });

      if (controller.signal.aborted) return;

      // Fallback: if LRCLIB has no lyrics for a YouTube MV, try the MV's own manual CC subtitles directly!
      if (!result && this.settings.autoMvSync && !this.manualTrack) {
        result = await this.mvSyncService.fetchYouTubeCaptionsFallback(track, {
          signal: controller.signal
        });
        if (controller.signal.aborted) return;
      }

      if (!result) {
        this.lyricsStatus = 'notFound';
        this.lyricsData = null;
      } else if (result.instrumental && !result.hasSynced && !result.hasPlain) {
        this.lyricsStatus = 'instrumental';
        this.lyricsData = result;
      } else if (result.hasSynced) {
        this.lyricsStatus = 'synced';
        this.lyricsData = result;
      } else if (result.hasPlain) {
        this.lyricsStatus = 'plain';
        this.lyricsData = result;
      } else {
        this.lyricsStatus = 'notFound';
        this.lyricsData = null;
      }
    } catch (err) {
      if (err && err.name === 'AbortError') return;
      this.lyricsStatus = 'notFound';
      this.lyricsData = null;
    }

    this._updateVisibility();
    this._rebuildTrayMenu();
    this._broadcastState();

    // Launch non-blocking MV auto-sync (skip if lyrics already came directly from YouTube CC!)
    if (this.lyricsStatus === 'synced' && this.lyricsData && !this.lyricsData.fromYouTubeCC && !this.manualTrack) {
      this._resolveMvSync(track, this.lyricsData, bypassCache);
    }
  }

  _buildPayload() {
    return {
      track: this._getEffectiveTrack(),
      lyricsStatus: this.lyricsStatus,
      lyricsData: this.lyricsData,
      mvSyncMap: this.mvSyncMap,
      mvSyncStatus: this.mvSyncStatus,
      effectiveManualOffsetSec: this._getCurrentTrackManualOffset(),
      autoLaunchEnabled: this._getAutoLaunchEnabled(),
      settings: this.settings,
      isUnlockedForDrag: this.isUnlockedForDrag,
      platform: process.platform
    };
  }

  _broadcastState() {
    const payload = this._buildPayload();
    if (this.overlayWindow && !this.overlayWindow.isDestroyed()) {
      this.overlayWindow.webContents.send('state:update', payload);
    }
    if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
      this.welcomeWindow.webContents.send('state:update', payload);
    }
  }

  cleanup() {
    this._clearPauseHideTimer();
    this._cancelMvSync();
    globalShortcut.unregisterAll();
    this.monitor.stop();
  }
}

const instance = new LyricsMarqueeApp();

// Log unexpected main-process errors instead of silently crashing
function logFatalError(tag, err) {
  try {
    const logPath = path.join(app.getPath('userData'), 'app-error.log');
    const msg = `[${new Date().toISOString()}] ${tag}: ${err && err.stack ? err.stack : String(err)}\n`;
    fs.appendFileSync(logPath, msg, 'utf8');
  } catch (_) {}
}

process.on('uncaughtException', (err) => logFatalError('uncaughtException', err));
process.on('unhandledRejection', (err) => logFatalError('unhandledRejection', err));

// If user double-clicks Desktop/Start Menu shortcut while already running, open the friendly Quick Control Center!
app.on('second-instance', () => {
  instance._openWelcomeWindow();
});

app.whenReady().then(() => {
  instance.init();
});

app.on('window-all-closed', (e) => {
  // Keep running in menu bar / system tray even if search dialog closes
  e.preventDefault();
});

app.on('before-quit', () => {
  instance.cleanup();
});
