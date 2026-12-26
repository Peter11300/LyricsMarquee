# Changelog

All notable changes to **LyricsMarquee** will be documented in this file.

## [2.4.0] - 2026-12-26
### Added
- **Previous and next song**, in the menu of the icon and as shortcuts: Ctrl+Alt+PageUp and Ctrl+Alt+PageDown (macOS: ⌥⌘, and ⌥⌘.). Like play / pause they are for the player whose song is on the lyrics bar, and the bar says so when that player cannot do it, such as "previous" in a single YouTube video. On macOS browsers need `media-control`, as for play / pause.
- **Shortcuts can be changed** in "More settings": press new keys, switch a shortcut off, or go back to the default. Keys that another program uses, that the system needs or that would get in the way of writing are refused with the reason, and the old ones go on working. Everybody's Ctrl+Shift+L and Ctrl+Alt+P (macOS: ⇧⌘L and ⌥⌘P) stay as they are until changed.
- **Choose the lyrics yourself**: "Manual Search" now lists the versions LRCLIB has, with title, singer, length and whether they follow the song. Click one and it is on the lyrics bar at once; it stays with this song and is used every time it plays, matched to the video like any other. "Automatic", the first entry of the list, goes back; so does the menu. Until now the search took one version by itself, did not follow the song, and was forgotten with the next one.
- **Import a `.lrc` file**, or a text without times, in the same window. The program keeps a copy. UTF-8, UTF-16, Big5, GBK, Shift-JIS and Windows-1252 are understood, and a translation with the same time stands behind its line.
- What you chose belongs to one recording: a live version with the same name is looked up as before. Nothing replaces it, neither "Look up again" nor word-by-word lyrics, which only colour the lines that say the same.
- **MV sync keeps working when YouTube changes** (Windows): yt-dlp, the program that gets the sound and the words of a video, was downloaded once and never again. It is now compared with the newest one every week in the background, and every day while it gets nothing. A download must have the checksum that its makers publish, and must run, before it takes the place of the old one.
- The settings say so when MV sync got nothing from three videos in a row, with a button to update it (on macOS the command for Homebrew). They said "✓ Active" before, also with a broken file.

### Fixed
- **Every song skipped while MV sync was working left about 30 MB in the folder for temporary files** (Windows). What older versions have left there is not removed: folders called `_MEI` and a number in `%TEMP%` can be deleted while no such program runs.
- **Lyrics from the description of a video**:
  - Recipes and travel plans are no longer taken for lyrics.
  - Of a Japanese or Korean song, the words that are sung are shown and not their Chinese translation.
  - Below the heading "歌詞" or "Lyrics", a line such as "你說：…" no longer cuts off the rest of the song or hides all of it. Lines with their time in brackets are understood.
  - The heading itself and names above it are no longer shown as the first line.
- A song that is only on YouTube is looked up again by itself when YouTube refuses once. The bar does not say so every time.
- **Japanese lyrics keep their own characters** when lyrics are converted to Traditional Chinese (声, not 聲). Chinese credits and translations in them are still converted.

## [2.3.1] - 2026-12-24
### Fixed
- **MV sync by sound could be many seconds off**, such as 7 and later 15 seconds in 周杰倫's "愛在西元前", or find nothing: only every second place in the video was compared, and the right one may lie between two of them. Every place is compared now. Videos that older versions compared by sound, or found nothing for, are looked at once more.

## [2.3.0] - 2026-12-23
### Added
- **Lyrics from the description of the video**: when LRCLIB has nothing for a music video and it has no subtitles in Chinese, the lyrics that the label or the singer wrote below it are shown. They have no times, and the bar says where they are from. Nothing more is downloaded for it. Works together with "Auto-sync YouTube MVs".

### Fixed
- **Songs that LRCLIB has were not found when the title of the video says more than the name of the song**, such as "多年後 Years Later - 緯來戲劇台" or "無情人 請你離開". Of 46 Mandarin, Cantonese and Taiwanese videos without lyrics, 10 have them now.
- Records on the YouTube channel "Release - Topic" (such as 陳粒's "果实") were looked up as songs of a singer called "Release". The singer is now taken from what YouTube writes below the video.
- A song without lyrics is looked up again once the MV sync programs have been installed.
- The same words were asked several times in another order. A song that is nowhere is given up sooner.

## [2.2.0] - 2026-12-23
### Changed
- **MV sync no longer needs ffmpeg**: the program reads the sound of a video itself. On Windows that is 119 MB less to download, and the ffmpeg that older versions put into the settings folder is removed; one you have installed yourself stays. On macOS `brew install yt-dlp` is enough.
- The parts of the settings window look pressed while the mouse button is held on them.
- macOS: closer to other Mac programs. The menu shows its shortcuts at the right end and has no pictures in front of some entries only, Cmd+comma opens the settings, the hand is for links only, and shortcuts are written as ⇧⌘L and ⌥⌘P.

### Fixed
- **MV sync by sound failed now and then** because YouTube refuses some visits. The download is tried up to three times.
- macOS: some texts told about the lower right corner, a desktop icon, starting the computer or an installer, which is how it is on Windows.
- The English label "Background strength" was cut off.

## [2.1.1] - 2026-12-23
### Changed
- **Far less CPU while a line is sung**: only that line is drawn again, not the whole picture. Measured on one Windows computer: 2% of one core instead of 13% with whole-screen lyrics (2560 x 1440), 0.8% instead of 3.3% with five lines.
- Windows: a new song is noticed after about 0.2 seconds instead of 0.5.
- The Electron version (up to 2.0.0) is gone from the source code; it stays in the tag `electron-final` and in the old releases.

### Fixed
- **The next video of the same song** (audio after the music video, a live version) was shown with the timing of the last one, and after a few of them with the lyrics of another length.
- **A bar on a screen that was unplugged** came back with only an eighth of it to be seen. It now comes back as a whole, and returns when the screen does.
- While the lyrics source was down, hiding and showing the bar ended the wait for it: the song stayed without lyrics.
- Play / Pause says that it cannot reach the player also when the bar is hidden because nothing plays or no lyrics were found.
- Setting the clock of the computer back kept "lyrics not found" on the screen for as long, and stopped the lyrics.
- Windows: with the Electron version still open from its ZIP there were two bars, and both wrote the settings. It is ended now, as on macOS.
- What goes wrong inside with one song no longer closes the program.
- "Look up again" says when nothing was found; switching between Traditional and Simplified no longer looks up podcasts; MV sync switched on in the moment a player leaves out the length starts all the same.
- Line breaks and readings above Kanji in word-by-word files were shown as letters.
- A settings folder that is not there at the start (on a network drive) is no longer replaced by the defaults when it comes back.
- With "reduce motion" switched on, the bars beside the title did not turn pale in a pause.
- Windows: a word over many lines emptied its line; a click on a side handle fixed the width of the bar; the settings window says when another program uses the Play / Pause shortcut.
- macOS: the button for the Homebrew command says that it was copied.
- macOS: the Electron version stayed open beside the new one while it asked whether to install the update. It is stopped now after some seconds; its settings are kept.

## [2.1.0] - 2026-12-23
### Changed
- **The macOS version is rewritten in Rust** as well, and no longer brings a browser engine along. Measured on one Apple Silicon Mac with two lines of lyrics, against 1.5.1:
  - Memory while playing: 37 MB instead of 308 MB, 21 MB instead of 193 MB when nothing plays.
  - CPU while playing: 3% of one core instead of 15%. The computer was busy meanwhile, so take it as a comparison only.
  - Installed size: 4.4 MB instead of 223 MB.
- **It needs macOS 13 or later.** On macOS 11 and 12 please stay with [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0) and choose "Remind Me Later" when it offers this version.
- macOS: "Hide in fullscreen" now does what it says. If the lyrics should stay while you work in a fullscreen window, switch it off in the settings.
- macOS: settings and the timing of each song are kept. If the old version is still open, the new one ends it. macOS may ask once more whether LyricsMarquee may control Spotify, Music or the browser.
- A downloaded update must have the size and checksum that GitHub tells for it, on both systems.

## [2.0.0] - 2026-12-22
### Changed
- **The Windows version is rewritten in Rust** and no longer brings a browser engine along. It looks and works the same. Measured on one computer with five lines of word-by-word lyrics:
  - Memory: 12 to 18 MB instead of 227 MB.
  - CPU while playing: 3 to 4% of one core instead of 22%.
  - Installed size: 4.5 MB instead of 252 MB; the installer is a 2 MB download instead of 86 MB.
- Updating from 1.x on Windows keeps the settings, the timing of each song, the shortcuts and "start with Windows".
- **macOS**: same app as 1.5.1, only the version number is new, so that both systems stay on the same one.

## [1.5.1] - 2026-12-21
### Changed
- **Uses about 80 MB less memory**: the Simplified / Traditional Chinese dictionary is kept once instead of four times, with the same results.
- Takes about 40 MB less disk space: only the four interface languages are shipped with the browser engine.
- Drawing the lyrics bar costs a little less CPU: a background blur that never had a visible effect is gone.

### Fixed
- **Settings and lyric timings could be lost**: a full disk, a power cut or a virus scanner holding the file at startup put everything back to the defaults. The files are now swapped in whole and kept twice.
- **An update could hang at 99%** when the disk was full or the installer was in use, until the app was restarted. It now ends with the reason and can be tried again.
- The app closed for an update even when the installer had not started (taken away by a virus scanner, for example).
- The "new version" dialog opened again every six hours on top of the unanswered one, also during the download.
- The progress of an update and the reason of a failure were replaced by "Update now" a second later while music was playing.
- Pressing Play / Pause twice stopped both players when two were running. Within ten seconds, the second press now brings back what the first one paused.
- Play / Pause says so on the lyrics bar when there is no way to reach the player.
- Word-by-word lyrics showed wrong Traditional characters in lines with certain words (理发 → 理發 instead of 理髮).
- After a short failure of LRCLIB, a song could stay without word-by-word lyrics for a week.
- The timing of a song was forgotten when the browser reported its length late, or a second longer or shorter.

## [1.5.0] - 2026-12-21
### Added
- **Words light up as they are sung**, like karaoke, in one line, several lines and full screen. Word timing comes from the AMLL TTML database, LRCLIB and Unison; songs without it keep showing whole lines. Can be switched off in the settings window.
- Songs without time-synced lyrics on LRCLIB are also looked up in those word-by-word collections.
- **Play / Pause** with Ctrl+Alt+P (⌘⌥P on Mac) or the tray menu, for the player whose song is on the lyrics bar.

### Changed
- Simplified Chinese lyrics are converted to Taiwan wording as well as Traditional characters (信息 → 資訊, 视频 → 影片).

### Fixed
- Lyrics taken from a video's own subtitles stayed in Simplified Chinese with conversion switched on.

## [1.4.0] - 2026-12-21
### Added
- **Custom look**: six one-click color themes plus your own colors, background strength, corner radius, text weight and any installed font, with a live sample in the settings window. The outline around the letters follows the text color, and a hint appears when text and background are too similar.
- Short confirmation on the lyrics bar when the lyrics timing is adjusted.

### Removed
- NetEase Cloud Music and QQ Music as lyrics sources: their terms do not allow third-party software to use the service or to copy whole lyrics. Lyrics now come from LRCLIB only, so fewer Mandarin and Taiwanese songs have time-synced lyrics (in a test of 1,371 YouTube titles, 74% instead of 87%).

### Changed
- **YouTube titles are understood far more often**: `〈〉`, quotes, `|`, `/`, `_` and drama / film names are handled, label channels are no longer taken for the singer, and the original singer is used for covers.
- **Fewer wrong lyrics**: a song with the same name by another singer is only used when its length matches, or when that singer is named in the video title.
- Lyrics of Mandarin songs appear sooner: the fallback sources are asked after two LRCLIB lookups instead of up to sixteen.
- **The badge shows the right names**: a title like "Song - Singer" cannot be decided by itself, so singer and song are corrected by the lyrics that were found.
- **The lyrics bar uses about a fifth of the CPU** it used before while it is visible.
- Manual search starts with the song that is playing, and failures are shown in orange instead of green.
- "Later" on the update dialog asks again after three days instead of never.

### Fixed
- The show / hide shortcut is no longer advertised when another app already uses it; the settings window says so.
- "系統播放" was shown untranslated in the other interface languages.
- **A temporary failure switched off MV sync for a video for good** (tools not installed yet, YouTube refusing, changing the song during the analysis).
- Being offline or rate limited for a moment was remembered as "no lyrics"; the song is now looked up again by itself.
- Closing the tab during a lookup brought the empty bar back; hiding the bar during a manual search left it on "searching"; a late failure of the previous song cleared the lyrics of the new one.
- MV sync and the length check were skipped when the browser reported the length later than the title.
- Lyrics ran ahead and jumped back during story scenes in the middle of a video.
- The timing of a song that was just adjusted could be the first to be forgotten.

## [1.3.0] - 2026-12-20
### Added
- **Synced-lyrics fallback sources**: when LRCLIB has no time-synced version (common for Mandarin songs), NetEase Cloud Music and QQ Music are queried in turn; production-credit lines are stripped and results are checked against the track's artist and length.
- **Adjustable lyrics bar width**: while unlocked, pull either side handle to resize (double-click a handle to return to automatic width); the width is remembered.

### Changed
- **Simpler first run**: one screen with a single "Start" button; every other option is folded under "More settings" and each switch states what happens when it is on and off.
- **"Lyrics not found" is now shown for a few seconds** before the bar hides itself, and the track badge says so when lyrics are plain text or the player gives no playback position (instead of silently scrolling the whole song).
- **Manual search no longer stays locked forever**: the manually found lyrics apply to the current song and automatic detection resumes with the next one.
- **Shorter tray menu**: everyday actions on top, all appearance / behaviour options under "More Options"; the two overlapping auto-hide switches are merged into the same single switch the settings window uses.
- **MV sync components install automatically** in the background on Windows (retried on later launches if the download fails) instead of being an optional button.

### Fixed
- Titles such as `Artist - Song『lyric quote』【動態歌詞】` were parsed as the song "動態歌詞", so no lyrics were found.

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
