<p align="center">
  <strong>🌐 語言 / Language：</strong>
  <a href="README.md"><strong>繁體中文</strong></a> ·
  <a href="docs/README.en.md">English</a> ·
  <a href="docs/README.zh-CN.md">简体中文</a> ·
  <a href="docs/README.ja.md">日本語</a>
</p>

# LyricsMarquee ♫ — 免費跨平台桌面動態歌詞

打開 **YouTube、Spotify、YouTube Music、Apple Music** 就能在桌面自動浮出同步歌詞！  
**完全免費、免註冊登入、支援 Windows & macOS、內建繁中／簡中／英文／日文介面、1～11 行與全螢幕歌詞、看影片自動隱身不擋字幕，連有片頭劇情的 YouTube MV 也能自動對齊。**

[![Download](https://img.shields.io/badge/下載最新版-Windows%20%26%20macOS-10b981?style=for-the-badge)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![CI](https://github.com/Peter11300/LyricsMarquee/actions/workflows/ci.yml/badge.svg)](https://github.com/Peter11300/LyricsMarquee/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

<p align="center">
  <img src="assets/demo.gif" alt="LyricsMarquee Demo — Floating & Full-Screen Lyrics with YouTube MV Auto-Sync" width="840" />
</p>

---

## 📥 快速下載與安裝（免懂程式）

前往 **[下載頁面（Releases）](https://github.com/Peter11300/LyricsMarquee/releases/latest)** 選擇你的電腦系統：

### 🪟 Windows 10 / 11
1. 下載 **`LyricsMarquee-Setup-2.1.0.exe`**（推薦一鍵安裝；若想免安裝可選 `LyricsMarquee-2.1.0-win.zip`）。
2. 點兩下自動安裝（免系統管理員權限），幾秒內就會建立桌面捷徑並自動開啟 **「快速設定中心」**。
3. **若 Windows 跳出藍色保護畫面**「Windows 已保護您的電腦」：這是個人免費開源軟體未購買商業憑證的正常現象，點 **「其他資訊」→「仍要執行」** 即可。
4. 打開 Spotify、Chrome / Edge（YouTube / YouTube Music）或 Apple Music 播歌就會自動出現歌詞！

### 🍎 macOS 13 以上（Apple Silicon M1–M4 / Intel）
> macOS 11、12 請下載 [2.0.0](https://github.com/Peter11300/LyricsMarquee/releases/tag/v2.0.0)。

1. 依 Mac 晶片下載對應映像檔（或用 Homebrew 一行安裝：`brew install --cask peter11300/tap/lyricsmarquee`）：
   - **M1 / M2 / M3 / M4 晶片**：下載 **`LyricsMarquee-2.1.0-arm64.dmg`**
   - **舊款 Intel Mac**：下載 **`LyricsMarquee-2.1.0-x64.dmg`**
2. 雙擊 `.dmg`，將 **LyricsMarquee** 拖進 **Applications（應用程式）** 資料夾。
3. **首次開啟若遇未簽章提示**：打開「系統設定 → 隱私權與安全性」滑到底按 **「仍要打開」**（或對 App 按右鍵 → 打開）。
4. 首次讀取 Spotify / Apple Music 時 macOS 會詢問自動化權限，請按 **「允許」**。
   - *（選配進階：若常在 Chrome / Safari 看 YouTube，安裝 `brew install media-control` 可啟用瀏覽器精準時間軸同步。）*

---

## ✨ 為什麼好用？

- **多語言介面（自動偵測系統語言）**：內建 **繁體中文、简体中文、English、日本語**，在設定中心可隨時一鍵切換。
- **想看幾行就看幾行**：自由切換 **1 / 2 / 3 / 5 / 7 / 11 行** 與 **全螢幕滿版滾動歌詞**，點兩下桌面圖示（Windows）或右上角選單列音符（macOS）隨時調整。
- **不干擾打字與工作**：預設**滑鼠穿透**，不影響點網頁、玩遊戲，也不搶中文輸入法選字焦點。
- **看影片自動隱身**：在 YouTube 看 VLOG、開箱、教學、超過 12 分鐘長影片或全螢幕看劇時自動隱藏不擋字幕；快捷鍵 **`Ctrl + Shift + L`**（macOS 為 **`⌘ + ⇧ + L`**）隨時開關。
- **YouTube MV 自動對時**：遇到有片頭劇情或中段插播的 Official MV，自動扣除劇情段讓歌詞準確對齊；Windows 第一次啟動會在背景自動裝好對時元件，不用任何操作（沒裝成功時可到設定中心按「重試安裝」；macOS 執行 `brew install yt-dlp ffmpeg`），連冷門華語 MV 也能自動聽聲音對齊。
- **逐字上色，像 KTV 一樣**：唱到哪個字就亮到哪個字，單行、多行和全螢幕都可以。**不是每首歌都有**：要有逐字資料的歌才會（目前約四分之一，熱門歌較多），沒有的歌維持整句顯示，也可以在設定中心關掉。
- **外觀自己配**：六種配色一鍵套用，也能自己調文字與背景顏色、濃度、圓角、粗細和字體，邊調邊看效果。
- **位置、寬度自己決定**：在設定中心點「拖曳移動／調寬度」，按住歌詞列拖到喜歡的位置、拉左右兩側調整寬度（在側邊把手上點兩下恢復自動寬度），再按「鎖定位置」。
- **自動檢查更新 & 開機自啟**：有新版時會自動提醒，點一下就能下載升級並保留所有設定與快取。

---

## ❓ 常見問題

**Q：視窗關掉之後，要怎麼重新打開設定畫面？**  
- **Windows**：直接點兩下桌面的 **LyricsMarquee** 圖示，或點右下角工作列音符（若被收合請點 `^`）。
- **macOS**：點螢幕右上角選單列的小音符圖示 → `開啟快速設定中心…`。

**Q：某些冷門歌找不到歌詞怎麼辦？**  
在設定中心點 **「手動搜尋歌詞」** 直接輸入歌名或歌手即可。

**Q：不想用了怎麼移除？**  
- **Windows**：到「設定 → 應用程式 → 已安裝的應用程式」找到 LyricsMarquee 解除安裝。
- **macOS**：從 Applications 資料夾把 LyricsMarquee 拖進垃圾桶即可。

---

<details>
<summary>🛠️ 給開發者：架構說明與本機開發（點擊展開）</summary>

### 專案架構
| 模組 | 職責 |
| --- | --- |
| `src/shared/i18n.js` | 四國語言（`zh-TW` / `zh-CN` / `en` / `ja`）單一字典與系統語系偵測 |
| `src/main/windowsGsmtc.ps1` | Windows 原生 WinRT GSMTC 背景輪詢與全螢幕偵測 |
| `src/main/mediaMonitor.js` | 跨平台媒體監聽（Windows GSMTC / macOS `media-control` & AppleScript） |
| `src/main/titleCleaner.js` | 清掉 YouTube 標題裡的雜訊、戲劇名與標籤 |
| `src/main/trackParser.js` | 從標題列出可能的「歌手／歌名」組合、雙語拆解、非音樂影片過濾 |
| `src/main/lyricsService.js` | LRCLIB 查詢、多候補評分、磁碟快取與 `429` 限流保護 |
| `src/main/chineseConversion.js` | OpenCC 繁簡轉換，共用一份詞庫以節省記憶體 |
| `src/main/wordLyrics.js` | 逐字歌詞：讀取 AMLL / LRCLIB / Unison，檢查是不是真的逐字，並對齊到正在播的版本 |
| `src/shared/appearance.js` | 自訂外觀的配色、檢查與套用 |
| `src/main/userFile.js` | 設定與時間調整的安全存檔（先寫好再換上，並保留備份） |
| `src/main/trackOffsets.js` | 每首歌各自的時間調整 |
| `src/main/mvSyncService.js` | 三層 YouTube MV 自動對時（SponsorBlock / 手動 CC / 8 頻段音訊頻譜對齊） |
| `src/main/updateService.js` | GitHub Releases 自動版本檢查、PE/DMG 驗證與一鍵更新 |
| `src/main/index.js` | Electron 主程序、零搶焦點懸浮視窗、系統匣選單、快速設定中心 |
| `src/renderer/` | 60fps 跑馬燈／多行／全螢幕渲染、快速設定中心、手動搜尋視窗 |

### 本機開發與打包
```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee
npm install
npm test        # 執行全部單元測試
npm start       # 啟動開發模式
npm run build:mac   # 打包 macOS Apple Silicon + Intel (.dmg)
python scripts/make-demo.py   # 介面改版後，重錄示範影片／GIF／教學圖
```

從 2.1 起，Windows 與 macOS 版都用 Rust 寫成（不帶瀏覽器引擎），程式與打包方式在 [`rust/`](rust/README.md)；上表與上面的指令是之前的 Electron 版，已不再發佈，留著產生 Rust 版的對照測試。

### 致謝
- [LRCLIB](https://lrclib.net/) · [SponsorBlock](https://sponsor.ajay.app/) · [opencc-js](https://github.com/nk2028/opencc-js)
- 逐字歌詞：[AMLL TTML DataBase](https://github.com/amll-dev/amll-ttml-db) · [LRCLIB](https://lrclib.net/) · [Unison](https://unison.betterlyrics.org)（使用時會標示 Unison 與投稿者）

</details>

## License

[MIT](LICENSE)
