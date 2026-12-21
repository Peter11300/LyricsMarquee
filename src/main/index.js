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
  shell,
  dialog
} = require('electron');
const { spawn } = require('child_process');
const { once } = require('events');
const path = require('path');
const fs = require('fs');

const { readUserFile, writeUserFile } = require('./userFile');
const { MediaMonitor, SYSTEM_SOURCE } = require('./mediaMonitor');
const { LyricsService, LyricsUnavailableError, toTraditional } = require('./lyricsService');
const { WordLyricsService } = require('./wordLyrics');
const { MvSyncService } = require('./mvSyncService');
const { clampOverlayWidth, resizeFromEdge } = require('./overlayGeometry');
const { UpdateService } = require('./updateService');
const { parseTrackMetadata, isLikelyNonMusic, manualLockReleased } = require('./trackParser');
const { createTrayIconPng } = require('./trayIcon');
const { SUPPORTED_LANGUAGES, resolveLanguage, getBundle, t } = require('../shared/i18n');
const { DEFAULT_APPEARANCE, sanitizeAppearance } = require('../shared/appearance');

// Ensure single instance
const gotLock = app.requestSingleInstanceLock();
if (!gotLock) {
  app.quit();
}

const ENGINE_AUTO_INSTALL_MAX_TRIES = 3;
const UPDATE_SNOOZE_MS = 3 * 24 * 60 * 60 * 1000; // "Later" on the update dialog: ask again after three days
const LOOKUP_RETRY_MS = [20_000, 60_000, 180_000]; // a lyrics source was down: ask again after this long
const MAX_LENGTH_CORRECTIONS = 2; // per song: the "length" of a live stream never stops growing
const SAME_LENGTH_SEC = 12; // lyrics found without knowing the length are kept when they differ by no more
const NOT_FOUND_NOTICE_MS = 4000; // how long "lyrics not found" stays up before the bar hides itself

const DEFAULT_SETTINGS = {
  language: 'auto',               // 'auto' | 'zh-TW' | 'zh-CN' | 'en' | 'ja'
  isVisible: true,
  displayMode: 'synced',          // 'synced' | 'continuousTicker'
  visualStyle: 'frostedPill',     // 'frostedPill' | 'fullWidthBar' | 'transparentText'
  position: 'bottom',             // 'bottom' | 'center' | 'top' | 'custom'
  visibleLines: 5,                // 1 | 2 | 3 | 5 | 7 | 11 | 'fullscreen'
  fontSize: 21,
  opacity: 0.84,
  appearance: DEFAULT_APPEARANCE, // colours, font, corners: see shared/appearance.js
  marqueeSpeed: 'medium',         // 'slow' | 'medium' | 'fast'
  convertTraditional: true,
  showTrackBadge: true,
  showNextLine: true,
  wordByWord: true,               // colour the words as they are sung
  hideWhenPaused: false,
  hideWhenNotFound: true,
  hideWhenFullscreen: true,
  filterNonMusic: true,
  autoMvSync: true,
  autoCheckUpdates: true,
  dismissedUpdateVersion: '',
  dismissedUpdateAt: 0,
  hasSeenWelcome: false,
  engineAutoInstallTries: 0,      // background installs of the MV sync components attempted so far
  ignoredSources: [],
  lyricOffsetSec: 0,
  customBounds: null,             // { x, y }
  customWidth: null               // lyrics bar width set by pulling its side handles; null = automatic
};

/** Values typed or dragged by the user in the settings window. */
function sanitizeSetting(key, value) {
  if (key === 'appearance') return sanitizeAppearance(value);
  if (key === 'opacity') return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : DEFAULT_SETTINGS.opacity;
  return value;
}

const SHORTCUT_LABEL = process.platform === 'darwin' ? '⌘⇧L' : 'Ctrl+Shift+L';
const PLAY_SHORTCUT_LABEL = process.platform === 'darwin' ? '⌘⌥P' : 'Ctrl+Alt+P';

const KNOWN_SOURCES = ['Spotify', 'Edge', 'Chrome', 'Firefox', 'VLC', 'Apple Music', 'Safari', 'Arc', 'Brave'];

class LyricsMarqueeApp {
  constructor() {
    this.settingsPath = path.join(app.getPath('userData'), 'settings.json');
    this.trackOffsetsPath = path.join(app.getPath('userData'), 'track-offsets.json');
    this.settings = this._loadSettings();
    this.trackOffsets = this._loadTrackOffsets();
    this.isUnlockedForDrag = false;
    this.overlayResize = null; // { edge, offset } while a side handle is being pulled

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
    this.wordLyrics = new WordLyricsService({
      cacheDir: path.join(app.getPath('userData'), 'lyrics-cache'),
      fetchLrclib: (url, signal) => this.lyricsService._fetchJson(url, signal)
    });
    this.activeWordsController = null;
    this.wordsNeedTimeline = false; // looked up once the player says where it is in the song
    this.mvSyncService = new MvSyncService({
      cacheDir: path.join(app.getPath('userData'), 'mv-sync-cache'),
      binDir: path.join(app.getPath('userData'), 'bin')
    });
    this.updateService = new UpdateService({
      currentVersion: app.getVersion()
    });

    this.currentTrack = null;
    this.manualTrack = null;
    this.shortcutOk = true; // false when another app already owns the show / hide shortcut
    this.manualLockedKey = ''; // identity of the song that was playing when the user searched manually
    this.notFoundNoticeUntil = 0;
    this.notFoundNoticeTimer = null;
    this.lookupRetryTimer = null;
    this.lookupRetries = 0;
    this.lookupLength = null; // length of the song the running / last lookup was made with
    this.lengthCorrections = 0;
    this.forcedKey = null; // video the user looked up by hand although it was skipped as not being music
    this.currentTrackKey = '';
    this.lyricsStatus = 'idle'; // 'idle' | 'searching' | 'synced' | 'plain' | 'instrumental' | 'notFound'
    this.lyricsData = null;
    this.activeFetchController = null;
    this.mvSyncStatus = 'none'; // 'none' | 'analyzing' | 'active'
    this.mvSyncMap = null;
    this.activeMvSyncController = null;
    this.engineInstallPromise = null;
    this.updateInfo = null;
    this.updateProgress = null; // { state: 'downloading' | 'installing' | 'error', pct, text } while updating or after it failed
    this.updateDialog = null; // closes the open "new version" dialog
    this.isDownloadingUpdate = false;
    this.updateStartupTimer = null;
    this.updateIntervalTimer = null;
    this.pauseHideTimer = null;
    this.isFullscreen = false;
    this.skippedReason = null; // null | 'ignoredSource' | 'nonMusic' | 'hidden'
  }

  _loadTrackOffsets() {
    return readUserFile(this.trackOffsetsPath, (err) => logFatalError('track-offsets', err)) || {};
  }

  _saveTrackOffsets() {
    const entries = Object.entries(this.trackOffsets);
    if (entries.length > 500) this.trackOffsets = Object.fromEntries(entries.slice(-500));
    this._saveUserFile(this.trackOffsetsPath, this.trackOffsets);
  }

  _saveUserFile(file, value) {
    try {
      writeUserFile(file, value);
    } catch (err) {
      logFatalError(path.basename(file), err); // still in use until the app is closed; the next change tries again
    }
  }

  /**
   * Under which name the timing of this song is stored ('' = nowhere), and under which it is to be saved. The length
   * tells versions of a song apart, but a browser may report it late and not always the same: the nearest one counts.
   */
  _trackOffsetKeys(track) {
    const title = `${(track.rawTitle || track.title || '').toLowerCase()}::`;
    const length = Math.round((track.duration || 0) / 5);
    const UNKNOWN = 1.5; // one of the two lengths is not known: less sure than the next 5 seconds
    const [nearest] = Object.keys(this.trackOffsets)
      .filter((key) => key.startsWith(title) && /^\d+$/.test(key.slice(title.length)))
      .map((key) => ({ key, stored: Number(key.slice(title.length)) }))
      .map(({ key, stored }) => ({ key, away: length === stored ? 0 : length && stored ? Math.abs(length - stored) : UNKNOWN }))
      .filter(({ away }) => away <= UNKNOWN)
      .sort((x, y) => x.away - y.away);
    const stored = nearest ? nearest.key : '';
    return { stored, target: length ? title + length : stored || title + length };
  }

  _getCurrentTrackManualOffset() {
    const track = this._getEffectiveTrack();
    if (!track) return Number(this.settings.lyricOffsetSec || 0);
    const { stored } = this._trackOffsetKeys(track);
    return stored ? Number(this.trackOffsets[stored] || 0) : 0;
  }

  _loadSettings() {
    const stored = readUserFile(this.settingsPath, (err) => logFatalError('settings', err));
    if (stored) return { ...DEFAULT_SETTINGS, ...stored, appearance: sanitizeAppearance(stored.appearance) };
    const detected = resolveLanguage('auto', app.getLocale());
    return {
      ...DEFAULT_SETTINGS,
      convertTraditional: detected === 'zh-TW'
    };
  }

  _lang() {
    return resolveLanguage(this.settings.language, app.getLocale());
  }

  _t(key, vars = null) {
    return t(this._lang(), key, vars);
  }

  _saveSettings() {
    this._saveUserFile(this.settingsPath, this.settings);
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
      this._openWelcomeWindow({ firstRun: true });
    }

    // MV 對時元件是核心功能，不再讓使用者自己決定裝不裝：Windows 首次啟動（含舊版升級後第一次）自動在背景安裝。
    // ponytail: 只自動嘗試一次；失敗後由設定中心的「重試安裝」處理，要自動重試時再加退避。
    // The MV sync components are not optional: fetch them in the background. A failed download
    // (offline, blocked network) is retried on the next launches, a few times at most.
    const engineTries = Number(this.settings.engineAutoInstallTries) || 0;
    if (process.platform === 'win32' && engineTries < ENGINE_AUTO_INSTALL_MAX_TRIES) {
      this.mvSyncService.checkAudioEngineStatus().then((status) => {
        if (status.ready) return;
        this.settings.engineAutoInstallTries = engineTries + 1;
        this._saveSettings();
        this._installAudioEngine();
      }).catch(() => {});
    }

    // Automatic background update checks (6s after startup, then every 6 hours)
    this._scheduleUpdateChecks();
  }

  _scheduleUpdateChecks() {
    if (this.updateStartupTimer) clearTimeout(this.updateStartupTimer);
    if (this.updateIntervalTimer) clearInterval(this.updateIntervalTimer);
    if (!this.settings.autoCheckUpdates) return;

    this.updateStartupTimer = setTimeout(() => {
      this._checkForUpdates({ interactive: false });
    }, 6000);

    this.updateIntervalTimer = setInterval(() => {
      if (this.settings.autoCheckUpdates) {
        this._checkForUpdates({ interactive: false });
      }
    }, 6 * 60 * 60 * 1000);
  }

  async _checkForUpdates({ interactive = false } = {}) {
    const info = await this.updateService.checkForUpdates();
    if (info && info.ok) {
      this.updateInfo = info;
      this._rebuildTrayMenu();
      this._broadcastState();
    }

    if (!interactive) {
      if (
        info &&
        info.ok &&
        info.hasUpdate &&
        (info.latestVersion !== this.settings.dismissedUpdateVersion
          || Date.now() - (Number(this.settings.dismissedUpdateAt) || 0) > UPDATE_SNOOZE_MS)
      ) {
        if (!this.updateDialog && !this.isDownloadingUpdate) this._promptUpdateDialog(info); // else: nobody has answered the last one yet
      }
      return info;
    }

    if (!info || !info.ok) {
      dialog.showMessageBox({
        type: 'warning',
        title: this._t('dlgCheckTitle'),
        message: this._t('dlgNetworkErrTitle'),
        detail: (info && info.error) ? `${info.error}\n${this._t('dlgNetworkErrDetail')}` : this._t('dlgNetworkErrDetail'),
        buttons: [this._t('dlgBtnOk')]
      });
      return info;
    }

    if (!info.hasUpdate) {
      dialog.showMessageBox({
        type: 'info',
        title: this._t('dlgCheckTitle'),
        message: this._t('dlgUpToDateMsg', { version: info.currentVersion }),
        detail: this._t('dlgUpToDateDetail'),
        buttons: [this._t('dlgBtnOk')]
      });
      return info;
    }

    this._promptUpdateDialog(info);
    return info;
  }

  async _promptUpdateDialog(info) {
    if (this.isDownloadingUpdate) {
      this._openWelcomeWindow(); // shows how far it is
      return;
    }
    if (this.updateDialog) this.updateDialog.abort(); // asked for by hand: the old one may be behind other windows
    const dialogControl = new AbortController();
    this.updateDialog = dialogControl;
    const canWinAuto = process.platform === 'win32' && Boolean(info.installerAsset?.isWindowsExe);
    const canMacAuto = process.platform === 'darwin' && Boolean(info.installerAsset?.isMacDmg);
    const primaryBtn = canWinAuto
      ? this._t('dlgBtnInstallWin')
      : canMacAuto
        ? this._t('dlgBtnInstallMac')
        : this._t('dlgBtnOpenPage');
    const detailText = canWinAuto
      ? this._t('dlgNewVerDetailWin')
      : canMacAuto
        ? this._t('dlgNewVerDetailMac')
        : this._t('dlgBtnOpenPage');

    const res = await dialog.showMessageBox({
      type: 'info',
      title: this._t('dlgNewVerTitle'),
      message: this._t('dlgNewVerMsg', { latest: info.latestVersion, current: info.currentVersion }),
      detail: detailText,
      buttons: [primaryBtn, this._t('dlgBtnReleaseNotes'), this._t('dlgBtnLater')],
      defaultId: 0,
      cancelId: 2,
      signal: dialogControl.signal
    });
    if (dialogControl.signal.aborted) return;
    this.updateDialog = null;

    if (res.response === 0) {
      if (canWinAuto || canMacAuto) {
        this._openWelcomeWindow();
        await this._downloadAndInstallUpdate();
      } else {
        shell.openExternal(info.releaseUrl);
      }
    } else if (res.response === 1) {
      shell.openExternal(info.releaseUrl);
    } else if (res.response === 2) {
      this.settings.dismissedUpdateVersion = info.latestVersion;
      this.settings.dismissedUpdateAt = Date.now();
      this._saveSettings();
    }
  }

  async _downloadAndInstallUpdate() {
    if (this.isDownloadingUpdate) return { ok: false, message: 'Download in progress' };
    const info = this.updateInfo || await this.updateService.checkForUpdates();
    if (!info || !info.ok || !info.hasUpdate) {
      return { ok: false, message: this._t('dlgUpToDateMsg', { version: app.getVersion() }) };
    }

    const canWinAuto = process.platform === 'win32' && Boolean(info.installerAsset?.isWindowsExe);
    const canMacAuto = process.platform === 'darwin' && Boolean(info.installerAsset?.isMacDmg);

    if (!canWinAuto && !canMacAuto) {
      shell.openExternal(info.releaseUrl);
      return { ok: true, openedBrowser: true };
    }

    this.isDownloadingUpdate = true;
    const sendProgress = (payload) => {
      this.updateProgress = payload;
      if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
        this.welcomeWindow.webContents.send('update:progress', payload);
      }
    };

    try {
      sendProgress({ state: 'downloading', pct: 0, text: this._t('btnDownloadingPct', { pct: 0 }) });
      if (canWinAuto) {
        const installerPath = await this.updateService.downloadWindowsInstaller(
          info.installerAsset,
          ({ pct }) => {
            sendProgress({ state: 'downloading', pct, text: this._t('btnDownloadingPct', { pct }) });
          }
        );
        sendProgress({ state: 'installing', pct: 100, text: this._t('btnInstalling') });
        const child = spawn(installerPath, [], { detached: true, stdio: 'ignore' });
        await once(child, 'spawn'); // fails when a virus scanner has taken the file away: then this app must stay
        child.unref();
        setTimeout(() => app.quit(), 600);
        return { ok: true };
      } else {
        const dmgPath = await this.updateService.downloadMacDmg(
          info.installerAsset,
          ({ pct }) => {
            sendProgress({ state: 'downloading', pct, text: this._t('btnDownloadingPct', { pct }) });
          }
        );
        sendProgress({ state: 'installing', pct: 100, text: this._t('btnInstalling') });
        const openError = await shell.openPath(dmgPath);
        if (openError) throw new Error(openError);
        this.isDownloadingUpdate = false;
        sendProgress(null);
        return { ok: true, openedDmg: true };
      }
    } catch (err) {
      this.isDownloadingUpdate = false;
      const msg = err ? err.message : 'Download failed';
      sendProgress({ state: 'error', text: msg });
      return { ok: false, message: msg };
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

    const customWidth = Number(this.settings.customWidth);
    const width = isFullWidth
      ? area.width
      : customWidth > 0
        ? clampOverlayWidth(customWidth, area.width)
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
      if (!this.isUnlockedForDrag || !this.overlayWindow || this.overlayResize) return;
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
        // Tell the user once that nothing was found, then get out of the way
        if (this.lyricsStatus === 'notFound' && Date.now() < this.notFoundNoticeUntil) {
          if (!this.overlayWindow.isVisible()) {
            this.overlayWindow.showInactive();
            this._applyOverlayBehavior(true);
          }
          return;
        }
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

  _clearNotFoundNotice() {
    this.notFoundNoticeUntil = 0;
    if (this.notFoundNoticeTimer) {
      clearTimeout(this.notFoundNoticeTimer);
      this.notFoundNoticeTimer = null;
    }
  }

  _startNotFoundNotice() {
    this._clearNotFoundNotice();
    this.notFoundNoticeUntil = Date.now() + NOT_FOUND_NOTICE_MS;
    this.notFoundNoticeTimer = setTimeout(() => {
      this.notFoundNoticeTimer = null;
      this._updateVisibility();
    }, NOT_FOUND_NOTICE_MS + 50);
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
    this.tray.setToolTip(this._t('trayTooltip'));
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

  /** The song as shown to the user: the names are corrected by the lyrics that were found. */
  _getShownTrack() {
    const track = this._getEffectiveTrack();
    const reading = track && this.lyricsData && this.lyricsData.reading;
    return reading ? { ...track, ...reading } : track;
  }

  _statusLabel() {
    const track = this._getShownTrack();
    if (!track) return this._t('waitingTrack');
    const titleStr = track.artist ? `${track.title} — ${track.artist}` : track.title;
    const truncated = titleStr.length > 34 ? `${titleStr.slice(0, 33)}…` : titleStr;
    return `♪ ${truncated}`;
  }

  _lyricsBadgeLabel() {
    const track = this._getEffectiveTrack();
    const sourceText = track ? this._t('sourcePrefix', { source: this._sourceLabel(track.source) }) : this._t('supportedSources');
    if (!this.manualTrack) {
      if (this.skippedReason === 'ignoredSource') return `${sourceText} ｜ ${this._t('statusIgnoredSource')}`;
      if (this.skippedReason === 'nonMusic') return `${sourceText} ｜ ${this._t('statusNonMusic')}`;
      if (this.skippedReason === 'hidden') return `${sourceText} ｜ ${this._t('statusHiddenPaused')}`;
    }
    let syncSuffix = '';
    if (this.lyricsStatus === 'synced') {
      if (this.mvSyncStatus === 'analyzing') {
        syncSuffix = this._t('mvSyncAnalyzing');
      } else if (this.mvSyncStatus === 'active' && this.mvSyncMap) {
        if (this.mvSyncMap.method === 'sponsorblock') syncSuffix = this._t('mvSyncSponsorBlock');
        else if (this.mvSyncMap.method === 'youtube-cc') syncSuffix = this._t('mvSyncCC');
        else if (this.mvSyncMap.method === 'audio-spectral') {
          syncSuffix = this.mvSyncMap.hasMidCut ? this._t('mvSyncAudioMid') : this._t('mvSyncAudio');
        }
      }
    }
    switch (this.lyricsStatus) {
      case 'searching': return `${sourceText} ｜ ${this._t('statusSearching')}`;
      case 'synced': return `${sourceText} ｜ ${this._t('statusSynced')}${syncSuffix}`;
      case 'plain': return `${sourceText} ｜ ${this._t('statusPlain')}`;
      case 'instrumental': return `${sourceText} ｜ ${this._t('statusInstrumental')}`;
      case 'notFound': return `${sourceText} ｜ ${this._t('statusNotFound')}`;
      default: return sourceText;
    }
  }

  /** Menu text ending in "({shortcut})"; the hint is dropped when the shortcut does not work. */
  _withShortcut(key, which = 'lyrics') {
    const [label, ok] = which === 'play' ? [PLAY_SHORTCUT_LABEL, this.playShortcutOk] : [SHORTCUT_LABEL, this.shortcutOk];
    const text = this._t(key, { shortcut: label });
    return ok ? text : text.replace(`(${label})`, '').trim();
  }

  _sourceLabel(source) {
    return source === SYSTEM_SOURCE ? this._t('sourceSystem') : source;
  }

  _rebuildTrayMenu() {
    if (!this.tray) return;
    this.tray.setToolTip(this._t(this.settings.isVisible ? 'trayTooltip' : 'trayTooltipHidden'));
    const s = this.settings;
    const currentOffset = this._getCurrentTrackManualOffset();
    const offsetStr = currentOffset === 0
      ? '0.0s'
      : `${currentOffset > 0 ? '+' : ''}${currentOffset.toFixed(1)}s`;
    const linesValStr = s.visibleLines === 'fullscreen'
      ? this._t('linesFullscreenShort')
      : this._t('linesCountShort', { n: s.visibleLines || 5 });

    const template = [
      { label: this._statusLabel(), enabled: false },
      { label: this._lyricsBadgeLabel(), enabled: false },
      ...(this.lyricsData && this.lyricsData.wordCredit ? [{
        label: this.lyricsData.wordCredit.text,
        submenu: [
          { label: this._t('creditOpenSong'), click: () => shell.openExternal(this.lyricsData?.wordCredit?.url || 'https://unison.betterlyrics.org') },
          { label: this._t('creditOpenSubmitter'), enabled: Boolean(this.lyricsData.wordCredit.submitterUrl), click: () => shell.openExternal(this.lyricsData?.wordCredit?.submitterUrl || 'https://unison.betterlyrics.org') }
        ]
      }] : []),
      ...(this.updateInfo && this.updateInfo.hasUpdate ? [{
        label: this._t('trayUpdateAvailable', { version: this.updateInfo.latestVersion }),
        click: () => this._promptUpdateDialog(this.updateInfo)
      }] : []),
      { type: 'separator' },
      {
        label: this._withShortcut('trayPlayPause', 'play'),
        enabled: Boolean(this.currentTrack),
        click: () => this._togglePlayPause()
      },
      {
        label: this._t('trayOpenControlCenter'),
        click: () => this._openWelcomeWindow()
      },
      {
        label: s.isVisible
          ? this._withShortcut('trayHideOverlay')
          : this._withShortcut('trayShowOverlay'),
        click: () => this._toggleVisible()
      },
      {
        label: this.isUnlockedForDrag ? this._t('trayLockDrag') : this._t('trayUnlockDrag'),
        click: () => this._toggleUnlockDrag()
      },
      { type: 'separator' },
      {
        label: this._t('trayManualSearch'),
        click: () => this._openSearchWindow()
      },
      ...(this.manualTrack ? [{
        label: this._t('trayClearManual'),
        click: () => this._clearManualOverride()
      }] : []),
      {
        label: this._t('trayRefetch'),
        enabled: Boolean(this._getEffectiveTrack()),
        click: () => this._refetchCurrentLyrics(true)
      },
      {
        label: this._t('trayOffset', { offset: offsetStr }),
        submenu: [
          { label: this._t('offsetPlus05'), click: () => this._adjustOffset(0.5) },
          { label: this._t('offsetPlus10'), click: () => this._adjustOffset(1.0) },
          { label: this._t('offsetMinus05'), click: () => this._adjustOffset(-0.5) },
          { label: this._t('offsetMinus10'), click: () => this._adjustOffset(-1.0) },
          { type: 'separator' },
          { label: this._t('offsetReset'), click: () => this._resetOffset() }
        ]
      },
      { type: 'separator' },
      {
        label: this._t('trayMore'),
        submenu: [
          {
            label: this._t('trayVisibleLines', { value: linesValStr }),
            submenu: [
              { label: this._t('lineOpt1'), type: 'radio', checked: s.visibleLines === 1, click: () => this._updateSetting('visibleLines', 1, true) },
              { label: this._t('lineOpt2'), type: 'radio', checked: s.visibleLines === 2, click: () => this._updateSetting('visibleLines', 2, true) },
              { label: this._t('lineOpt3'), type: 'radio', checked: s.visibleLines === 3, click: () => this._updateSetting('visibleLines', 3, true) },
              { label: this._t('lineOpt5'), type: 'radio', checked: s.visibleLines === 5 || !s.visibleLines, click: () => this._updateSetting('visibleLines', 5, true) },
              { label: this._t('lineOpt7'), type: 'radio', checked: s.visibleLines === 7, click: () => this._updateSetting('visibleLines', 7, true) },
              { label: this._t('lineOpt11'), type: 'radio', checked: s.visibleLines === 11, click: () => this._updateSetting('visibleLines', 11, true) },
              { type: 'separator' },
              { label: this._t('lineOptFullscreen'), type: 'radio', checked: s.visibleLines === 'fullscreen', click: () => this._updateSetting('visibleLines', 'fullscreen', true) }
            ]
          },
          {
            label: this._t('trayDisplayMode'),
            submenu: [
              {
                label: this._t('modeSynced'),
                type: 'radio',
                checked: s.displayMode === 'synced',
                click: () => this._updateSetting('displayMode', 'synced')
              },
              {
                label: this._t('modeTicker'),
                type: 'radio',
                checked: s.displayMode === 'continuousTicker',
                click: () => this._updateSetting('displayMode', 'continuousTicker')
              }
            ]
          },
          {
            label: this._t('trayVisualStyle'),
            submenu: [
              { label: this._t('styleFrosted'), type: 'radio', checked: s.visualStyle === 'frostedPill', click: () => this._updateSetting('visualStyle', 'frostedPill', true) },
              { label: this._t('styleFullWidth'), type: 'radio', checked: s.visualStyle === 'fullWidthBar', click: () => this._updateSetting('visualStyle', 'fullWidthBar', true) },
              { label: this._t('styleTransparent'), type: 'radio', checked: s.visualStyle === 'transparentText', click: () => this._updateSetting('visualStyle', 'transparentText', true) }
            ]
          },
          {
            label: this._t('trayPosition'),
            submenu: [
              { label: this._t('posBottom'), type: 'radio', checked: s.position === 'bottom', click: () => this._updateSetting('position', 'bottom', true) },
              { label: this._t('posCenter'), type: 'radio', checked: s.position === 'center', click: () => this._updateSetting('position', 'center', true) },
              { label: this._t('posTop'), type: 'radio', checked: s.position === 'top', click: () => this._updateSetting('position', 'top', true) },
              { label: this._t('posCustom'), type: 'radio', enabled: Boolean(s.customBounds), checked: s.position === 'custom', click: () => this._updateSetting('position', 'custom', true) }
            ]
          },
          {
            label: this._t('trayFontSize'),
            submenu: [
              { label: this._t('fontSmall'), type: 'radio', checked: s.fontSize === 17, click: () => this._updateSetting('fontSize', 17, true) },
              { label: this._t('fontMedium'), type: 'radio', checked: s.fontSize === 21, click: () => this._updateSetting('fontSize', 21, true) },
              { label: this._t('fontLarge'), type: 'radio', checked: s.fontSize === 26, click: () => this._updateSetting('fontSize', 26, true) },
              { label: this._t('fontXLarge'), type: 'radio', checked: s.fontSize === 32, click: () => this._updateSetting('fontSize', 32, true) },
              { label: this._t('fontHuge'), type: 'radio', checked: s.fontSize === 40, click: () => this._updateSetting('fontSize', 40, true) }
            ]
          },
          {
            label: this._t('trayOpacity'),
            submenu: [
              { label: this._t('opacityLight'), type: 'radio', checked: s.opacity === 0.55, click: () => this._updateSetting('opacity', 0.55) },
              { label: this._t('opacityMedium'), type: 'radio', checked: s.opacity === 0.84, click: () => this._updateSetting('opacity', 0.84) },
              { label: this._t('opacityHigh'), type: 'radio', checked: s.opacity === 0.95, click: () => this._updateSetting('opacity', 0.95) }
            ]
          },
          {
            label: this._t('traySpeed'),
            submenu: [
              { label: this._t('speedSlow'), type: 'radio', checked: s.marqueeSpeed === 'slow', click: () => this._updateSetting('marqueeSpeed', 'slow') },
              { label: this._t('speedMedium'), type: 'radio', checked: s.marqueeSpeed === 'medium', click: () => this._updateSetting('marqueeSpeed', 'medium') },
              { label: this._t('speedFast'), type: 'radio', checked: s.marqueeSpeed === 'fast', click: () => this._updateSetting('marqueeSpeed', 'fast') }
            ]
          },
          { type: 'separator' },
          {
            label: this._t('trayPreferences'),
            submenu: [
              {
                label: this._t('prefTraditional'),
                type: 'checkbox',
                checked: s.convertTraditional,
                click: () => {
                  this._updateSetting('convertTraditional', !s.convertTraditional);
                  this._refetchCurrentLyrics(false);
                }
              },
              {
                label: this._t('toggleWordByWordTitle'),
                type: 'checkbox',
                checked: s.wordByWord,
                click: () => this._updateSetting('wordByWord', !s.wordByWord)
              },
              {
                label: this._t('prefTrackBadge'),
                type: 'checkbox',
                checked: s.showTrackBadge,
                click: () => this._updateSetting('showTrackBadge', !s.showTrackBadge, true)
              },
              {
                label: this._t('prefNextLine'),
                type: 'checkbox',
                checked: s.showNextLine,
                click: () => this._updateSetting('showNextLine', !s.showNextLine)
              },
              {
                label: this._t('prefHidePaused'),
                type: 'checkbox',
                checked: s.hideWhenPaused,
                click: () => {
                  this._updateSetting('hideWhenPaused', !s.hideWhenPaused);
                  this._updateVisibility();
                }
              },
              {
                label: this._t('toggleSmartHideTitle'),
                type: 'checkbox',
                checked: Boolean(s.hideWhenNotFound && s.filterNonMusic),
                click: () => this._setSmartHide(!(s.hideWhenNotFound && s.filterNonMusic))
              },
              {
                label: this._t('prefHideFullscreen'),
                type: 'checkbox',
                checked: s.hideWhenFullscreen,
                click: () => {
                  this._updateSetting('hideWhenFullscreen', !s.hideWhenFullscreen);
                  this._updateVisibility();
                }
              },
              {
                label: this._t('prefAutoMvSync'),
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
                label: this._t('prefAutoLaunch'),
                type: 'checkbox',
                checked: this._getAutoLaunchEnabled(),
                click: () => this._setAutoLaunchEnabled(!this._getAutoLaunchEnabled())
              },
              {
                label: this._t('prefAutoUpdate'),
                type: 'checkbox',
                checked: s.autoCheckUpdates,
                click: () => {
                  this._updateSetting('autoCheckUpdates', !s.autoCheckUpdates);
                  this._scheduleUpdateChecks();
                }
              }
            ]
          },
          {
            label: this._t('traySources'),
            submenu: (() => {
              const baseSources = process.platform === 'win32'
                ? ['Spotify', 'Edge', 'Chrome', 'Firefox', 'VLC', 'Apple Music', SYSTEM_SOURCE]
                : KNOWN_SOURCES;
              const activeSource = this.currentTrack ? this._normalizeSourceKey(this.currentTrack.source) : '';
              const list = activeSource && !baseSources.includes(activeSource)
                ? [...baseSources, activeSource]
                : baseSources;
              return list.map((src) => ({
                label: this._sourceLabel(src),
                type: 'checkbox',
                checked: !this._isSourceIgnored(src),
                click: () => this._toggleIgnoredSource(src)
              }));
            })()
          },
          {
            label: this._t('trayLanguage'),
            submenu: [
              {
                label: this._t('langAuto'),
                type: 'radio',
                checked: !s.language || s.language === 'auto',
                click: () => this._updateSetting('language', 'auto')
              },
              { type: 'separator' },
              ...SUPPORTED_LANGUAGES.map((l) => ({
                label: l.label,
                type: 'radio',
                checked: s.language === l.code,
                click: () => this._updateSetting('language', l.code)
              }))
            ]
          }
        ]
      }
    ];

    if (process.platform === 'darwin') {
      template.push({ type: 'separator' });
      const hasMc = this.monitor.hasMediaControl();
      template.push({
        label: hasMc ? this._t('macMediaControlOk') : this._t('macMediaControlHint'),
        enabled: !hasMc,
        click: () => {
          shell.openExternal('https://github.com/ungive/media-control');
        }
      });
    }

    template.push(
      { type: 'separator' },
      {
        label: this._t('trayCheckUpdate', { version: app.getVersion() }),
        click: () => this._checkForUpdates({ interactive: true })
      },
      {
        label: this._t('trayQuit'),
        click: () => app.quit()
      }
    );

    this.tray.setContextMenu(Menu.buildFromTemplate(template));
  }

  // One switch for "stay out of the way when it is not a song": hide when no lyrics are found and skip
  // non-music / long videos. The settings window shows the same switch, so the two can never disagree.
  _setSmartHide(enabled) {
    this.settings.hideWhenNotFound = enabled;
    this.settings.filterNonMusic = enabled;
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

  _updateSetting(key, value, relayout = false) {
    this.settings[key] = value;
    this._saveSettings();
    if (relayout) {
      this._applyWindowLayout();
    }
    this._rebuildTrayMenu();
    this._broadcastState();
    if (key === 'wordByWord' || key === 'visibleLines' || key === 'displayMode') {
      this._upgradeToWords(this._getEffectiveTrack());
    }
  }

  /** Short confirmation on the lyrics bar for actions whose effect is otherwise invisible. */
  _showOverlayNotice(text) {
    if (this.overlayWindow && !this.overlayWindow.isDestroyed()) {
      this.overlayWindow.webContents.send('overlay:notice', text);
    }
  }

  _togglePlayPause() {
    if (!this.monitor.togglePlayPause()) this._showOverlayNotice(this._t('playPauseFailed'));
  }

  _storeTrackOffset(track, sec) {
    const { stored, target } = this._trackOffsetKeys(track);
    // Re-added at the end: the list is trimmed from the front, so a song just adjusted is the last to go
    const { [stored]: _previous, ...others } = this.trackOffsets;
    this.trackOffsets = sec === 0 ? others : { ...others, [target]: sec };
    this._saveTrackOffsets();
  }

  _adjustOffset(delta) {
    const track = this._getEffectiveTrack();
    const next = Math.round((this._getCurrentTrackManualOffset() + delta) * 10) / 10;
    if (track) {
      this._storeTrackOffset(track, next);
      this._rebuildTrayMenu();
      this._broadcastState();
    } else {
      this._updateSetting('lyricOffsetSec', next);
    }
    this._showOverlayNotice(next === 0
      ? this._t('offsetZero')
      : this._t(next > 0 ? 'offsetEarlier' : 'offsetLater', { sec: Math.abs(next).toFixed(1) }));
  }

  _resetOffset() {
    const track = this._getEffectiveTrack();
    if (track) {
      this._storeTrackOffset(track, 0);
      this._rebuildTrayMenu();
      this._broadcastState();
    } else {
      this._updateSetting('lyricOffsetSec', 0);
    }
    this._showOverlayNotice(this._t('offsetZero'));
  }

  _cancelMvSync() {
    if (this.activeMvSyncController) {
      this.activeMvSyncController.abort();
      this.activeMvSyncController = null;
    }
    this.mvSyncStatus = 'none';
    this.mvSyncMap = null;
  }

  _cancelWords() {
    if (this.activeWordsController) this.activeWordsController.abort();
    this.activeWordsController = null;
    this.wordsNeedTimeline = false;
  }

  _findWords(track, base, { signal, bypassCache }) {
    return this.wordLyrics.find(track, base, { signal, bypassCache, convert: this.settings.convertTraditional ? toTraditional : undefined });
  }

  /**
   * Lyrics are on screen already. Replace line lyrics by word-by-word ones when there are any and they can be shown,
   * and plain lyrics in any case: the words bring the timing that was missing.
   */
  async _upgradeToWords(track, bypassCache = false) {
    this._cancelWords();
    const s = this.settings;
    const base = this.lyricsData;
    const isPlain = this.lyricsStatus === 'plain';
    if (!isPlain && (!s.wordByWord || s.displayMode !== 'synced')) return;
    if (!track || !base || (!isPlain && this.lyricsStatus !== 'synced') || base.wordCredit !== undefined) return;
    if (base.fromYouTubeCC) return; // timed by the video itself, words of the song would not fit
    if (!track.hasAccurateTimestamp) {
      this.wordsNeedTimeline = true;
      return;
    }

    const controller = new AbortController();
    this.activeWordsController = controller;
    try {
      const words = await this._findWords(track, isPlain ? null : base, { signal: controller.signal, bypassCache });
      if (controller.signal.aborted || this.lyricsData !== base || !words) return;
      this.lyricsData = { ...base, hasSynced: true, syncedLines: words.lines, wordCredit: words.credit };
      this.lyricsStatus = 'synced';
      this._rebuildTrayMenu();
      this._broadcastState();
      if (isPlain && !this.manualTrack) this._resolveMvSync(track, this.lyricsData, bypassCache);
    } catch (err) {
      // What is on screen stays. A source that is down is nothing to report.
      if (!controller.signal.aborted && !(err instanceof LyricsUnavailableError)) logFatalError('wordLyrics', err);
    }
  }

  async _resolveMvSync(track, lyricsData, bypassCache = false) {
    this._cancelMvSync();
    if (!this.settings.autoMvSync || this.manualTrack) return;
    if (lyricsData.fromYouTubeCC) return; // the video's own captions are already on its timeline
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
      // A manual search goes on in the background: nothing would start it again after showing the bar
      if (!this.manualTrack) this._stopLookup();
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
    if (this.settings.isVisible) this._upgradeToWords(this._getEffectiveTrack()); // hiding the bar cancelled it
  }

  // Side handles are only offered for the floating bar: the full-width style and full-screen lyrics have a fixed width.
  _canResizeOverlay() {
    return Boolean(this.isUnlockedForDrag && this.overlayWindow && !this.overlayWindow.isDestroyed()
      && this.settings.visualStyle !== 'fullWidthBar' && this.settings.visibleLines !== 'fullscreen');
  }

  _startOverlayResize(edge) {
    if (!this._canResizeOverlay() || (edge !== 'left' && edge !== 'right')) return;
    const b = this.overlayWindow.getBounds();
    const edgeX = edge === 'left' ? b.x : b.x + b.width;
    // Remember where inside the handle it was grabbed, so the bar does not jump on the first move.
    this.overlayResize = { edge, offset: edgeX - screen.getCursorScreenPoint().x };
  }

  _moveOverlayResize() {
    if (!this.overlayResize || !this._canResizeOverlay()) return;
    const b = this.overlayWindow.getBounds();
    const { edge, offset } = this.overlayResize;
    const next = resizeFromEdge(b, edge, screen.getCursorScreenPoint().x + offset, {
      keepCentered: this.settings.position !== 'custom',
      areaWidth: screen.getDisplayMatching(b).workArea.width
    });
    if (next.x !== b.x || next.width !== b.width) {
      this.overlayWindow.setBounds({ x: next.x, y: b.y, width: next.width, height: b.height }, false);
    }
  }

  _endOverlayResize() {
    if (!this.overlayResize) return;
    this.overlayResize = null;
    if (!this.overlayWindow || this.overlayWindow.isDestroyed()) return;
    const b = this.overlayWindow.getBounds();
    this.settings.customWidth = b.width;
    if (this.settings.position === 'custom') {
      this.settings.customBounds = { x: b.x, y: b.y };
    }
    this._saveSettings();
    this._applyWindowLayout();
  }

  _resetOverlayWidth() {
    if (!this._canResizeOverlay()) return;
    this.overlayResize = null;
    this.settings.customWidth = null;
    this._saveSettings();
    this._applyWindowLayout();
  }

  _toggleUnlockDrag() {
    this.overlayResize = null;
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
      this.shortcutOk = globalShortcut.register('CommandOrControl+Shift+L', () => {
        this._toggleVisible();
      });
    } catch (_) {
      this.shortcutOk = false;
    }
    try {
      this.playShortcutOk = globalShortcut.register('CommandOrControl+Alt+P', () => this._togglePlayPause());
    } catch (_) {
      this.playShortcutOk = false;
    }
    if (!this.shortcutOk || !this.playShortcutOk) {
      this._rebuildTrayMenu();
      this._broadcastState();
    }
  }

  _registerIpc() {
    ipcMain.handle('state:get', () => this._buildPayload());

    ipcMain.on('window:lock', () => {
      if (this.isUnlockedForDrag) {
        this._toggleUnlockDrag();
      }
    });

    // Width handles on the lyrics bar. The renderer only says which side; the cursor position is read here.
    ipcMain.on('overlay:resizeStart', (_event, edge) => this._startOverlayResize(edge));
    ipcMain.on('overlay:resizeMove', () => this._moveOverlayResize());
    ipcMain.on('overlay:resizeEnd', () => this._endOverlayResize());
    ipcMain.on('overlay:resizeReset', () => this._resetOverlayWidth());

    ipcMain.handle('lyrics:manualSearch', (_event, { title, artist }) => this._startManualSearch(title, artist));

    ipcMain.on('lyrics:clearManual', () => this._clearManualOverride());

    ipcMain.on('search:close', () => {
      if (this.searchWindow && !this.searchWindow.isDestroyed()) {
        this.searchWindow.close();
      }
    });

    ipcMain.handle('settings:set', (_event, { key, value, relayout }) => {
      if (Object.prototype.hasOwnProperty.call(DEFAULT_SETTINGS, key)) {
        this._updateSetting(key, sanitizeSetting(key, value), Boolean(relayout));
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

    ipcMain.handle('engine:status', async () => ({
      ...(await this.mvSyncService.checkAudioEngineStatus()),
      installing: Boolean(this.engineInstallPromise)
    }));

    ipcMain.handle('engine:install', () => this._installAudioEngine());

    // 設定中心依內容高度自動調整視窗（首次只顯示必要內容，展開「更多設定」才變高）
    ipcMain.on('welcome:fitHeight', (_event, contentHeight) => {
      const win = this.welcomeWindow;
      if (!win || win.isDestroyed() || !Number.isFinite(contentHeight)) return;
      const area = screen.getDisplayMatching(win.getBounds()).workArea;
      const height = Math.round(Math.max(240, Math.min(contentHeight, area.height - 60)));
      const [width, current] = win.getContentSize();
      if (height === current) return;
      win.setContentSize(width, height);
      const b = win.getBounds();
      const overflow = b.y + b.height - (area.y + area.height);
      if (overflow > 0) win.setPosition(b.x, Math.max(area.y, b.y - overflow));
    });

    ipcMain.on('welcome:close', () => {
      if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
        this.welcomeWindow.close();
      }
    });

    ipcMain.handle('update:check', () => this._checkForUpdates({ interactive: false }));

    ipcMain.handle('update:install', () => this._downloadAndInstallUpdate());

    ipcMain.on('shell:openExternal', (_event, url) => {
      if (typeof url === 'string' && /^https:\/\//i.test(url)) {
        shell.openExternal(url);
      }
    });
  }

  // 自動安裝與手動「重試」共用同一個進行中的安裝，避免同時下載兩份
  _installAudioEngine() {
    if (this.engineInstallPromise) return this.engineInstallPromise;
    const sendProgress = (progress) => {
      if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
        this.welcomeWindow.webContents.send('engine:progress', progress);
      }
    };
    this.engineInstallPromise = this.mvSyncService.installWindowsAudioEngine(sendProgress)
      .catch((err) => ({ ok: false, message: err ? err.message : '' }))
      .then((res) => {
        this.engineInstallPromise = null;
        if (res && res.ok && this.currentTrack && this.lyricsData?.hasSynced && !this.manualTrack) {
          this._resolveMvSync(this.currentTrack, this.lyricsData, true);
        }
        sendProgress({ done: true, ok: Boolean(res && res.ok), message: (res && res.message) || '' });
        return res;
      });
    return this.engineInstallPromise;
  }

  _openWelcomeWindow({ firstRun = false } = {}) {
    if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
      this.welcomeWindow.show();
      this.welcomeWindow.focus();
      return;
    }

    const iconPath = path.join(__dirname, '..', '..', 'assets', 'icon.png');
    this.welcomeWindow = new BrowserWindow({
      width: 575,
      height: firstRun ? 420 : 740,
      resizable: false,
      minimizable: true,
      maximizable: false,
      title: this._t('controlCenterTitle'),
      backgroundColor: '#0f141e',
      ...(fs.existsSync(iconPath) ? { icon: iconPath } : {}),
      webPreferences: {
        preload: path.join(__dirname, '..', 'preload', 'preload.js'),
        contextIsolation: true,
        nodeIntegration: false
      }
    });

    this.welcomeWindow.setMenuBarVisibility(false);
    this.welcomeWindow.loadFile(
      path.join(__dirname, '..', 'renderer', 'welcome.html'),
      firstRun ? { query: { first: '1' } } : undefined
    );
    this.welcomeWindow.webContents.on('did-finish-load', () => {
      this._broadcastState();
    });
    this.welcomeWindow.on('closed', () => {
      this.welcomeWindow = null;
    });
  }

  async _startManualSearch(title, artist) {
    const parsed = parseTrackMetadata(title || '', artist || '', { trustArtist: true });
    if (!parsed.title) return { ok: false, message: this._t('searchNeedTitle') };

    const manual = {
      isManual: true,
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
      source: this._t('manualSource'),
      capturedAt: Date.now(),
      hasAccurateTimestamp: false
    };

    this.manualTrack = manual;
    this.lookupRetries = 0;
    this.manualLockedKey = this._trackIdentityKey(this.currentTrack);
    this.currentTrackKey = `manual::${manual.artist}::${manual.title}`;
    this.settings.isVisible = true;
    this._saveSettings();
    this._updateVisibility();
    await this._loadLyricsForTrack(manual, true);
    return { ok: true, status: this.lyricsStatus };
  }

  _clearManualOverride() {
    this.manualTrack = null;
    this.currentTrackKey = '';
    if (this.currentTrack) {
      this._handleDetectedTrack(this.currentTrack);
    } else {
      this._stopLookup();
      this._cancelMvSync();
      this.lyricsStatus = 'idle';
      this.lyricsData = null;
      this._updateVisibility();
      this._rebuildTrayMenu();
      this._broadcastState();
    }
  }

  _openSearchWindow() {
    if (this.searchWindow && !this.searchWindow.isDestroyed()) {
      this.searchWindow.focus();
      return;
    }

    const iconPath = path.join(__dirname, '..', '..', 'assets', 'icon.png');
    this.searchWindow = new BrowserWindow({
      width: 440,
      height: 265,
      resizable: false,
      minimizable: false,
      maximizable: false,
      title: this._t('searchWindowTitle'),
      alwaysOnTop: true,
      backgroundColor: '#14171f',
      ...(fs.existsSync(iconPath) ? { icon: iconPath } : {}),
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
      // Manual lyrics stay for the song they were searched for; the next song is detected automatically again
      if (!manualLockReleased(this.manualLockedKey, this._trackIdentityKey(track))) return;
      this.manualTrack = null;
      this.currentTrackKey = '';
    }

    const newKey = this._trackIdentityKey(track);

    if (!track) {
      if (this.currentTrackKey !== '' || this.skippedReason !== null) {
        this._stopLookup();
        this._cancelMvSync();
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
      this._stopLookup();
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
    if (newKey !== this.forcedKey) this.forcedKey = null;
    if (this.settings.filterNonMusic && !this.forcedKey) {
      const check = isLikelyNonMusic(
        track.rawTitle || track.title,
        track.rawArtist || track.artist,
        track.duration,
        track.source
      );
      if (check.nonMusic) {
        this._stopLookup();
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
        this._stopLookup();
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
      this.lookupRetries = 0;
      this.lengthCorrections = 0;
      this._loadLyricsForTrack(track, false);
    } else if (track.duration && this.lengthCorrections < MAX_LENGTH_CORRECTIONS
      && (!this.lookupLength || Math.abs(this.lookupLength - track.duration) > SAME_LENGTH_SEC)) {
      this.lengthCorrections++;
      // Browsers may report the length a moment after the title, or that of the previous video first. It decides which recording fits and whether the
      // video needs MV sync, so what was found without it is checked now.
      const found = this.lyricsStatus === 'synced' && this.lyricsData;
      if (found && found.duration && Math.abs(found.duration - track.duration) <= SAME_LENGTH_SEC) {
        this.lookupLength = track.duration;
        this._resolveMvSync(track, found);
        this._broadcastState();
      } else {
        this._loadLyricsForTrack(track, false);
      }
    } else {
      // Same track: push updated elapsedTime / play state to renderer smoothly
      this._updateVisibility();
      this._broadcastState();
    }
    if (this.wordsNeedTimeline && track.hasAccurateTimestamp) this._upgradeToWords(track);
  }

  async _refetchCurrentLyrics(bypassCache) {
    const track = this._getEffectiveTrack();
    if (!track) return;
    // Allow user to force-fetch even if a track was auto-skipped as non-music
    this.skippedReason = null;
    this.currentTrackKey = this._trackIdentityKey(track);
    if (!this.manualTrack) this.forcedKey = this.currentTrackKey;
    await this._loadLyricsForTrack(track, bypassCache);
  }

  /** Stop the running lookup and everything that would still act on it later. */
  _stopLookup() {
    if (this.activeFetchController) {
      this.activeFetchController.abort();
      this.activeFetchController = null;
    }
    this._cancelWords();
    this._clearNotFoundNotice();
    clearTimeout(this.lookupRetryTimer);
    this.lookupRetryTimer = null;
  }

  /** A source was down: ask again by itself while the same song is still playing. */
  _scheduleLookupRetry(track) {
    const delay = LOOKUP_RETRY_MS[this.lookupRetries];
    if (delay === undefined) return;
    this.lookupRetryTimer = setTimeout(() => {
      this.lookupRetries++;
      this._loadLyricsForTrack(track, false);
    }, delay);
  }

  async _loadLyricsForTrack(track, bypassCache) {
    this._stopLookup();
    this._cancelMvSync();
    const controller = new AbortController();
    this.activeFetchController = controller;
    this.lookupLength = track.duration || null;

    this.lyricsStatus = 'searching';
    this.lyricsData = null;
    this._updateVisibility();
    this._rebuildTrayMenu();
    this._broadcastState();

    try {
      let unavailable = null; // a source was down, so "not found" is not certain
      const noteUnavailable = (err) => {
        if (!err || err.name !== 'LyricsUnavailableError') throw err;
        unavailable = err;
        return null;
      };
      let result = await this.lyricsService.fetchLyrics(track, {
        convertTraditional: this.settings.convertTraditional,
        bypassCache,
        signal: controller.signal
      }).catch(noteUnavailable);

      if (controller.signal.aborted) return;

      // Fallback: if LRCLIB has no lyrics for a YouTube MV, try the MV's own manual CC subtitles directly!
      if (!result && !unavailable && this.settings.autoMvSync && !this.manualTrack) {
        result = await this.mvSyncService.fetchYouTubeCaptionsFallback(track, {
          signal: controller.signal,
          convert: this.settings.convertTraditional ? toTraditional : undefined
        });
        if (controller.signal.aborted) return;
      }

      // Songs LRCLIB does not have may still be in the word-by-word collections
      if (!result) {
        const words = await this._findWords(track, null, { signal: controller.signal, bypassCache }).catch(noteUnavailable);
        if (controller.signal.aborted) return;
        if (words) result = { plainLines: [], hasPlain: false, duration: null, hasSynced: true, syncedLines: words.lines, wordCredit: words.credit };
        else if (unavailable) throw unavailable;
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
      // Another song took over: whatever went wrong here must not touch its lyrics
      if (controller.signal.aborted) return;
      this.lyricsStatus = 'notFound';
      this.lyricsData = null;
      if (err && err.name === 'LyricsUnavailableError') this._scheduleLookupRetry(track);
    }
    this.activeFetchController = null;

    if (this.lyricsStatus === 'notFound' && this.lookupRetries === 0) this._startNotFoundNotice(); // not again for every retry
    this._updateVisibility();
    this._rebuildTrayMenu();
    this._broadcastState();

    // Launch non-blocking MV auto-sync
    if (this.lyricsStatus === 'synced' && this.lyricsData && !this.manualTrack) {
      this._resolveMvSync(track, this.lyricsData, bypassCache);
    }
    this._upgradeToWords(track, bypassCache);
  }

  _buildPayload() {
    return {
      track: this._getShownTrack(),
      lyricsStatus: this.lyricsStatus,
      lyricsData: this.lyricsData,
      mvSyncMap: this.mvSyncMap,
      mvSyncStatus: this.mvSyncStatus,
      effectiveManualOffsetSec: this._getCurrentTrackManualOffset(),
      autoLaunchEnabled: this._getAutoLaunchEnabled(),
      appVersion: app.getVersion(),
      updateInfo: this.updateInfo,
      updateProgress: this.updateProgress,
      locale: this._lang(),
      i18n: getBundle(this._lang()),
      settings: this.settings,
      isUnlockedForDrag: this.isUnlockedForDrag,
      platform: process.platform,
      shortcutTaken: this.shortcutOk ? '' : SHORTCUT_LABEL
    };
  }

  _broadcastState() {
    const payload = this._buildPayload();
    if (this.overlayWindow && !this.overlayWindow.isDestroyed()) {
      this.overlayWindow.webContents.send('state:update', payload);
    }
    if (this.welcomeWindow && !this.welcomeWindow.isDestroyed()) {
      this.welcomeWindow.setTitle(this._t('controlCenterTitle'));
      this.welcomeWindow.webContents.send('state:update', payload);
    }
    if (this.searchWindow && !this.searchWindow.isDestroyed()) {
      this.searchWindow.setTitle(this._t('searchWindowTitle'));
      this.searchWindow.webContents.send('state:update', payload);
    }
  }

  cleanupTimers() {
    this._clearPauseHideTimer();
    this._stopLookup();
  }

  cleanup() {
    this.cleanupTimers();
    if (this.updateStartupTimer) clearTimeout(this.updateStartupTimer);
    if (this.updateIntervalTimer) clearInterval(this.updateIntervalTimer);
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
// Lets a debugger reach the running app when verifying behaviour by hand (never set in normal use)
if (process.env.LYRICSMARQUEE_DEBUG === '1') globalThis.__lyricsMarquee = instance;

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

module.exports = { LyricsMarqueeApp }; // for the tests; Electron ignores it
