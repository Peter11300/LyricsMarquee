'use strict';

const { EventEmitter } = require('events');
const { execFile, spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const { parseTrackMetadata, isMusicPlayer } = require('./trackParser');

const MUSIC_URL_MARKERS = [
  'music.youtube.com',
  'youtube.com/watch',
  'open.spotify.com',
  'soundcloud.com',
  'play.kkbox.com',
  'music.apple.com',
  'bilibili.com/video'
];

function execFileAsync(cmd, args, timeoutMs = 2500) {
  return new Promise((resolve) => {
    try {
      execFile(cmd, args, { timeout: timeoutMs, maxBuffer: 1024 * 512 }, (err, stdout) => {
        if (err) return resolve(null);
        resolve(stdout ? stdout.toString('utf8').trim() : '');
      });
    } catch (_) {
      resolve(null);
    }
  });
}

// Stored in users' settings as the id of "any other player"; shown translated (sourceSystem)
const SYSTEM_SOURCE = '系統播放';

function mapSourceName(rawId = '') {
  const id = String(rawId).toLowerCase();
  if (id.includes('spotify')) return 'Spotify';
  if (id.includes('apple') && id.includes('music')) return 'Apple Music';
  if (id.includes('chrome')) return 'Chrome';
  if (id.includes('msedge') || id.includes('edge')) return 'Edge';
  if (id.includes('safari')) return 'Safari';
  if (id.includes('arc') || id.includes('thebrowser')) return 'Arc';
  if (id.includes('brave')) return 'Brave';
  if (id.includes('firefox')) return 'Firefox';
  if (id.includes('vlc')) return 'VLC';
  return SYSTEM_SOURCE;
}

// Pressing play / pause a second time soon after brings back what the first press paused, even when another player is
// still running and has taken its place on the lyrics bar. The same as $undoSeconds in windowsGsmtc.ps1.
const UNDO_PAUSE_MS = 10_000;

function findMediaControlBinary() {
  const candidates = [
    '/opt/homebrew/bin/media-control',
    '/usr/local/bin/media-control',
    '/usr/bin/media-control'
  ];
  for (const bin of candidates) {
    if (fs.existsSync(bin)) return bin;
  }
  return null;
}

class MediaMonitor extends EventEmitter {
  constructor(options = {}) {
    super();
    this.pollIntervalMs = options.pollIntervalMs || 1000;
    this.timer = null;
    this.isPolling = false;
    this.platform = process.platform;
    this.mediaControlPath = this.platform === 'darwin' ? findMediaControlBinary() : null;
    this.winProc = null;
    this.winBuffer = '';
    this.lastTrack = null;
    this.pausedOnMac = null; // { command, at } of the last pause
    this.isFullscreen = false;
    this.scriptsDir = options.scriptsDir || __dirname;
  }

  hasMediaControl() {
    if (this.platform !== 'darwin') return false;
    this.mediaControlPath = findMediaControlBinary();
    return Boolean(this.mediaControlPath);
  }

  /**
   * Play or pause the player whose song is shown. Windows: the worker toggles the session it last reported.
   * macOS: Spotify and Music are told directly, anything else through media-control when it is installed.
   * @returns {boolean} whether the request could be sent
   */
  togglePlayPause() {
    if (this.platform === 'win32') {
      if (!this.winProc || !this.winProc.stdin || !this.winProc.stdin.writable) return false;
      this.winProc.stdin.write('toggle\n');
      return true;
    }
    if (this.platform !== 'darwin') return false;
    const undo = this.pausedOnMac && Date.now() - this.pausedOnMac.at < UNDO_PAUSE_MS;
    const command = undo ? this.pausedOnMac.command : this._macToggleCommand();
    this.pausedOnMac = command && !undo && this.lastTrack && this.lastTrack.isPlaying ? { command, at: Date.now() } : null;
    if (!command) return false;
    this._run(...command);
    return true;
  }

  /** [program, arguments] that plays or pauses the player whose song is shown, null when there is no way to tell it */
  _macToggleCommand() {
    const app = { Spotify: 'Spotify', 'Apple Music': 'Music' }[this.lastTrack && this.lastTrack.source];
    // "is running": telling a closed program anything would start it
    if (app) return ['/usr/bin/osascript', ['-e', `if application "${app}" is running then tell application "${app}" to playpause`]];
    return this.mediaControlPath ? [this.mediaControlPath, ['toggle-play-pause']] : null;
  }

  _run(cmd, args) {
    execFile(cmd, args, { timeout: 3000 }, () => {}); // ponytail: fire and forget, the next poll shows whether it worked
  }

  start() {
    this.stopped = false;
    if (this.platform === 'win32') {
      this._startWindowsWorker();
      return;
    }
    if (this.timer) return;
    this._pollMac();
    this.timer = setInterval(() => this._pollMac(), this.pollIntervalMs);
  }

  stop() {
    this.stopped = true;
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
    if (this.winProc) {
      try {
        this.winProc.kill();
      } catch (_) {}
      this.winProc = null;
    }
  }

  // =========================================================================
  // Windows 10/11 GSMTC persistent worker
  // =========================================================================
  _startWindowsWorker() {
    if (this.winProc) return;

    // Support both dev path and electron-builder extraResources path
    let scriptPath = path.join(this.scriptsDir, 'windowsGsmtc.ps1');
    if (process.resourcesPath) {
      const packaged = path.join(process.resourcesPath, 'windowsGsmtc.ps1');
      if (fs.existsSync(packaged)) {
        scriptPath = packaged;
      }
    }

    const ps = spawn(
      'powershell.exe',
      ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', scriptPath],
      { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] } // stdin carries play / pause requests
    );
    this.winProc = ps;
    ps.stdin.on('error', () => {}); // the worker died: it is restarted below
    this.winBuffer = '';

    ps.stdout.setEncoding('utf8');
    ps.stdout.on('data', (chunk) => {
      this.winBuffer += chunk;
      let idx;
      while ((idx = this.winBuffer.indexOf('\n')) >= 0) {
        const line = this.winBuffer.slice(0, idx).trim();
        this.winBuffer = this.winBuffer.slice(idx + 1);
        if (!line) continue;
        this._handleWindowsPayload(line);
      }
    });

    ps.on('error', () => {
      this.winProc = null;
    });

    ps.on('exit', () => {
      this.winProc = null;
      // Auto-restart after 3 seconds if unexpectedly closed
      setTimeout(() => {
        if (!this.stopped && !this.winProc && this.platform === 'win32') {
          this._startWindowsWorker();
        }
      }, 3000);
    });
  }

  _handleWindowsPayload(jsonLine) {
    try {
      const data = JSON.parse(jsonLine);
      if (typeof data.isFullscreen === 'boolean' && data.isFullscreen !== this.isFullscreen) {
        this.isFullscreen = data.isFullscreen;
        this.emit('fullscreen', this.isFullscreen);
      }

      if (data.empty || data.error || !data.title) {
        this._emitTrack(null);
        return;
      }

      const parsed = parseTrackMetadata(data.title, data.artist, { trustArtist: isMusicPlayer(mapSourceName(data.sourceApp)) });
      const capturedAt = data.timestamp ? Date.parse(data.timestamp) || Date.now() : Date.now();
      const hasElapsed = typeof data.elapsedTime === 'number' && !Number.isNaN(data.elapsedTime);
      const hasDuration = typeof data.duration === 'number' && data.duration > 0;

      const track = {
        rawTitle: data.title,
        rawArtist: data.artist || '',
        title: parsed.title,
        artist: parsed.artist,
        alternates: parsed.alternates,
        album: data.album || '',
        duration: hasDuration ? data.duration : null,
        elapsedTime: hasElapsed ? Math.max(0, data.elapsedTime) : null,
        isPlaying: Boolean(data.isPlaying),
        playbackRate: typeof data.playbackRate === 'number' ? data.playbackRate : (data.isPlaying ? 1 : 0),
        source: mapSourceName(data.sourceApp),
        capturedAt,
        hasAccurateTimestamp: hasElapsed && hasDuration
      };
      this._emitTrack(track);
    } catch (_) {
      // Ignore malformed chunk
    }
  }

  // =========================================================================
  // macOS Multi-Source Polling (media-control + Spotify + Music + Browsers)
  // =========================================================================
  async _pollMac() {
    if (this.isPolling) return;
    this.isPolling = true;
    try {
      const candidates = [];

      // 1. Check media-control (auto-detect if installed while app is running!)
      if (!this.mediaControlPath) {
        this.mediaControlPath = findMediaControlBinary();
      }
      let mcTrack = null;
      if (this.mediaControlPath) {
        mcTrack = await this._queryMediaControl();
        if (mcTrack) {
          if (mcTrack.isPlaying) {
            this._emitTrack(mcTrack);
            return;
          }
          candidates.push(mcTrack);
        }
      }

      // Inspect currently running apps WITHOUT launching anything
      const running = await this._getRunningMacApps();

      // 2. Spotify Desktop (exact AppleScript timestamps!)
      if (running.has('Spotify')) {
        const sp = await this._querySpotifyMac();
        if (sp) {
          if (sp.isPlaying) {
            this._emitTrack(sp);
            return;
          }
          candidates.push(sp);
        }
      }

      // 3. Apple Music (exact AppleScript timestamps!)
      if (running.has('Music')) {
        const am = await this._queryAppleMusicMac();
        if (am) {
          if (am.isPlaying) {
            this._emitTrack(am);
            return;
          }
          candidates.push(am);
        }
      }

      // 4. Browsers (Google Chrome, Microsoft Edge, Arc, Brave, Safari)
      // When media-control is installed, never trust unverified browser tab title as "playing"
      // because media-control already gives the true system playing/paused state.
      const browserList = [
        { proc: 'Google Chrome', appName: 'Google Chrome', source: 'Chrome', engine: 'chromium' },
        { proc: 'Microsoft Edge', appName: 'Microsoft Edge', source: 'Edge', engine: 'chromium' },
        { proc: 'Arc', appName: 'Arc', source: 'Arc', engine: 'chromium' },
        { proc: 'Brave Browser', appName: 'Brave Browser', source: 'Brave', engine: 'chromium' },
        { proc: 'Safari', appName: 'Safari', source: 'Safari', engine: 'safari' }
      ];

      for (const browser of browserList) {
        if (!running.has(browser.proc)) continue;
        const bt = await this._queryBrowserMac(browser, { trustUnverifiedPlaying: !this.mediaControlPath });
        if (bt) {
          if (bt.isPlaying) {
            this._emitTrack(bt);
            return;
          }
          candidates.push(bt);
        }
      }

      // Fall back to first paused candidate if any, else null
      this._emitTrack(candidates[0] || null);
    } finally {
      this.isPolling = false;
    }
  }

  async _getRunningMacApps() {
    const out = await execFileAsync('/bin/ps', ['-ax', '-o', 'comm='], 1500);
    const set = new Set();
    if (!out) return set;
    for (const line of out.split('\n')) {
      if (line.includes('/Spotify.app/')) set.add('Spotify');
      else if (line.includes('/Music.app/')) set.add('Music');
      else if (line.includes('/Google Chrome.app/')) set.add('Google Chrome');
      else if (line.includes('/Microsoft Edge.app/')) set.add('Microsoft Edge');
      else if (line.includes('/Arc.app/')) set.add('Arc');
      else if (line.includes('/Brave Browser.app/')) set.add('Brave Browser');
      else if (line.includes('/Safari.app/')) set.add('Safari');
    }
    return set;
  }

  async _queryMediaControl() {
    if (!this.mediaControlPath) return null;
    const out = await execFileAsync(this.mediaControlPath, ['get'], 1500);
    if (!out || out === 'null') return null;
    try {
      const data = JSON.parse(out);
      if (!data || !data.title) return null;
      const parsed = parseTrackMetadata(data.title, data.artist || '', { trustArtist: isMusicPlayer(mapSourceName(data.bundleIdentifier || data.processIdentifier || '')) });
      const capturedAt = data.timestamp ? Date.parse(data.timestamp) || Date.now() : Date.now();
      const hasElapsed = typeof data.elapsedTime === 'number' && !Number.isNaN(data.elapsedTime);
      const hasDuration = typeof data.duration === 'number' && data.duration > 0;
      const isPlaying = typeof data.playing === 'boolean'
        ? data.playing
        : (typeof data.playbackRate === 'number' ? data.playbackRate > 0 : false);

      return {
        rawTitle: data.title,
        rawArtist: data.artist || '',
        title: parsed.title,
        artist: parsed.artist,
        alternates: parsed.alternates,
        album: data.album || '',
        duration: hasDuration ? data.duration : null,
        elapsedTime: hasElapsed ? Math.max(0, data.elapsedTime) : null,
        isPlaying,
        playbackRate: typeof data.playbackRate === 'number' ? data.playbackRate : (isPlaying ? 1 : 0),
        source: mapSourceName(data.bundleIdentifier || data.processIdentifier || ''),
        capturedAt,
        hasAccurateTimestamp: hasElapsed
      };
    } catch (_) {
      return null;
    }
  }

  async _querySpotifyMac() {
    const script = `
      tell application "Spotify"
        set pState to (player state as string)
        if pState is "stopped" then return ""
        set tName to name of current track
        set tArtist to artist of current track
        set tAlbum to album of current track
        set tDur to duration of current track
        set tPos to player position
        return pState & "|||" & tName & "|||" & tArtist & "|||" & tAlbum & "|||" & (tDur as string) & "|||" & (tPos as string)
      end tell
    `;
    const out = await execFileAsync('/usr/bin/osascript', ['-e', script], 1500);
    if (!out) return null;
    const parts = out.split('|||');
    if (parts.length < 6) return null;
    const [state, rawTitle, rawArtist, album, durMsStr, posStr] = parts;
    if (!rawTitle) return null;

    const durationSec = Number(durMsStr) > 1000 ? Number(durMsStr) / 1000 : Number(durMsStr) || null;
    const elapsedSec = Number(posStr);
    const parsed = parseTrackMetadata(rawTitle, rawArtist, { trustArtist: true });

    return {
      rawTitle,
      rawArtist,
      title: parsed.title,
      artist: parsed.artist,
      alternates: parsed.alternates,
      album: album || '',
      duration: durationSec,
      elapsedTime: Number.isFinite(elapsedSec) ? Math.max(0, elapsedSec) : null,
      isPlaying: state === 'playing',
      playbackRate: state === 'playing' ? 1 : 0,
      source: 'Spotify',
      capturedAt: Date.now(),
      hasAccurateTimestamp: Number.isFinite(elapsedSec)
    };
  }

  async _queryAppleMusicMac() {
    const script = `
      tell application "Music"
        set pState to (player state as string)
        if pState is "stopped" then return ""
        set tName to name of current track
        set tArtist to artist of current track
        set tAlbum to album of current track
        set tDur to duration of current track
        set tPos to player position
        return pState & "|||" & tName & "|||" & tArtist & "|||" & tAlbum & "|||" & (tDur as string) & "|||" & (tPos as string)
      end tell
    `;
    const out = await execFileAsync('/usr/bin/osascript', ['-e', script], 1500);
    if (!out) return null;
    const parts = out.split('|||');
    if (parts.length < 6) return null;
    const [state, rawTitle, rawArtist, album, durStr, posStr] = parts;
    if (!rawTitle) return null;

    const durationSec = Number(durStr) || null;
    const elapsedSec = Number(posStr);
    const parsed = parseTrackMetadata(rawTitle, rawArtist, { trustArtist: true });

    return {
      rawTitle,
      rawArtist,
      title: parsed.title,
      artist: parsed.artist,
      alternates: parsed.alternates,
      album: album || '',
      duration: durationSec,
      elapsedTime: Number.isFinite(elapsedSec) ? Math.max(0, elapsedSec) : null,
      isPlaying: state === 'playing',
      playbackRate: state === 'playing' ? 1 : 0,
      source: 'Apple Music',
      capturedAt: Date.now(),
      hasAccurateTimestamp: Number.isFinite(elapsedSec)
    };
  }

  async _queryBrowserMac(browser, options = {}) {
    const trustUnverifiedPlaying = options.trustUnverifiedPlaying !== false;
    // JS snippet that safely extracts active <video>/<audio> + MediaSession metadata
    const jsPayload = `(function(){var m=document.querySelector('video,audio');var ms=(navigator.mediaSession&&navigator.mediaSession.metadata)?navigator.mediaSession.metadata:null;return JSON.stringify({hasMedia:!!m,paused:m?!!m.paused:null,time:m&&isFinite(m.currentTime)?m.currentTime:null,dur:m&&isFinite(m.duration)?m.duration:null,rate:m&&isFinite(m.playbackRate)?m.playbackRate:1,msTitle:ms&&ms.title?ms.title:'',msArtist:ms&&ms.artist?ms.artist:''});})();`;

    const escapedJs = jsPayload.replace(/\\/g, '\\\\').replace(/"/g, '\\"');

    let script;
    if (browser.engine === 'safari') {
      script = `
        tell application "Safari"
          if (count of windows) is 0 then return ""
          set fallbackMatch to ""
          repeat with w in windows
            try
              set ct to current tab of w
              set cu to URL of ct
              set ctt to name of ct
              if cu contains "youtube.com/watch" or cu contains "music.youtube.com" or cu contains "open.spotify.com" or cu contains "soundcloud.com" or cu contains "play.kkbox.com" or cu contains "music.apple.com" or cu contains "bilibili.com/video" then
                set jsRes to ""
                try
                  set jsRes to do JavaScript "${escapedJs}" in ct
                end try
                if jsRes contains "\\"paused\\":false" then
                  return ctt & "|||" & cu & "|||" & jsRes
                end if
                if fallbackMatch is "" then
                  set fallbackMatch to ctt & "|||" & cu & "|||" & jsRes
                end if
              end if
            end try
          end repeat
          repeat with w in windows
            repeat with t in tabs of w
              try
                set u to URL of t
                set tt to name of t
                if u contains "youtube.com/watch" or u contains "music.youtube.com" or u contains "open.spotify.com" or u contains "soundcloud.com" or u contains "play.kkbox.com" or u contains "music.apple.com" or u contains "bilibili.com/video" then
                  set jsRes to ""
                  try
                    set jsRes to do JavaScript "${escapedJs}" in t
                  end try
                  if jsRes contains "\\"paused\\":false" then
                    return tt & "|||" & u & "|||" & jsRes
                  end if
                  if fallbackMatch is "" then
                    set fallbackMatch to tt & "|||" & u & "|||" & jsRes
                  end if
                end if
              end try
            end repeat
          end repeat
          return fallbackMatch
        end tell
      `;
    } else {
      // Chromium family (Chrome, Edge, Arc, Brave): check active tab of each window FIRST!
      script = `
        tell application "${browser.appName}"
          if (count of windows) is 0 then return ""
          set fallbackMatch to ""
          repeat with w in windows
            try
              set atab to active tab of w
              set au to URL of atab
              set att to title of atab
              if au contains "youtube.com/watch" or au contains "music.youtube.com" or au contains "open.spotify.com" or au contains "soundcloud.com" or au contains "play.kkbox.com" or au contains "music.apple.com" or au contains "bilibili.com/video" then
                set jsRes to ""
                try
                  set jsRes to execute atab javascript "${escapedJs}"
                end try
                if jsRes contains "\\"paused\\":false" then
                  return att & "|||" & au & "|||" & jsRes
                end if
                if fallbackMatch is "" then
                  set fallbackMatch to att & "|||" & au & "|||" & jsRes
                end if
              end if
            end try
          end repeat
          repeat with w in windows
            repeat with t in tabs of w
              try
                set u to URL of t
                set tt to title of t
                if u contains "youtube.com/watch" or u contains "music.youtube.com" or u contains "open.spotify.com" or u contains "soundcloud.com" or u contains "play.kkbox.com" or u contains "music.apple.com" or u contains "bilibili.com/video" then
                  set jsRes to ""
                  try
                    set jsRes to execute t javascript "${escapedJs}"
                  end try
                  if jsRes contains "\\"paused\\":false" then
                    return tt & "|||" & u & "|||" & jsRes
                  end if
                  if fallbackMatch is "" then
                    set fallbackMatch to tt & "|||" & u & "|||" & jsRes
                  end if
                end if
              end try
            end repeat
          end repeat
          return fallbackMatch
        end tell
      `;
    }

    const out = await execFileAsync('/usr/bin/osascript', ['-e', script], 1800);
    if (!out) return null;
    const parts = out.split('|||');
    if (parts.length < 2) return null;

    const tabTitle = (parts[0] || '').trim();
    const tabUrl = (parts[1] || '').trim();
    const jsRaw = (parts[2] || '').trim();

    if (!tabTitle || !MUSIC_URL_MARKERS.some((m) => tabUrl.includes(m))) {
      return null;
    }

    // Ignore bare homepages with generic titles
    if (/^(YouTube|YouTube Music|Spotify|SoundCloud|KKBOX|Apple Music)$/i.test(tabTitle)) {
      return null;
    }

    let jsInfo = null;
    if (jsRaw && jsRaw.startsWith('{')) {
      try {
        jsInfo = JSON.parse(jsRaw);
      } catch (_) {}
    }

    const rawTitle = (jsInfo && jsInfo.msTitle) ? jsInfo.msTitle : tabTitle;
    const rawArtist = (jsInfo && jsInfo.msArtist) ? jsInfo.msArtist : '';
    const parsed = parseTrackMetadata(rawTitle, rawArtist);

    const hasJsTime = jsInfo && jsInfo.hasMedia && typeof jsInfo.time === 'number';
    const isPlaying = jsInfo && jsInfo.hasMedia && typeof jsInfo.paused === 'boolean'
      ? !jsInfo.paused
      : trustUnverifiedPlaying;

    const platformTag = tabUrl.includes('music.youtube.com')
      ? `${browser.source} (YT Music)`
      : tabUrl.includes('youtube.com')
        ? `${browser.source} (YouTube)`
        : tabUrl.includes('spotify.com')
          ? `${browser.source} (Spotify Web)`
          : browser.source;

    return {
      rawTitle,
      rawArtist,
      title: parsed.title,
      artist: parsed.artist,
      alternates: parsed.alternates,
      album: '',
      duration: (jsInfo && typeof jsInfo.dur === 'number' && jsInfo.dur > 0) ? jsInfo.dur : null,
      elapsedTime: hasJsTime ? Math.max(0, jsInfo.time) : null,
      isPlaying,
      playbackRate: (jsInfo && typeof jsInfo.rate === 'number') ? jsInfo.rate : (isPlaying ? 1 : 0),
      source: platformTag,
      capturedAt: Date.now(),
      hasAccurateTimestamp: Boolean(hasJsTime)
    };
  }

  _emitTrack(track) {
    this.lastTrack = track;
    this.emit('track', track);
  }
}

module.exports = {
  MediaMonitor,
  SYSTEM_SOURCE
};
