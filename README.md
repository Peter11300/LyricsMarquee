# LyricsMarquee

> 跨平台（Windows & macOS）透明懸浮／多行／全螢幕桌面歌詞，專為 **Spotify、YouTube（含 Official MV）、YouTube Music、Apple Music 與瀏覽器播放器** 打造。

[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

## 主要特色

- **跨平台原生媒體偵測（免登入、免 API Key）**
  - **Windows 10 / 11**：內建呼叫原生 **GSMTC (`GlobalSystemMediaTransportControls`)** API，直接支援 Spotify、Chrome、Edge、Firefox、Apple Music、VLC 等所有系統媒體播放器，並具備精準時間軸。
  - **macOS**：支援 Spotify、Apple Music 與 Chromium / Safari 瀏覽器分頁，安裝 `media-control` 後可啟用全系統精準對時。
- **三層 YouTube Official MV 全自動對時（片頭劇情＋中段插播自動對齊）**
  1. **SponsorBlock (`music_offtopic`)**：自動扣除 MV 片頭劇情、中段對話與片尾工作人員名單，劇情段自動暫停歌詞。
  2. **YouTube 官方手動 CC 字幕**：當 MV 內建官方手動字幕時，自動比對偏移量；若 LRCLIB 查無冷門新歌，亦可直接作為同步歌詞保底。
  3. **多段音訊頻譜對齊（Spectral Flux Cross-Correlation）**：找不到 SponsorBlock 或 CC 時，自動尋找 YouTube Music 錄音室母帶，透過本機 `yt-dlp` ＋ `ffmpeg` 以純 JS 8 頻段對數頻譜通量分段比對（每 25 秒一段），精準偵測片頭與中段劇情偏移並永久寫入本機快取。
- **多行與全螢幕沉浸歌詞**
  - 支援 **1 / 2 / 3 / 5 / 7 / 11 行** 與 **全螢幕滿版捲動模式**，仿 Apple Music / Spotify 居中高亮放大、上下句漸層淡出與羽化遮罩；同時保留經典單行連續橫向跑馬燈模式。
  - 三種外觀風格（毛玻璃膠囊、全寬跑馬燈條、純透明浮動文字）、五段字體大小（17px ～ 40px）、背景透明度與頂部／中央／底部／自由拖曳位置。
- **零干擾設計（不搶焦點、看影片不擋字幕）**
  - 預設滑鼠穿透（Click-Through）且不搶 Windows 視窗與中文輸入法（注音／新注音）選字焦點。
  - **看影片防干擾**：自動略過瀏覽器長影片（>12 分鐘）、VLOG／開箱／教學／Podcast／影音平台；查無歌詞時自動隱藏；全螢幕看片或玩遊戲時自動隱藏；按 `Ctrl + Shift + L` 隱藏時同步暫停背景查詞；系統匣可個別勾選／忽略指定來源 App。
- **華語／多語 YouTube 雜訊標題清洗與繁簡轉換**
  - 自動處理非官方搬運頻道、`歌名 - 歌手` 反轉、全形 `｜`、`feat.`、單／雙引號、無空格中英雙語歌手（如 `徐暐翔Vash Hsu`），並透過 `opencc-js` 自動轉為繁體中文。
  - 支援**每首歌獨立記憶微調偏移（±0.5s）**、本機磁碟歌詞快取與 LRCLIB `HTTP 429` 限流保護。

---

## 快速安裝（Windows）

1. 前往 [Releases](https://github.com/Peter11300/LyricsMarquee/releases) 下載 `LyricsMarquee-1.0.0-win.zip`（免安裝可攜版）。
2. 解壓縮至任意資料夾（建議 `%LOCALAPPDATA%\Programs\LyricsMarquee`）。
3. 雙擊 `LyricsMarquee.exe` 啟動，右下角系統匣會出現音符圖示。
4. 快捷鍵：`Ctrl + Shift + L`（macOS 為 `Cmd + Shift + L`）一鍵顯示／隱藏。

### 選配：啟用第三層「YouTube MV 音訊頻譜自動對齊」
SponsorBlock 劇情段扣除免安裝任何外部工具即可運作；若希望連未標記 SponsorBlock 的冷門華語 MV 也能自動做音訊波形對齊，請在系統安裝：
- `ffmpeg`（Windows 可用 `winget install Gyan.FFmpeg`）
- `yt-dlp`（可用 `winget install yt-dlp.yt-dlp` 或 `pip install --user yt-dlp`）

---

## 從原始碼開發與打包

```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee
npm install

# 執行單元測試
npm test

# 本機啟動開發模式
npm start

# 打包 Windows 免安裝 zip / 安裝檔
npm run build:win
npm run build:win-installer

# 打包 macOS .dmg（需在 macOS 執行）
npm run build:mac
```

---

## 系統架構概覽

| 模組 | 職責 |
| --- | --- |
| `src/main/windowsGsmtc.ps1` | Windows 原生 WinRT GSMTC 背景輪詢與全螢幕偵測 |
| `src/main/mediaMonitor.js` | 跨平台媒體監聽（Windows GSMTC / macOS `media-control` & AppleScript） |
| `src/main/trackParser.js` | YouTube／瀏覽器雜訊標題清洗、雙語拆解、非音樂影片過濾 |
| `src/main/lyricsService.js` | LRCLIB 查詢、多候補評分、OpenCC 繁簡轉換、磁碟快取與 429 限流保護 |
| `src/main/mvSyncService.js` | 三層 YouTube MV 自動對時（SponsorBlock / 手動 CC / 8 頻段音訊頻譜對齊） |
| `src/main/index.js` | Electron 主程序、懸浮視窗不搶焦點控制、系統匣選單、每曲偏移記憶 |
| `src/renderer/marquee.js` | 60fps 時間插值、MV 分段時間軸映射、多行／全螢幕居中捲動與橫向跑馬燈 |

---

## 致謝與資料來源

- 歌詞資料庫：[LRCLIB](https://lrclib.net/)
- MV 非音樂片段資料：[SponsorBlock](https://sponsor.ajay.app/)
- 繁簡轉換：[opencc-js](https://github.com/nk2028/opencc-js)

## License

[MIT](LICENSE)
