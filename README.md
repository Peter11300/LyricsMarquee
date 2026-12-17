# LyricsMarquee ♫ — 免費桌面動態歌詞

打開 **YouTube、Spotify、YouTube Music、Apple Music** 就能在桌面自動浮出同步歌詞！  
**完全免費、免註冊登入、支援 1～11 行與全螢幕歌詞、看影片會自動隱身不擋字幕，連有片頭劇情的 YouTube MV 也能自動對齊。**

[![Download Windows](https://img.shields.io/badge/Windows%2010%2F11-%E4%B8%80%E9%8D%B5%E5%AE%89%E8%A3%9D%E6%AA%94%E4%B8%8B%E8%BC%89-10b981?style=for-the-badge&logo=windows)](https://github.com/Peter11300/LyricsMarquee/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg?style=for-the-badge)](LICENSE)

---

## 📥 3 步驟開始使用（免懂程式）

### 第 1 步：下載安裝檔
前往 **[下載頁面（Releases）](https://github.com/Peter11300/LyricsMarquee/releases/latest)**，點選下載：
- **`LyricsMarquee-Setup-1.1.0.exe`**（推薦！一鍵安裝，自動建好桌面捷徑，之後不想用也可從 Windows 正常解除安裝）
- *（進階免安裝版：若不想安裝，也可下載同頁面的 `LyricsMarquee-1.1.0-win.zip`）*

### 第 2 步：點兩下安裝
雙擊下載好的 `LyricsMarquee-Setup-1.1.0.exe`，幾秒鐘就會自動安裝完畢並開啟 **「快速設定中心」**。

> **💡 如果 Windows 跳出藍色警告「Windows 已保護您的電腦」怎麼辦？**  
> 這是因為本專案為個人免費開源軟體，尚未購買付費商業憑證。請點選畫面上的 **「其他資訊」→「仍要執行」** 即可安心安裝（所有程式碼皆公開於本頁面）。

### 第 3 步：直接播歌！
打開你平常聽歌的 **Spotify、Chrome / Edge（YouTube / YouTube Music）、Apple Music** 開始播放音樂，歌詞就會自動浮出！

---

## ✨ 為什麼好用？

- **想看幾行就看幾行**：內建 **1 行、2 行、3 行、5 行、7 行、11 行** 與 **全螢幕滿版滾動歌詞**，點兩下桌面圖示開啟「快速設定中心」一鍵切換。
- **不干擾打字與工作**：預設**滑鼠完全穿透**，不影響點網頁、玩遊戲，也不會搶走中文注音輸入法的選字焦點。
- **看影片自動隱身**：在 YouTube 看 VLOG、開箱、教學、長影片（超過 12 分鐘）或全螢幕看劇時，會自動隱藏不擋字幕；按 **`Ctrl + Shift + L`** 也能隨時一鍵隱藏／顯示。
- **YouTube MV 自動對時**：遇到有片頭劇情或中段插播的 Official MV，會自動扣除劇情段讓歌詞準確對齊；在「快速設定中心」按一次 **「一鍵自動安裝」** 進階音訊引擎，連冷門華語 MV 也能自動聽聲音對齊！
- **開機自動啟動**：在「快速設定中心」打勾即可，每次開電腦自動在背景待命。
- **繁體中文友善**：簡體歌詞自動轉成繁體中文，支援每首歌各自記住微調秒數。

---

## ❓ 常見問題

**Q：視窗關掉之後，要怎麼重新調整字體大小或行數？**  
A：直接**點兩下桌面上的 LyricsMarquee 圖示**（或點電腦右下角工作列的小音符圖示，若被收合可點一下 `^` 箭頭），就會重新開啟「快速設定中心」。

**Q：有些歌找不到歌詞怎麼辦？**  
A：可以在「快速設定中心」點 **「手動搜尋歌詞」** 直接輸入歌名或歌手。

**Q：不想用了怎麼移除？**  
A：到 Windows「設定 → 應用程式 → 已安裝的應用程式」找到 **LyricsMarquee** 按解除安裝即可完全移除。

---

<details>
<summary>🛠️ 給開發者：技術原理、自行開發與打包（點擊展開）</summary>

### 系統架構
| 模組 | 說明 |
| --- | --- |
| `src/main/windowsGsmtc.ps1` | Windows 原生 WinRT GSMTC 背景輪詢與全螢幕偵測 |
| `src/main/mediaMonitor.js` | 跨平台媒體偵測（Windows GSMTC / macOS `media-control` & AppleScript） |
| `src/main/trackParser.js` | YouTube／瀏覽器雜訊標題清洗、中英雙語拆解、非音樂影片過濾 |
| `src/main/lyricsService.js` | LRCLIB 查詢、多候補評分、OpenCC 繁簡轉換、磁碟快取與 `429` 限流保護 |
| `src/main/mvSyncService.js` | 三層 YouTube MV 自動對時（SponsorBlock / 手動 CC / 8 頻段音訊頻譜互相關對齊）與一鍵引擎下載器 |
| `src/main/index.js` | Electron 主程序、零搶焦點懸浮視窗、系統匣選單、快速設定中心與每曲偏移記憶 |
| `src/renderer/marquee.js` | 60fps 時間插值、MV 分段時間軸映射、多行／全螢幕居中捲動與橫向跑馬燈 |
| `src/renderer/welcome.html` / `welcome.js` | 新手引導與視覺化快速設定中心 |

### 本機開發與打包
```bash
git clone https://github.com/Peter11300/LyricsMarquee.git
cd LyricsMarquee
npm install

# 執行單元測試
npm test

# 啟動開發模式
npm start

# 打包 Windows 一鍵安裝檔 (.exe) 與免安裝版 (.zip)
npm run build:win

# 打包 macOS .dmg（需在 macOS 執行）
npm run build:mac
```

### 致謝與資料來源
- 歌詞資料庫：[LRCLIB](https://lrclib.net/)
- MV 非音樂片段資料：[SponsorBlock](https://sponsor.ajay.app/)
- 繁簡轉換：[opencc-js](https://github.com/nk2028/opencc-js)

</details>

## License

[MIT](LICENSE)
