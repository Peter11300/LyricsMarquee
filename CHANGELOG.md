# Changelog

All notable changes to **LyricsMarquee** will be documented in this file.

## [1.2.0] - 2026-12-17
### Added
- **Auto-Updater**: Automatic background update checks against GitHub Releases (startup + every 6 hours) and manual check button; 1-click download & upgrade on Windows (PE verification + auto-relaunch) and architecture-matched `.dmg` download on macOS.
- **4-Language UI (i18n)**: Built-in Traditional Chinese (`zh-TW`), Simplified Chinese (`zh-CN`), English (`en`), and Japanese (`ja`) with automatic system locale detection and instant live switching.
- **Cross-Platform CI/CD**: GitHub Actions workflows for 3-OS unit testing (`ubuntu-latest`, `windows-latest`, `macos-latest`) and tag-triggered automated release builds for Windows (`Setup.exe` + `-win.zip`) and macOS (`arm64.dmg` + `x64.dmg`).
- **Official Product Landing Page & Homebrew Tap**: GitHub Pages site (`https://peter11300.github.io/LyricsMarquee/`) with OS/language auto-detection, SEO structured data, and `brew install --cask peter11300/tap/lyricsmarquee`.
- **Community Standards**: Issue templates (Bug / MV Sync / Feature), PR template, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, and GitHub Discussions.

### Fixed
- Homebrew binary path resolution (`/opt/homebrew/bin`, `/usr/local/bin`) on macOS Finder-launched apps.
- Title-weighted YouTube video matching so same-duration MVs by the same artist never collide.

## [1.1.0] - 2026-12-17
### Added
- One-click Windows NSIS installer (`LyricsMarquee-Setup.exe`) with custom multi-resolution app icon and automatic Desktop / Start Menu shortcuts.
- Visual **Quick Control Center** (`welcome.html`) opening on first launch and whenever the Desktop icon is clicked while running.
- Built-in **Launch at Startup** toggle and Windows 1-click **MV Audio Alignment Engine** installer (`yt-dlp` + `ffmpeg`).

## [1.0.0] - 2026-12-17
### Added
- Initial open-source release with Windows GSMTC & macOS media detection, LRCLIB synced lyrics, OpenCC Traditional Chinese conversion, 1–11 lines & full-screen scrolling modes, zero focus-stealing Windows overlay, smart non-music video auto-hide, per-track offset memory, and 3-layer YouTube Official MV auto-sync (SponsorBlock + Manual CC + 8-band Spectral Flux audio alignment).
