'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');

const REPO_OWNER = 'Peter11300';
const REPO_NAME = 'LyricsMarquee';
const LATEST_RELEASE_API = `https://api.github.com/repos/${REPO_OWNER}/${REPO_NAME}/releases/latest`;
const RELEASES_PAGE_URL = `https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/latest`;

/**
 * Parse a semver string like "v1.2.0" or "1.2.3-beta.1" into [major, minor, patch].
 */
function parseSemver(versionStr) {
  const cleaned = String(versionStr || '').trim().replace(/^v/i, '').split('-')[0];
  const parts = cleaned.split('.').map((n) => parseInt(n, 10));
  if (parts.length === 0 || parts.some((n) => Number.isNaN(n))) return [0, 0, 0];
  return [parts[0] || 0, parts[1] || 0, parts[2] || 0];
}

/**
 * Return true if candidateVersion is strictly newer than currentVersion.
 */
function isNewerVersion(candidateVersion, currentVersion) {
  const a = parseSemver(candidateVersion);
  const b = parseSemver(currentVersion);
  for (let i = 0; i < 3; i++) {
    if (a[i] > b[i]) return true;
    if (a[i] < b[i]) return false;
  }
  return false;
}

/**
 * Pick the best downloadable installer asset for the current platform.
 */
function pickInstallerAsset(assets = [], platform = process.platform, arch = process.arch) {
  if (!Array.isArray(assets) || assets.length === 0) return null;
  if (platform === 'win32') {
    const setupExe = assets.find((a) => a && /setup.*\.exe$/i.test(a.name || '') && a.browser_download_url);
    if (setupExe) return setupExe;
    const anyExe = assets.find((a) => a && /\.exe$/i.test(a.name || '') && a.browser_download_url);
    if (anyExe) return anyExe;
    return assets.find((a) => a && /-win\.zip$/i.test(a.name || '') && a.browser_download_url) || null;
  }
  if (platform === 'darwin') {
    const dmgs = assets.filter((a) => a && /\.dmg$/i.test(a.name || '') && a.browser_download_url);
    if (dmgs.length === 0) return null;
    if (arch === 'arm64') {
      return dmgs.find((a) => /arm64/i.test(a.name)) || dmgs.find((a) => /universal/i.test(a.name)) || dmgs[0];
    }
    return dmgs.find((a) => /x64|intel/i.test(a.name)) || dmgs.find((a) => !/arm64/i.test(a.name)) || dmgs[0];
  }
  return null;
}

class UpdateService {
  constructor(options = {}) {
    this.currentVersion = options.currentVersion || '1.0.0';
    this.userAgent = `LyricsMarquee/${this.currentVersion} (https://github.com/${REPO_OWNER}/${REPO_NAME})`;
    this.latestInfo = null;
  }

  async checkForUpdates({ signal } = {}) {
    try {
      const res = await fetch(LATEST_RELEASE_API, {
        headers: {
          'User-Agent': this.userAgent,
          'Accept': 'application/vnd.github+json'
        },
        signal
      });
      if (!res.ok) {
        return { ok: false, error: `HTTP ${res.status}`, hasUpdate: false, currentVersion: this.currentVersion };
      }

      const data = await res.json();
      const latestTag = String(data.tag_name || '').trim();
      const latestVersion = latestTag.replace(/^v/i, '');
      const hasUpdate = Boolean(latestVersion) && isNewerVersion(latestVersion, this.currentVersion);
      const asset = pickInstallerAsset(data.assets || [], process.platform, process.arch);

      const info = {
        ok: true,
        hasUpdate,
        currentVersion: this.currentVersion,
        latestVersion: latestVersion || this.currentVersion,
        tagName: latestTag || `v${this.currentVersion}`,
        releaseTitle: data.name || latestTag || 'New Release',
        releaseNotes: String(data.body || '').trim(),
        releaseUrl: data.html_url || RELEASES_PAGE_URL,
        installerAsset: asset
          ? {
              name: asset.name,
              size: asset.size || 0,
              downloadUrl: asset.browser_download_url,
              isWindowsExe: /\.exe$/i.test(asset.name || ''),
              isMacDmg: /\.dmg$/i.test(asset.name || '')
            }
          : null,
        checkedAt: Date.now()
      };

      this.latestInfo = info;
      return info;
    } catch (err) {
      if (err && err.name === 'AbortError') throw err;
      return {
        ok: false,
        error: err ? err.message : '網路連線失敗',
        hasUpdate: false,
        currentVersion: this.currentVersion
      };
    }
  }

  /**
   * Download the Windows Setup EXE to OS temp folder, verify MZ PE header, and return local path.
   */
  async downloadWindowsInstaller(asset, onProgress = () => {}) {
    if (!asset || !asset.downloadUrl || !asset.isWindowsExe) {
      throw new Error('找不到 Windows 安裝檔');
    }

    const safeName = path.basename(asset.name).replace(/[^A-Za-z0-9._-]/g, '_');
    const destPath = path.join(os.tmpdir(), safeName);

    const res = await fetch(asset.downloadUrl, {
      headers: { 'User-Agent': this.userAgent },
      redirect: 'follow'
    });
    if (!res.ok) {
      throw new Error(`下載失敗 (HTTP ${res.status})`);
    }

    const total = Number(res.headers.get('content-length') || asset.size || 0);
    const reader = res.body.getReader();
    const out = fs.createWriteStream(destPath);
    let received = 0;

    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        out.write(Buffer.from(value));
        received += value.byteLength;
        if (total > 0) {
          const pct = Math.min(99, Math.round((received / total) * 100));
          onProgress({ pct, received, total });
        }
      }
      await new Promise((resolve, reject) => {
        out.on('finish', resolve);
        out.on('error', reject);
        out.end();
      });

      // Verify downloaded file is a genuine Windows PE executable ("MZ") and > 1 MB
      const stat = fs.statSync(destPath);
      if (stat.size < 1024 * 1024) {
        throw new Error('下載檔案異常過小');
      }
      const fd = fs.openSync(destPath, 'r');
      const magic = Buffer.alloc(2);
      fs.readSync(fd, magic, 0, 2, 0);
      fs.closeSync(fd);
      if (magic[0] !== 0x4d || magic[1] !== 0x5a) {
        throw new Error('下載檔案格式驗證失敗');
      }

      onProgress({ pct: 100, received: stat.size, total: stat.size });
      return destPath;
    } catch (err) {
      out.destroy();
      try { fs.unlinkSync(destPath); } catch (_) {}
      throw err;
    }
  }

  /**
   * Download macOS DMG to OS temp folder and verify non-empty payload.
   */
  async downloadMacDmg(asset, onProgress = () => {}) {
    if (!asset || !asset.downloadUrl || !asset.isMacDmg) {
      throw new Error('macOS DMG asset not found');
    }

    const safeName = path.basename(asset.name).replace(/[^A-Za-z0-9._-]/g, '_');
    const destPath = path.join(os.tmpdir(), safeName);

    const res = await fetch(asset.downloadUrl, {
      headers: { 'User-Agent': this.userAgent },
      redirect: 'follow'
    });
    if (!res.ok) {
      throw new Error(`Download failed (HTTP ${res.status})`);
    }

    const total = Number(res.headers.get('content-length') || asset.size || 0);
    const reader = res.body.getReader();
    const out = fs.createWriteStream(destPath);
    let received = 0;

    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        out.write(Buffer.from(value));
        received += value.byteLength;
        if (total > 0) {
          const pct = Math.min(99, Math.round((received / total) * 100));
          onProgress({ pct, received, total });
        }
      }
      await new Promise((resolve, reject) => {
        out.on('finish', resolve);
        out.on('error', reject);
        out.end();
      });

      const stat = fs.statSync(destPath);
      if (stat.size < 1024 * 1024) {
        throw new Error('Downloaded DMG is unexpectedly small');
      }

      onProgress({ pct: 100, received: stat.size, total: stat.size });
      return destPath;
    } catch (err) {
      out.destroy();
      try { fs.unlinkSync(destPath); } catch (_) {}
      throw err;
    }
  }
}

module.exports = {
  UpdateService,
  parseSemver,
  isNewerVersion,
  pickInstallerAsset,
  RELEASES_PAGE_URL
};
