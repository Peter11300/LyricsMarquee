<p align="center">
  <strong>🌐 Language:</strong>
  <a href="../README.md">繁體中文</a> ·
  <a href="README.en.md"><strong>English</strong></a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md">日本語</a>
</p>

# LyricsMarquee ♫ — Free Cross-Platform Floating Desktop Lyrics

Play music on **YouTube, Spotify, YouTube Music, or Apple Music** and enjoy synchronized floating lyrics on your desktop — automatically!  
**100% free, no login or API keys required, supports Windows & macOS, 4 built-in languages, 1–11 lines & full-screen scrolling lyrics, smart auto-hide when watching videos, and automatic YouTube Official MV sync.**

[![Download](https://img.shields.io/badge/Download%20Latest-Windows%20%26%20macOS-10b981?style=for-the-badge)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![CI](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml/badge.svg)](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

<p align="center">
  <img src="../assets/demo.en.gif" alt="LyricsMarquee Demo — Floating & Full-Screen Lyrics with YouTube MV Auto-Sync" width="840" />
</p>

---

## 📥 Easy Install (No Coding Required)

Go to the **[Releases Page](https://github.com/Peter11300/LyricsMarquee/releases/latest)** and pick your platform:

### 🪟 Windows 10 / 11
1. Download **`LyricsMarquee-Setup-2.1.0.exe`** (1-click installer, recommended; or grab `LyricsMarquee-2.1.0-win.zip` for portable use).
2. Double-click the installer (no admin prompt required). It creates a Desktop shortcut and opens the **Quick Control Center** automatically.
3. **If Windows SmartScreen shows "Windows protected your PC"**: This is normal for unsigned open-source apps. Click **More info → Run anyway**.
4. Play any song on Spotify, Chrome / Edge (YouTube / YouTube Music), or Apple Music — lyrics appear immediately!

### 🍎 macOS 13 or later (Apple Silicon M1–M4 & Intel)
> On macOS 11 or 12, download [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0).

1. Download the `.dmg` for your Mac (or install via Homebrew: `brew install --cask peter11300/tap/lyricsmarquee`):
   - **Apple Silicon (M1 / M2 / M3 / M4)**: **`LyricsMarquee-2.1.0-arm64.dmg`**
   - **Intel Mac**: **`LyricsMarquee-2.1.0-x64.dmg`**
2. Open the `.dmg` and drag **LyricsMarquee** into your **Applications** folder.
3. **First launch warning (unsigned app)**: Open **System Settings → Privacy & Security**, scroll down, and click **Open Anyway** (or Right-click the app → Open).
4. Allow Automation permission when prompted so LyricsMarquee can detect Spotify / Apple Music.
   - *(Optional tip for precise browser sync on macOS: install `brew install media-control`.)*

---

## ✨ Key Features

- **Multi-Language UI**: Auto-detects system language with instant switching between **English, 繁體中文, 简体中文, and 日本語**.
- **Flexible Layouts**: Switch between **1 / 2 / 3 / 5 / 7 / 11 lines** or **Full-Screen Scrolling Lyrics** (Apple Music / Spotify style), plus 3 visual themes (Frosted Glass, Full-Width Bar, Pure Transparent Text).
- **Zero-Distraction Overlay**: Click-through by default and never steals keyboard focus or interrupts IME typing.
- **Smart Video Auto-Hide**: Automatically hides during vlogs, tutorials, long videos (>12 min), fullscreen movies, or games. Press **`Ctrl + Shift + L`** (macOS: **`⌘ + ⇧ + L`**) anytime to toggle.
- **3-Layer Automatic YouTube MV Sync**: Automatically handles MV story intros and mid-song skits via **SponsorBlock**, **YouTube manual CC**, and **multi-chunk audio waveform alignment** (on Windows the sync components install themselves in the background on first launch; `brew install yt-dlp ffmpeg` on macOS).
- **Words light up as they are sung**: in one line, several lines or full screen, each word is colored as the singer reaches it, like karaoke. **Not every song has it**: only songs with word timing (about a quarter for now, more of the popular ones); others show whole lines; you can switch it off in the settings.
- **Make it yours**: six one-click color themes, or pick your own colors, background strength, corners, text weight and font with a live preview.
- **Put it where you want, as wide as you want**: choose "Move / Resize" in the settings, drag the bar anywhere, pull either side to change its width (double-click a side handle for automatic width), then lock it.
- **Auto-Updates & Launch at Startup**: Checks GitHub Releases automatically and upgrades with 1 click while preserving all settings and cached lyrics.

---

## ❓ FAQ

- **How do I reopen settings?** Double-click the **LyricsMarquee** desktop icon (Windows) or click the music note icon in the menu bar / system tray.
- **How do I uninstall?** On Windows, use **Settings → Apps → Installed apps → LyricsMarquee → Uninstall**. On macOS, drag LyricsMarquee from Applications to Trash.

## License

[MIT](../LICENSE)
