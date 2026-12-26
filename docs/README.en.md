<p align="center">
  <strong>🌐 Language:</strong>
  <a href="../README.md">繁體中文</a> ·
  <a href="README.en.md"><strong>English</strong></a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md">日本語</a>
</p>

# LyricsMarquee ♫ — Free Cross-Platform Floating Desktop Lyrics

Play music on **YouTube, Spotify, YouTube Music, or Apple Music** and enjoy synchronized floating lyrics on your desktop — automatically!  
**100% free, no login or API keys required, supports Windows & macOS, 4 built-in languages, 1–11 lines & full-screen scrolling lyrics, smart auto-hide when watching videos, and automatic YouTube Official MV sync. A 2–3 MB download that is small enough to leave running all day.**

👉 **[Website: demo video and step-by-step setup](https://peter11300.github.io/LyricsMarquee/en/)**

[![Download](https://img.shields.io/badge/Download%20Latest-Windows%20%26%20macOS-10b981?style=for-the-badge)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![Version](https://img.shields.io/github/v/release/Peter11300/LyricsMarquee?label=version&color=10b981)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![CI](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml/badge.svg)](https://github.com/Peter11300/LyricsMarquee/actions/workflows/rust.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](../LICENSE)

<p align="center">
  <img src="../assets/demo.en.gif" alt="LyricsMarquee Demo — Floating & Full-Screen Lyrics with YouTube MV Auto-Sync" width="840" />
</p>

---

## 📥 Easy Install (No Coding Required)

Go to the **[Releases Page](https://github.com/Peter11300/LyricsMarquee/releases/latest)** and pick your platform:

### 🪟 Windows 10 / 11
1. Download **`LyricsMarquee-Setup-2.4.0.exe`** (1-click installer, recommended; or grab `LyricsMarquee-2.4.0-win.zip` for portable use).
2. Double-click the installer (no admin prompt required). It creates a Desktop shortcut and opens the **Quick Control Center** automatically.
3. **If Windows SmartScreen shows "Windows protected your PC"**: This is normal for unsigned open-source apps. Click **More info → Run anyway**.
4. Play any song on Spotify, Chrome / Edge (YouTube / YouTube Music), or Apple Music — lyrics appear immediately!

### 🍎 macOS 13 or later (Apple Silicon & Intel)
> On macOS 11 or 12, download [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0).

1. Download the `.dmg` for your Mac (or install via Homebrew: `brew install --cask peter11300/tap/lyricsmarquee`):
   - **Apple Silicon (M1 or later)**: **`LyricsMarquee-2.4.0-arm64.dmg`**
   - **Intel Mac**: **`LyricsMarquee-2.4.0-x64.dmg`**
2. Open the `.dmg` and drag **LyricsMarquee** into your **Applications** folder.
3. **First launch warning (unsigned app)**: Open **System Settings → Privacy & Security**, scroll down, and click **Open Anyway** (on macOS 13 and 14 you can also right-click the app → Open).
4. Allow Automation permission when prompted so LyricsMarquee can detect Spotify / Apple Music.
   - *(Optional tip for precise browser sync on macOS: install `brew install media-control`.)*

---

## ✨ Key Features

- **Light**: written in Rust, it draws the lyrics itself instead of bringing a whole browser along. On Windows, playing a song with five lines of lyrics takes less than 20 MB of memory and 1–2% of one processor core ([how it was measured, and the numbers for Mac](../rust/README.md), in Chinese).
- **Multi-Language UI**: Auto-detects system language with instant switching between **English, 繁體中文, 简体中文, and 日本語**.
- **Flexible Layouts**: Switch between **1 / 2 / 3 / 5 / 7 / 11 lines** or **Full-Screen Scrolling Lyrics** (Apple Music / Spotify style), plus 3 visual themes (Frosted Glass, Full-Width Bar, Pure Transparent Text).
- **Zero-Distraction Overlay**: Click-through by default and never steals keyboard focus or interrupts IME typing.
- **Smart Video Auto-Hide**: Automatically hides during vlogs, tutorials, long videos (>12 min), fullscreen movies, or games. Press **`Ctrl + Shift + L`** (macOS: **`⇧⌘L`**) anytime to toggle.
- **Control the player from anywhere**: play / pause with **`Ctrl + Alt + P`** (macOS: **`⌥⌘P`**), previous song with **`Ctrl + Alt + PageUp`** (**`⌥⌘,`**), next song with **`Ctrl + Alt + PageDown`** (**`⌥⌘.`**), or use the menu of the icon. When a player does not support it, the lyrics bar says so. Every shortcut can be changed, switched off or set back in "More settings → Shortcuts".
- **3-Layer Automatic YouTube MV Sync**: Automatically handles MV story intros and mid-song skits via **SponsorBlock**, **YouTube manual CC**, and **multi-chunk audio waveform alignment** (on Windows the sync components install themselves in the background on first launch; `brew install yt-dlp` on macOS).
- **Words light up as they are sung**: in one line, several lines or full screen, each word is colored as the singer reaches it, like karaoke. **Not every song has it**: only songs with word timing (about a quarter for now, more of the popular ones); others show whole lines; you can switch it off in the settings.
- **Make it yours**: six one-click color themes, or pick your own colors, background strength, corners, text weight and font with a live preview.
- **Put it where you want, as wide as you want**: choose "Move / Resize" in the settings, drag the bar anywhere, pull either side to change its width (double-click a side handle for automatic width), then lock it.
- **Auto-Updates & Launch at Startup**: Checks GitHub Releases automatically and upgrades with 1 click while preserving all settings and cached lyrics.

---

## ❓ FAQ

- **How do I reopen settings?** Double-click the **LyricsMarquee** desktop icon (Windows) or click the music note icon in the menu bar / system tray.
- **No lyrics, or the wrong song?** Click **Manual Search** in the settings, type the title or artist, and pick one of the versions listed. You can also import your own `.lrc` file. Your choice is remembered and used the next time the song plays.
- **Why do some lyrics not follow the song?** Plain text without a time for each line scrolls slowly as a whole. For a music video that LRCLIB does not have, the lyrics that the label or artist wrote in the video description are shown; they are plain text too, and the bar says where they are from.
- **How do I uninstall?** On Windows, use **Settings → Apps → Installed apps → LyricsMarquee → Uninstall**. On macOS, drag LyricsMarquee from Applications to Trash.

---

<details>
<summary>🛠️ For developers (click to expand)</summary>

Everything is written in Rust and drawn natively, without a browser engine. Architecture, packaging and measurements are in [`rust/README.md`](../rust/README.md) (in Chinese); see also [`CONTRIBUTING.md`](../CONTRIBUTING.md).

```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee/rust
cargo test      # run all tests
cargo run       # start the development version
```

The source code of the Electron version (before 2.0.0) is in the tag [`electron-final`](https://github.com/Peter11300/LyricsMarquee/tree/electron-final).

### Thanks to
- [LRCLIB](https://lrclib.net/) · [SponsorBlock](https://sponsor.ajay.app/) · [opencc-js](https://github.com/nk2028/opencc-js)
- Word-by-word lyrics: [AMLL TTML DataBase](https://github.com/amll-dev/amll-ttml-db) · [LRCLIB](https://lrclib.net/) · [Unison](https://unison.betterlyrics.org) (Unison and the contributor are named when their lyrics are shown)

</details>

## License

[MIT](../LICENSE)
