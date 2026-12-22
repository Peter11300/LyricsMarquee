# LyricsMarquee 2（Rust 版，Windows 與 macOS）

整個程式用 Rust 重寫：歌詞、設定、搜尋視窗都是原生繪製，沒有 HTML／JavaScript，也不帶瀏覽器引擎。
設定檔、歌詞快取、逐首時間微調沿用 Electron 版的同一個資料夾與格式（Windows：`%APPDATA%\lyrics-marquee`；macOS：`~/Library/Application Support/lyrics-marquee`），兩版可以互相切換（先結束其中一版再開另一版）。
macOS 版需要 macOS 13 以上，設計說明在 [`docs/2026-12-22-macos.md`](docs/2026-12-22-macos.md)。
macOS 的 Rust 版還沒發佈，發佈的仍是上一層的 Electron 版，版本號與這裡相同（推送 `v*` 標籤時由 `release.yml` 一起發佈，兩邊版本號不同會中止；發佈後會自動更新 `homebrew-tap` 的版本與校驗碼）。

| Windows，2026-12-22 在同一台電腦量測 | Rust 2.0.0 | Electron 1.5.1 |
|---|---|---|
| 安裝後大小 | 4.5 MB | 252 MB |
| 記憶體（5 行歌詞、逐字上色） | 12～18 MB | 227 MB |
| 播放中 CPU（單核心），5 行 | 3～4% | 22% |
| 播放中 CPU（單核心），全螢幕歌詞 | 18% | 28% |

記憶體是所有處理程序的私有工作集；CPU 是啟動 15 秒後、播放同一首歌 18 秒的平均，不含顯示卡。

| macOS（Apple Silicon），2026-12-22 在同一台電腦量測 | Rust 2.0.0 | Electron 1.5.1 |
|---|---|---|
| 安裝後大小 | 4.4 MB | 223 MB |
| 記憶體，播放中（2 行歌詞、逐字上色） | 37 MB | 308 MB |
| 記憶體，沒在播歌 | 21 MB | 193 MB |
| CPU（單核心），播放中，2 行 | 3% | 15% |
| CPU（單核心），播放中，5 行 | 13% | 未量測 |
| CPU（單核心），沒在播歌 | 0.1% | 1.1% |
| CPU（單核心），全螢幕歌詞 | 27% | 未量測 |

記憶體是所有處理程序的 footprint 合計，含 `media-control`。量測時電腦正忙著編譯其他專案，CPU 數字只適合互相比較；不含視窗伺服器與顯示卡。

## 開發

Windows 需要 Rust（`x86_64-pc-windows-gnu`）與 MinGW-w64（`gcc`、`windres`）；macOS 需要 Rust 與 Xcode 命令列工具。

```bash
cargo test                      # 全部測試
cargo run                       # 開發版
bash -c 'LYRICSMARQUEE_DATA_DIR=/c/temp/lm cargo run'   # 用另外的設定資料夾，不動到平常用的設定
pwsh installer/build.ps1        # 安裝檔與免安裝 ZIP，放在 target/dist（另需 Node.js 與 NSIS 3）
pwsh installer/build.ps1 -Trial # 用別的名稱與資料夾的安裝檔，試裝時不影響已安裝的版本
installer/build-mac.sh          # macOS 的 .app 與 .dmg，放在 target/dist（另需 Node.js，並先在上一層執行 npm ci）
```

沒有真的在播歌時，Windows 可以用假播放器試：`cargo run --example fake_player -- 晴天 周杰倫 269 30 60`。

推送到 `main`、`rust-rewrite` 或對 `main` 開 PR 時，GitHub Actions（`.github/workflows/rust.yml`）會跑全部測試、建出安裝檔與 ZIP，再用已發佈的 1.5.1 實際升級一次（`installer/upgrade-test.ps1`，只在 CI 上跑），檔案可從該次執行的 Artifacts 下載。
macOS 的測試與兩種處理器的 `.dmg` 在 `.github/workflows/rust-mac.yml`，只供試用，發佈流程不會用到。

## 程式怎麼分工

| 位置 | 內容 |
|---|---|
| `src/app/` | 狀態機：收到事件（換歌、查到歌詞、按下選單）後決定要做什麼；不碰視窗也不碰網路 |
| `src/win/` | 視窗、系統匣、媒體偵測、螢幕報讀；只有這裡呼叫 Windows |
| `src/mac/` | 同樣的工作，只有這裡呼叫 macOS |
| `src/overlay.rs`、`src/panel.rs` | 歌詞列與設定畫面的內容 |
| `src/paint.rs`、`src/text.rs` | 畫圖形與文字 |
| `src/track_parser.rs`、`src/title_cleaner.rs` | 從影片標題認出歌名與歌手 |
| `src/lyrics_service.rs`、`src/word_lyrics/` | 找歌詞、找逐字時間 |
| `src/mv_sync/` | MV 對時 |

## 與 JavaScript 版的對照測試

標題解析、繁簡轉換、歌詞評分與解析、MV 對時的答案，都用 `tools/` 裡的產生器從 JavaScript 版取得，存在 `tests/fixtures/`，
`cargo test` 會逐筆比對。JavaScript 版的規則有改時，重新產生：

```bash
node tools/gen_title_fixtures.js
node tools/gen_chinese_fixtures.js
node tools/gen_lyrics_fixtures.js
node tools/mv_fixtures.js
```

標題與歌詞的產生器後面加上數字（例如 `node tools/gen_lyrics_fixtures.js 20000`）會另外產生大量題目：
標題的在 `cargo test` 時一起比對，歌詞的要用 `cargo test --test lyrics_diff -- --ignored`。

## 還沒驗證的部分

- 多螢幕插拔、不同縮放比例之間移動、實際的螢幕報讀軟體
- MSVC 工具鏈
- macOS：真的 Spotify／Apple Music／瀏覽器、用滑鼠拖曳歌詞列、實際按下全域快捷鍵、多螢幕、Intel 版、從 1.5.1 就地升級、登入時啟動
- macOS：沒有開發者憑證，下載後第一次開啟要到「系統設定 → 隱私權與安全性」按「仍要打開」

## 用 Rust 版取代已發佈的 macOS 版之前

- 版本號要比 2.0.0 高，不然現有使用者收不到更新
- arm64 與 x64 的 `.dmg` 都要發佈：只放 arm64 時，舊版的更新功能會讓 Intel 使用者下載到不能執行的檔案
- 新版需要 macOS 13，Electron 版支援到 macOS 11，而舊版的更新功能不檢查系統版本；`homebrew-tap` 的 cask 要加上 `depends_on macos: ">= :ventura"`
- 「全螢幕時自動隱藏」預設開啟，在 Electron 的 macOS 版沒有作用：換到這版後，在全螢幕視窗工作時歌詞會收起來
